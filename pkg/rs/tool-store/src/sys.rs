//! The few operating-system calls the store needs.

use std::fs::{self, File};
use std::io;
use std::path::Path;

/// Takes an exclusive advisory lock on `file`. With `wait` false the
/// answer is whether the lock was free; otherwise the call blocks.
#[cfg(unix)]
pub(crate) fn lock_exclusive(file: &File, wait: bool) -> io::Result<bool> {
    use rustix::fs::{FlockOperation, flock};
    let operation = if wait {
        FlockOperation::LockExclusive
    } else {
        FlockOperation::NonBlockingLockExclusive
    };
    loop {
        match flock(file, operation) {
            Ok(()) => return Ok(true),
            Err(rustix::io::Errno::INTR) => {}
            Err(rustix::io::Errno::WOULDBLOCK) if !wait => return Ok(false),
            Err(error) => return Err(error.into()),
        }
    }
}

/// Takes a shared advisory lock on `file`, waiting for an exclusive
/// holder to let go.
#[cfg(unix)]
pub(crate) fn lock_shared(file: &File) -> io::Result<()> {
    use rustix::fs::{FlockOperation, flock};
    loop {
        match flock(file, FlockOperation::LockShared) {
            Ok(()) => return Ok(()),
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn lock_shared(_file: &File) -> io::Result<()> {
    Err(io::Error::other(
        "the tool store supports Linux and macOS only",
    ))
}

#[cfg(not(unix))]
pub(crate) fn lock_exclusive(_file: &File, _wait: bool) -> io::Result<bool> {
    Err(io::Error::other(
        "the tool store supports Linux and macOS only",
    ))
}

/// Clears the close-on-exec flag of `file`.
#[cfg(unix)]
pub(crate) fn keep_across_exec(file: &File) -> io::Result<()> {
    use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};
    let flags = fcntl_getfd(file)?;
    fcntl_setfd(file, flags - FdFlags::CLOEXEC)?;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn keep_across_exec(_file: &File) -> io::Result<()> {
    Err(io::Error::other(
        "the tool store supports Linux and macOS only",
    ))
}

/// Whether `path` is a regular file someone may execute.
#[cfg(unix)]
pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Sets a file's permission bits.
#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Makes a symbolic link at `link` holding `target` as written.
#[cfg(unix)]
pub(crate) fn symlink(target: &str, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
pub(crate) fn symlink(target: &str, link: &Path) -> io::Result<()> {
    std::fs::copy(link.parent().unwrap_or(Path::new(".")).join(target), link).map(|_| ())
}

/// Removes a tree, including one a tool left read-only directories in.
pub(crate) fn remove_tree(path: &Path) -> io::Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    if !meta.is_dir() {
        return std::fs::remove_file(path);
    }
    if std::fs::remove_dir_all(path).is_ok() {
        return Ok(());
    }
    make_writable(path);
    std::fs::remove_dir_all(path)
}

fn make_writable(dir: &Path) {
    let _ = set_mode(dir, 0o700);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_writable(&entry.path());
        }
    }
}

/// The number of files under `path` and their total size. A file with
/// several links under it (cargo links each artifact it hands out to
/// the copy it built) counts once, as it takes its room once.
pub(crate) fn tree_size(path: &Path) -> (u64, u64) {
    let mut files = 0;
    let mut bytes = 0;
    let mut linked = std::collections::HashSet::new();
    let mut pending = vec![path.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => pending.push(entry.path()),
                Ok(meta) => {
                    files += 1;
                    if first_link(&meta, &mut linked) {
                        bytes += meta.len();
                    }
                }
                Err(_) => {}
            }
        }
    }
    (files, bytes)
}

/// Whether `meta` is the first link seen of its file: always for a file
/// with one link.
#[cfg(unix)]
fn first_link(meta: &fs::Metadata, seen: &mut std::collections::HashSet<(u64, u64)>) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    meta.nlink() <= 1 || seen.insert((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn first_link(_meta: &fs::Metadata, _seen: &mut std::collections::HashSet<(u64, u64)>) -> bool {
    true
}

/// The first executable called `name` in the directories of `path`.
pub(crate) fn which(name: &str, path: &str) -> Option<std::path::PathBuf> {
    if name.contains('/') {
        let candidate = Path::new(name);
        return is_executable(candidate).then(|| candidate.to_path_buf());
    }
    path.split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| is_executable(candidate))
}

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What a file's metadata says beyond its size: the inode, and when its
/// content and its inode last changed, in nanoseconds. An ordinary
/// process can set the first two times and not the third, so an edit
/// that puts the size and the modification time back still moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    pub(crate) inode: u64,
    pub(crate) mtime_ns: i64,
    pub(crate) ctime_ns: i64,
}

#[cfg(unix)]
pub(crate) fn stat(meta: &fs::Metadata) -> Option<Stat> {
    use std::os::unix::fs::MetadataExt as _;
    Some(Stat {
        inode: meta.ino(),
        mtime_ns: meta.mtime().saturating_mul(1_000_000_000) + meta.mtime_nsec(),
        ctime_ns: meta.ctime().saturating_mul(1_000_000_000) + meta.ctime_nsec(),
    })
}

#[cfg(not(unix))]
pub(crate) fn stat(_meta: &fs::Metadata) -> Option<Stat> {
    None
}
