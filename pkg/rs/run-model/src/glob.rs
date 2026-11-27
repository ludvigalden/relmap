//! Path patterns and path arithmetic over repository-relative paths.
//!
//! Paths are `/`-separated, carry no leading `./`, and the repository
//! root is `.`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use regex::Regex;

/// A compiled path pattern: `**/` spans any number of directories, `**`
/// anything, `*` and `?` stay inside one path segment, `[…]` is a
/// character class, everything else is literal.
#[derive(Clone, Debug)]
pub struct Glob {
    regex: Regex,
    prefix: String,
}

/// The patterns compiled so far, by their text. A plan asks for the
/// same few patterns once per file it considers, and compiling one
/// costs far more than matching it.
static COMPILED: OnceLock<Mutex<HashMap<String, Glob>>> = OnceLock::new();

impl Glob {
    /// The pattern compiled, once per text for the life of the process.
    pub fn new(pattern: &str) -> Glob {
        let compiled = COMPILED.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(known) = compiled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(pattern)
        {
            return known.clone();
        }
        let glob = Glob::compile(pattern);
        compiled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pattern.to_owned(), glob.clone());
        glob
    }

    fn compile(pattern: &str) -> Glob {
        let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
        let chars: Vec<char> = pattern.chars().collect();
        let mut out = String::from("^");
        let mut at = 0;
        while at < chars.len() {
            let rest = &chars[at..];
            if rest.starts_with(&['*', '*', '/']) {
                out.push_str("(?:.*/)?");
                at += 3;
            } else if rest.starts_with(&['*', '*']) {
                out.push_str(".*");
                at += 2;
            } else if rest[0] == '*' {
                out.push_str("[^/]*");
                at += 1;
            } else if rest[0] == '?' {
                out.push_str("[^/]");
                at += 1;
            } else if rest[0] == '['
                && let Some(close) = rest.iter().skip(2).position(|ch| *ch == ']')
            {
                let class: String = rest[1..close + 2].iter().collect();
                let class = class.replace('\\', "\\\\");
                let class = match class.strip_prefix('!') {
                    Some(negated) => format!("^{negated}"),
                    None => class,
                };
                out.push('[');
                out.push_str(&class);
                out.push(']');
                at += close + 3;
            } else {
                out.push_str(&regex::escape(&rest[0].to_string()));
                at += 1;
            }
        }
        out.push('$');
        // A pattern whose translation is not a valid expression matches
        // nothing rather than everything.
        let regex =
            Regex::new(&out).unwrap_or_else(|_| Regex::new("^\\b$").expect("constant pattern"));
        Glob {
            regex,
            prefix: literal_prefix(pattern),
        }
    }

    pub fn matches(&self, path: &str) -> bool {
        self.regex.is_match(path)
    }

    /// The directory part of the pattern before its first wildcard; `.`
    /// when the pattern starts with one.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }
}

/// Several patterns, any of which may match.
#[derive(Clone, Debug, Default)]
pub struct GlobSet(Vec<Glob>);

impl GlobSet {
    pub fn new<S: AsRef<str>>(patterns: &[S]) -> GlobSet {
        GlobSet(
            patterns
                .iter()
                .map(|pattern| Glob::new(pattern.as_ref()))
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, path: &str) -> bool {
        self.0.iter().any(|glob| glob.matches(path))
    }

    pub fn globs(&self) -> &[Glob] {
        &self.0
    }
}

fn literal_prefix(pattern: &str) -> String {
    let head = match pattern.find(['*', '?', '[']) {
        Some(at) => &pattern[..at],
        None => return pattern.trim_end_matches('/').to_string(),
    };
    let dir = match head.rfind('/') {
        Some(at) => &head[..at],
        None => "",
    };
    if dir.is_empty() {
        ".".to_string()
    } else {
        dir.to_string()
    }
}

/// Whether `path` is `prefix` or lies below it. The root contains all.
pub fn under(path: &str, prefix: &str) -> bool {
    if prefix == "." || prefix.is_empty() {
        return true;
    }
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

/// The directory holding `path`; `.` at the top.
pub fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(at) => &path[..at],
        None => ".",
    }
}

/// Joins a repository-relative directory and a relative path.
pub fn join(dir: &str, rest: &str) -> String {
    if dir == "." || dir.is_empty() {
        rest.to_string()
    } else if rest == "." || rest.is_empty() {
        dir.to_string()
    } else {
        format!("{dir}/{rest}")
    }
}

/// `path` as seen from the directory `from`, both repository-relative.
pub fn relative(path: &str, from: &str) -> String {
    if from == "." || from.is_empty() {
        return path.to_string();
    }
    if path == from {
        return ".".to_string();
    }
    if under(path, from) {
        return path[from.len() + 1..].to_string();
    }
    let base: Vec<&str> = from.split('/').collect();
    let target: Vec<&str> = if path == "." {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    let shared = base
        .iter()
        .zip(&target)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<&str> = vec![".."; base.len() - shared];
    parts.extend(&target[shared..]);
    parts.join("/")
}

/// Resolves `.` and `..` lexically. `None` when the path climbs above
/// its start.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    })
}
