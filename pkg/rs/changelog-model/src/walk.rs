//! Finding a family's documents on disk.

use std::io;
use std::path::{Path, PathBuf};

/// Every `.kdl` file under `dir`, recursively, in byte order of their
/// paths so the index and every diagnostic never depend on directory
/// iteration order.
pub fn documents(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    walk(dir, &mut found)?;
    found.sort();
    Ok(found)
}

// Each failing call names its directory; the recursion is not wrapped,
// so a deep failure carries its own path once.
fn walk(dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir).map_err(|error| within(dir, error))? {
        let entry = entry.map_err(|error| within(dir, error))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| within(dir, error))?;
        if kind.is_dir() {
            walk(&path, found)?;
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "kdl") {
            found.push(path);
        }
    }
    Ok(())
}

fn within(dir: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", dir.display()))
}
