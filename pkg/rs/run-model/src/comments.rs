//! The comment check: comment kinds, their limits and extensions, and
//! the blocks of a text over them. A block spans blank lines and ends at
//! code or a directive. Pure.

use std::collections::BTreeMap;

use map_kdl::types::{CommentDisable, CommentExtension, CommentKind};
use map_model::{Finding, Site};

use crate::declared::{Declarations, Layer};
use crate::glob::Glob;

/// The kind source code's comments are of.
pub const CODE: &str = "code";

/// The kinds every map knows, with their limits: code comments at most
/// 250 characters and 5 lines a block; script and data comments
/// unlimited until a map limits them.
const KINDS: [(&str, Option<u64>, Option<u64>); 3] = [
    (CODE, Some(250), Some(5)),
    ("script", None, None),
    ("data", None, None),
];

/// The extensions every map knows: the kind and the delimiter of each.
const EXTENSIONS: [(&str, &str, &str); 23] = [
    ("rs", CODE, "//"),
    ("go", CODE, "//"),
    ("js", CODE, "//"),
    ("jsx", CODE, "//"),
    ("mjs", CODE, "//"),
    ("cjs", CODE, "//"),
    ("ts", CODE, "//"),
    ("tsx", CODE, "//"),
    ("mts", CODE, "//"),
    ("cts", CODE, "//"),
    ("py", CODE, "#"),
    ("sh", "script", "#"),
    ("bash", "script", "#"),
    ("zsh", "script", "#"),
    ("kdl", "data", "//"),
    ("toml", "data", "#"),
    ("yaml", "data", "#"),
    ("yml", "data", "#"),
    ("c", CODE, "//"),
    ("h", CODE, "//"),
    ("cpp", CODE, "//"),
    ("java", CODE, "//"),
    ("swift", CODE, "//"),
];

/// What a line comment's text begins with when it speaks to a tool, not
/// a reader: it ends a block and is not counted.
const DIRECTIVES: [&str; 20] = [
    "go:",
    "nolint",
    "lint:",
    "fmt:",
    "eslint-",
    "@ts-",
    "prettier-ignore",
    "biome-ignore",
    "oxlint-",
    "rustfmt:",
    "noqa",
    "type:",
    "pylint:",
    "pyright:",
    "mypy:",
    "shellcheck ",
    "yamllint ",
    "taplo:",
    "-*-",
    "SPDX-",
];

/// The limits of a block: none where `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub chars: Option<u64>,
    pub lines: Option<u64>,
}

impl Limits {
    /// Whether a block is held to anything at all.
    pub fn any(self) -> bool {
        self.chars.is_some() || self.lines.is_some()
    }

    /// What the limits are, as a finding says them.
    pub fn shown(self) -> String {
        let mut said = Vec::new();
        if let Some(chars) = self.chars {
            said.push(format!("{chars} character(s)"));
        }
        if let Some(lines) = self.lines {
            said.push(format!("{lines} line(s)"));
        }
        said.join(", ")
    }
}

/// How the files of one extension are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub kind: String,
    pub delimiter: String,
    /// The extension's own limits, over its kind's.
    pub own: Limits,
}

/// One `disable` in force.
#[derive(Clone, Debug)]
pub struct Excuse {
    pub kind: String,
    /// The patterns as written; empty for everywhere.
    pub globs: Vec<String>,
    pub reason: String,
    pub site: Site,
    compiled: Vec<Glob>,
}

impl Excuse {
    /// What the disable names, as a line says it.
    pub fn shown(&self) -> String {
        if self.globs.is_empty() {
            "everywhere".to_owned()
        } else {
            self.globs
                .iter()
                .map(|glob| format!("\"{glob}\""))
                .collect::<Vec<_>>()
                .join(" ")
        }
    }

    fn covers(&self, kind: &str, path: &str) -> bool {
        self.kind == kind
            && (self.compiled.is_empty() || self.compiled.iter().any(|glob| glob.matches(path)))
    }
}

/// The comment check a map declares.
#[derive(Clone, Debug)]
pub struct Policy {
    pub kinds: BTreeMap<String, Limits>,
    pub extensions: BTreeMap<String, Extension>,
    pub excuses: Vec<Excuse>,
}

/// What a file is read as: its kind, delimiter and limits.
#[derive(Clone, Debug)]
pub struct Reading<'p> {
    pub kind: &'p str,
    pub delimiter: &'p str,
    pub limits: Limits,
    /// The disable that turns the kind off for the file, by index.
    pub excused: Option<usize>,
}

impl Policy {
    /// How the file at `path` is read; `None` when its extension names
    /// no kind or its kind has no limits.
    pub fn reading(&self, path: &str) -> Option<Reading<'_>> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        let extension = self.extensions.get(extension)?;
        let kind = self.kinds.get(&extension.kind).copied().unwrap_or_default();
        let limits = Limits {
            chars: extension.own.chars.or(kind.chars),
            lines: extension.own.lines.or(kind.lines),
        };
        if !limits.any() {
            return None;
        }
        let excused = self
            .excuses
            .iter()
            .position(|excuse| excuse.covers(&extension.kind, path));
        Some(Reading {
            kind: &extension.kind,
            delimiter: &extension.delimiter,
            limits,
            excused,
        })
    }
}

fn positive(value: Option<i64>) -> Option<u64> {
    value.and_then(|value| u64::try_from(value).ok())
}

fn merge_kind(kinds: &mut BTreeMap<String, Limits>, kind: &CommentKind) {
    let entry = kinds.entry(kind.name.as_str().to_owned()).or_default();
    if let Some(chars) = positive(kind.chars) {
        entry.chars = Some(chars);
    }
    if let Some(lines) = positive(kind.lines) {
        entry.lines = Some(lines);
    }
}

fn merge_extension(extensions: &mut BTreeMap<String, Extension>, written: &CommentExtension) {
    let name = written.extension.as_str().to_owned();
    let known = extensions.get(&name).cloned();
    let (Some(kind), Some(delimiter)) = (
        written
            .kind
            .as_ref()
            .map(|kind| kind.as_str().to_owned())
            .or_else(|| known.as_ref().map(|known| known.kind.clone())),
        written
            .delimiter
            .as_ref()
            .map(|delimiter| delimiter.as_str().to_owned())
            .or_else(|| known.as_ref().map(|known| known.delimiter.clone())),
    ) else {
        return;
    };
    let mut own = known.map(|known| known.own).unwrap_or_default();
    if let Some(chars) = positive(written.chars) {
        own.chars = Some(chars);
    }
    if let Some(lines) = positive(written.lines) {
        own.lines = Some(lines);
    }
    extensions.insert(
        name,
        Extension {
            kind,
            delimiter,
            own,
        },
    );
}

fn excuse_of(disable: &CommentDisable, site: &Site) -> Excuse {
    Excuse {
        kind: disable.kind.as_str().to_owned(),
        globs: disable.globs.clone(),
        reason: disable.reason.as_str().to_owned(),
        site: site.clone(),
        compiled: disable.globs.iter().map(|glob| Glob::new(glob)).collect(),
    }
}

/// The comment check the committed map declares; `None` when no
/// committed document declares one. The built-in kinds and extensions
/// come first, and each document's lines change them in the order
/// read.
pub fn policy(declared: &Declarations) -> Option<Policy> {
    let committed: Vec<_> = declared
        .comments()
        .filter(|(layer, _)| *layer != Layer::Local)
        .collect();
    if committed.is_empty() {
        return None;
    }
    let mut kinds: BTreeMap<String, Limits> = KINDS
        .iter()
        .map(|(name, chars, lines)| {
            (
                (*name).to_owned(),
                Limits {
                    chars: *chars,
                    lines: *lines,
                },
            )
        })
        .collect();
    let mut extensions: BTreeMap<String, Extension> = EXTENSIONS
        .iter()
        .map(|(extension, kind, delimiter)| {
            (
                (*extension).to_owned(),
                Extension {
                    kind: (*kind).to_owned(),
                    delimiter: (*delimiter).to_owned(),
                    own: Limits::default(),
                },
            )
        })
        .collect();
    let mut excuses = Vec::new();
    for (_, comments) in committed {
        for kind in &comments.value.kinds {
            merge_kind(&mut kinds, kind);
        }
        for extension in &comments.value.extensions {
            merge_extension(&mut extensions, extension);
        }
        for disable in &comments.value.disables {
            excuses.push(excuse_of(disable, &comments.site));
        }
    }
    Some(Policy {
        kinds,
        extensions,
        excuses,
    })
}

fn declaration(why: String, site: &Site) -> Finding {
    Finding::new(&diagnostics::COMMENT_DECLARATION, why, site.clone())
}

/// What the schema cannot say about the comment check: it is declared
/// in a committed document, every kind an extension or a disable names
/// is known, a new extension names its kind and delimiter, and no kind
/// or extension is written twice in one document.
pub fn vet(declared: &Declarations) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut known: Vec<String> = KINDS
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .collect();
    let mut extensions: Vec<String> = EXTENSIONS
        .iter()
        .map(|(extension, _, _)| (*extension).to_owned())
        .collect();
    for (layer, comments) in declared.comments() {
        if layer == Layer::Local {
            findings.push(declaration(
                "comments in map.local/ would change the limits on this machine alone; declare them in a committed map document".to_owned(),
                &comments.site,
            ));
        }
        for kind in &comments.value.kinds {
            known.push(kind.name.as_str().to_owned());
        }
    }
    for (layer, comments) in declared.comments() {
        if layer == Layer::Local {
            continue;
        }
        let site = &comments.site;
        let mut seen_kinds: Vec<&str> = Vec::new();
        for kind in &comments.value.kinds {
            let name = kind.name.as_str();
            if seen_kinds.contains(&name) {
                findings.push(declaration(
                    format!("kind {name} is written twice in one document; keep one line"),
                    site,
                ));
            }
            seen_kinds.push(name);
        }
        let mut seen_extensions: Vec<&str> = Vec::new();
        for extension in &comments.value.extensions {
            let name = extension.extension.as_str();
            if seen_extensions.contains(&name) {
                findings.push(declaration(
                    format!("extension \"{name}\" is written twice in one document; keep one line"),
                    site,
                ));
            }
            seen_extensions.push(name);
            if let Some(kind) = &extension.kind
                && !known.iter().any(|known| known == kind.as_str())
            {
                findings.push(declaration(
                    format!("extension \"{name}\" kind={kind}: no kind is named so; declare it with a kind line"),
                    site,
                ));
            }
            if !extensions.iter().any(|known| known == name)
                && (extension.kind.is_none() || extension.delimiter.is_none())
            {
                findings.push(declaration(
                    format!("extension \"{name}\" is no built-in extension: write its kind= and its delimiter="),
                    site,
                ));
            }
            extensions.push(name.to_owned());
        }
        for disable in &comments.value.disables {
            let kind = disable.kind.as_str();
            if !known.iter().any(|known| known == kind) {
                findings.push(declaration(
                    format!("disable {kind}: no kind is named so"),
                    site,
                ));
            }
        }
    }
    findings
}

/// One block over its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The 1-based line of the block's first comment line.
    pub line: u32,
    /// How many comment lines it holds.
    pub lines: u64,
    /// Its characters: each line trimmed, plus one per break.
    pub chars: u64,
}

/// Whether a comment's text, after its delimiter, speaks to a tool.
pub fn directive(text: &str) -> bool {
    let text = text.trim_start_matches(['/', '!', '#']).trim_start();
    DIRECTIVES
        .iter()
        .any(|directive| text.starts_with(directive))
}

/// What one line of the file is, for the blocks.
enum Line<'t> {
    Blank,
    Comment(&'t str),
    /// A code line, or a directive: it ends a block.
    Break,
}

fn classify<'t>(raw: &'t str, delimiter: &str, at: usize) -> Line<'t> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Line::Blank;
    }
    if !trimmed.starts_with(delimiter) {
        return Line::Break;
    }
    // A script's first line naming its interpreter.
    if at == 0 && trimmed.starts_with("#!") && !trimmed.starts_with("#![") {
        return Line::Break;
    }
    let rest = &trimmed[delimiter.len()..];
    if directive(rest) {
        return Line::Break;
    }
    Line::Comment(trimmed)
}

/// Whether the first block of a file is its licence header.
fn licence(lines: &[&str]) -> bool {
    lines.iter().any(|line| {
        let lower = line.to_lowercase();
        lower.contains("license") || lower.contains("licence") || lower.contains("copyright")
    })
}

/// Whether the Rust line after a block declares a public item, past its
/// attributes and blank lines.
fn public_item(rest: &[&str]) -> bool {
    rest.iter()
        .map(|line| line.trim())
        .find(|line| !line.is_empty() && !line.starts_with("#["))
        .is_some_and(|line| {
            line.strip_prefix("pub")
                .is_some_and(|after| after.starts_with(' ') || after.starts_with('('))
        })
}

/// Whether the text says it is generated, in its first lines.
pub fn generated(text: &str) -> bool {
    text.lines().take(5).any(|line| {
        let lower = line.to_lowercase();
        lower.contains("@generated")
            || (lower.contains("generated") && lower.contains("do not edit"))
    })
}

/// Every block of `text` over `limits`. In Rust (`rust` set), a block
/// of `///` lines alone before a public item documents it and is not
/// held to the limits; a file's first block naming a licence or a
/// copyright is its header and is not either.
pub fn over(text: &str, delimiter: &str, limits: Limits, rust: bool) -> Vec<Block> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut found = Vec::new();
    let mut first = true;
    let mut at = 0;
    while at < lines.len() {
        match classify(lines[at], delimiter, at) {
            Line::Comment(_) => {}
            Line::Blank => {
                at += 1;
                continue;
            }
            Line::Break => {
                // An interpreter line does not keep a licence from
                // being the file's header.
                first = first && at == 0 && lines[at].starts_with("#!");
                at += 1;
                continue;
            }
        }
        let start = at;
        let mut held: Vec<&str> = Vec::new();
        let mut end = at;
        while at < lines.len() {
            match classify(lines[at], delimiter, at) {
                Line::Comment(text) => {
                    held.push(text);
                    end = at;
                }
                Line::Blank => {}
                Line::Break => break,
            }
            at += 1;
        }
        let header = first && licence(&held);
        first = false;
        let documents = rust
            && held.iter().all(|line| line.starts_with("///"))
            && public_item(&lines[end + 1..]);
        if header || documents {
            continue;
        }
        let count = held.len() as u64;
        let chars = held
            .iter()
            .map(|line| line.chars().count() as u64)
            .sum::<u64>()
            + count.saturating_sub(1);
        let long = limits.chars.is_some_and(|most| chars > most);
        let tall = limits.lines.is_some_and(|most| count > most);
        if long || tall {
            found.push(Block {
                line: u32::try_from(start + 1).unwrap_or(u32::MAX),
                lines: count,
                chars,
            });
        }
    }
    found
}
