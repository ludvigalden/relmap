//! The run's scratch root: one private directory outside the
//! repository, with an owner file and a lock that says its run is alive.
//!
//! ```text
//! <base>/relmap-scratch-<uid>/run-<pid>-<nanos>/
//!     owner            who made it: pid, start, repository
//!     lock             held (flock) for the life of the run
//!     keep             present when the root is to stay
//!     <N>/             the TMPDIR of task N
//!     t<N>-<task>/     one directory per task
//!         scratch/     the task's {scratch}
//!         out/         output spilled from memory
//!         work/        copies the engine takes (backups, scratch trees)
//! ```
//!
//! A task's TMPDIR is a short name directly under the root, not inside
//! the directory its name labels: a tool makes unix sockets there, and a
//! socket's path holds at most 104 bytes on macOS and 108 on Linux.
//!
//! A root whose lock nobody holds belongs to a dead run and is swept
//! when the next run starts, unless it carries `keep`.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use rustix::fs::{FlockOperation, flock};

/// A task's directories under the scratch root.
#[derive(Clone, Debug)]
pub struct TaskDirs {
    pub root: PathBuf,
    pub tmp: PathBuf,
    pub scratch: PathBuf,
    pub out: PathBuf,
    pub work: PathBuf,
}

/// The scratch root of one run.
pub struct Scratch {
    root: PathBuf,
    keep: bool,
    counter: AtomicUsize,
    /// Held for the life of the run; released when the root is dropped.
    _lock: File,
    /// What happened while the root was made: a refused base, swept
    /// roots.
    pub notes: Vec<String>,
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

/// Makes the shared parent of the run roots, or takes the one there:
/// it must be a real directory (no link to one) that the current user
/// owns. Its mode is set to 0700 through a handle opened on the
/// directory itself, never by following a name again.
fn private_parent(path: &Path, uid: u32) -> io::Result<()> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory (a link or another file stands there)",
            path.display()
        )));
    }
    if meta.uid() != uid {
        return Err(io::Error::other(format!(
            "{} belongs to user {}, not to this user",
            path.display(),
            meta.uid()
        )));
    }
    let dir = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let opened = rustix::fs::fstat(&dir)?;
    if opened.st_ino != meta.ino() || opened.st_uid != uid {
        return Err(io::Error::other(format!(
            "{} changed while it was checked",
            path.display()
        )));
    }
    if opened.st_mode & 0o077 != 0 {
        rustix::fs::fchmod(&dir, Mode::from_raw_mode(0o700))?;
    }
    Ok(())
}

/// Removes a tree, including one a tool left read-only directories in.
pub fn remove_tree(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fn writable(dir: &Path) {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                writable(&entry.path());
            }
        }
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if !meta.is_dir() {
        let _ = fs::remove_file(path);
        return;
    }
    if fs::remove_dir_all(path).is_err() {
        writable(path);
        let _ = fs::remove_dir_all(path);
    }
}

fn try_lock(file: &File) -> bool {
    loop {
        match flock(file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return true,
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return false,
        }
    }
}

/// Removes the roots of dead runs under `parent`; answers how many.
fn sweep(parent: &Path) -> usize {
    let mut swept = 0;
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let path = entry.path();
        let named = entry.file_name().to_string_lossy().starts_with("run-");
        // A link is never followed: only a real directory is a root.
        let real_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !named || !real_dir || path.join("keep").exists() {
            continue;
        }
        // A root is made, then locked, then given its owner file. One
        // whose lock is free and that has an owner file was set up and
        // let go; one still being set up is only abandoned when old.
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|made| SystemTime::now().duration_since(made).ok())
            .is_some_and(|age| age > Duration::from_secs(60));
        let dead = match File::open(path.join("lock")) {
            Ok(lock) => try_lock(&lock) && (path.join("owner").exists() || old),
            Err(_) => old,
        };
        if dead {
            remove_tree(&path);
            swept += 1;
        }
    }
    swept
}

impl Scratch {
    /// Makes the root. `base` is tried first, then `TMPDIR`, `/tmp` and
    /// the user's cache directory; a base inside the repository is
    /// refused.
    pub fn create(
        base: Option<&Path>,
        repo: &Path,
        env: &std::collections::BTreeMap<String, String>,
        keep: bool,
    ) -> io::Result<Scratch> {
        let repo = canonical(repo);
        let mut notes = Vec::new();
        let mut candidates: Vec<PathBuf> = Vec::new();
        candidates.extend(base.map(Path::to_path_buf));
        candidates.extend(
            env.get("TMPDIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
        );
        candidates.push(PathBuf::from("/tmp"));
        candidates.extend(
            env.get("HOME")
                .filter(|dir| !dir.is_empty())
                .map(|home| Path::new(home).join(".cache/relmap/scratch")),
        );
        let uid = rustix::process::getuid().as_raw();
        let mut last = io::Error::other("no scratch location");
        for candidate in candidates {
            if !candidate.is_absolute() {
                notes.push(format!(
                    "scratch: {} is not an absolute path; trying the next location",
                    candidate.display()
                ));
                continue;
            }
            let _ = fs::create_dir_all(&candidate);
            let place = canonical(&candidate);
            if place.starts_with(&repo) {
                notes.push(format!(
                    "scratch: {} is inside the repository; trying the next location",
                    candidate.display()
                ));
                continue;
            }
            let parent = place.join(format!("relmap-scratch-{uid}"));
            if let Err(error) = private_parent(&parent, uid) {
                notes.push(format!(
                    "scratch: {} cannot be used: {error}; trying the next location",
                    parent.display()
                ));
                last = error;
                continue;
            }
            let swept = sweep(&parent);
            if swept > 0 {
                notes.push(format!("scratch: removed {swept} root(s) of dead runs"));
            }
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            let root = parent.join(format!("run-{}-{nanos}", std::process::id()));
            if let Err(error) = private_dir(&root) {
                last = error;
                continue;
            }
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(root.join("lock"))?;
            if !try_lock(&lock) {
                last = io::Error::other("the scratch lock is held");
                continue;
            }
            fs::write(
                root.join("owner"),
                format!(
                    "pid {}\nstarted {nanos}\nrepository {}\n",
                    std::process::id(),
                    repo.display()
                ),
            )?;
            if keep {
                fs::write(root.join("keep"), "")?;
            }
            return Ok(Scratch {
                root,
                keep,
                counter: AtomicUsize::new(0),
                _lock: lock,
                notes,
            });
        }
        Err(last)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn kept(&self) -> bool {
        self.keep
    }

    /// Makes the directories of one task.
    pub fn task_dirs(&self, id: &str) -> io::Result<TaskDirs> {
        let number = self.counter.fetch_add(1, Ordering::SeqCst);
        let safe: String = id
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                    ch
                } else {
                    '_'
                }
            })
            .take(60)
            .collect();
        let root = self.root.join(format!("t{number}-{safe}"));
        let dirs = TaskDirs {
            tmp: self.root.join(number.to_string()),
            scratch: root.join("scratch"),
            out: root.join("out"),
            work: root.join("work"),
            root,
        };
        private_dir(&dirs.root)?;
        for dir in [&dirs.tmp, &dirs.scratch, &dirs.out, &dirs.work] {
            private_dir(dir)?;
        }
        Ok(dirs)
    }

    /// Removes a task's directories, unless the root is kept.
    pub fn release(&self, dirs: &TaskDirs) {
        if !self.keep {
            remove_tree(&dirs.tmp);
            remove_tree(&dirs.root);
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.keep {
            remove_tree(&self.root);
        }
    }
}
