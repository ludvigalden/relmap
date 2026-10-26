//! The documents of a declaration family, found by walking its directory,
//! and the relmap-side path checks the schema readers cannot express.

use std::io;
use std::path::{Component, Path, PathBuf};

/// Every `.kdl` file under `dir`, recursively, in byte order of their
/// paths so the reading and its diagnostics never depend on directory
/// iteration order.
pub(crate) fn documents(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    walk(dir, &mut found)?;
    found.sort();
    Ok(found)
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&path, found)?;
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "kdl") {
            found.push(path);
        }
    }
    Ok(())
}

/// `path` relative to `root` with `/` separators, as diagnostics show it.
pub(crate) fn shown(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// Whether `relative` (under `changelog/releases/`, as its components) is
/// a release record in a directory named by a bare version, such as
/// `2026/10/02/tern/0.3.0/release.kdl`. Release directories are named
/// `<line>-<version>`; a directory name beginning with a digit is a bare
/// version. The first three components are the date directories, so the
/// version directory sits at the fourth component or deeper.
pub(crate) fn bare_version_release(relative: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    let [.., parent, file] = parts.as_slice() else {
        return false;
    };
    *file == "release.kdl"
        && parts.len() >= 5
        && parent
            .to_str()
            .and_then(|name| name.bytes().next())
            .is_some_and(|first| first.is_ascii_digit())
}
