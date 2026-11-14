//! The commits an action on commits checks: the base its range starts
//! from, the commits of each range, and each commit's message written to
//! a file. Git is read by sub-process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use run_exec::Options;
use run_model::model::{Decls, On};
use run_model::plan::{PlanRequest, commit_range};

/// What was read for a run, and the directory the messages are in,
/// removed when this is dropped.
#[derive(Default)]
pub(crate) struct Gathered {
    base: Option<String>,
    commits: BTreeMap<String, Vec<String>>,
    files: BTreeMap<String, String>,
    dir: Option<PathBuf>,
}

impl Drop for Gathered {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Gathered {
    /// Hands what was read to a plan request.
    pub(crate) fn apply(&self, request: &mut PlanRequest) {
        request.base = self.base.clone();
        request.commits = self.commits.clone();
        request.commit_files = self.files.clone();
    }
}

/// The trimmed standard output of `git ARGS` in `root`, when it
/// succeeds.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The base of a run: `--base`, else the merge base of HEAD with the
/// upstream of the current branch, else with `origin/HEAD`.
fn base(root: &Path, options: &Options) -> Option<String> {
    if let Some(base) = &options.base {
        return Some(base.clone());
    }
    ["@{upstream}", "origin/HEAD"]
        .iter()
        .find_map(|other| git(root, &["merge-base", "HEAD", other]))
        .filter(|base| !base.is_empty())
}

/// Reads the commits of every range an action on commits in effect
/// names, oldest first, and writes each commit's message to a file.
/// Nothing is read when no such action is in effect.
pub(crate) fn gather(root: &Path, decls: &Decls, options: &Options) -> Gathered {
    let actions: Vec<_> = decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled && resolved.action.on == On::Commits)
        .map(|resolved| &resolved.action)
        .collect();
    if actions.is_empty() || options.hook {
        return Gathered::default();
    }
    let mut gathered = Gathered::default();
    gathered.base = base(root, options);
    let dir = std::env::temp_dir().join(format!("relmap-commits-{}", std::process::id()));
    for action in actions {
        let Some(range) = commit_range(action, gathered.base.as_deref()) else {
            continue;
        };
        if gathered.commits.contains_key(&range) {
            continue;
        }
        let listed = git(root, &["rev-list", "--reverse", &range]).unwrap_or_default();
        let shas: Vec<String> = listed.lines().map(str::to_owned).collect();
        for sha in &shas {
            if gathered.files.contains_key(sha) {
                continue;
            }
            let Some(message) = git(root, &["log", "-1", "--format=%B", sha]) else {
                continue;
            };
            if std::fs::create_dir_all(&dir).is_err() {
                continue;
            }
            gathered.dir = Some(dir.clone());
            let file = dir.join(format!("{sha}.msg"));
            if std::fs::write(&file, format!("{message}\n")).is_ok() {
                gathered
                    .files
                    .insert(sha.clone(), file.to_string_lossy().into_owned());
            }
        }
        gathered.commits.insert(range, shas);
    }
    gathered
}
