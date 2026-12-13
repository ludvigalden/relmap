//! The commits of a change record that names none: those of the pull
//! request that introduced it, read from git. The authoring reference
//! (change records) states the rule.

use std::collections::HashMap;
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
    let mut one = Introduced::new(dir);
    one.batch = false;
    one.introduction(path)
}

/// The adding commit of a path and its parents, as `git log --format=%H
/// %P` prints them.
type Added = (String, Vec<String>);

/// The commits a merge brought in, newest first, each with its parents.
type Brought = Vec<(String, Vec<String>)>;

/// Reads the commits of hashless records under one repository. The
/// default branch's branch commits are read once, the commit that added
/// each record under `dir` in one walk of the first-parent history, and
/// the commits each merge brought in once per merge.
pub(crate) struct Introduced {
    top: Option<String>,
    /// `dir` from the top of the work tree, the pathspec of the walk.
    scope: Option<String>,
    batch: bool,
    added: Option<HashMap<String, Added>>,
    merged: HashMap<String, Brought>,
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
        let scope = top
            .as_deref()
            .and_then(|top| relative(Path::new(top), dir))
            .map(|scope| {
                if scope.is_empty() {
                    ".".to_owned()
                } else {
                    scope
                }
            });
        Introduced {
            top,
            scope,
            batch: true,
            added: None,
            merged: HashMap::new(),
            branch: None,
        }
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
        let (adder, parents) = match self.walked(top, path) {
            Some(walked) => walked?,
            None => adding_commit(top, path)?,
        };
        if let [first, second, ..] = parents.as_slice() {
            let range = format!("{first}..{second}");
            let mut commits = vec![(adder, parents.clone())];
            let brought = self
                .merged
                .entry(range)
                .or_insert_with_key(|range| brought_in(top, range));
            commits.extend(brought.iter().cloned());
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

    /// Read ahead what [`Introduced::commits`] asks git for the records
    /// at `paths`: the walk, then the commits of each merge that added
    /// one, the merges read side by side.
    pub(crate) fn prepare(&mut self, paths: &[&Path]) {
        let Some(top) = self.top.clone() else {
            return;
        };
        let top = Path::new(&top);
        let mut ranges: Vec<String> = Vec::new();
        for path in paths {
            if let Some(Some((_, parents))) = self.walked(top, path)
                && let [first, second, ..] = parents.as_slice()
            {
                let range = format!("{first}..{second}");
                if !self.merged.contains_key(&range) && !ranges.contains(&range) {
                    ranges.push(range);
                }
            }
        }
        let width = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, 8);
        for batch in ranges.chunks(width) {
            let read: Vec<(String, Brought)> = std::thread::scope(|scope| {
                let handles: Vec<_> = batch
                    .iter()
                    .map(|range| scope.spawn(move || (range.clone(), brought_in(top, range))))
                    .collect();
                handles
                    .into_iter()
                    .filter_map(|handle| handle.join().ok())
                    .collect()
            });
            self.merged.extend(read);
        }
    }

    /// The commit that added `path`, from the one walk: `Some(None)`
    /// where the walk holds none, `None` where it cannot answer (outside
    /// the scope, or a path git would quote) and git is asked alone.
    fn walked(&mut self, top: &Path, path: &Path) -> Option<Option<Added>> {
        if !self.batch {
            return None;
        }
        let key = relative(top, path)?;
        let scope = self.scope.as_deref()?;
        let within = scope == "." || key.starts_with(&format!("{scope}/"));
        if !within
            || key
                .chars()
                .any(|c| !c.is_ascii() || c.is_ascii_control() || c == '"' || c == '\\')
        {
            return None;
        }
        let added = self.added.get_or_insert_with(|| walk(top, scope));
        Some(added.get(&key).cloned())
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

/// The commits of `range`, newest first, each with its parents.
fn brought_in(top: &Path, range: &str) -> Brought {
    lines(top, &["rev-list", "--parents", range])
        .into_iter()
        .filter_map(|line| {
            let mut words = line.split_whitespace().map(str::to_owned);
            let hash = words.next()?;
            Some((hash, words.collect()))
        })
        .collect()
}

/// The newest commit of the first-parent history that added `path`,
/// with its parents.
fn adding_commit(top: &Path, path: &Path) -> Option<Added> {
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
    Some((adder, words.collect()))
}

/// What [`adding_commit`] answers for each path under `scope`, keyed
/// from the top of the work tree, in one walk. Renames are not paired,
/// as when one path is asked alone; quoted paths are left out.
fn walk(top: &Path, scope: &str) -> HashMap<String, Added> {
    let mut added: HashMap<String, Added> = HashMap::new();
    let mut commit: Option<Added> = None;
    for line in lines(
        top,
        &[
            "log",
            "--format=\u{1}%H %P",
            "--diff-filter=A",
            "--first-parent",
            "--no-renames",
            "--name-only",
            "--",
            scope,
        ],
    ) {
        if let Some(header) = line.strip_prefix('\u{1}') {
            let mut words = header.split_whitespace().map(str::to_owned);
            commit = words.next().map(|hash| (hash, words.collect()));
            continue;
        }
        if line.starts_with('"') {
            continue;
        }
        if let Some(commit) = &commit {
            added.entry(line).or_insert_with(|| commit.clone());
        }
    }
    added
}

/// `path` from the top of the work tree `top`, with `/` between its
/// parts; a relative `path` is taken from `top`, as git takes it.
fn relative(top: &Path, path: &Path) -> Option<String> {
    let inside = if path.is_absolute() {
        let canonical = path.canonicalize().ok();
        let top = top.canonicalize().ok()?;
        match canonical
            .as_deref()
            .and_then(|path| path.strip_prefix(&top).ok())
        {
            Some(inside) => inside.to_path_buf(),
            None => path.strip_prefix(&top).ok()?.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    };
    let parts: Vec<&str> = inside
        .components()
        .map(|part| match part {
            std::path::Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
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
