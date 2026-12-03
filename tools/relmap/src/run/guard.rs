//! The tracked-write guard: modified and untracked paths are hashed
//! before a suite run and re-read after it; any change withholds the
//! verdict, since a test that rewrites what it tests proves nothing.

use std::collections::BTreeMap;
use std::path::Path;

use run_model::record::{Provenance, TaskRecord, TestCounts};
use run_model::status::{Cause, TaskStatus};

/// The paths git shows as not committed, each with a hash of its
/// content (`-` for one that cannot be read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot(BTreeMap<String, String>);

/// The state of the work tree at `root`; `None` where it is no git work
/// tree or git cannot be run: there is then nothing to compare.
pub(crate) fn snapshot(root: &Path) -> Option<Snapshot> {
    // A root below the work tree's top (a map in a directory of a larger
    // repository) sees its own paths alone, and git names them from the
    // top: the root's own prefix is taken off each.
    let prefix = crate::git::command(root)
        .args(["rev-parse", "--show-prefix"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())?;
    let output = crate::git::command(root)
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
            ".",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut paths = BTreeMap::new();
    for entry in output.stdout.split(|byte| *byte == 0) {
        let Some(path) = entry
            .get(3..)
            .and_then(|path| std::str::from_utf8(path).ok())
            .map(|path| path.strip_prefix(prefix.as_str()).unwrap_or(path))
        else {
            continue;
        };
        // What relmap itself keeps for this machine is its own to
        // write.
        if path.starts_with("map.local/") {
            continue;
        }
        let hash = std::fs::read(root.join(path))
            .map(|bytes| blake3::hash(&bytes).to_hex().to_string())
            .unwrap_or_else(|_| "-".to_owned());
        paths.insert(path.to_owned(), hash);
    }
    Some(Snapshot(paths))
}

/// The paths that differ between two states of the tree, sorted.
fn differing(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut out: Vec<String> = before
        .0
        .iter()
        .filter(|(path, hash)| after.0.get(*path) != Some(hash))
        .map(|(path, _)| path.clone())
        .chain(
            after
                .0
                .keys()
                .filter(|path| !before.0.contains_key(*path))
                .cloned(),
        )
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The record of the guard once every task has ended: `None` when the
/// tree is as it was.
pub(crate) fn verdict(root: &Path, before: &Snapshot) -> Option<TaskRecord> {
    let after = snapshot(root)?;
    let changed = differing(before, &after);
    if changed.is_empty() {
        return None;
    }
    let shown: Vec<&str> = changed.iter().take(20).map(String::as_str).collect();
    let more = if changed.len() > shown.len() {
        format!(" and {} more", changed.len() - shown.len())
    } else {
        String::new()
    };
    Some(TaskRecord {
        id: "tracked-tree".to_owned(),
        action: "tracked-tree".to_owned(),
        form: "check".to_owned(),
        status: TaskStatus::Error,
        cause: Some(Cause::TreeModified),
        detail: Some(format!(
            "the run changed the work tree: {}{more}",
            shown.join(", ")
        )),
        exit: None,
        members: Vec::new(),
        widened: false,
        blocked: Vec::new(),
        findings: 0,
        tests: TestCounts::default(),
        changed,
        seconds: 0.0,
        argv: Vec::new(),
        provenance: Provenance::default(),
        output: None,
        failed: false,
        below_threshold: false,
        partial: false,
        work: Vec::new(),
        env: None,
        suite: None,
        cases: Vec::new(),
        case_counts: Default::default(),
        started: 0,
        case_errors: Vec::new(),
        said: Default::default(),
        acceptances: Vec::new(),
        alone: None,
        expect_key: None,
        expected: None,
        store: None,
    })
}
