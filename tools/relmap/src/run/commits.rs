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

/// Whether `git ARGS` in `root` succeeds.
pub(crate) fn git_ok(root: &Path, args: &[&str]) -> bool {
    crate::git::command(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The base of a run: `--base`, else the merge base of HEAD with the
/// upstream of the current branch, else with the default branch on
/// `origin` ([`default_branch`]). Never all of history: where none of
/// them names a start, the error says why.
pub(super) fn base(root: &Path, options: &Options) -> Result<String, String> {
    if let Some(base) = &options.base {
        return Ok(base.clone());
    }
    if let Some(base) =
        git(root, &["merge-base", "HEAD", "@{upstream}"]).filter(|base| !base.is_empty())
    {
        return Ok(base);
    }
    let trunk = default_branch(root)?;
    git(root, &["merge-base", "HEAD", &trunk])
        .filter(|base| !base.is_empty())
        .ok_or_else(|| {
            format!(
                "no --base was given, the branch has no upstream, and HEAD shares no history with {trunk}; pass --base REF"
            )
        })
}

/// The remote-tracking ref of the repository's default branch: the one
/// branch the changelog's stable channels publish from, on `origin`.
fn default_branch(root: &Path) -> Result<String, String> {
    let pass = "pass --base REF";
    let Some(settled) = crate::vet::settle_quietly(root) else {
        return Err(format!(
            "no --base was given, the branch has no upstream, and the changelog configuration that names the default branch does not read (`relmap vet changelog`); {pass}"
        ));
    };
    let mut branches: Vec<&str> = settled
        .channel_names()
        .into_iter()
        .filter_map(|name| settled.channel(name))
        .filter(|channel| {
            channel.prerelease.is_none()
                && channel.maintenance != Some(true)
                && channel.ephemeral != Some(true)
        })
        .map(|channel| channel.branch.as_str())
        .collect();
    branches.sort_unstable();
    branches.dedup();
    let [branch] = branches.as_slice() else {
        return Err(format!(
            "no --base was given, the branch has no upstream, and the changelog's stable channels name {} branch(es) ({}), not the one default branch; {pass}",
            branches.len(),
            branches.join(", ")
        ));
    };
    if branch.contains(['*', '?', '[', '{']) {
        return Err(format!(
            "no --base was given, the branch has no upstream, and the changelog's stable channel names the pattern {branch}, not the default branch; {pass}"
        ));
    }
    let trunk = format!("origin/{branch}");
    if !git_ok(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/remotes/{trunk}^{{commit}}"),
        ],
    ) {
        return Err(format!(
            "no --base was given, the branch has no upstream, and {trunk}, the default branch the changelog's stable channel names, is not here; fetch it, or {pass}"
        ));
    }
    Ok(trunk)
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
    gathered.base = base(root, options).ok();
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

/// The bounds the committed identity lists name (`until`), each
/// resolved against HEAD to the commits it reaches, itself included.
#[derive(Default)]
pub(crate) struct Bounds {
    reach: BTreeMap<String, std::collections::HashSet<String>>,
}

impl Bounds {
    /// Reads every bound of `lists`, once each: a bound that is no full
    /// hash, names no commit of the repository, or names one HEAD does
    /// not descend from is a problem, one per identity it bounds, and
    /// then holds for no commit.
    pub(crate) fn read(
        root: &Path,
        lists: &[(run_model::commits::Role, &[run_model::commits::Identity])],
    ) -> (Self, Vec<run_model::commits::Problem>) {
        let mut bounds = Bounds::default();
        let mut broken: BTreeMap<String, &'static str> = BTreeMap::new();
        let mut problems = Vec::new();
        for (role, list) in lists {
            for identity in list.iter() {
                let Some(bound) = &identity.until else {
                    continue;
                };
                if !bounds.reach.contains_key(bound) && !broken.contains_key(bound) {
                    match reach(root, bound) {
                        Ok(reach) => {
                            bounds.reach.insert(bound.clone(), reach);
                        }
                        Err(reason) => {
                            broken.insert(bound.clone(), reason);
                        }
                    }
                }
                if let Some(reason) = broken.get(bound) {
                    problems.push(run_model::commits::Problem {
                        code: &diagnostics::COMMIT_BOUND,
                        message: format!(
                            "the bound {bound} of the {} {} {reason}",
                            match role {
                                run_model::commits::Role::Author => "author",
                                run_model::commits::Role::Committer => "committer",
                            },
                            identity.who()
                        ),
                    });
                }
            }
        }
        (bounds, problems)
    }

    /// Whether the commit `sha` is the bound or one the bound reaches;
    /// never for a bound that could not be read.
    pub(crate) fn within(&self, bound: &str, sha: &str) -> bool {
        self.reach
            .get(bound)
            .is_some_and(|reach| reach.contains(sha))
    }
}

/// The commits `bound` reaches, itself included, when it is a full hash
/// of a commit HEAD descends from; else why not.
fn reach(root: &Path, bound: &str) -> Result<std::collections::HashSet<String>, &'static str> {
    if !run_model::commits::full_hash(bound) {
        return Err("is no full commit hash");
    }
    let named = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{bound}^{{commit}}"),
        ],
    );
    if named.as_deref() != Some(bound) {
        return Err("names no commit of this repository");
    }
    if !git_ok(root, &["merge-base", "--is-ancestor", bound, "HEAD"]) {
        return Err("names a commit HEAD does not descend from");
    }
    match git(root, &["rev-list", bound]) {
        Some(listed) => Ok(listed.lines().map(str::to_owned).collect()),
        None => Err("names a commit whose history git cannot read"),
    }
}

/// What the committed lists say of the author and committer of
/// `commit`, `short` naming it, the bounds read in `bounds`; with
/// whether an identity bounded by `until` named one of them where an
/// unbounded one did not.
pub(crate) fn judged(
    authors: &[run_model::commits::Identity],
    committers: &[run_model::commits::Identity],
    bounds: &Bounds,
    commit: &Read,
    short: &str,
) -> (Vec<run_model::commits::Problem>, bool) {
    use run_model::commits::Role;
    let mut problems = Vec::new();
    let mut bounded = false;
    let within = |bound: &str| bounds.within(bound, &commit.sha);
    for (role, list, ident) in [
        (Role::Author, authors, &commit.author),
        (Role::Committer, committers, &commit.committer),
    ] {
        if list.is_empty() {
            continue;
        }
        let said = format!("{short} was");
        let found = run_model::commits::identity_problems(list, role, &said, ident, &within);
        if found.is_empty()
            && !run_model::commits::identity_problems(
                list,
                role,
                &said,
                ident,
                &run_model::commits::unbounded,
            )
            .is_empty()
        {
            bounded = true;
        }
        problems.extend(found.into_iter().map(|(_, problem)| problem));
    }
    (problems, bounded)
}

/// The `commits` task of `relmap check`: each commit of the window the
/// policy names checked against the rules the committed map declares (a
/// merge's message aside, as git writes it), and the author and
/// committer of each, merges included, against the committed lists. The
/// window starts after the base ([`base`]); under `--from-root` it is
/// every commit HEAD reaches. The declared floor bounds the messages
/// read in every window, an explicit `--base` included: a commit the
/// floor reaches is judged by identity alone. An identity bounded by
/// `until` names only the commits its bound reaches; a bound that does
/// not read is a finding. A window git cannot read withholds the
/// verdict. `None` when the map declares neither rules nor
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
    let declared_floor = policy.as_ref().and_then(|policy| policy.floor.as_ref());
    // The commit the window starts after: the base, never all of history
    // unless --from-root asks for it.
    let start = if options.from_root {
        None
    } else {
        match base(root, options) {
            Ok(base) => Some(base),
            Err(why) => {
                record.status = TaskStatus::Skipped;
                record.cause = Some(Cause::Skip(SkipReason::NoBase));
                record.detail = Some(why);
                return Some((record, Vec::new()));
            }
        }
    };
    // The floor, which bounds the messages read in every window: a
    // message is judged only if the floor does not reach its commit.
    let mut floor_at = None;
    if let Some(declared) = declared_floor {
        match floor(root, declared) {
            Floor::At(sha) => floor_at = Some(sha),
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
            }
        }
    }
    let range = match &start {
        Some(start) => format!("{start}..HEAD"),
        None => "HEAD".to_owned(),
    };
    // The commits whose messages are read: the window's after the floor.
    let messages: Option<std::collections::BTreeSet<String>> = match &floor_at {
        Some(floor) => match git(root, &["rev-list", &format!("{floor}..HEAD")]) {
            Some(listed) => Some(listed.lines().map(str::to_owned).collect()),
            None => return Some(unreadable(record, findings, &range, started)),
        },
        None => None,
    };
    let Some(read) = window(root, &range) else {
        return Some(unreadable(record, findings, &range, started));
    };
    let (bounds, broken) = Bounds::read(
        root,
        &[
            (Role::Author, authors.as_slice()),
            (Role::Committer, committers.as_slice()),
        ],
    );
    // The bounds' own problems first, then each commit's in order.
    let mut said = broken;
    let mut merges = 0;
    let mut bounded = 0;
    for commit in &read {
        let short = &commit.sha[..commit.sha.len().min(12)];
        let mut problems = Vec::new();
        if commit.merge {
            merges += 1;
        } else if let Some(policy) = &policy
            && messages
                .as_ref()
                .is_none_or(|messages| messages.contains(&commit.sha))
        {
            let Some(message) = git(root, &["log", "-1", "--format=%B", &commit.sha]) else {
                return Some(unreadable(record, findings, &range, started));
            };
            let message = run_model::commits::cleaned(&message);
            problems.extend(run_model::commits::check(policy, short, &message));
        }
        let (found, by_bound) = judged(&authors, &committers, &bounds, commit, short);
        problems.extend(found);
        if by_bound {
            bounded += 1;
        }
        said.extend(problems);
    }
    for problem in said {
        let mut finding = run_model::record::Finding::new("commits", None);
        finding.rule = Some(problem.code.code().to_owned());
        finding.severity = run_model::model::Severity::Error;
        finding.message = problem.message;
        findings.push(finding);
    }
    let mut merged = if merges > 0 {
        format!(", {merges} merge(s) judged by identity alone")
    } else {
        String::new()
    };
    if bounded > 0 {
        merged.push_str(&format!(
            ", {bounded} named by an identity bounded by until"
        ));
    }
    record.detail = Some(match (&start, &floor_at) {
        (Some(start), Some(floor)) => format!(
            "{} commit(s) since {}, messages since {} (the floor){merged}",
            read.len(),
            &start[..start.len().min(12)],
            &floor[..floor.len().min(12)]
        ),
        (Some(start), None) => format!(
            "{} commit(s) since {}{merged}",
            read.len(),
            &start[..start.len().min(12)]
        ),
        (None, Some(floor)) => format!(
            "{} commit(s) from the root, messages since {} (the floor){merged}",
            read.len(),
            &floor[..floor.len().min(12)]
        ),
        (None, None) => format!("{} commit(s) from the root{merged}", read.len()),
    });
    record.findings = findings.len() as u64;
    if !findings.is_empty() {
        record.status = TaskStatus::Findings;
        record.failed = true;
    }
    record.seconds = started.elapsed().as_secs_f64();
    Some((record, findings))
}

/// One commit of a window: its sha, whether it is a merge, and its
/// author and committer as `Name <email>`.
pub(crate) struct Read {
    pub(crate) sha: String,
    pub(crate) merge: bool,
    pub(crate) author: String,
    pub(crate) committer: String,
}

/// The commits git lists for `args` (a range, or revisions and
/// exclusions), oldest first, merges included; `None` when git cannot
/// list them.
fn window(root: &Path, range: &str) -> Option<Vec<Read>> {
    window_of(root, &[range])
}

/// As [`window`], for several revision arguments.
pub(crate) fn window_of(root: &Path, revisions: &[&str]) -> Option<Vec<Read>> {
    let mut args = vec![
        "log",
        "-z",
        "--reverse",
        "--format=%H%x00%P%x00%an%x00%ae%x00%cn%x00%ce",
    ];
    args.extend_from_slice(revisions);
    args.push("--");
    let output = crate::git::command(root)
        .args(&args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<&str> = text.split('\0').collect();
    let mut read = Vec::new();
    for chunk in fields.chunks(6) {
        let [sha, parents, an, ae, cn, ce] = chunk else {
            // The empty field after the last terminator.
            if chunk.iter().all(|field| field.trim().is_empty()) {
                break;
            }
            return None;
        };
        let sha = sha.trim_start_matches('\n');
        if sha.len() < 40 {
            return None;
        }
        read.push(Read {
            sha: sha.to_owned(),
            merge: parents.split_whitespace().count() > 1,
            author: format!("{an} <{ae}>"),
            committer: format!("{cn} <{ce}>"),
        });
    }
    Some(read)
}

/// The task withheld: the window git could not read.
fn unreadable(
    mut record: run_model::record::TaskRecord,
    findings: Vec<run_model::record::Finding>,
    range: &str,
    started: std::time::Instant,
) -> (
    run_model::record::TaskRecord,
    Vec<run_model::record::Finding>,
) {
    record.status = run_model::status::TaskStatus::Error;
    record.cause = Some(run_model::status::Cause::Incomplete);
    record.detail = Some(format!(
        "not checked: git cannot read the commits of {range}"
    ));
    record.findings = findings.len() as u64;
    record.seconds = started.elapsed().as_secs_f64();
    (record, findings)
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
/// No bounded identity names the commit being made.
pub(crate) fn identity_problems(
    declared: &run_model::Declarations,
    role: run_model::commits::Role,
    ident: &str,
) -> Vec<(bool, run_model::commits::Problem)> {
    let list = run_model::commits::identities(declared, role, run_model::commits::Reach::Commit);
    run_model::commits::identity_problems(
        &list,
        role,
        "the commit would be",
        ident,
        &run_model::commits::unbounded,
    )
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
