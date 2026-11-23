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
/// policy names (a merge aside) checked against the rules the map
/// declares. The window starts after an explicit `--base`, else after
/// the declared floor, else after the merge base with the branch's
/// upstream or `origin/HEAD`. `None` when the map declares no policy; a
/// skipped task when no start is known.
pub(crate) fn policy_task(
    root: &Path,
    declared: &run_model::Declarations,
    options: &Options,
) -> Option<(
    run_model::record::TaskRecord,
    Vec<run_model::record::Finding>,
)> {
    use run_model::status::{Cause, SkipReason, TaskStatus};
    let policy = run_model::commits::policy(declared)?;
    let started = std::time::Instant::now();
    let mut record = run_model::record::TaskRecord {
        id: "commits".to_owned(),
        action: "commits".to_owned(),
        form: "check".to_owned(),
        status: TaskStatus::Clean,
        cause: None,
        detail: None,
        exit: None,
        members: Vec::new(),
        widened: false,
        blocked: Vec::new(),
        findings: 0,
        tests: run_model::record::TestCounts::default(),
        changed: Vec::new(),
        seconds: 0.0,
        argv: Vec::new(),
        provenance: run_model::record::Provenance::default(),
        output: None,
        failed: false,
        partial: false,
        work: Vec::new(),
        env: None,
        suite: None,
        cases: Vec::new(),
        case_counts: Default::default(),
        started: 0,
        case_errors: Vec::new(),
        said: Default::default(),
    };
    let mut findings = Vec::new();
    // The commit the window starts after, and how its start was named.
    let mut from_floor = false;
    let start = if let Some(base) = &options.base {
        Some(base.clone())
    } else if let Some(declared) = &policy.floor {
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
        let message = run_model::commits::cleaned(&message);
        for problem in run_model::commits::check(&policy, short, &message) {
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

/// What the commit policy says of the message in `file`, as diagnostics
/// on standard error; whether it holds.
pub(crate) fn check_message_file(declared: &run_model::Declarations, file: &Path) -> bool {
    let Some(policy) = run_model::commits::policy(declared) else {
        return true;
    };
    let Ok(raw) = std::fs::read_to_string(file) else {
        return true;
    };
    let message = run_model::commits::cleaned(&raw);
    let problems = run_model::commits::check(&policy, "commit message", &message);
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
    problems.is_empty()
}
