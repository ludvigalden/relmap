//! The commits of a change record that names none: those of the pull
//! request that introduced it, read from git. The authoring reference
//! (change records) states the rule.

use std::path::Path;

use crate::resolve::git;

/// The default branch a branch's commits are counted from, in order of
/// preference: the remote's default, then the usual names.
const DEFAULTS: [&str; 5] = [
    "refs/remotes/origin/HEAD",
    "refs/remotes/origin/main",
    "refs/remotes/origin/master",
    "refs/heads/main",
    "refs/heads/master",
];

/// How a change record entered the history, and so the commits a
/// record that names none takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Introduction {
    /// Added by a merge on the first-parent history: the merge first,
    /// then every commit it brought in, newest first, each with its
    /// parents.
    Merge { commits: Vec<(String, Vec<String>)> },
    /// Added on a branch the default branch does not hold yet: every
    /// commit of that branch, newest first.
    Branch { commits: Vec<String> },
    /// Added by one commit of the first-parent history: a squash merge
    /// or a direct commit.
    Commit { commit: String },
}

impl Introduction {
    /// The commits a record that names none takes, newest first.
    pub fn commits(&self) -> Vec<String> {
        match self {
            Introduction::Merge { commits } => {
                commits.iter().map(|(hash, _)| hash.clone()).collect()
            }
            Introduction::Branch { commits } => commits.clone(),
            Introduction::Commit { commit } => vec![commit.clone()],
        }
    }
}

/// How the change record at `path` entered the history of the
/// repository holding `dir`, as a record that names no commit is read;
/// `None` where git holds no commit that added it.
pub fn introduction(dir: &Path, path: &Path) -> Option<Introduction> {
    Introduced::new(dir).introduction(path)
}

/// Reads the commits of hashless records under one repository; the
/// default branch's branch commits are read once.
pub(crate) struct Introduced {
    top: Option<String>,
    branch: Option<Vec<String>>,
}

impl Introduced {
    /// For the repository holding `dir`; `None` outside one.
    pub(crate) fn new(dir: &Path) -> Introduced {
        let top = git(dir, &["rev-parse", "--show-toplevel"], b"")
            .ok()
            .and_then(|out| String::from_utf8(out).ok())
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        Introduced { top, branch: None }
    }

    /// The commits of the record at `path`, newest first; empty where
    /// git does not hold it.
    pub(crate) fn commits(&mut self, path: &Path) -> Vec<String> {
        self.introduction(path)
            .map(|introduction| introduction.commits())
            .unwrap_or_default()
    }

    /// How the record at `path` entered the history; `None` where git
    /// does not hold it.
    pub(crate) fn introduction(&mut self, path: &Path) -> Option<Introduction> {
        let top = self.top.clone()?;
        let top = Path::new(&top);
        let shown = path.to_string_lossy();
        let line = lines(
            top,
            &[
                "log",
                "--format=%H %P",
                "-1",
                "--diff-filter=A",
                "--first-parent",
                "--",
                &shown,
            ],
        )
        .into_iter()
        .next()?;
        let mut words = line.split_whitespace().map(str::to_owned);
        let adder = words.next()?;
        let parents: Vec<String> = words.collect();
        if let [first, second, ..] = parents.as_slice() {
            let range = format!("{first}..{second}");
            let mut commits = vec![(adder, parents.clone())];
            commits.extend(
                lines(top, &["rev-list", "--parents", &range])
                    .into_iter()
                    .filter_map(|line| {
                        let mut words = line.split_whitespace().map(str::to_owned);
                        let hash = words.next()?;
                        Some((hash, words.collect()))
                    }),
            );
            return Some(Introduction::Merge { commits });
        }
        let branch = self.branch(top);
        if branch.contains(&adder) {
            return Some(Introduction::Branch {
                commits: branch.to_vec(),
            });
        }
        Some(Introduction::Commit { commit: adder })
    }

    /// The commit a bare `sealed` of the release record at `path` stands
    /// for: its release commit ([`crate::release_commits`]) where HEAD
    /// holds the bare seal, else HEAD, which the seal is written on top
    /// of. `None` where git names neither.
    pub(crate) fn seal(&self, path: &Path) -> Option<String> {
        let top = Path::new(self.top.as_deref()?);
        let canonical = path.canonicalize().ok()?;
        let relative = canonical
            .strip_prefix(top.canonicalize().ok()?)
            .ok()?
            .to_string_lossy()
            .into_owned();
        let head = lines(top, &["rev-parse", "--verify", "-q", "HEAD"])
            .into_iter()
            .next()?;
        let committed = git(top, &["cat-file", "blob", &format!("HEAD:{relative}")], b"")
            .ok()
            .and_then(|out| String::from_utf8(out).ok())
            .and_then(|text| crate::resolve::seal_of(&text));
        if committed.as_deref() != Some("") {
            return Some(head);
        }
        let written = relative
            .strip_suffix("/release.kdl")
            .unwrap_or(&relative)
            .to_owned();
        crate::resolve::release_commits(top, std::slice::from_ref(&written))
            .ok()
            .and_then(|(found, _)| found.get(&written).map(|commit| commit.at.clone()))
            .or(Some(head))
    }

    /// The commits HEAD has that the default branch does not.
    fn branch(&mut self, top: &Path) -> &[String] {
        self.branch.get_or_insert_with(|| {
            DEFAULTS
                .iter()
                .find_map(|name| {
                    let verify = format!("{name}^{{commit}}");
                    git(top, &["rev-parse", "--verify", "-q", &verify], b"").ok()?;
                    Some(lines(top, &["rev-list", &format!("{name}..HEAD")]))
                })
                .unwrap_or_default()
        })
    }
}

/// The non-empty lines git prints for `args`; none where it fails.
fn lines(top: &Path, args: &[&str]) -> Vec<String> {
    git(top, args, b"")
        .ok()
        .and_then(|out| String::from_utf8(out).ok())
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
