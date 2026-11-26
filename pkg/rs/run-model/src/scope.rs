//! Paths in, scope out.
//!
//! One resolver serves hand-typed paths and a hook's staged paths. No
//! path means the whole index from the current directory down.

use crate::glob::{GlobSet, join, normalize, under};
use crate::index::Index;

/// The paths a request asks for, repository-relative. Empty: everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub paths: Vec<String>,
}

impl Scope {
    pub fn whole() -> Scope {
        Scope::default()
    }

    pub fn is_whole(&self) -> bool {
        self.paths.is_empty()
    }

    /// Whether a path lies inside the request.
    pub fn contains(&self, path: &str) -> bool {
        self.paths.is_empty() || self.paths.iter().any(|scope| under(path, scope))
    }

    /// Whether a path lies inside the request or contains part of it.
    pub fn touches(&self, path: &str) -> bool {
        self.paths.is_empty()
            || self
                .paths
                .iter()
                .any(|scope| under(path, scope) || under(scope, path))
    }
}

/// A request path that cannot be honoured: a usage error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopeError {
    /// The path climbs out of the repository.
    OutsideRepository(String),
    /// Nothing exists at the path.
    Missing(String),
    /// The path exists but lies outside every declared area.
    OutsideAreas(String),
}

impl std::fmt::Display for ScopeError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScopeError::OutsideRepository(path) => write!(out, "{path} is outside the repository"),
            ScopeError::Missing(path) => write!(out, "{path} does not exist"),
            ScopeError::OutsideAreas(path) => {
                write!(out, "{path} lies outside every declared area")
            }
        }
    }
}

/// Whether an `inputs` pattern reaches `path`: matches it, or, for a
/// directory, matches something below it.
fn routed(index: &dyn Index, inputs: &GlobSet, path: &str) -> bool {
    if inputs.is_empty() {
        return false;
    }
    if !index.is_dir(path) {
        return inputs.matches(path);
    }
    let inside = format!("{path}/x");
    inputs
        .globs()
        .iter()
        .any(|glob| glob.matches(&inside) || (glob.prefix() != "." && under(glob.prefix(), path)))
}

/// An absolute path as a path from the repository `root`, when it lies
/// in it: as written, or as its nearest existing ancestor resolves (a
/// root reached through a link); `None` outside.
fn within(root: &std::path::Path, absolute: &str) -> Option<String> {
    use std::path::Path;
    let relative = |path: &Path| -> Option<String> {
        let rest = path.strip_prefix(root).ok()?;
        let text = rest.to_str()?.to_owned();
        normalize(if text.is_empty() { "." } else { &text })
    };
    if let Some(found) = relative(Path::new(absolute)) {
        return Some(found);
    }
    let canonical_root = root.canonicalize().ok()?;
    let mut existing = Path::new(absolute);
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            let mut path = canonical;
            path.extend(rest.iter().rev());
            let inside = path
                .strip_prefix(&canonical_root)
                .ok()?
                .to_str()?
                .to_owned();
            return normalize(if inside.is_empty() { "." } else { &inside });
        }
        rest.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

/// Resolves request paths, given relative to `cwd` (itself
/// repository-relative), into a scope; one written absolute is read
/// from `root`, as written or as its nearest existing ancestor
/// resolves.
///
/// `staged` is the hook's mode: a path that no longer exists (a staged
/// deletion) or lies outside every area is kept: it still selects its
/// directory and unit, or is listed as selected by nothing.
///
/// `inputs` are the `inputs` patterns of the actions in effect: a path
/// outside every area that one of them reaches (a fixture corpus no
/// area walks) is routed to those actions, not refused.
pub fn resolve(
    index: &dyn Index,
    root: &std::path::Path,
    cwd: &str,
    raw: &[String],
    staged: bool,
    inputs: &GlobSet,
) -> Result<Scope, Vec<ScopeError>> {
    let mut paths = Vec::new();
    let mut errors = Vec::new();
    let requested: Vec<String> = if raw.is_empty() {
        vec![".".to_string()]
    } else {
        raw.to_vec()
    };
    for given in &requested {
        let trimmed = given.trim_end_matches('/');
        let trimmed = if trimmed.is_empty() { "." } else { trimmed };
        let joined = if trimmed.starts_with('/') {
            within(root, trimmed)
        } else {
            normalize(&join(cwd, trimmed))
        };
        let Some(path) = joined else {
            errors.push(ScopeError::OutsideRepository(given.clone()));
            continue;
        };
        if path != "." {
            let present = index.exists(&path) || index.is_dir(&path);
            if !present && !staged {
                errors.push(ScopeError::Missing(path));
                continue;
            }
            if !index.in_area(&path) && !staged && !routed(index, inputs, &path) {
                errors.push(ScopeError::OutsideAreas(path));
                continue;
            }
        }
        paths.push(path);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if paths.iter().any(|path| path == ".") {
        return Ok(Scope::whole());
    }
    paths.sort();
    paths.dedup();
    let kept: Vec<String> = paths
        .iter()
        .filter(|path| {
            !paths
                .iter()
                .any(|other| other != *path && under(path, other))
        })
        .cloned()
        .collect();
    Ok(Scope { paths: kept })
}
