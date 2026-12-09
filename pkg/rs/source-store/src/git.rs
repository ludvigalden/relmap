//! Fetches a tree from git into a cache and writes out the raw blobs at
//! `<commit>:<path>`, read with `git ls-tree` and `git cat-file` alone:
//! no attribute, filter or checkout applies.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};

use crate::digest::{hex, lines_digest, tree_digest};
use crate::key::is_commit;

/// Why git could not give the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// git is missing, or a fetch, a read or a write failed; git's last
    /// line of complaint.
    Failed(String),
    /// Offline, and the cache holds no such commit.
    Offline,
    /// The commit holds no directory at the path.
    NoPath,
    /// The tree at the path has no digest, and why.
    NoDigest(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::Failed(why) | GitError::NoDigest(why) => f.write_str(why),
            GitError::Offline => f.write_str("the cache does not hold it"),
            GitError::NoPath => f.write_str("no directory at the path"),
        }
    }
}

/// The fetch cache: `root` holds one bare repository per URL.
#[derive(Clone, Debug)]
pub struct Cache {
    root: PathBuf,
}

/// One cached repository, locked against another placer while held.
struct Repo {
    dir: PathBuf,
    _lock: File,
}

fn failed(why: impl Into<String>) -> GitError {
    GitError::Failed(why.into())
}

/// The settings every git call here runs under: no helper protocol,
/// no prompt, and nothing of the caller's repository environment.
fn scrubbed(mut command: Command) -> Command {
    command
        .args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.allow=user",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
        ])
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
    ] {
        command.env_remove(name);
    }
    command
}

/// A `git` command on the bare repository `dir`.
fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("--git-dir").arg(dir);
    scrubbed(command)
}

/// git's last non-empty line of complaint.
fn last_line(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or_else(
            || format!("git exited {}", output.status.code().unwrap_or(-1)),
            str::to_owned,
        )
}

fn run(command: &mut Command) -> Result<Output, GitError> {
    command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| failed(format!("git cannot be run: {error}")))
}

/// Whether `command` succeeds, and its stdout trimmed.
fn answer(command: &mut Command) -> Result<Option<String>, GitError> {
    let output = run(command)?;
    Ok(output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

impl Cache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The name the cache keeps `url` under.
    fn name(url: &str) -> String {
        hex(&Sha256::digest(url.as_bytes()))[..32].to_owned()
    }

    /// The repository for `url`, locked; made with `create`, else
    /// `None` when it is not there.
    fn open(&self, url: &str, create: bool) -> Result<Option<Repo>, GitError> {
        let name = Self::name(url);
        let dir = self.root.join(format!("{name}.git"));
        if !create && !dir.is_dir() {
            return Ok(None);
        }
        std::fs::create_dir_all(&self.root)
            .map_err(|error| failed(format!("{} cannot be made: {error}", self.root.display())))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(format!("{name}.lock")))
            .map_err(|error| failed(format!("the cache lock cannot be opened: {error}")))?;
        lock.lock()
            .map_err(|error| failed(format!("the cache lock cannot be taken: {error}")))?;
        if !dir.join("HEAD").is_file() {
            let output = run(scrubbed(Command::new("git"))
                .args(["init", "--bare", "-q"])
                .arg(&dir))?;
            if !output.status.success() {
                return Err(failed(format!(
                    "the cache cannot be made: {}",
                    last_line(&output)
                )));
            }
        }
        Ok(Some(Repo { dir, _lock: lock }))
    }

    /// The commit `rev` of `url` is: a commit id is itself, any other
    /// name (or none: HEAD) is what it names now. Offline, only what an
    /// earlier fetch left in the cache can answer; online, a commit id
    /// the cache holds is not fetched again and a name always is.
    pub fn resolve(&self, url: &str, rev: Option<&str>, offline: bool) -> Result<String, GitError> {
        if url.starts_with('-') || rev.is_some_and(|rev| rev.starts_with('-')) {
            return Err(failed("an origin that starts with - is refused"));
        }
        let label = rev.map_or_else(|| "head".to_owned(), |rev| format!("rev:{rev}"));
        let recorded = format!("refs/relmap/rev/{}", hex(&Sha256::digest(label.as_bytes())));
        let Some(repo) = self.open(url, !offline)? else {
            return Err(GitError::Offline);
        };
        let held = |name: &str| -> Result<Option<String>, GitError> {
            answer(
                git(&repo.dir)
                    .args(["rev-parse", "--verify", "--quiet"])
                    .arg(format!("{name}^{{commit}}")),
            )
        };
        if let Some(rev) = rev.filter(|rev| is_commit(rev))
            && let Some(commit) = held(rev)?
        {
            return Ok(commit);
        }
        if offline {
            return held(&recorded)?.ok_or(GitError::Offline);
        }
        let want = rev.filter(|rev| !rev.is_empty()).unwrap_or("HEAD");
        let fetched = run(git(&repo.dir)
            .args(["fetch", "--quiet", "--no-tags", "--depth=1"])
            .arg(url)
            .arg(want))?;
        let commit = if fetched.status.success() {
            held("FETCH_HEAD")?
        } else {
            None
        };
        let commit = match commit {
            Some(commit) => commit,
            None => self.fetch_everything(&repo, url, rev, &fetched)?,
        };
        for name in [recorded, format!("refs/relmap/commit/{commit}")] {
            let output = run(git(&repo.dir).args(["update-ref", &name, &commit]))?;
            if !output.status.success() {
                return Err(failed(format!(
                    "the cache cannot record {commit}: {}",
                    last_line(&output)
                )));
            }
        }
        Ok(commit)
    }

    /// The fallback for a server that refuses a want by id, and for a
    /// short id: every branch and tag, then the name looked up in them.
    fn fetch_everything(
        &self,
        repo: &Repo,
        url: &str,
        rev: Option<&str>,
        first: &Output,
    ) -> Result<String, GitError> {
        let Some(rev) = rev.filter(|rev| !rev.is_empty()) else {
            return Err(failed(format!("cannot fetch {url}: {}", last_line(first))));
        };
        let all = run(git(&repo.dir)
            .args(["fetch", "--quiet", "--no-tags"])
            .arg(url)
            .args([
                "+refs/heads/*:refs/relmap/heads/*",
                "+refs/tags/*:refs/relmap/tags/*",
            ]))?;
        if !all.status.success() {
            return Err(failed(format!(
                "cannot fetch {url} at {rev}: {}",
                last_line(&all)
            )));
        }
        for name in [
            rev.to_owned(),
            format!("refs/relmap/tags/{rev}"),
            format!("refs/relmap/heads/{rev}"),
        ] {
            let found = answer(
                git(&repo.dir)
                    .args(["rev-parse", "--verify", "--quiet"])
                    .arg(format!("{name}^{{commit}}")),
            )?;
            if let Some(commit) = found {
                return Ok(commit);
            }
        }
        Err(failed(format!(
            "cannot fetch {url} at {rev}: {}",
            last_line(first)
        )))
    }

    /// Writes the tree at `<commit>:<path>` of `url` into `dest` (made),
    /// each blob's raw bytes, and returns the digest of what it wrote.
    /// Everything is checked before the first file is written, and what
    /// was written is digested again from disk.
    pub fn export(
        &self,
        url: &str,
        commit: &str,
        path: &str,
        dest: &Path,
    ) -> Result<String, GitError> {
        let Some(repo) = self.open(url, false)? else {
            return Err(failed(format!("the cache holds nothing of {url}")));
        };
        let treeish = if path.is_empty() {
            format!("{commit}^{{tree}}")
        } else {
            format!("{commit}:{path}")
        };
        match answer(git(&repo.dir).args(["cat-file", "-t"]).arg(&treeish))? {
            Some(kind) if kind == "tree" => {}
            _ => return Err(GitError::NoPath),
        }
        let listing = run(git(&repo.dir).args(["ls-tree", "-r", "-z"]).arg(&treeish))?;
        if !listing.status.success() {
            return Err(failed(format!(
                "cannot list {treeish}: {}",
                last_line(&listing)
            )));
        }
        let files = files_of(&listing.stdout)?;
        std::fs::create_dir_all(dest)
            .map_err(|error| failed(format!("{} cannot be made: {error}", dest.display())))?;
        let promised = write_blobs(&repo, &files, dest)?;
        match tree_digest(dest) {
            Ok(written) if written == promised => Ok(written),
            Ok(_) => Err(GitError::NoDigest(
                "the tree cannot be written faithfully here: two of its paths collide, as on a case-insensitive filesystem".to_owned(),
            )),
            Err(why) => Err(GitError::NoDigest(format!("what was written has no digest: {why}"))),
        }
    }
}

/// One blob to write.
struct Blob {
    oid: String,
    path: String,
    executable: bool,
}

/// The blobs of an `ls-tree -r -z` listing, every path checked. A
/// gitlink is left out; a link, a special file or a path that cannot
/// be a name in the tree leaves it with no digest.
fn files_of(listing: &[u8]) -> Result<Vec<Blob>, GitError> {
    let mut files = Vec::new();
    for record in listing
        .split(|&byte| byte == 0)
        .filter(|record| !record.is_empty())
    {
        let Some(tab) = record.iter().position(|&byte| byte == b'\t') else {
            return Err(failed("git ls-tree answered what is not read"));
        };
        let meta = String::from_utf8_lossy(&record[..tab]).into_owned();
        let raw = &record[tab + 1..];
        let mut words = meta.split(' ');
        let (mode, kind, oid) = (
            words.next().unwrap_or(""),
            words.next().unwrap_or(""),
            words.next().unwrap_or(""),
        );
        let shown = String::from_utf8_lossy(raw).into_owned();
        match (mode, kind) {
            ("160000", _) => continue,
            ("120000", _) => {
                return Err(GitError::NoDigest(format!("{shown} is a symbolic link")));
            }
            ("100644" | "100755", "blob") => {}
            _ => return Err(GitError::NoDigest(format!("{shown} is a special file"))),
        }
        let Ok(path) = std::str::from_utf8(raw) else {
            return Err(GitError::NoDigest(format!("{shown} is not UTF-8")));
        };
        if path.contains(['\n', '\\']) {
            return Err(GitError::NoDigest(format!(
                "{path:?} is named with a newline or a backslash"
            )));
        }
        if path.split('/').any(|part| {
            part.is_empty() || part == "." || part == ".." || part.eq_ignore_ascii_case(".git")
        }) {
            return Err(GitError::NoDigest(format!(
                "{path:?} has a component that is empty, `.`, `..` or `.git`"
            )));
        }
        files.push(Blob {
            oid: oid.to_owned(),
            path: path.to_owned(),
            executable: mode == "100755",
        });
    }
    Ok(files)
}

/// Writes `files` below `dest`, each created new, and returns the
/// digest the blobs promise.
fn write_blobs(repo: &Repo, files: &[Blob], dest: &Path) -> Result<String, GitError> {
    let mut child = git(&repo.dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(format!("git cannot be run: {error}")))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(failed("git cat-file did not start"));
    };
    let mut reader = BufReader::new(stdout);
    let mut lines = Vec::new();
    let written = (|| -> Result<(), GitError> {
        for file in files {
            writeln!(stdin, "{}", file.oid)
                .and_then(|()| stdin.flush())
                .map_err(|error| failed(format!("git cat-file stopped: {error}")))?;
            let mut header = String::new();
            reader
                .read_line(&mut header)
                .map_err(|error| failed(format!("git cat-file stopped: {error}")))?;
            let mut words = header.split_whitespace();
            let (_, kind, size) = (words.next(), words.next(), words.next());
            let (Some("blob"), Some(size)) =
                (kind, size.and_then(|size| size.parse::<usize>().ok()))
            else {
                return Err(failed(format!(
                    "git has no blob {} for {}",
                    file.oid, file.path
                )));
            };
            let mut bytes = vec![0u8; size];
            reader
                .read_exact(&mut bytes)
                .map_err(|error| failed(format!("git cat-file stopped: {error}")))?;
            let mut newline = [0u8; 1];
            reader
                .read_exact(&mut newline)
                .map_err(|error| failed(format!("git cat-file stopped: {error}")))?;
            let at = dest.join(&file.path);
            if let Some(parent) = at.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    failed(format!("{} cannot be made: {error}", parent.display()))
                })?;
            }
            let mut out = OpenOptions::new().write(true).create_new(true).open(&at).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    GitError::NoDigest(
                        "the tree cannot be written faithfully here: two of its paths collide, as on a case-insensitive filesystem".to_owned(),
                    )
                } else {
                    failed(format!("{} cannot be written: {error}", at.display()))
                }
            })?;
            out.write_all(&bytes)
                .map_err(|error| failed(format!("{} cannot be written: {error}", at.display())))?;
            #[cfg(unix)]
            if file.executable {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = out.set_permissions(std::fs::Permissions::from_mode(0o755));
            }
            lines.push((file.path.clone(), hex(&Sha256::digest(&bytes))));
        }
        Ok(())
    })();
    drop(stdin);
    drop(reader);
    let _ = child.wait();
    written?;
    Ok(lines_digest(lines))
}
