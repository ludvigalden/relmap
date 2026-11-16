//! Paths as diagnostics show them, and the one place a repository root
//! is opened.

use std::path::{Path, PathBuf};

use crate::Exit;

/// `path` relative to `root` with `/` separators, as diagnostics show it.
pub(crate) fn shown(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// The canonical form of the repository root a verb was given, the
/// current directory when it was given none. A root that cannot be
/// opened is said on stderr and is a usage error.
pub(crate) fn open_root(root: Option<&Path>) -> Result<PathBuf, Exit> {
    canonical_root(root.unwrap_or(Path::new(".")))
}

/// The canonical form of `root`, for a verb that chose its own default.
pub(crate) fn canonical_root(root: &Path) -> Result<PathBuf, Exit> {
    root.canonicalize().map_err(|error| {
        eprintln!("relmap: cannot open root {}: {error}", root.display());
        Exit::Usage
    })
}
