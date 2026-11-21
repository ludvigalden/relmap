//! The imports of source files, read for `check undeclared-import`.
//! Comments and string contents are blanked first; nothing is run.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use map_kdl::types::{InferMode, Language};
use regex::Regex;

use crate::classify::Classification;
use crate::identity::Identities;
use crate::{Catalog, Tree, glob};

/// What the check found in the files it read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Imports {
    /// How many files a kind in effect reads imports of.
    pub(crate) files: usize,
    pub(crate) undeclared: Vec<Undeclared>,
    /// Each file that could not be read, with why.
    pub(crate) unread: Vec<(String, String)>,
}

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
        let text = match tree.text(path) {
            Ok(text) => text,
            Err(error) => {
                imports.unread.push((path.to_owned(), error.to_string()));
                continue;
            }
        };
        let mut reported: BTreeSet<String> = BTreeSet::new();
        for (name, offset) in names(lang, &text) {
            for unit in known.resolve(lang, &dimension, path, &name) {
                if placed.components.contains(&unit)
                    || placed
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

    /// The units an import of `name` in the file at `path` names.
    fn resolve(&self, lang: Language, dimension: &str, path: &str, name: &str) -> Vec<String> {
        match lang {
            // A crate is spelled in code with its package name's hyphens
            // as underscores.
            Language::Rust => self
                .named(dimension)
                .filter(|(id, _)| id.replace('-', "_") == name)
                .flat_map(|(_, units)| units.iter().cloned())
                .collect(),
            Language::Ts => {
                if name.starts_with("./") || name.starts_with("../") || name == "." || name == ".."
                {
                    return relative(glob::parent(path), name)
                        .and_then(|target| self.holder(&target, dimension))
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
                self.named(dimension)
                    .filter(|(id, _)| **id == package)
                    .flat_map(|(_, units)| units.iter().cloned())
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
                    .flat_map(|(_, units)| units.iter().cloned())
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
struct Literal {
    start: usize,
    text: String,
}

/// The source with every comment and every literal's contents replaced
/// by spaces, newlines kept, so offsets stay those of the source; and
/// the string literals in order.
struct Blanked {
    code: String,
    literals: Vec<Literal>,
}

/// Each name `text` imports, with the byte offset it is written at.
fn names(lang: Language, text: &str) -> Vec<(String, usize)> {
    match lang {
        Language::Rust => rust(text),
        Language::Ts => es(text),
        Language::Go => go(text),
    }
}

static RUST_USE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)^[ \t]*(?:pub(?:[ \t]*\([^)\n]*\))?[ \t]+)?(?:use[ \t]+(?:::)?|extern[ \t]+crate[ \t]+)([A-Za-z_][A-Za-z0-9_]*)",
    )
    .expect("the pattern is a literal that compiles")
});

static GO_IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*import\b").expect("the pattern is a literal that compiles")
});

/// The crate each `use` and `extern crate` at the start of a line names,
/// less the paths that name no crate of a manifest.
fn rust(text: &str) -> Vec<(String, usize)> {
    let blanked = blank(text, Language::Rust);
    RUST_USE
        .captures_iter(&blanked.code)
        .filter_map(|captures| captures.get(1))
        .filter(|name| {
            !matches!(
                name.as_str(),
                "crate" | "self" | "super" | "std" | "core" | "alloc" | "proc_macro" | "test"
            )
        })
        .map(|name| (name.as_str().to_owned(), name.start()))
        .collect()
}

/// Each specifier an `import`, an `export … from`, a `require(…)` or an
/// `import(…)` names with a string literal.
fn es(text: &str) -> Vec<(String, usize)> {
    let blanked = blank(text, Language::Ts);
    let code = blanked.code.as_bytes();
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
    // Whether the code before `end` ends with the keyword `word`, not as
    // part of a longer name or a member access.
    let keyword = |end: usize, word: &str| {
        let before = blanked.code[..end].trim_end();
        before.strip_suffix(word).is_some_and(|rest| {
            rest.as_bytes()
                .last()
                .is_none_or(|&byte| !ident(byte) && byte != b'.')
        })
    };
    let mut found = Vec::new();
    for literal in &blanked.literals {
        let quote = literal.start - 1;
        let before = blanked.code[..quote].trim_end();
        let statement = keyword(quote, "from") || keyword(quote, "import");
        let call = before.ends_with('(')
            && (keyword(before.len() - 1, "require") || keyword(before.len() - 1, "import"))
            && code
                .get(literal.start + literal.text.len() + 1..)
                .and_then(|rest| rest.iter().find(|byte| !byte.is_ascii_whitespace()))
                == Some(&b')');
        if statement || call {
            found.push((literal.text.clone(), quote));
        }
    }
    found
}

/// Each path an `import` declaration names, alone or in a block.
fn go(text: &str) -> Vec<(String, usize)> {
    let blanked = blank(text, Language::Go);
    let code = blanked.code.as_bytes();
    let mut found = Vec::new();
    for declaration in GO_IMPORT.find_iter(&blanked.code) {
        let mut at = declaration.end();
        while code
            .get(at)
            .is_some_and(|byte| *byte == b' ' || *byte == b'\t')
        {
            at += 1;
        }
        let first = blanked
            .literals
            .partition_point(|literal| literal.start <= at);
        if code.get(at) == Some(&b'(') {
            let close = blanked.code[at..]
                .find(')')
                .map_or(code.len(), |offset| at + offset);
            for literal in blanked.literals[first..]
                .iter()
                .take_while(|literal| literal.start < close)
            {
                found.push((literal.text.clone(), literal.start - 1));
            }
        } else {
            let line_end = blanked.code[at..]
                .find('\n')
                .map_or(code.len(), |offset| at + offset);
            if let Some(literal) = blanked.literals.get(first)
                && literal.start < line_end
            {
                found.push((literal.text.clone(), literal.start - 1));
            }
        }
    }
    found
}

/// Blank the comments and literal contents of `text` as `lang` writes
/// them. Unterminated comments and literals run to the end of the text.
fn blank(text: &str, lang: Language) -> Blanked {
    let bytes = text.as_bytes();
    let mut code = bytes.to_vec();
    let mut literals = Vec::new();
    let mut at = 0;
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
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
                let end = block_end(bytes, at + 2, lang == Language::Rust);
                clear(&mut code, at, end);
                at = end;
            }
            b'r' if lang == Language::Rust
                && (at == 0 || !ident(bytes[at - 1]) || bytes[at - 1] == b'b')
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
            b'\'' if lang == Language::Ts => {
                let end = quoted_end(bytes, at + 1, b'\'');
                literals.push(Literal {
                    start: at + 1,
                    text: text[at + 1..end].to_owned(),
                });
                clear(&mut code, at + 1, end);
                at = (end + 1).min(bytes.len());
            }
            b'`' if lang != Language::Rust => {
                let end = if lang == Language::Go {
                    bytes[at + 1..]
                        .iter()
                        .position(|&b| b == b'`')
                        .map_or(bytes.len(), |offset| at + 1 + offset)
                } else {
                    quoted_end(bytes, at + 1, b'`')
                };
                if lang == Language::Go {
                    literals.push(Literal {
                        start: at + 1,
                        text: text[at + 1..end].to_owned(),
                    });
                }
                clear(&mut code, at + 1, end);
                at = (end + 1).min(bytes.len());
            }
            b'\'' => {
                // A character literal; in Rust an apostrophe before a
                // name with no closing one is a lifetime and stays.
                let end = match (next, lang) {
                    (Some(b'\\'), _) => Some(quoted_end(bytes, at + 1, b'\'')),
                    (_, Language::Go) => Some(quoted_end(bytes, at + 1, b'\'')),
                    _ => char_end(text, at + 1),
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

/// The offset just past the `*/` closing a block comment whose body
/// starts at `from`; Rust's nest.
fn block_end(bytes: &[u8], from: usize, nests: bool) -> usize {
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
