//! Placeholder expansion: `{name}`, with `{{`/`}}` as literal braces.
//! Plan-time values are substituted; executor-only values stay [`Late`];
//! an unknown name is an error value.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::Ref;

/// A value the executor fills in just before it spawns the task.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Late {
    /// `{capture.A.K}`: the value action `A` captured under key `K`.
    Capture { action: Ref, key: String },
    /// `{tool.NAME}`: the path of a tool's executable.
    Tool(Ref),
    /// `{tool.NAME}` naming another executable of a tool's recipe.
    Bin { tool: Ref, name: String },
    /// `{fact.NAME}`: a value the version probe of the task's tool yields.
    Fact { tool: Option<Ref>, name: String },
    /// `{scratch}`: a per-task directory outside the repository.
    Scratch,
    /// A path inside the task's scratch directory (`{work.overlay}`,
    /// `{work.dir}`).
    InScratch(String),
    /// `{slots}`: the process slots the task holds, its `slots` within
    /// `--max-tools`.
    Slots,
}

impl fmt::Display for Late {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Late::Capture { action, key } => write!(out, "{{capture.{action}.{key}}}"),
            Late::Tool(name) => write!(out, "{{tool.{name}}}"),
            Late::Bin { name, .. } => write!(out, "{{tool.{name}}}"),
            Late::Fact { name, .. } => write!(out, "{{fact.{name}}}"),
            Late::Scratch => write!(out, "{{scratch}}"),
            Late::InScratch(path) => write!(out, "{{scratch}}/{path}"),
            Late::Slots => write!(out, "{{slots}}"),
        }
    }
}

/// A piece of an expanded argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Lit(String),
    Late(Late),
}

/// One expanded argument: text, with late-bound values kept symbolic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arg {
    pub pieces: Vec<Piece>,
}

impl Arg {
    pub fn lit(text: &str) -> Arg {
        Arg {
            pieces: vec![Piece::Lit(text.to_string())],
        }
    }

    /// The late-bound values the argument still needs.
    pub fn lates(&self) -> impl Iterator<Item = &Late> {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Late(late) => Some(late),
            Piece::Lit(_) => None,
        })
    }

    pub fn is_resolved(&self) -> bool {
        self.lates().next().is_none()
    }

    /// The final text, with every late-bound value supplied by `fill`;
    /// the first value `fill` cannot supply is the error.
    pub fn resolve(&self, fill: &dyn Fn(&Late) -> Option<String>) -> Result<String, Late> {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Lit(text) => out.push_str(text),
                Piece::Late(late) => out.push_str(&fill(late).ok_or_else(|| late.clone())?),
            }
        }
        Ok(out)
    }
}

/// The text of the argument; late-bound values print as their
/// placeholders.
impl fmt::Display for Arg {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for piece in &self.pieces {
            match piece {
                Piece::Lit(text) => out.write_str(text)?,
                Piece::Late(late) => write!(out, "{late}")?,
            }
        }
        Ok(())
    }
}

/// A placeholder nothing provides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandError {
    pub placeholder: String,
    /// The declared argument it appears in.
    pub argument: String,
}

impl fmt::Display for ExpandError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "nothing provides {{{}}} in \"{}\"",
            self.placeholder, self.argument
        )
    }
}

/// What a name resolves to.
pub enum Lookup {
    Value(String),
    Late(Late),
    Unknown,
}

/// A token of a declared argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Lit(String),
    Name(String),
}

/// A placeholder's name: a lowercase letter, then letters, digits, `.`,
/// `-` and `_`. A capture's key alone may carry the prefix its capture
/// adds, a word and a colon before the name (`capture.build.cdylib:NAME`).
fn is_name(text: &str) -> bool {
    fn plain(text: &str) -> bool {
        let mut chars = text.chars();
        chars.next().is_some_and(|first| first.is_ascii_lowercase())
            && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    }
    let Some((head, name)) = text.split_once(':') else {
        return plain(text);
    };
    plain(head)
        && head
            .strip_prefix("capture.")
            .and_then(|rest| rest.rsplit_once('.'))
            .is_some_and(|(action, prefix)| !action.is_empty() && !prefix.is_empty())
        && !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
}

/// Splits a declared argument into literal text and placeholder names.
pub fn tokenize(template: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut lit = String::new();
    let mut rest = template;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("{{") {
            lit.push('{');
            rest = after;
        } else if let Some(after) = rest.strip_prefix("}}") {
            lit.push('}');
            rest = after;
        } else if first == '{'
            && let Some(close) = rest.find('}')
            && is_name(&rest[1..close])
        {
            if !lit.is_empty() {
                tokens.push(Token::Lit(std::mem::take(&mut lit)));
            }
            tokens.push(Token::Name(rest[1..close].to_string()));
            rest = &rest[close + 1..];
        } else {
            lit.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    if !lit.is_empty() {
        tokens.push(Token::Lit(lit));
    }
    tokens
}

/// The placeholder a declared argument consists of, when it is nothing
/// else (`{files}`, `{members}`, an argument group's name).
pub fn sole_placeholder(template: &str) -> Option<String> {
    match tokenize(template).as_slice() {
        [Token::Name(name)] => Some(name.clone()),
        _ => None,
    }
}

/// Whether an argv hands a task's members to its tool: an argument that
/// is `{members}`, `{files}` (`files` true: an action on files) or
/// `{dirs}` (`dirs` true: an action on directories), written directly or
/// in an argument group the argv names (`group` answers a name with that
/// group's argv; groups expand one level deep, as a task's argv does).
/// An argv that hands none runs its tool over whatever the tool finds
/// from its working directory, however narrow the request.
pub fn hands_members(
    argv: &[&str],
    files: bool,
    dirs: bool,
    group: &dyn Fn(&str) -> Option<Vec<String>>,
) -> bool {
    let lists =
        |name: &str| name == "members" || (files && name == "files") || (dirs && name == "dirs");
    argv.iter()
        .any(|template| match sole_placeholder(template) {
            Some(name) if lists(&name) => true,
            Some(name) => group(&name).is_some_and(|inner| {
                inner
                    .iter()
                    .any(|template| sole_placeholder(template).is_some_and(|name| lists(&name)))
            }),
            None => false,
        })
}

/// Expands one declared argument.
pub fn expand(template: &str, lookup: &dyn Fn(&str) -> Lookup) -> Result<Arg, ExpandError> {
    fn push(out: &mut Vec<Piece>, text: &str) {
        match out.last_mut() {
            Some(Piece::Lit(last)) => last.push_str(text),
            _ => out.push(Piece::Lit(text.to_string())),
        }
    }
    let mut out: Vec<Piece> = Vec::new();
    for token in tokenize(template) {
        match token {
            Token::Lit(text) => push(&mut out, &text),
            Token::Name(name) => match lookup(&name) {
                Lookup::Value(value) => push(&mut out, &value),
                Lookup::Late(late) => out.push(Piece::Late(late)),
                Lookup::Unknown => {
                    return Err(ExpandError {
                        placeholder: name,
                        argument: template.to_string(),
                    });
                }
            },
        }
    }
    if out.is_empty() {
        out.push(Piece::Lit(String::new()));
    }
    Ok(Arg { pieces: out })
}

/// Substitutes the names a table knows and leaves every other
/// placeholder as written: for values declared inside parsers, where an
/// unknown name is not the parser's to judge.
pub fn substitute(template: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for token in tokenize(template) {
        match token {
            Token::Lit(text) => out.push_str(&text),
            Token::Name(name) => match values.get(&name) {
                Some(value) => out.push_str(value),
                None => {
                    out.push('{');
                    out.push_str(&name);
                    out.push('}');
                }
            },
        }
    }
    out
}

/// The digit runs of a version, for ordering (`1.26.0` → `[1, 26, 0]`).
pub fn version_key(version: &str) -> Vec<u64> {
    version
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().unwrap_or(u64::MAX))
        .collect()
}

/// Orders two versions by their digit runs, a missing run counting as
/// zero (`1.26` equals `1.26.0`).
pub fn version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let (mut left, mut right) = (version_key(left), version_key(right));
    let len = left.len().max(right.len());
    left.resize(len, 0);
    right.resize(len, 0);
    left.cmp(&right)
}

/// Whether a version satisfies a comparison such as `>=3`, `<1.80`,
/// `=2.5` or a bare `3` (the version starts with those components).
pub fn version_satisfies(version: &str, spec: &str) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let spec = spec.trim();
    let (op, wanted) = ["<=", ">=", "==", "!=", "<", ">", "="]
        .iter()
        .find_map(|op| spec.strip_prefix(op).map(|rest| (*op, rest.trim())))
        .unwrap_or(("~", spec));
    let order = version_cmp(version, wanted);
    match op {
        "<=" => order != Greater,
        ">=" => order != Less,
        "<" => order == Less,
        ">" => order == Greater,
        "!=" => order != Equal,
        "=" | "==" => order == Equal,
        _ => version_key(version).starts_with(&version_key(wanted)),
    }
}
