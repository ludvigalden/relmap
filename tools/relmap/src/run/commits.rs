//! The commits an action on commits checks: the base its range starts
//! from, the commits of each range, and each commit's message written to
//! a file. Git is read by sub-process.

use std::collections::{BTreeMap, BTreeSet};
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
    unread: BTreeSet<String>,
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
        request.commits_unread = self.unread.clone();
        request.commit_files = self.files.clone();
    }
}

/// The trimmed standard output of `git ARGS` in `root`, when it
/// succeeds.
pub(super) fn git(root: &Path, args: &[&str]) -> Option<String> {
    git_untrimmed(root, args).map(|text| text.trim().to_owned())
}

/// The standard output of `git ARGS` in `root` as it is, when it
/// succeeds: a file's name may start or end with a space.
fn git_untrimmed(root: &Path, args: &[&str]) -> Option<String> {
    let output = crate::git::command(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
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

/// Where a run's change starts: the commit after which it does, and what
/// is none of its own.
pub(super) struct Start {
    /// The commit the change starts after.
    pub(super) base: String,
    /// The default branch as its remote has it ([`trunk`]): a commit it
    /// reaches is no part of the change. None under an explicit `--base`.
    held: Option<String>,
    /// Why nothing says which commits the default branch has, where the
    /// upstream alone names the base.
    untold: Option<String>,
}

/// What a merge of the default branch, not pushed yet, brought into the
/// change: it lies after the base, and is no work of the branch.
pub(super) struct Merged {
    /// The commit of the default branch that was merged.
    pub(super) commit: String,
    /// The paths, from the root, that only the default branch changed.
    pub(super) paths: BTreeSet<String>,
    /// The paths the default branch changed and the work tree does not
    /// hold as it does, but for those the branch had removed by the
    /// base: where one is as it was at the base, the branch took that
    /// change back.
    pub(super) kept_out: BTreeSet<String>,
}

impl Start {
    /// What the default branch brought in since the base: a path it
    /// changed that the work tree still holds as it does and that the
    /// branch had not changed, neither before the base nor in a commit
    /// of its own since. None where nothing was merged or git cannot
    /// tell.
    pub(super) fn merged(&self, root: &Path) -> Option<Merged> {
        let held = self.held.as_deref()?;
        // Branches merged both ways have several merge bases, some of
        // them the branch's own commits: those on its first-parent line.
        let shared = git(root, &["merge-base", "--all", "HEAD", held])?;
        let since = format!("{}..HEAD", self.base);
        let line = git(root, &["rev-list", "--first-parent", &since])?;
        let own: BTreeSet<&str> = line.lines().collect();
        let known = |at: &str| git_ok(root, &["merge-base", "--is-ancestor", at, &self.base]);
        let commit = shared.lines().find(|at| !own.contains(at) && !known(at))?;
        let names = |args: &[&str]| -> Option<BTreeSet<String>> {
            let listed = git_untrimmed(root, args)?;
            let listed = listed.split('\0').map(|path| path.trim_start_matches('\n'));
            Some(
                listed
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
                    .collect(),
            )
        };
        const DIFF: [&str; 5] = ["diff", "--name-only", "--no-renames", "-z", "--relative"];
        let differs = |from: &[&str]| names(&[&DIFF[..], from, &["--"]].concat());
        let mut paths = differs(&[&self.base, commit])?;
        let fork = git(root, &["merge-base", &self.base, commit])?;
        let pushed = differs(&[&fork, &self.base])?;
        let ours = differs(&[commit])?;
        let theirs = differs(&[&fork, commit])?;
        let removed = differs(&["--diff-filter=D", &fork, &self.base])?;
        let kept_out = theirs
            .intersection(&ours)
            .filter(|path| !removed.contains(*path))
            .cloned()
            .collect();
        let touched = names(&[
            "log",
            "--no-merges",
            "--no-show-signature",
            "--format=",
            "--name-only",
            "--no-renames",
            "-z",
            "--relative",
            &since,
            "--not",
            held,
            "--",
        ])?;
        // A file the default branch renamed is the branch's under its new
        // name too, where the branch had changed it under the old one.
        let renames = [
            "diff",
            "--name-status",
            "-M",
            "--diff-filter=R",
            "-z",
            "--relative",
            &fork,
            commit,
            "--",
        ];
        let renames = git_untrimmed(root, &renames)?;
        let renames: Vec<&str> = renames.split('\0').collect();
        let renamed: BTreeMap<&str, &str> = renames
            .as_chunks::<3>()
            .0
            .iter()
            .map(|entry| (entry[2], entry[1]))
            .collect();
        paths.retain(|path| {
            let before = renamed.get(path.as_str()).copied().unwrap_or(path);
            !ours.contains(path)
                && [&pushed, &touched]
                    .iter()
                    .all(|own| !own.contains(path) && !own.contains(before))
        });
        Some(Merged {
            commit: commit.to_owned(),
            paths,
            kept_out,
        })
    }
}

/// The base of a run ([`start`]).
pub(super) fn base(root: &Path, options: &Options) -> Result<String, String> {
    start(root, options).map(|start| start.base)
}

/// Where a run's change starts: after `--base`; else after the merge base
/// of HEAD with the branch's upstream, or, without one, with the default
/// branch on `origin`. Never all of history: else the error says why.
pub(super) fn start(root: &Path, options: &Options) -> Result<Start, String> {
    if let Some(base) = &options.base {
        return Ok(Start {
            base: base.clone(),
            held: None,
            untold: None,
        });
    }
    let fork = |with: &str| git(root, &["merge-base", "HEAD", with]).filter(|at| !at.is_empty());
    let named = default_branch(root);
    let (base, held, untold) = if let Some(base) = fork("@{upstream}") {
        // The upstream alone starts a window too wide, never too narrow.
        match named.and_then(|branch| trunk(root, &branch)) {
            Ok(held) => (base, Some(held), None),
            Err(why) => (base, None, Some(why)),
        }
    } else {
        let start = named.and_then(|branch| {
            let origin = format!("refs/remotes/origin/{branch}");
            if !is_commit(root, &origin) {
                return Err(absent(&branch));
            }
            let base = fork(&origin).ok_or_else(|| {
                format!("HEAD shares no history with origin/{branch}; pass --base REF")
            })?;
            Ok((base, trunk(root, &branch)?))
        });
        match start {
            Ok((base, held)) => (base, Some(held), None),
            Err(why) => {
                return Err(format!(
                    "no --base was given, the branch has no upstream, and {why}"
                ));
            }
        }
    };
    // Between a rebase and its push the upstream is the branch as it was:
    // what lies before the fork from the default branch is that branch's.
    let base = held
        .as_deref()
        .and_then(fork)
        .filter(|at| git_ok(root, &["merge-base", "--is-ancestor", &base, at]))
        .unwrap_or(base);
    Ok(Start { base, held, untold })
}

/// A remote-tracking ref as git shortens it.
fn shown(name: &str) -> &str {
    name.strip_prefix("refs/remotes/").unwrap_or(name)
}

/// Whether `name` is a ref here that names a commit.
fn is_commit(root: &Path, name: &str) -> bool {
    let commit = format!("{name}^{{commit}}");
    git_ok(root, &["rev-parse", "--verify", "--quiet", &commit])
}

/// Why the default branch says nothing: its ref is not here.
fn absent(branch: &str) -> String {
    format!(
        "origin/{branch}, the default branch the changelog's stable channel names, is not here; fetch it, or pass --base REF"
    )
}

/// The default branch as the repository's own remote has it: the one
/// whose default branch HEAD's branch tracks, else `upstream` (`origin`
/// is then a fork, with commits the repository may never have taken),
/// else `origin`.
fn trunk(root: &Path, branch: &str) -> Result<String, String> {
    let known = ["upstream", "origin"].map(|remote| format!("refs/remotes/{remote}/{branch}"));
    let tracked = git(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]).filter(|name| {
        name.strip_prefix("refs/remotes/")
            .is_some_and(|name| name.ends_with(&format!("/{branch}")))
            && !known.contains(name)
            && git(root, &["config", "--get", &tracks(root)]).as_deref()
                == Some(&format!("refs/heads/{branch}"))
    });
    tracked
        .into_iter()
        .chain(known)
        .find(|name| is_commit(root, name))
        .ok_or_else(|| absent(branch))
}

/// The configuration key of the branch HEAD's branch tracks.
fn tracks(root: &Path) -> String {
    // Not `--short`, which a tag of the same name makes `heads/NAME`.
    let head = git(root, &["symbolic-ref", "--quiet", "HEAD"]).unwrap_or_default();
    let branch = head.strip_prefix("refs/heads/").unwrap_or(&head);
    format!("branch.{branch}.merge")
}

/// The name of the repository's default branch: the one branch the
/// changelog's stable channels publish from.
fn default_branch(root: &Path) -> Result<String, String> {
    let Some(settled) = crate::vet::settle_quietly(root) else {
        return Err(
            "the changelog configuration that names the default branch does not read (`relmap vet changelog`); pass --base REF"
                .to_owned(),
        );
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
            "the changelog's stable channels name {} branch(es) ({}), not the one default branch; pass --base REF",
            branches.len(),
            branches.join(", ")
        ));
    };
    if branch.contains(['*', '?', '[', '{']) {
        return Err(format!(
            "the changelog's stable channel names the pattern {branch}, not the default branch; pass --base REF"
        ));
    }
    Ok((*branch).to_owned())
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
    let (base, held) = match start(root, options) {
        Ok(start) => (Some(start.base), start.held),
        Err(_) => (None, None),
    };
    gathered.base = base;
    let dir = std::env::temp_dir().join(format!("relmap-commits-{}", std::process::id()));
    for action in actions {
        let Some(range) = commit_range(action, gathered.base.as_deref()) else {
            continue;
        };
        if gathered.commits.contains_key(&range) {
            continue;
        }
        // A range that starts at the run's base leaves out what the
        // default branch has; one the action writes out is its own.
        let from_base = action
            .select
            .range
            .as_deref()
            .is_none_or(|range| range.contains("{base}"));
        let mut args = vec!["rev-list", "--reverse", range.as_str()];
        if from_base && let Some(held) = &held {
            args.extend(["--not", held.as_str()]);
        }
        let Some(listed) = git(root, &args) else {
            gathered.unread.insert(range);
            continue;
        };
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
/// window starts after the base ([`start`]) and leaves out what the
/// default branch's remote already has, unless `--base` says where it
/// starts; under `--from-root` it is every commit HEAD reaches. The declared floor bounds the messages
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
    let (start, held, untold) = if options.from_root {
        (None, None, None)
    } else {
        match start(root, options) {
            Ok(start) => (Some(start.base), start.held, start.untold),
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
    let messages: Option<BTreeSet<String>> = match &floor_at {
        Some(floor) => match git(root, &["rev-list", &format!("{floor}..HEAD")]) {
            Some(listed) => Some(listed.lines().map(str::to_owned).collect()),
            None => return Some(unreadable(record, findings, &range, started)),
        },
        None => None,
    };
    let mut revisions = vec![range.as_str()];
    if let Some(held) = &held {
        revisions.extend(["--not", held.as_str()]);
    }
    let Some(read) = window_of(root, &revisions) else {
        return Some(unreadable(record, findings, &range, started));
    };
    // What the default branch brought into the window, by a merge of it.
    let mut left_out = String::new();
    if let Some(held) = &held {
        let Some(all) = git(root, &["rev-list", "--count", &range])
            .and_then(|count| count.parse::<usize>().ok())
        else {
            return Some(unreadable(record, findings, &range, started));
        };
        let count = all.saturating_sub(read.len());
        if count > 0 {
            left_out = format!(", {count} already on {} left out", shown(held));
        }
    }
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
    let mut merged = left_out;
    if merges > 0 {
        merged.push_str(&format!(", {merges} merge(s) judged by identity alone"));
    }
    if bounded > 0 {
        merged.push_str(&format!(
            ", {bounded} named by an identity bounded by until"
        ));
    }
    if let Some(why) = untold.filter(|_| !read.is_empty()) {
        merged.push_str(&format!(
            "; commits the default branch already has are not told apart: {why}"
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

/// The commits git lists for `revisions` (a range, or revisions and
/// exclusions), oldest first, merges included; `None` when git cannot
/// list them.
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
