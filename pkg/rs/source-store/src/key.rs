//! The store's paths: the normalised `path=` of an origin, the key of an
//! unpinned one, and the target of an entry.

use sha2::{Digest, Sha256};

use crate::digest::hex;

/// `path` as the contract normalises it: `.` and empty segments are
/// dropped, each `..` takes back the segment before it, and the
/// segments are joined by `/`. `None` for a path that is absolute, holds
/// a `\`, or climbs past the root. The root is the empty string.
pub fn normalize_path(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    Some(segments.join("/"))
}

/// The key of an unpinned origin: the lowercase hex SHA-256 of
/// `git=<git>\n`, then `path=<path>\n` when the normalised `path` is not
/// empty, then `rev=<rev>\n` when the origin has a `rev` (an empty one
/// included). `git` and `rev` are as the lock writes them.
pub fn origin_key(git: &str, path: Option<&str>, rev: Option<&str>) -> String {
    let mut text = format!("git={git}\n");
    if let Some(path) = path.filter(|path| !path.is_empty()) {
        text.push_str(&format!("path={path}\n"));
    }
    if let Some(rev) = rev {
        text.push_str(&format!("rev={rev}\n"));
    }
    hex(&Sha256::digest(text.as_bytes()))
}

/// The path of an entry under the store, `/`-separated: `sha256/<hex>`
/// for a pin (`sha256:<hex>`), else `origin/<key>`.
pub fn target(git: &str, path: Option<&str>, rev: Option<&str>, pinned: Option<&str>) -> String {
    match pinned {
        Some(pin) => format!("sha256/{}", pin.strip_prefix("sha256:").unwrap_or(pin)),
        None => format!("origin/{}", origin_key(git, path, rev)),
    }
}

/// Whether `digest` is a pin: `sha256:` and 64 lowercase hex digits.
pub fn is_digest(digest: &str) -> bool {
    digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Whether `rev` is a full commit id, which names one commit for good
/// and so is never fetched again once it is held.
pub fn is_commit(rev: &str) -> bool {
    rev.len() == 40
        && rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
