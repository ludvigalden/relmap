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

/// Writes `bytes` to `path` through a temporary sibling and a rename, so
/// a reader never sees half a file, its parents made. A temporary an
/// interrupted write left is removed only when it is a regular file; the
/// new one is created, never opened through a link. A file that stood at
/// `path` keeps its permissions (an executable script stays one). A
/// failure removes the temporary and leaves `path` as it was.
pub(crate) fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".relmap-tmp");
    let temporary = PathBuf::from(temporary);
    if let Ok(meta) = std::fs::symlink_metadata(&temporary) {
        if !meta.is_file() {
            return Err(std::io::Error::other(format!(
                "{} exists and is not a regular file",
                temporary.display()
            )));
        }
        std::fs::remove_file(&temporary)?;
    }
    let kept = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|meta| meta.permissions());
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        if let Some(permissions) = kept {
            file.set_permissions(permissions)?;
        }
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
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
