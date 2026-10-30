//! Consistency between commits and the changes declaring them: the
//! same-commit-code check and the touches warnings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_proc::ItemKind;
use changelog_proc::types::Severity;
use diagnostics::Level;

use crate::config::Settled;
use crate::coverage::{Commit, Report, Verdict};
use crate::exempt::path_matches;
use crate::index::{Family, Index};
use crate::rewrites::Rewrites;

/// One commit that stages a change record together with a path the
/// change touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameCommit {
    pub commit: String,
    pub change: String,
    /// The change record, relative to the repository root.
    pub record: String,
    pub path: String,
    pub level: Level,
}

impl SameCommit {
    pub fn message(&self) -> String {
        format!(
            "commit {} adds change {} and stages {}, which the change touches; commit the code first",
            self.commit, self.change, self.path
        )
    }
}

/// Every commit of `commits` that stages a change record and a path its
/// change touches, at the level the configuration's `same-commit-code`
/// sets (none under `ignore`). Squash commits, which a rewrite record
/// names as a replacement, and merges, which have two parents, are
/// exempt. `root` is the repository the index was read under.
pub fn same_commit_code(
    commits: &[Commit],
    root: &Path,
    index: &Index,
    rewrites: &Rewrites,
    config: &Settled,
) -> Vec<SameCommit> {
    let level = match config.config().same_commit_code {
        Some(Severity::Ignore) => return Vec::new(),
        Some(Severity::Warn) => Level::Warning,
        _ => Level::Error,
    };
    let squashes = rewrites.squashes();
    let records = change_records(root, index);
    let mut found = Vec::new();
    for commit in commits {
        if commit.parents.len() == 2 || squashes.contains_key(commit.hash.as_str()) {
            continue;
        }
        for staged in &commit.paths {
            let Some((slug, touches)) = records.get(staged) else {
                continue;
            };
            for path in &commit.paths {
                if touches.iter().any(|touch| path_matches(touch, path)) {
                    found.push(SameCommit {
                        commit: commit.hash.clone(),
                        change: (*slug).to_owned(),
                        record: staged.clone(),
                        path: path.clone(),
                        level,
                    });
                }
            }
        }
    }
    found
}

/// Every staged change record of `staged` together with each other
/// staged path its change touches, at the configured level (none under
/// `ignore`). `staged` is the index's staged paths, read for commit
/// hygiene only; the commit field of each row is empty, since the
/// commit does not exist yet.
pub fn same_commit_staged(
    staged: &[String],
    root: &Path,
    index: &Index,
    config: &Settled,
) -> Vec<SameCommit> {
    let level = match config.config().same_commit_code {
        Some(Severity::Ignore) => return Vec::new(),
        Some(Severity::Warn) => Level::Warning,
        _ => Level::Error,
    };
    let records = change_records(root, index);
    let mut found = Vec::new();
    for record in staged {
        let Some((slug, touches)) = records.get(record) else {
            continue;
        };
        for path in staged {
            if touches.iter().any(|touch| path_matches(touch, path)) {
                found.push(SameCommit {
                    commit: String::new(),
                    change: (*slug).to_owned(),
                    record: record.clone(),
                    path: path.clone(),
                    level,
                });
            }
        }
    }
    found
}

/// Every change record of `index`, by its path from `root`, with its
/// slug and touches.
fn change_records<'a>(root: &Path, index: &'a Index) -> BTreeMap<String, (&'a str, &'a [String])> {
    index
        .family(Family::Changes)
        .flat_map(|entry| {
            let record = shown(root, entry.path());
            entry.values().iter().filter_map(move |value| match value {
                ItemKind::Change(change) => Some((
                    record.clone(),
                    (change.slug.as_str(), change.touches.as_slice()),
                )),
                _ => None,
            })
        })
        .collect()
}

/// Every unit a referenced in-scope commit changes that no change
/// referencing it touches, one message per commit and unit, in report
/// order. `units_of` maps a path, path pattern, or unit path to the
/// units it names.
pub fn touches_warnings(
    report: &Report,
    commits: &[Commit],
    index: &Index,
    units_of: &dyn Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let touches: BTreeMap<&str, &[String]> = index
        .family(Family::Changes)
        .flat_map(|entry| entry.values().iter())
        .filter_map(|value| match value {
            ItemKind::Change(change) => Some((change.slug.as_str(), change.touches.as_slice())),
            _ => None,
        })
        .collect();
    let by_hash: BTreeMap<&str, &Commit> = commits.iter().map(|c| (c.hash.as_str(), c)).collect();
    let mut warnings = Vec::new();
    for row in &report.in_scope {
        let Verdict::Referenced { by, .. } = &row.verdict else {
            continue;
        };
        let Some(commit) = by_hash.get(row.commit.as_str()) else {
            continue;
        };
        let declared: BTreeSet<String> = by
            .iter()
            .filter_map(|slug| touches.get(slug.as_str()))
            .flat_map(|touched| touched.iter())
            .flat_map(|touch| units_of(touch))
            .collect();
        let changed: BTreeSet<String> = commit.paths.iter().flat_map(|p| units_of(p)).collect();
        for unit in changed.difference(&declared) {
            warnings.push(format!(
                "commit {} changes {unit}, but no change referencing it touches {unit}",
                commit.hash
            ));
        }
    }
    warnings
}

fn shown(root: &Path, path: &Path) -> String {
    let relative: PathBuf = path.strip_prefix(root).unwrap_or(path).to_path_buf();
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}
