//! The imports of source files, read for `check undeclared-import` and
//! for the rules whose allow lists the names an import may take.
//! Comments and string contents are blanked first; nothing is run.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use map_kdl::types::{InferMode, Language};
use regex::Regex;

use crate::classify::Classification;
use crate::identity::Identities;
use crate::{Catalog, Tree, glob, script};

/// What the check found in the files it read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Imports {
    /// How many files a kind in effect reads imports of.
    pub(crate) files: usize,
    pub(crate) undeclared: Vec<Undeclared>,
    /// Each file that could not be read, with why.
    pub(crate) unread: Vec<(String, String)>,
    /// Each import of a unit of another component, with the names it
    /// takes; a file that cannot be read takes every name of every
    /// unit.
    pub(crate) takes: Vec<Take>,
    /// The components and parts with a file whose imports are read.
    pub(crate) read: BTreeSet<String>,
}

/// One import of a unit by a file of another component.
#[derive(Clone, Debug)]
pub(crate) struct Take {
    pub(crate) file: String,
    /// The 1-based line and column of the specifier; none for a file
    /// that cannot be read.
    pub(crate) at: Option<(u32, u32)>,
    /// The unit imported; none when the file cannot be read.
    pub(crate) unit: Option<String>,
    pub(crate) part: Option<String>,
    pub(crate) components: BTreeSet<String>,
    pub(crate) taken: Taken,
    /// The entry point of the unit the import names: the specifier past
    /// the package name, or the import path past the module's, `.` for
    /// the root. None for an import that names none: a relative import,
    /// a Rust `use`, a file that cannot be read.
    pub(crate) subpath: Option<String>,
}

/// What one import takes from the unit it names.
#[derive(Clone, Debug)]
pub(crate) enum Taken {
    /// Every name, by the form named: a namespace import, `export *`,
    /// a bare, dynamic or `require` import, or one whose names are not
    /// read. `type_only` when the import is written `type`.
    Every { form: &'static str, type_only: bool },
    /// The names as the unit exports them, each with whether it is
    /// imported as a type only.
    Names(Vec<(String, bool)>),
}

/// One import as written: the specifier, its byte offset, and what it
/// takes.
struct Import {
    name: String,
    offset: usize,
    taken: Taken,
}

/// The form of an import whose names are not read.
const UNREAD_NAMES: &str = "an import whose names relmap does not read";

/// One import of a unit of another component that no manifest of the
/// importing file's components depends on.
#[derive(Clone, Debug)]
pub(crate) struct Undeclared {
    pub(crate) file: String,
    /// The 1-based line and column of the name as written.
    pub(crate) at: (u32, u32),
    pub(crate) name: String,
    pub(crate) unit: String,
    pub(crate) components: Vec<String>,
}

/// Read the imports of every file a kind in effect reads imports of,
/// and keep each that names a unit of another component that no
/// manifest edge in `manifests` (consumer, dependency) backs. Each
/// unit a file imports is reported once, at its first import.
pub(crate) fn read(
    catalog: &Catalog,
    tree: &Tree,
    classified: &Classification,
    identities: &Identities,
    manifests: &BTreeSet<(String, String)>,
) -> Imports {
    let known = Known::new(identities, classified, catalog);
    let mut imports = Imports::default();
    for (path, placed) in classified.files() {
        if tree.fixture(path) {
            continue;
        }
        let Some((lang, dimension)) = language(catalog, classified, path, placed) else {
            continue;
        };
        imports.files += 1;
        imports
            .read
            .extend(placed.components.iter().chain(&placed.part).cloned());
        let take = |at, unit, taken, subpath| Take {
            file: path.to_owned(),
            at,
            unit,
            part: placed.part.clone(),
            components: placed.components.clone(),
            taken,
            subpath,
        };
        let text = match tree.text(path) {
            Ok(text) => text,
            Err(error) => {
                imports.unread.push((path.to_owned(), error.to_string()));
                imports.takes.push(take(
                    None,
                    None,
                    Taken::Every {
                        form: "a file that cannot be read",
                        type_only: false,
                    },
                    None,
                ));
                continue;
            }
        };
        let mut reported: BTreeSet<String> = BTreeSet::new();
        for Import {
            name,
            offset,
            taken,
        } in names(lang, &text)
        {
            for (unit, subpath) in known.resolve(lang, &dimension, path, &name) {
                if placed.components.contains(&unit) {
                    continue;
                }
                imports.takes.push(take(
                    Some(position(&text, offset)),
                    Some(unit.clone()),
                    taken.clone(),
                    subpath,
                ));
                if placed
                    .components
                    .iter()
                    .any(|own| manifests.contains(&(own.clone(), unit.clone())))
                    || !reported.insert(unit.clone())
                {
                    continue;
                }
                imports.undeclared.push(Undeclared {
                    file: path.to_owned(),
                    at: position(&text, offset),
                    name: name.clone(),
                    unit,
                    components: placed.components.iter().cloned().collect(),
                });
            }
        }
    }
    imports
}

/// The language a kind of the file reads its imports in, by the file's
/// extension, with the identity dimension of that kind: the kind of the
/// file's part first, then the kinds of its components.
fn language(
    catalog: &Catalog,
    classified: &Classification,
    path: &str,
    placed: &crate::Placement,
) -> Option<(Language, String)> {
    let part_kind = placed
        .part
        .as_ref()
        .and_then(|part| classified.homes.get(part))
        .map(|home| home.kind.as_str());
    let component_kinds = placed.components.iter().flat_map(|component| {
        classified
            .components
            .get(component)
            .into_iter()
            .flat_map(|held| held.kinds())
    });
    part_kind
        .into_iter()
        .chain(component_kinds)
        .find_map(|kind| {
            let decl = catalog.kinds.get(kind)?;
            decl.infers
                .iter()
                .filter(|inference| inference.mode == InferMode::Imports)
                .filter_map(|inference| inference.lang)
                .find(|lang| written_in(*lang, path))
                .map(|lang| (lang, catalog.dimension(kind)))
        })
}

/// The entry point a specifier's remainder past its package names:
/// `/events` is `events`, and nothing (or a lone `/`) the root, `.`.
fn entry_point(rest: &str) -> String {
    match rest.trim_matches('/') {
        "" => ".".to_owned(),
        inner => inner.to_owned(),
    }
}

/// Whether the file at `path` is a source of `lang`, by its extension.
fn written_in(lang: Language, path: &str) -> bool {
    let extensions: &[&str] = match lang {
        Language::Rust => &["rs"],
        Language::Ts => &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"],
        Language::Go => &["go"],
    };
    path.rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.ends_with('/') && extensions.contains(&extension))
}

/// The 1-based line and column, in characters, of a byte offset.
fn position(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    let column = before[start..].chars().count() + 1;
    (
        u32::try_from(line).unwrap_or(u32::MAX),
        u32::try_from(column).unwrap_or(u32::MAX),
    )
}

/// Every unit a name can stand for, by the identifiers units are known
/// by.
struct Known {
    /// Each unit's identifiers, by dimension.
    ids: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// Each component's path, with the dimensions of its kinds.
    components: Vec<(String, BTreeSet<String>)>,
}

impl Known {
    fn new(identities: &Identities, classified: &Classification, catalog: &Catalog) -> Self {
        let mut ids: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
        for (path, unit) in identities.units() {
            for claim in &unit.claims {
                for id in claim.id.iter().chain(&unit.declared) {
                    ids.entry(claim.dimension.clone())
                        .or_default()
                        .entry(id.clone())
                        .or_default()
                        .insert(path.to_owned());
                }
            }
        }
        let components = classified
            .components()
            .map(|(path, component)| {
                let dimensions = component
                    .kinds()
                    .map(|kind| catalog.dimension(kind))
                    .collect();
                (path.to_owned(), dimensions)
            })
            .collect();
        Self { ids, components }
    }

    fn named(&self, dimension: &str) -> impl Iterator<Item = (&String, &BTreeSet<String>)> {
        self.ids.get(dimension).into_iter().flatten()
    }

    /// The units an import of `name` in the file at `path` names, each
    /// with the subpath it names of it, if any.
    fn resolve(
        &self,
        lang: Language,
        dimension: &str,
        path: &str,
        name: &str,
    ) -> Vec<(String, Option<String>)> {
        let at = |subpath: Option<String>| move |unit: &String| (unit.clone(), subpath.clone());
        match lang {
            // A crate is spelled in code with its package name's hyphens
            // as underscores. Only the crate of a `use` is read, so it
            // names no subpath.
            Language::Rust => self
                .named(dimension)
                .filter(|(id, _)| id.replace('-', "_") == name)
                .flat_map(|(_, units)| units.iter().map(at(None)))
                .collect(),
            Language::Ts => {
                if name.starts_with("./") || name.starts_with("../") || name == "." || name == ".."
                {
                    return relative(glob::parent(path), name)
                        .and_then(|target| self.holder(&target, dimension))
                        .map(|unit| (unit, None))
                        .into_iter()
                        .collect();
                }
                if name.starts_with(['/', '#']) || name.contains(':') {
                    return Vec::new();
                }
                let mut segments = name.split('/');
                let package = match segments.next() {
                    Some(scope) if scope.starts_with('@') => match segments.next() {
                        Some(rest) => format!("{scope}/{rest}"),
                        None => return Vec::new(),
                    },
                    Some(bare) => bare.to_owned(),
                    None => return Vec::new(),
                };
                let rest = &name[package.len()..];
                self.named(dimension)
                    .filter(|(id, _)| **id == package)
                    .flat_map(|(_, units)| units.iter().map(at(Some(entry_point(rest)))))
                    .collect()
            }
            // A package belongs to the module with the longest path that
            // is the import path or a directory of it.
            Language::Go => {
                let within = |id: &str| {
                    name == id
                        || name
                            .strip_prefix(id)
                            .is_some_and(|rest| rest.starts_with('/'))
                };
                let longest = self
                    .named(dimension)
                    .filter(|(id, _)| within(id))
                    .map(|(id, _)| id.len())
                    .max();
                self.named(dimension)
                    .filter(|(id, _)| within(id) && Some(id.len()) == longest)
                    .flat_map(|(id, units)| {
                        units.iter().map(at(Some(entry_point(&name[id.len()..]))))
                    })
                    .collect()
            }
        }
    }

    /// The deepest component at or above `path` with a kind of
    /// `dimension`.
    fn holder(&self, path: &str, dimension: &str) -> Option<String> {
        self.components
            .iter()
            .filter(|(at, dimensions)| {
                dimensions.contains(dimension) && glob::at_or_below(path, at)
            })
            .max_by_key(|(at, _)| glob::depth(at))
            .map(|(at, _)| at.clone())
    }
}

/// `relative`, read from the directory `at`, as a root-relative path;
/// `None` when it leaves the repository.
fn relative(at: &str, relative: &str) -> Option<String> {
    let mut segments: Vec<&str> = if at == "." {
        Vec::new()
    } else {
        at.split('/').collect()
    };
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(if segments.is_empty() {
        ".".to_owned()
    } else {
        segments.join("/")
    })
}

/// A string literal of the source: where its contents start, and the
/// contents as written, escapes included.
pub(crate) struct Literal {
    pub(crate) start: usize,
    pub(crate) text: String,
}

/// The source with every comment and every literal's contents replaced
/// by spaces, newlines kept, so offsets stay those of the source; and
/// the string literals in order.
pub(crate) struct Blanked {
    pub(crate) code: String,
    pub(crate) literals: Vec<Literal>,
}

/// Each name `text` imports, with the byte offset it is written at and
/// what it takes. Only TypeScript and JavaScript imports have their
/// names read; a Rust `use` or a Go import takes every name.
fn names(lang: Language, text: &str) -> Vec<Import> {
    let every = |(name, offset)| Import {
        name,
        offset,
        taken: Taken::Every {
            form: UNREAD_NAMES,
            type_only: false,
        },
    };
    match lang {
        Language::Rust => rust(text).into_iter().map(every).collect(),
        Language::Ts => es(text),
        Language::Go => go(text).into_iter().map(every).collect(),
    }
}

// `use` and `import` are keywords, so each names a declaration
// wherever it stands in the blanked code.
static RUST_USE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:use|extern\s+crate)\b").expect("the pattern is a literal that compiles")
});

static GO_IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bimport\b").expect("the pattern is a literal that compiles"));

/// The first segment of each path a `use` or an `extern crate` names,
/// less the paths that name no crate of a manifest.
fn rust(text: &str) -> Vec<(String, usize)> {
    let blanked = blank(text, Compiled::Rust);
    let code = blanked.code.as_bytes();
    let mut found = Vec::new();
    // How far the last declaration was read: nothing in it starts
    // another, so no text is read twice.
    let mut read = 0;
    for keyword in RUST_USE.find_iter(&blanked.code) {
        // `r#use` is a name, `<use` an element in a macro's markup, and
        // `use<…>` lists what a return type captures.
        if keyword.start() < read
            || matches!(code[..keyword.start()].last(), Some(b'#' | b'<'))
            || code.get(spaces(code, keyword.end())) == Some(&b'<')
        {
            continue;
        }
        read = paths(&blanked.code, keyword.end(), &mut found);
    }
    found
}

/// The offset of the first byte at or after `at` that is no space.
fn spaces(code: &[u8], mut at: usize) -> usize {
    while code.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Read the use tree at `at`: the first segment of its path, or of each
/// path of a group that no path stands before. Returns how far it read.
fn paths(code: &str, mut at: usize, found: &mut Vec<(String, usize)>) -> usize {
    let bytes = code.as_bytes();
    // The open groups with no path before them, and the braces open
    // under a path, whose items are no first segments.
    let (mut groups, mut nested) = (0usize, 0usize);
    let mut item = true;
    loop {
        at = spaces(bytes, at);
        if item {
            if bytes[at..].starts_with(b"::") {
                at = spaces(bytes, at + 2);
            }
            if bytes.get(at) == Some(&b'{') {
                groups += 1;
                at += 1;
                continue;
            }
            item = false;
            let start = if bytes[at..].starts_with(b"r#") {
                at + 2
            } else {
                at
            };
            let end = start
                + bytes[start..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                    .count();
            let name = &code[start..end];
            if !matches!(
                name,
                "" | "crate" | "self" | "super" | "std" | "core" | "alloc" | "proc_macro" | "test"
            ) && !name.starts_with(|c: char| c.is_ascii_digit())
            {
                found.push((name.to_owned(), at));
            }
            at = end;
        } else if groups == 0 {
            return at;
        } else {
            match bytes.get(at) {
                None | Some(b';') => return at,
                Some(b'{') => nested += 1,
                Some(b'}') if nested > 0 => nested -= 1,
                Some(b'}') => groups -= 1,
                Some(b',') if nested == 0 => item = true,
                Some(_) => {}
            }
            at += 1;
        }
    }
}

/// Each specifier an `import`, an `export … from`, a `require(…)` or an
/// `import(…)` names with a string literal, with the names it takes.
fn es(text: &str) -> Vec<Import> {
    let blanked = script::blank(text);
    let code = blanked.code.as_bytes();
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
    // Whether the code before `end` ends with the keyword `word`, not as
    // part of a longer name or a member access.
    let keyword = |end: usize, word: &str| {
        // `end` may fall inside a multi-byte character left in the code.
        let Some(before) = blanked.code.get(..end).map(str::trim_end) else {
            return false;
        };
        before.strip_suffix(word).is_some_and(|rest| {
            rest.as_bytes()
                .last()
                .is_none_or(|&byte| !ident(byte) && !matches!(byte, b'.' | b'#'))
        })
    };
    let mut found = Vec::new();
    for literal in &blanked.literals {
        let quote = literal.start - 1;
        let before = blanked.code[..quote].trim_end();
        let from = keyword(quote, "from");
        let bare = keyword(quote, "import");
        // The parenthesis is one byte, so `before.len() - 1` is a boundary
        // only when `before` ends with it.
        let paren = before.ends_with('(').then(|| before.len() - 1);
        let require = paren.is_some_and(|paren| keyword(paren, "require"));
        let mut after = code
            .get(literal.start + literal.text.len() + 1..)
            .unwrap_or_default()
            .iter()
            .filter(|byte| !byte.is_ascii_whitespace());
        // `import(…)` may give options after the specifier; `require`
        // takes it alone, with a comma after it or not.
        let dynamic = |paren| {
            ["import", "import.defer", "import.source"]
                .iter()
                .any(|word| keyword(paren, word))
        };
        let call = paren.is_some_and(|paren| require || dynamic(paren))
            && match after.next() {
                Some(b')') => true,
                Some(b',') => !require || after.next() == Some(&b')'),
                _ => false,
            };
        let every = |form| Taken::Every {
            form,
            type_only: false,
        };
        let taken = if from {
            let end = before.len() - "from".len();
            clause(&blanked, end)
        } else if bare {
            every("a bare import")
        } else if call && require {
            every("a require")
        } else if call {
            every("a dynamic import")
        } else {
            continue;
        };
        found.push(Import {
            name: literal.text.clone(),
            offset: quote,
            taken,
        });
    }
    found
}

/// What the `import` or `export` statement whose `from` starts at `end`
/// takes. A form not read as a list of names takes every name.
fn clause(blanked: &Blanked, end: usize) -> Taken {
    let code = &blanked.code;
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
    // The statement's keyword: the last `import` or `export` before
    // `from` that is a whole word and no member access.
    let start = ["import", "export"]
        .iter()
        .filter_map(|word| {
            code[..end].rmatch_indices(word).find(|(at, _)| {
                let after = at + word.len();
                code.as_bytes().get(after).is_none_or(|&byte| !ident(byte))
                    && code[..*at]
                        .trim_end()
                        .as_bytes()
                        .last()
                        .is_none_or(|&byte| !ident(byte) && byte != b'.')
            })
        })
        .max();
    let unread = Taken::Every {
        form: UNREAD_NAMES,
        type_only: false,
    };
    let Some((at, word)) = start else {
        return unread;
    };
    let body_at = at + word.len();
    let mut body = code[body_at..end].trim();
    let mut offset = body_at + (code[body_at..end].len() - code[body_at..end].trim_start().len());
    // `import type …` and `export type …`; `import type from` imports
    // a default named `type`.
    let mut type_only = false;
    if let Some(rest) = body.strip_prefix("type")
        && rest.starts_with(|c: char| c.is_whitespace() || c == '{' || c == '*')
        && !rest.trim_start().is_empty()
        && !rest.trim_start().starts_with(',')
    {
        type_only = true;
        offset += body.len() - rest.trim_start().len();
        body = rest.trim_start();
    }
    let every = |form| Taken::Every { form, type_only };
    let mut names = Vec::new();
    for (part, part_at) in split_top(body, offset) {
        if part.starts_with('*') {
            return every(if word == "export" {
                "an export *"
            } else {
                "a namespace import"
            });
        }
        if let Some(inner) = part
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            for (entry, entry_at) in split_top(inner, part_at + 1) {
                match specifier(blanked, entry, entry_at) {
                    Some((name, typed)) => names.push((name, type_only || typed)),
                    None => return unread,
                }
            }
        } else if word == "import" && !part.is_empty() && part.bytes().all(ident) {
            names.push(("default".to_owned(), type_only));
        } else {
            return unread;
        }
    }
    Taken::Names(names)
}

/// The comma-separated items of `text`, outside braces, each trimmed,
/// with its offset in the code; empty items are left out.
fn split_top(text: &str, offset: usize) -> Vec<(&str, usize)> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut from = 0;
    for (at, byte) in text.bytes().enumerate().chain([(text.len(), b',')]) {
        match byte {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let raw = &text[from..at];
                let item = raw.trim();
                if !item.is_empty() {
                    let lead = raw.len() - raw.trim_start().len();
                    items.push((item, offset + from + lead));
                }
                from = at + 1;
            }
            _ => {}
        }
    }
    items
}

/// The exported name one `{ … }` entry takes, with whether it is written
/// `type`: `a`, `a as b`, `type a`, `"a-b" as c`, `default as d`. None
/// for an entry not of these forms.
fn specifier(blanked: &Blanked, entry: &str, at: usize) -> Option<(String, bool)> {
    let (typed, entry, at) = match entry.strip_prefix("type") {
        Some(rest)
            if rest.starts_with(char::is_whitespace)
                && !rest.trim_start().starts_with("as")
                && !rest.trim_start().is_empty() =>
        {
            let name = rest.trim_start();
            (true, name, at + entry.len() - name.len())
        }
        _ => (false, entry, at),
    };
    let (name, rest) = if entry.starts_with(['"', '\'']) {
        let literal = blanked.literals.iter().find(|lit| lit.start == at + 1)?;
        let rest = entry.get(literal.text.len() + 2..)?;
        (literal.text.clone(), rest)
    } else {
        let end = entry
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(entry.len());
        if end == 0 {
            return None;
        }
        (entry[..end].to_owned(), &entry[end..])
    };
    let rest: Vec<&str> = rest.split_whitespace().collect();
    match rest.as_slice() {
        [] | ["as", _] => Some((name, typed)),
        _ => None,
    }
}

/// Each path an `import` declaration names, alone or in a block.
fn go(text: &str) -> Vec<(String, usize)> {
    let blanked = blank(text, Compiled::Go);
    let code = blanked.code.as_bytes();
    let mut found = Vec::new();
    // How far the last block was read.
    let mut read = 0;
    for keyword in GO_IMPORT.find_iter(&blanked.code) {
        if keyword.start() < read {
            continue;
        }
        let mut at = spaces(code, keyword.end());
        let block = code.get(at) == Some(&b'(');
        if !block {
            // A name for the package, `_` or `.` may stand before the
            // path.
            while code.get(at).is_some_and(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.') || !byte.is_ascii()
            }) {
                at += 1;
            }
            at = spaces(code, at);
        }
        let first = blanked
            .literals
            .partition_point(|literal| literal.start <= at);
        if block {
            read = blanked.code[at..]
                .find(')')
                .map_or(code.len(), |offset| at + offset);
            for literal in blanked.literals[first..]
                .iter()
                .take_while(|literal| literal.start < read)
            {
                found.push((literal.text.clone(), literal.start - 1));
            }
        } else if let Some(literal) = blanked.literals.get(first)
            && literal.start == at + 1
        {
            found.push((literal.text.clone(), at));
        }
    }
    found
}

/// The languages `blank` reads; `script::blank` reads the others.
#[derive(Clone, Copy, PartialEq)]
enum Compiled {
    Rust,
    Go,
}

/// Blank the comments and literal contents of `text` as `lang` writes
/// them. Unterminated comments and literals run to the end of the text.
fn blank(text: &str, lang: Compiled) -> Blanked {
    let bytes = text.as_bytes();
    let mut code = bytes.to_vec();
    let mut literals = Vec::new();
    let mut at = 0;
    let clear = |code: &mut Vec<u8>, from: usize, to: usize| {
        for byte in &mut code[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    while at < bytes.len() {
        let byte = bytes[at];
        let next = bytes.get(at + 1).copied();
        match byte {
            b'/' if next == Some(b'/') => {
                let end = text[at..]
                    .find('\n')
                    .map_or(bytes.len(), |offset| at + offset);
                clear(&mut code, at, end);
                at = end;
            }
            b'/' if next == Some(b'*') => {
                let end = block_end(bytes, at + 2, lang == Compiled::Rust);
                clear(&mut code, at, end);
                at = end;
            }
            b'r' if lang == Compiled::Rust
                && raw_prefix(bytes, at)
                && raw_start(bytes, at + 1).is_some() =>
            {
                let (hashes, open) = raw_start(bytes, at + 1).unwrap_or((0, at + 1));
                let start = open + 1;
                let end = raw_end(bytes, start, hashes);
                clear(&mut code, start, end.0);
                at = end.1;
            }
            b'"' => {
                let end = quoted_end(bytes, at + 1, b'"');
                literals.push(Literal {
                    start: at + 1,
                    text: text[at + 1..end].to_owned(),
                });
                clear(&mut code, at + 1, end);
                at = (end + 1).min(bytes.len());
            }
            b'`' if lang == Compiled::Go => {
                let end = bytes[at + 1..]
                    .iter()
                    .position(|&b| b == b'`')
                    .map_or(bytes.len(), |offset| at + 1 + offset);
                literals.push(Literal {
                    start: at + 1,
                    text: text[at + 1..end].to_owned(),
                });
                clear(&mut code, at + 1, end);
                at = (end + 1).min(bytes.len());
            }
            b'\'' => {
                // A character literal; in Rust an apostrophe before a
                // name with no closing one is a lifetime and stays.
                let end = if lang == Compiled::Go || next == Some(b'\\') {
                    Some(quoted_end(bytes, at + 1, b'\''))
                } else {
                    char_end(text, at + 1)
                };
                match end {
                    Some(end) => {
                        clear(&mut code, at + 1, end);
                        at = (end + 1).min(bytes.len());
                    }
                    None => at += 1,
                }
            }
            _ => at += 1,
        }
    }
    Blanked {
        code: String::from_utf8(code).unwrap_or_default(),
        literals,
    }
}

/// Whether the `r` at `at` starts a word, alone or after the `b` or `c`
/// of a byte or C string.
fn raw_prefix(bytes: &[u8], at: usize) -> bool {
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii();
    let start = match bytes[..at].last() {
        Some(b'b' | b'c') => at - 1,
        _ => at,
    };
    !bytes[..start].last().is_some_and(|&byte| ident(byte))
}

/// The offset just past the `*/` closing a block comment whose body
/// starts at `from`; Rust's nest.
pub(crate) fn block_end(bytes: &[u8], from: usize, nests: bool) -> usize {
    let mut depth = 1usize;
    let mut at = from;
    while at + 1 < bytes.len() {
        match (bytes[at], bytes[at + 1]) {
            (b'*', b'/') => {
                depth -= 1;
                at += 2;
                if depth == 0 {
                    return at;
                }
            }
            (b'/', b'*') if nests => {
                depth += 1;
                at += 2;
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The offset of the closing `quote` of a literal whose contents start
/// at `from`, past backslash escapes.
fn quoted_end(bytes: &[u8], from: usize, quote: u8) -> usize {
    let mut at = from;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == quote => return at,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The hashes of a Rust raw string opening at `from` (after the `r`),
/// with the offset of its quote.
fn raw_start(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let hashes = bytes[from.min(bytes.len())..]
        .iter()
        .take_while(|&&byte| byte == b'#')
        .count();
    (bytes.get(from + hashes) == Some(&b'"')).then_some((hashes, from + hashes))
}

/// The end of a raw string's contents starting at `from`, and the
/// offset past its closing quote and hashes.
fn raw_end(bytes: &[u8], from: usize, hashes: usize) -> (usize, usize) {
    let mut at = from;
    while at < bytes.len() {
        if bytes[at] == b'"'
            && bytes[at + 1..]
                .iter()
                .take(hashes)
                .filter(|&&byte| byte == b'#')
                .count()
                == hashes
        {
            return (at, (at + 1 + hashes).min(bytes.len()));
        }
        at += 1;
    }
    (bytes.len(), bytes.len())
}

/// The offset of the apostrophe closing a one-character literal whose
/// character starts at `from`; none when the next character is not
/// followed by one, as in a lifetime.
fn char_end(text: &str, from: usize) -> Option<usize> {
    let character = text.get(from..)?.chars().next()?;
    let close = from + character.len_utf8();
    (text.as_bytes().get(close) == Some(&b'\'')).then_some(close)
}
