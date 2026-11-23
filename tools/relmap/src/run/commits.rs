//! The commits an action on commits checks: the base its range starts
//! from, the commits of each range, and each commit's message written to
//! a file. Git is read by sub-process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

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
pub(super) fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = crate::git::command(root)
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
pub(super) fn base(root: &Path, options: &Options) -> Option<String> {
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

/// What the declared floor resolves to: the commit the range starts
/// after, or why it cannot.
enum Floor {
    /// The sha of a commit HEAD descends from.
    At(String),
    /// It names no commit of this repository.
    Missing,
    /// It names a commit HEAD does not descend from.
    Aside,
}

/// Resolves the floor as git reads it, against HEAD. The peel to a
/// commit makes a hash that names no object fail, and a tag resolve to
/// what it points at.
fn floor(root: &Path, floor: &str) -> Floor {
    let Some(resolved) = git(
        root,
        &["rev-parse", "--verify", &format!("{floor}^{{commit}}")],
    ) else {
        return Floor::Missing;
    };
    match git(root, &["merge-base", &resolved, "HEAD"]) {
        Some(base) if base == resolved => Floor::At(resolved),
        _ => Floor::Aside,
    }
}

/// The `commits` task of `relmap check`: each commit of the window the
/// policy names (a merge aside) checked against the rules the committed
/// map declares, and its author and committer against the committed
/// lists. The window starts after an explicit `--base`, else after the
/// declared floor, else after the merge base with the branch's upstream
/// or `origin/HEAD`. `None` when the map declares neither rules nor
/// lists; a skipped task when no start is known.
pub(crate) fn policy_task(
    root: &Path,
    declared: &run_model::Declarations,
    options: &Options,
) -> Option<(
    run_model::record::TaskRecord,
    Vec<run_model::record::Finding>,
)> {
    use run_model::commits::{Reach, Role};
    use run_model::status::{Cause, SkipReason, TaskStatus};
    let policy = run_model::commits::policy(declared, Reach::History);
    let authors = run_model::commits::identities(declared, Role::Author, Reach::History);
    let committers = run_model::commits::identities(declared, Role::Committer, Reach::History);
    if policy.is_none() && authors.is_empty() && committers.is_empty() {
        return None;
    }
    let started = std::time::Instant::now();
    let mut record = super::scan::record_named("commits");
    let mut findings = Vec::new();
    // The commit the window starts after, and how its start was named.
    let mut from_floor = false;
    let start = if let Some(base) = &options.base {
        Some(base.clone())
    } else if let Some(declared) = policy.as_ref().and_then(|policy| policy.floor.as_ref()) {
        from_floor = true;
        match floor(root, declared) {
            Floor::At(sha) => Some(sha),
            broken => {
                let mut finding = run_model::record::Finding::new("commits", None);
                finding.rule = Some(diagnostics::COMMIT_FLOOR.code().to_owned());
                finding.severity = run_model::model::Severity::Error;
                finding.message = format!(
                    "the floor {declared} {}",
                    match broken {
                        Floor::Missing => "names no commit of this repository",
                        _ => "names a commit HEAD does not descend from",
                    }
                );
                findings.push(finding);
                base(root, options)
            }
        }
    } else {
        base(root, options)
    };
    let Some(start) = start else {
        if findings.is_empty() {
            record.status = TaskStatus::Skipped;
            record.cause = Some(Cause::Skip(SkipReason::NoBase));
            record.detail = Some(
                "no --base was given and the branch has no upstream or origin/HEAD to start from"
                    .to_owned(),
            );
            return Some((record, Vec::new()));
        }
        record.detail =
            Some("the floor broke and nothing else names where the window starts".to_owned());
        record.findings = findings.len() as u64;
        record.status = TaskStatus::Findings;
        record.failed = true;
        record.seconds = started.elapsed().as_secs_f64();
        return Some((record, findings));
    };
    let range = format!("{start}..HEAD");
    let listed = git(root, &["rev-list", "--reverse", "--no-merges", &range]).unwrap_or_default();
    let mut checked = 0;
    for sha in listed.lines().filter(|line| !line.is_empty()) {
        let Some(message) = git(root, &["log", "-1", "--format=%B", sha]) else {
            continue;
        };
        checked += 1;
        let short = &sha[..sha.len().min(12)];
        let mut problems = Vec::new();
        if let Some(policy) = &policy {
            let message = run_model::commits::cleaned(&message);
            problems.extend(run_model::commits::check(policy, short, &message));
        }
        for (role, list, format) in [
            (Role::Author, &authors, "--format=%an <%ae>"),
            (Role::Committer, &committers, "--format=%cn <%ce>"),
        ] {
            if list.is_empty() {
                continue;
            }
            let ident = git(root, &["log", "-1", format, sha]).unwrap_or_default();
            problems.extend(
                run_model::commits::identity_problems(list, role, &format!("{short} was"), &ident)
                    .into_iter()
                    .map(|(_, problem)| problem),
            );
        }
        for problem in problems {
            let mut finding = run_model::record::Finding::new("commits", None);
            finding.rule = Some(problem.code.code().to_owned());
            finding.severity = run_model::model::Severity::Error;
            finding.message = problem.message;
            findings.push(finding);
        }
    }
    record.detail = Some(format!(
        "{checked} commit(s) since {}{}",
        &start[..start.len().min(12)],
        if from_floor { " (the floor)" } else { "" }
    ));
    record.findings = findings.len() as u64;
    if !findings.is_empty() {
        record.status = TaskStatus::Findings;
        record.failed = true;
    }
    record.seconds = started.elapsed().as_secs_f64();
    Some((record, findings))
}

/// What the policy in effect for the commit being made says of the
/// message in `bytes`, and what the map's scan patterns find in it;
/// `None` when the map declares neither a policy nor a scan.
pub(crate) fn message_problems(
    declared: &run_model::Declarations,
    bytes: &[u8],
) -> Option<Vec<run_model::commits::Problem>> {
    let policy = run_model::commits::policy(declared, run_model::commits::Reach::Commit);
    let scan = run_model::scan::policy(declared);
    if policy.is_none() && scan.is_none() {
        return None;
    }
    let label = "commit message";
    let (text, mut problems) = run_model::commits::text(label, bytes);
    let Some(text) = text else {
        return Some(problems);
    };
    let message = run_model::commits::cleaned(&text);
    if let Some(policy) = &policy {
        problems.extend(run_model::commits::check(policy, label, &message));
    }
    if let Some(scan) = &scan {
        problems.extend(super::scan::message(scan, &message));
    }
    Some(problems)
}

/// The identity git would make the next commit as, for `role`:
/// `git var GIT_AUTHOR_IDENT` or `GIT_COMMITTER_IDENT`, which the
/// `GIT_AUTHOR_*` and `GIT_COMMITTER_*` variables steer; empty when git
/// can tell none.
pub(crate) fn pending_ident(root: &Path, role: run_model::commits::Role) -> String {
    let var = match role {
        run_model::commits::Role::Author => "GIT_AUTHOR_IDENT",
        run_model::commits::Role::Committer => "GIT_COMMITTER_IDENT",
    };
    git(root, &["var", var]).unwrap_or_default()
}

/// What the identity lists in effect for the commit being made say of
/// `ident` as its `role`, each with whether this machine's list said it.
pub(crate) fn identity_problems(
    declared: &run_model::Declarations,
    role: run_model::commits::Role,
    ident: &str,
) -> Vec<(bool, run_model::commits::Problem)> {
    let list = run_model::commits::identities(declared, role, run_model::commits::Reach::Commit);
    run_model::commits::identity_problems(&list, role, "the commit would be", ident)
}

/// What the commit policy and the scan say of the message in `file`,
/// as diagnostics on standard error; whether it holds, and whether the
/// map declares a policy or a scan at all.
pub(crate) fn check_message_file(declared: &run_model::Declarations, file: &Path) -> (bool, bool) {
    let Ok(bytes) = std::fs::read(file) else {
        return (true, false);
    };
    let Some(problems) = message_problems(declared, &bytes) else {
        return (true, false);
    };
    for problem in &problems {
        eprintln!(
            "{}",
            diagnostics::render(
                problem.code.level(),
                problem.code,
                &problem.message,
                &file.display().to_string(),
                None
            )
        );
    }
    (problems.is_empty(), true)
}
