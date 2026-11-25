//! Content hashing: files, and the repository files a recipe is keyed by.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use regex::Regex;
use sha2::{Digest as _, Sha256, Sha512};

/// Lower-case hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 15)] as char);
    }
    out
}

/// BLAKE3 of a string, in hexadecimal.
pub(crate) fn blake3_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// A file's digests.
pub(crate) struct FileDigests {
    pub(crate) blake3: String,
    pub(crate) sha256: String,
    pub(crate) sha512: String,
    pub(crate) bytes: u64,
}

/// The bytes a standard base64 text holds; `None` when it holds none.
pub(crate) fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        }))
    };
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.trim().trim_end_matches('=').bytes() {
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Both digests of a file, read once.
pub(crate) fn digest_file(path: &Path) -> io::Result<FileDigests> {
    let mut file = File::open(path)?;
    let mut b3 = blake3::Hasher::new();
    let mut sha = Sha256::new();
    let mut sha512 = Sha512::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        b3.update(&buffer[..n]);
        sha.update(&buffer[..n]);
        sha512.update(&buffer[..n]);
        bytes += n as u64;
    }
    Ok(FileDigests {
        blake3: b3.finalize().to_hex().to_string(),
        sha256: hex(&sha.finalize()),
        sha512: hex(&sha512.finalize()),
        bytes,
    })
}

/// SHA-256 of a file, and its size.
pub(crate) fn sha256_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        bytes += n as u64;
    }
    Ok((hex(&sha.finalize()), bytes))
}

/// BLAKE3 of a file.
pub(crate) fn blake3_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// A glob as a regular expression over `/`-separated relative paths:
/// `*` and `?` stay within a component, `**` crosses them.
pub(crate) fn glob_regex(glob: &str) -> Result<Regex, String> {
    let mut out = String::from("^");
    let mut rest = glob;
    while let Some(c) = rest.chars().next() {
        if let Some(tail) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = tail;
        } else {
            match c {
                '*' => out.push_str("[^/]*"),
                '?' => out.push_str("[^/]"),
                c => out.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    out.push('$');
    Regex::new(&out).map_err(|error| format!("glob `{glob}`: {error}"))
}

/// The globs among `globs` that select none of `listing` (relative,
/// `/`-separated paths). A glob that does not compile is left to the
/// recipe's own refusal.
pub fn unmatched_inputs(globs: &[String], listing: &[String]) -> Vec<String> {
    globs
        .iter()
        .filter(|glob| {
            glob_regex(glob).is_ok_and(|pattern| !listing.iter().any(|path| pattern.is_match(path)))
        })
        .cloned()
        .collect()
}

/// The hash of the files `globs` select under `root`, and the files.
///
/// Paths are sorted and each contributes its path and the BLAKE3 of its
/// content (a symbolic link: its target text), so a touch changes
/// nothing and an edit, an addition or a removal changes the hash.
/// With `listing` the globs select among those repository-relative
/// paths; without, the directories the globs name are walked (`.git`
/// and `map.local` excepted).
pub(crate) fn inputs_hash(
    root: &Path,
    globs: &[String],
    listing: Option<&[String]>,
) -> Result<(String, BTreeSet<String>), String> {
    let patterns = globs
        .iter()
        .map(|glob| glob_regex(glob))
        .collect::<Result<Vec<_>, _>>()?;
    let mut selected = BTreeSet::new();
    match listing {
        Some(paths) => {
            for path in paths {
                if patterns.iter().any(|pattern| pattern.is_match(path)) {
                    selected.insert(path.clone());
                }
            }
        }
        None => {
            for (glob, pattern) in globs.iter().zip(&patterns) {
                let fixed: Vec<&str> = glob
                    .split('/')
                    .take_while(|part| !part.contains(['*', '?']))
                    .collect();
                let literal = fixed.len() == glob.split('/').count();
                let base = if literal {
                    fixed[..fixed.len() - 1].join("/")
                } else {
                    fixed.join("/")
                };
                walk(root, &base, pattern, &mut selected);
            }
        }
    }
    let mut hasher = blake3::Hasher::new();
    for path in &selected {
        let full = root.join(path);
        let content = match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_symlink() => std::fs::read_link(&full)
                .map(|target| blake3_text(&format!("link:{}", target.to_string_lossy()))),
            _ => blake3_file(&full),
        }
        .map_err(|error| format!("input {path}: {error}"))?;
        hasher.update(path.as_bytes());
        hasher.update(b"\0");
        hasher.update(content.as_bytes());
        hasher.update(b"\n");
    }
    Ok((hasher.finalize().to_hex().to_string(), selected))
}

fn walk(root: &Path, rel: &str, pattern: &Regex, selected: &mut BTreeSet<String>) {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                if !(rel.is_empty() && (name == ".git" || name == "map.local")) {
                    walk(root, &path, pattern, selected);
                }
            }
            Ok(_) if pattern.is_match(&path) => {
                selected.insert(path);
            }
            _ => {}
        }
    }
}
