//! The canonical tree digest: a line per file (hex SHA-256 of its bytes,
//! two spaces, its path), sorted by the path's bytes, hashed again and
//! written `sha256:HEX`.

use std::fmt;
use std::path::Path;

use sha2::{Digest, Sha256};

/// Why a tree has no digest: a link or special file, a name that is not
/// UTF-8 or holds a newline or `\`, or an entry that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoDigest(pub String);

impl fmt::Display for NoDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// The digest of lines already hashed: each a path and the hex digest of
/// its bytes, in any order.
pub(crate) fn lines_digest(mut lines: Vec<(String, String)>) -> String {
    lines.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut hasher = Sha256::new();
    for (path, digest) in &lines {
        hasher.update(digest.as_bytes());
        hasher.update(b"  ");
        hasher.update(path.as_bytes());
        hasher.update(b"\n");
    }
    format!("sha256:{}", hex(&hasher.finalize()))
}

/// The canonical digest of the directory at `root`, which must be a real
/// directory: nothing is followed through a link.
pub fn tree_digest(root: &Path) -> Result<String, NoDigest> {
    let meta = std::fs::symlink_metadata(root)
        .map_err(|error| NoDigest(format!("{} cannot be read: {error}", root.display())))?;
    if meta.file_type().is_symlink() {
        return Err(NoDigest("the target is a symbolic link".to_owned()));
    }
    if !meta.is_dir() {
        return Err(NoDigest("the target is not a directory".to_owned()));
    }
    let mut lines = Vec::new();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|error| NoDigest(format!("{} cannot be listed: {error}", dir.display())))?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                NoDigest(format!("{} cannot be listed: {error}", dir.display()))
            })?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(NoDigest(format!(
                    "the path {} is not UTF-8",
                    entry.path().display()
                )));
            };
            let relative = format!("{prefix}{name}");
            if name.contains(['\n', '\\']) {
                return Err(NoDigest(format!(
                    "the path {relative:?} has a newline or a backslash"
                )));
            }
            let kind = entry
                .file_type()
                .map_err(|error| NoDigest(format!("{relative} cannot be read: {error}")))?;
            if kind.is_dir() {
                pending.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path())
                    .map_err(|error| NoDigest(format!("{relative} cannot be read: {error}")))?;
                lines.push((relative, hex(&Sha256::digest(&bytes))));
            } else if kind.is_symlink() {
                return Err(NoDigest(format!("the tree holds a link at {relative}")));
            } else {
                return Err(NoDigest(format!(
                    "the tree holds a special file at {relative}"
                )));
            }
        }
    }
    Ok(lines_digest(lines))
}
