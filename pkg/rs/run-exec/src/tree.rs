//! What a write form did to the tree: content hashes before and after,
//! directory listings, copies to put files back from.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use run_model::glob::{GlobSet, join};

/// A BLAKE3 digest of a file's content.
pub type Digest = [u8; 32];

/// Files larger than this are hashed but not copied: they cannot be put
/// back.
const COPY_LIMIT: u64 = 256 << 20;

fn at(root: &Path, path: &str) -> PathBuf {
    if path == "." {
        root.to_path_buf()
    } else {
        root.join(path)
    }
}

/// The digest of a file; `None` when there is no regular file to read.
pub fn digest(path: &Path) -> Option<Digest> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).ok()?;
        return Some(*blake3::hash(target.to_string_lossy().as_bytes()).as_bytes());
    }
    if !meta.is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                hasher.update(&buffer[..count]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(*hasher.finalize().as_bytes())
}

/// The digests of the files that exist among `paths`.
pub fn digests<'a>(
    root: &Path,
    paths: impl IntoIterator<Item = &'a String>,
) -> BTreeMap<String, Digest> {
    paths
        .into_iter()
        .filter_map(|path| Some((path.clone(), digest(&at(root, path))?)))
        .collect()
}

/// The files directly in each of the directories.
pub fn list(root: &Path, dirs: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in dirs {
        for entry in fs::read_dir(at(root, dir)).into_iter().flatten().flatten() {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if !is_dir && let Some(name) = entry.file_name().to_str() {
                out.insert(join(dir, name));
            }
        }
    }
    out
}

/// Every file under a directory, repository-relative. Version-control
/// metadata is not walked.
pub fn walk(root: &Path, dir: &str, out: &mut BTreeSet<String>) {
    let mut pending = vec![dir.to_string()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(at(root, &dir)).into_iter().flatten().flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let path = join(&dir, &name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if name != ".git" {
                        pending.push(path);
                    }
                }
                Ok(_) => {
                    out.insert(path);
                }
                Err(_) => {}
            }
        }
    }
}

/// The files on disk the patterns match: walked, not read from the
/// index, since a generator may add files.
pub fn matching(root: &Path, patterns: &[String]) -> BTreeSet<String> {
    let globs = GlobSet::new(patterns);
    let mut found = BTreeSet::new();
    for glob in globs.globs() {
        let prefix = glob.prefix();
        let start = at(root, prefix);
        if start.is_dir() {
            let mut all = BTreeSet::new();
            walk(root, prefix, &mut all);
            found.extend(all.into_iter().filter(|path| glob.matches(path)));
        } else if fs::symlink_metadata(&start).is_ok() && glob.matches(prefix) {
            found.insert(prefix.to_string());
        }
    }
    found
}

/// Copies one file (or symbolic link) between trees, making the
/// directories it needs. Answers whether a copy now exists.
pub fn copy(from_root: &Path, to_root: &Path, path: &str) -> bool {
    let (from, to) = (at(from_root, path), at(to_root, path));
    let Ok(meta) = fs::symlink_metadata(&from) else {
        return false;
    };
    if let Some(parent) = to.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let _ = fs::remove_file(&to);
    if meta.file_type().is_symlink() {
        return fs::read_link(&from)
            .and_then(|target| std::os::unix::fs::symlink(target, &to))
            .is_ok();
    }
    meta.is_file() && meta.len() <= COPY_LIMIT && fs::copy(&from, &to).is_ok()
}

/// Copies of files as they were before a task, to put back from.
pub struct Backup {
    root: PathBuf,
    dir: PathBuf,
    saved: BTreeSet<String>,
    /// The files that existed when the backup was taken.
    existed: BTreeSet<String>,
}

impl Backup {
    /// Copies the files that exist among `paths` into `dir`.
    pub fn take<'a>(
        root: &Path,
        dir: &Path,
        paths: impl IntoIterator<Item = &'a String>,
    ) -> Backup {
        let mut backup = Backup {
            root: root.to_path_buf(),
            dir: dir.to_path_buf(),
            saved: BTreeSet::new(),
            existed: BTreeSet::new(),
        };
        for path in paths {
            if fs::symlink_metadata(at(root, path)).is_ok() {
                backup.existed.insert(path.clone());
                if copy(root, dir, path) {
                    backup.saved.insert(path.clone());
                }
            }
        }
        backup
    }

    /// Puts one file back as it was: rewritten from its copy, or removed
    /// when it did not exist. Answers whether the tree now has it as it
    /// was.
    pub fn restore(&self, path: &str) -> bool {
        if self.saved.contains(path) {
            copy(&self.dir, &self.root, path)
        } else if self.existed.contains(path) {
            false
        } else {
            let target = at(&self.root, path);
            fs::remove_file(&target).is_ok() || fs::symlink_metadata(&target).is_err()
        }
    }
}

/// The paths whose content differs between two snapshots, created and
/// deleted files included.
pub fn changed(before: &BTreeMap<String, Digest>, after: &BTreeMap<String, Digest>) -> Vec<String> {
    let mut paths: BTreeSet<&String> = before.keys().collect();
    paths.extend(after.keys());
    paths
        .into_iter()
        .filter(|path| before.get(*path) != after.get(*path))
        .cloned()
        .collect()
}

/// The directories directly in each of the directories; links to
/// directories are not followed.
pub fn subdirs(root: &Path, dirs: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in dirs {
        for entry in fs::read_dir(at(root, dir)).into_iter().flatten().flatten() {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_dir && let Some(name) = entry.file_name().to_str() {
                out.insert(join(dir, name));
            }
        }
    }
    out
}

/// Every file under the directories, at most `limit` of them. Answers
/// the files and whether the limit cut the walk short.
pub fn walk_bounded(
    root: &Path,
    dirs: &BTreeSet<String>,
    limit: usize,
) -> (BTreeSet<String>, bool) {
    let mut out = BTreeSet::new();
    let mut pending: Vec<String> = dirs.iter().cloned().collect();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(at(root, &dir)).into_iter().flatten().flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let path = join(&dir, &name);
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(path),
                Ok(_) => {
                    if out.len() >= limit {
                        return (out, true);
                    }
                    out.insert(path);
                }
                Err(_) => {}
            }
        }
    }
    (out, false)
}

/// Removes the directories that are empty, deepest first; a directory
/// that still holds something stays.
pub fn remove_empty(root: &Path, dirs: &BTreeSet<String>) {
    let mut all: Vec<String> = Vec::new();
    for dir in dirs {
        let mut found = BTreeSet::new();
        found.insert(dir.clone());
        let mut pending = vec![dir.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(at(root, &dir)).into_iter().flatten().flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir())
                    && let Some(name) = entry.file_name().to_str()
                {
                    let path = join(&dir, name);
                    found.insert(path.clone());
                    pending.push(path);
                }
            }
        }
        all.extend(found);
    }
    all.sort_by_key(|dir| std::cmp::Reverse(dir.matches('/').count()));
    for dir in all {
        let _ = fs::remove_dir(at(root, &dir));
    }
}

/// What a regular file looks like without reading it.
pub type Stamp = (u64, i64, i64, u64);

/// The regular files directly beside the repository (in its parent
/// directory), by name, each with its size, modification time and
/// inode: where a tool that writes outside the repository most often
/// writes, through a `..` it was not meant to follow.
pub fn beside(repo: &Path) -> BTreeMap<String, Stamp> {
    use std::os::unix::fs::MetadataExt;
    let mut out = BTreeMap::new();
    let Some(parent) = repo.parent() else {
        return out;
    };
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            out.insert(
                name.to_string(),
                (meta.len(), meta.mtime(), meta.mtime_nsec(), meta.ino()),
            );
        }
    }
    out
}
