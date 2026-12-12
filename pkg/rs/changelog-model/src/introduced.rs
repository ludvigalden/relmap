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
        let Some(top) = self.top.clone() else {
            return Vec::new();
        };
        let top = Path::new(&top);
        let shown = path.to_string_lossy();
        let Some(line) = lines(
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
        .next() else {
            return Vec::new();
        };
        let mut words = line.split_whitespace().map(str::to_owned);
        let Some(adder) = words.next() else {
            return Vec::new();
        };
        let parents: Vec<String> = words.collect();
        if let [first, second, ..] = parents.as_slice() {
            let range = format!("{first}..{second}");
            let mut commits = vec![adder];
            commits.extend(lines(top, &["rev-list", &range]));
            return commits;
        }
        let branch = self.branch(top);
        if branch.contains(&adder) {
            return branch.to_vec();
        }
        vec![adder]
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
