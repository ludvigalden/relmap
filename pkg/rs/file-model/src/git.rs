//! git's ignore and attribute rules, read as git reads them: an ignored
//! directory hides everything below it, and the last matching line wins
//! for each attribute. The caller hands the lines over.

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// The ignore rules of one `.gitignore`, matched against paths below
/// the root-relative directory it lies in.
#[derive(Clone, Debug)]
pub struct Level {
    dir: String,
    rules: Gitignore,
}

/// A `.gitignore` or `.gitattributes` pattern as the matcher must read it
/// to match as git does: git's wildmatch knows no braces, so `{` and `}`
/// are characters of a name (`*.{js,ts}` names a file of that name, not
/// two extensions). An escaped one stays as written.
pub fn literal_braces(pattern: &str) -> std::borrow::Cow<'_, str> {
    if !pattern.contains(['{', '}']) {
        return std::borrow::Cow::Borrowed(pattern);
    }
    let mut out = String::with_capacity(pattern.len() + 2);
    let mut escaped = false;
    for c in pattern.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '{' || c == '}' {
            out.push('\\');
        }
        out.push(c);
    }
    std::borrow::Cow::Owned(out)
}

impl Level {
    /// The rules `lines` make for the directory `dir` (`.` for the
    /// root). A line that is no valid pattern never matches, as in git.
    pub fn new<S: AsRef<str>>(dir: &str, lines: &[S]) -> Level {
        let dir = if dir.is_empty() { "." } else { dir };
        let mut builder = GitignoreBuilder::new(dir);
        for line in lines {
            let _never_matches = builder.add_line(None, &literal_braces(line.as_ref()));
        }
        let rules = builder.build().unwrap_or_else(|_| Gitignore::empty());
        Level {
            dir: dir.to_owned(),
            rules,
        }
    }

    /// What the last line matching `path` says: `Some(true)` ignored,
    /// `Some(false)` re-included, `None` when no line matches. Only the
    /// path itself is matched, not its directories.
    pub fn decided(&self, path: &str, dir: bool) -> Option<bool> {
        if !below(path, &self.dir) {
            return None;
        }
        match self.rules.matched(path, dir) {
            Match::Ignore(_) => Some(true),
            Match::Whitelist(_) => Some(false),
            Match::None => None,
        }
    }
}

/// Whether `path` lies below the directory `dir`.
fn below(path: &str, dir: &str) -> bool {
    dir == "."
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The `.gitignore` files of a tree, shallowest first.
#[derive(Clone, Debug, Default)]
pub struct Ignores {
    levels: Vec<Level>,
}

impl Ignores {
    /// The rules of the root's `.gitignore` alone.
    pub fn root<S: AsRef<str>>(lines: &[S]) -> Ignores {
        Ignores {
            levels: vec![Level::new(".", lines)],
        }
    }

    /// Lines read after the root's lines so far, as if appended to its
    /// `.gitignore`: git's last matching line still decides, since a
    /// later root level is asked before an earlier one. Nothing is
    /// recompiled but the new lines.
    pub fn append<S: AsRef<str>>(&mut self, lines: &[S]) {
        if !lines.is_empty() {
            self.push(Level::new(".", lines));
        }
    }

    /// Adds a deeper `.gitignore`'s rules.
    pub fn push(&mut self, level: Level) {
        self.levels.push(level);
        self.levels.sort_by_key(|level| depth(&level.dir));
    }

    /// What the rules say of `path` itself: the deepest file with a
    /// matching line decides, and its last such line wins.
    fn decided(&self, path: &str, dir: bool) -> Option<bool> {
        self.levels
            .iter()
            .rev()
            .find_map(|level| level.decided(path, dir))
    }

    /// Whether git ignores the root-relative `path`: a directory on the
    /// way that is ignored hides it whatever a later line says, as git
    /// never descends into an ignored directory.
    pub fn ignored(&self, path: &str, dir: bool) -> bool {
        self.ignored_at(path, dir).is_some()
    }

    /// [`Self::ignored_at`] with `extra` read after every root level, as
    /// if its lines were appended to the root's `.gitignore`. For rules
    /// that hold root levels only.
    pub fn ignored_at_with(&self, extra: &Level, path: &str, dir: bool) -> Option<(String, bool)> {
        self.walk(path, dir, Some(extra))
    }

    /// The first path on the way to `path` (one of its directories, or
    /// itself) that git ignores, with whether it is a directory.
    pub fn ignored_at(&self, path: &str, dir: bool) -> Option<(String, bool)> {
        self.walk(path, dir, None)
    }

    fn walk(&self, path: &str, dir: bool, extra: Option<&Level>) -> Option<(String, bool)> {
        let parts: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let mut here = String::new();
        for (at, part) in parts.iter().enumerate() {
            if !here.is_empty() {
                here.push('/');
            }
            here.push_str(part);
            let is_dir = at + 1 < parts.len() || dir;
            let decided = extra
                .and_then(|extra| extra.decided(&here, is_dir))
                .or_else(|| self.decided(&here, is_dir));
            if decided == Some(true) {
                return Some((here, is_dir));
            }
        }
        None
    }
}

fn depth(dir: &str) -> usize {
    if dir == "." {
        0
    } else {
        dir.split('/').count()
    }
}

/// Whether a pattern holds a wildcard of git's patterns.
pub fn has_wildcard(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '\\'])
}

// ---- attributes -----------------------------------------------------------

/// How one line of a `.gitattributes` leaves an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// `NAME`
    Set,
    /// `-NAME`
    Unset,
    /// `NAME=VALUE`
    Value(String),
    /// `!NAME`: back to unspecified.
    Unspecified,
}

/// One line of a `.gitattributes`: its pattern and what it does to each
/// attribute it names, macros expanded (`binary` is `-diff -merge
/// -text`).
#[derive(Clone, Debug)]
struct Line {
    pattern: Gitignore,
    states: Vec<(String, State)>,
}

/// The lines of a `.gitattributes` at the root, read as git reads them.
#[derive(Clone, Debug, Default)]
pub struct Attributes {
    lines: Vec<Line>,
}

/// The attribute words of a line, macros expanded.
pub fn states(words: &[&str]) -> Vec<(String, State)> {
    let mut out = Vec::new();
    for word in words {
        let (name, state) = if let Some(name) = word.strip_prefix('-') {
            (name, State::Unset)
        } else if let Some(name) = word.strip_prefix('!') {
            (name, State::Unspecified)
        } else if let Some((name, value)) = word.split_once('=') {
            (name, State::Value(value.to_owned()))
        } else {
            (*word, State::Set)
        };
        if name == "binary" && state == State::Set {
            for implied in ["diff", "merge", "text"] {
                out.push((implied.to_owned(), State::Unset));
            }
        }
        out.push((name.to_owned(), state));
    }
    out
}

/// The pattern of a `.gitattributes` line and the words after it: the
/// first word, or, where the line starts with `"`, the string git reads
/// there as C-style quoted (`\"`, `\\`, `\t`, `\n`, `\r`, octal
/// `\NNN`). `None` for a quote that does not close.
pub fn attribute_pattern(line: &str) -> Option<(String, &str)> {
    let line = line.trim_start();
    let Some(quoted) = line.strip_prefix('"') else {
        let end = line.find(char::is_whitespace).unwrap_or(line.len());
        return Some((line[..end].to_owned(), &line[end..]));
    };
    let mut bytes = Vec::new();
    let mut chars = quoted.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => {
                let pattern = String::from_utf8_lossy(&bytes).into_owned();
                return Some((pattern, &quoted[at + 1..]));
            }
            '\\' => {
                let (_, escaped) = chars.next()?;
                let byte = match escaped {
                    'a' => 0x07,
                    'b' => 0x08,
                    't' => b'\t',
                    'n' => b'\n',
                    'v' => 0x0b,
                    'f' => 0x0c,
                    'r' => b'\r',
                    '"' => b'"',
                    '\\' => b'\\',
                    '0'..='3' => {
                        let mut value = escaped.to_digit(8)?;
                        for _ in 0..2 {
                            let (_, digit) = chars.next()?;
                            value = value * 8 + digit.to_digit(8)?;
                        }
                        u8::try_from(value).ok()?
                    }
                    _ => return None,
                };
                bytes.push(byte);
            }
            other => {
                let mut buffer = [0; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }
    None
}

/// A path from the root as the anchored `.gitattributes` pattern that
/// matches that file alone: git's wildcards and escape (`*`, `?`, `[`,
/// `\`) escaped with `\`, and the whole C-style quoted, as git reads a
/// pattern that starts with `"`, where the path holds whitespace (which
/// would end the pattern), a `"` or a control character.
pub fn literal_pattern(path: &str) -> String {
    let mut pattern = String::from("/");
    for c in path.trim_start_matches('/').chars() {
        if matches!(c, '*' | '?' | '[' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    if !pattern
        .chars()
        .any(|c| c.is_ascii_whitespace() || c == '"' || c.is_ascii_control())
    {
        return pattern;
    }
    let mut quoted = String::from("\"");
    for c in pattern.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            c if c.is_ascii_control() => quoted.push_str(&format!("\\{:03o}", c as u32)),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

impl Attributes {
    /// The rules of a root `.gitattributes` holding `text`. Comments,
    /// blank lines and negated patterns (which git refuses) say
    /// nothing.
    pub fn new(text: &str) -> Attributes {
        let mut lines = Vec::new();
        // git reads past a byte-order mark.
        for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let Some((pattern, rest)) = attribute_pattern(line) else {
                continue;
            };
            let words: Vec<&str> = rest.split_whitespace().collect();
            let mut builder = GitignoreBuilder::new(".");
            if builder.add_line(None, &literal_braces(&pattern)).is_err() {
                continue;
            }
            let Ok(pattern) = builder.build() else {
                continue;
            };
            lines.push(Line {
                pattern,
                states: states(&words),
            });
        }
        Attributes { lines }
    }

    /// Whether a line's pattern matches the root-relative file `path`,
    /// whatever the line sets.
    pub fn matches(&self, path: &str) -> bool {
        self.lines
            .iter()
            .any(|line| matches!(line.pattern.matched(path, false), Match::Ignore(_)))
    }

    /// The state of `attribute` for the root-relative file `path`: that
    /// of the last line matching the file that names it; `None` while
    /// unspecified.
    pub fn of(&self, path: &str, attribute: &str) -> Option<State> {
        for line in self.lines.iter().rev() {
            if !matches!(line.pattern.matched(path, false), Match::Ignore(_)) {
                continue;
            }
            if let Some((_, state)) = line.states.iter().rev().find(|(name, _)| name == attribute) {
                return match state {
                    State::Unspecified => None,
                    other => Some(other.clone()),
                };
            }
        }
        None
    }
}
