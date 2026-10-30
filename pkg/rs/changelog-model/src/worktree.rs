//! The hooks' git calls: the staged paths, read for commit hygiene
//! only; the hooks directory; committer dates of rewritten commits; and
//! the one write, staging regenerated files. Also the commit a name a
//! caller passes stands for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::resolve::{GitError, Probe, git, utc};

/// One path the index holds staged against HEAD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub path: String,
    /// The staged change removes the path.
    pub deleted: bool,
}

/// Every path staged against HEAD, sorted: one `git diff --cached`.
/// The answer serves commit hygiene only; it never says what changed
/// or what releases.
pub fn staged(root: &Path) -> Result<(Vec<Staged>, Probe), GitError> {
    const DIFF_CACHED: &str = "diff --cached --name-status";
    let output = git(
        root,
        &["diff", "--cached", "--name-status", "--no-renames", "-z"],
        b"",
    )?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: DIFF_CACHED.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let mut fields = text.split('\0').filter(|field| !field.is_empty());
    let mut found = Vec::new();
    while let Some(status) = fields.next() {
        let path = fields.next().ok_or_else(|| GitError::Output {
            command: DIFF_CACHED.to_owned(),
            detail: format!("status {status:?} without a path"),
        })?;
        found.push(Staged {
            path: path.to_owned(),
            deleted: status.starts_with('D'),
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((found, Probe::new(DIFF_CACHED, 0)))
}

/// Stage each of `paths` as the work tree holds it: a present file is
/// added, a missing one removed from the index. One
/// `git update-index`, never a commit.
pub fn stage(root: &Path, paths: &[String]) -> Result<Option<Probe>, GitError> {
    if paths.is_empty() {
        return Ok(None);
    }
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    git(
        root,
        &["update-index", "--add", "--remove", "-z", "--stdin"],
        &input,
    )?;
    Ok(Some(Probe::new(
        "update-index --add --remove --stdin",
        paths.len(),
    )))
}

/// The directory git runs hooks from, `core.hooksPath` respected.
pub fn hooks_dir(root: &Path) -> Result<PathBuf, GitError> {
    let output = git(root, &["rev-parse", "--git-path", "hooks"], b"")?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: "rev-parse --git-path hooks".to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let dir = PathBuf::from(text.trim_end_matches('\n'));
    Ok(if dir.is_absolute() {
        dir
    } else {
        root.join(dir)
    })
}

/// The UTC committer date, `YYYY-MM-DDTHH:MM:SSZ`, of each of `hashes`
/// that names a commit: one `git log --no-walk --stdin`.
pub fn committer_dates(
    root: &Path,
    hashes: &[String],
) -> Result<(BTreeMap<String, String>, Option<Probe>), GitError> {
    const LOG: &str = "log --no-walk --stdin";
    if hashes.is_empty() {
        return Ok((BTreeMap::new(), None));
    }
    let mut input = String::new();
    for hash in hashes {
        input.push_str(hash);
        input.push('\n');
    }
    let output = git(
        root,
        &["log", "--no-walk=unsorted", "--stdin", "--format=%H %ct"],
        input.as_bytes(),
    )?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: LOG.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let mut found = BTreeMap::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (hash, epoch) = line.split_once(' ').ok_or_else(|| GitError::Output {
            command: LOG.to_owned(),
            detail: format!("an unreadable line {line:?}"),
        })?;
        let epoch: i64 = epoch.parse().map_err(|_| GitError::Output {
            command: LOG.to_owned(),
            detail: format!("{hash}: a committer date {epoch:?}"),
        })?;
        found.insert(hash.to_owned(), utc(epoch));
    }
    Ok((found, Some(Probe::new(LOG, hashes.len()))))
}

/// The git directory of the repository holding `root`; fails when git
/// cannot be run or `root` lies in no repository.
pub fn repository(root: &Path) -> Result<(PathBuf, Probe), GitError> {
    const GIT_DIR: &str = "rev-parse --git-dir";
    let output = git(root, &["rev-parse", "--git-dir"], b"")?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: GIT_DIR.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let dir = PathBuf::from(text.trim_end_matches('\n'));
    let dir = if dir.is_absolute() {
        dir
    } else {
        root.join(dir)
    };
    Ok((dir, Probe::new(GIT_DIR, 0)))
}

/// The commit `name` stands for in the repository at `root`, or `None`
/// when it names no commit: one `git rev-parse --verify`.
pub fn commit_named(root: &Path, name: &str) -> Result<(Option<String>, Probe), GitError> {
    const REV_PARSE: &str = "rev-parse --verify";
    let probe = Probe::new(REV_PARSE, 1);
    let spelled = format!("{name}^{{commit}}");
    match git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spelled,
        ],
        b"",
    ) {
        Ok(output) => {
            let text = String::from_utf8(output).map_err(|_| GitError::Output {
                command: REV_PARSE.to_owned(),
                detail: "non-UTF-8 output".to_owned(),
            })?;
            let commit = text.trim_end_matches('\n');
            Ok(((!commit.is_empty()).then(|| commit.to_owned()), probe))
        }
        // `--verify --quiet` fails without a word for a name that is no
        // commit; any other failure is git's own.
        Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => Ok((None, probe)),
        Err(error) => Err(error),
    }
}
