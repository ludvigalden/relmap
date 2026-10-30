//! Commit ancestry for `heads`: the commit graph read once, in the
//! same git round that resolves the changelog's refs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use changelog_model::{GitError, Index, Resolution, Rewrites, Walked};

/// The parents of every commit a resolution walked.
#[derive(Clone, Debug, Default)]
pub struct Ancestry {
    parents: BTreeMap<String, Vec<String>>,
}

impl Ancestry {
    /// The ancestry of a walked commit graph.
    pub fn new(walked: Walked) -> Self {
        Self {
            parents: walked.into_iter().collect(),
        }
    }

    /// The commits of `commits` that are no ancestor of another one of
    /// them, sorted by hash. A commit the graph does not hold is its
    /// own head.
    pub fn heads(&self, commits: &BTreeSet<String>) -> Vec<String> {
        let mut behind: BTreeSet<String> = BTreeSet::new();
        for commit in commits {
            if behind.contains(commit) {
                continue;
            }
            let mut queue: Vec<&str> = self
                .parents
                .get(commit)
                .map(|parents| parents.iter().map(String::as_str).collect())
                .unwrap_or_default();
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            while let Some(at) = queue.pop() {
                if !seen.insert(at) {
                    continue;
                }
                behind.insert(at.to_owned());
                if let Some(parents) = self.parents.get(at) {
                    queue.extend(parents.iter().map(String::as_str));
                }
            }
        }
        commits
            .iter()
            .filter(|commit| !behind.contains(*commit))
            .cloned()
            .collect()
    }
}

/// Why the commit graph could not be read.
#[derive(Debug)]
pub struct AncestryError(pub GitError);

impl fmt::Display for AncestryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            GitError::Spawn(error) => write!(
                f,
                "git cannot be run ({error}); per-version records need git"
            ),
            GitError::Failed { command, stderr } => write!(f, "{command} failed: {stderr}"),
            GitError::Output { command, detail } => {
                write!(f, "{command} printed output that cannot be read: {detail}")
            }
            _ => write!(f, "git cannot be asked"),
        }
    }
}

impl std::error::Error for AncestryError {}

/// Every ref of `index` resolved in the repository holding `root`, and
/// the ancestry of every commit they name: one `cat-file --batch` and
/// one `rev-list --stdin --parents`, whatever the history's size.
pub fn read_ancestry(
    root: &Path,
    index: &Index,
    rewrites: &Rewrites,
) -> Result<(Resolution, Ancestry), AncestryError> {
    let (resolution, walked) =
        changelog_model::resolve_walking(root, index, rewrites).map_err(AncestryError)?;
    Ok((resolution, Ancestry::new(walked)))
}
