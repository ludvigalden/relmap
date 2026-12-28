//! `relmap deploy apply`: probe and judge one environment again, apply
//! what it judges `deploy` and check it live, holding to the version the
//! plan was approved for at the branch's commit.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use release_model::deploy::{self as judge, Candidate, Direction, Judged, Live, LiveState, State};
use run_model::model::DeployForm;
use serde_json::{Value, json};
use sha2::Digest as _;

use super::form::{self, Facts};
use super::{
    ApplyArgs, Deployment, PLAN_SCHEMA, PROBE_SCHEMA, RESULT_SCHEMA, live_json, live_of, now_of,
    read_documents, report, schema_is,
};
use crate::Exit;
use crate::session::Session;

/// What became of one deployment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Done {
    Deployed,
    Live,
    /// The target build is handed over and waits outside the pipeline:
    /// by this apply, or by an earlier one.
    Pending,
    Waiting,
    Refused,
    Failed,
    Unverified,
}

impl Done {
    fn as_str(self) -> &'static str {
        match self {
            Done::Deployed => "deployed",
            Done::Live => "live",
            Done::Pending => "pending",
            Done::Waiting => "waiting",
            Done::Refused => "refused",
            Done::Failed => "failed",
            Done::Unverified => "unverified",
        }
    }
}

// The reasons an outcome carries beside the judgement's own.
const FILE_DIGEST_DIFFERS: &str = "file-digest-differs";
const ENVIRONMENT_REFUSED: &str = "environment-refused";
const LIVE_CHANGED: &str = "live-changed";
const TARGET_CHANGED: &str = "target-changed";
const PREPARED_MISMATCH: &str = "prepared-mismatch";
const PLAN_FAILED: &str = "plan-failed";
const APPLY_FAILED: &str = "apply-failed";
const PROBE_FAILED: &str = "probe-failed";
const NOT_LIVE_AFTER_APPLY: &str = "not-live-after-apply";

/// One deployment's outcome.
struct Outcome {
    id: String,
    outcome: Done,
    direction: Option<Direction>,
    version: Option<String>,
    build: Option<String>,
    previous: Option<Live>,
    live: Option<Live>,
    reason: Option<&'static str>,
    code: Option<&'static str>,
    tasks: Vec<Value>,
}

impl Outcome {
    fn refused(&mut self, reason: &'static str, code: &'static str) {
        self.outcome = Done::Refused;
        self.reason = Some(reason);
        self.code = Some(code);
    }
}

/// The plan document `--plan` names; `Err` exits 2.
fn read_plan(path: &Path) -> Result<Value, Exit> {
    let bytes = std::fs::read(path).map_err(|error| {
        eprintln!("relmap: --plan {} cannot be read: {error}", path.display());
        Exit::Usage
    })?;
    let plan: Value = serde_json::from_slice(&bytes).map_err(|_| {
        eprintln!("relmap: --plan {} is no JSON document", path.display());
        Exit::Usage
    })?;
    if !schema_is(&plan, PLAN_SCHEMA) {
        eprintln!(
            "relmap: --plan {} is no {PLAN_SCHEMA} document",
            path.display()
        );
        return Err(Exit::Usage);
    }
    Ok(plan)
}

/// The commit `branch` names on `remote`, read as tags are, never
/// fetched; `None` when the remote has no such branch.
fn remote_branch(root: &Path, remote: &str, branch: &str) -> Result<Option<String>, String> {
    let reference = format!("refs/heads/{branch}");
    // Through the one git command relmap runs: never waiting on a
    // credential prompt, its messages in one locale.
    let output = crate::git::command(root)
        .args(["ls-remote", "--", remote, &reference])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(_, name)| *name == reference)
        .map(|(commit, _)| commit.to_owned()))
}

/// A plan applies only at the commit its branch is at on the remote: a
/// later commit (a yank, a release) is a newer run's to plan. `Err` is
/// the exit.
fn current(world: &super::World<'_>, args: &ApplyArgs) -> Result<(), Exit> {
    if args.allow_behind {
        return Ok(());
    }
    match remote_branch(world.root, &world.remote, &world.branch) {
        Ok(Some(tip)) if tip == world.head => Ok(()),
        Ok(Some(tip)) => {
            report(
                &diagnostics::PLAN_SUPERSEDED,
                &format!(
                    "{} was made at {}, and {} on {} is at {tip}: a newer run plans again; nothing was applied (--allow-behind applies it anyway)",
                    args.plan.display(),
                    world.head,
                    world.branch,
                    world.remote
                ),
                &args.plan.to_string_lossy(),
            );
            Err(Exit::Findings)
        }
        Ok(None) => {
            eprintln!(
                "relmap: remote {} has no branch {}, so whether the plan is current cannot be told; nothing was applied (--allow-behind applies it anyway)",
                world.remote, world.branch
            );
            Err(Exit::Withheld)
        }
        Err(why) => {
            eprintln!(
                "relmap: cannot read branch {} of remote {}: {why}; nothing was applied",
                world.branch, world.remote
            );
            Err(Exit::Withheld)
        }
    }
}

pub(super) fn run(session: &Session<'_>, args: &ApplyArgs) -> Exit {
    let started = match now_of(args.now.as_deref()) {
        Ok(now) => now,
        Err(exit) => return exit,
    };
    let plan = match read_plan(&args.plan) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    let branch = plan["branch"].as_str().map(str::to_owned);
    let remote = plan["remote"].as_str().unwrap_or("origin").to_owned();
    // A break-glass plan rolls to its version; apply judges as it did.
    let to = plan["to"].as_str().map(str::to_owned);
    let mut world = match super::world(session, branch.as_deref(), &remote) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    world.keep_output = true;
    let exit = apply(&world, args, &plan, to.as_deref(), started);
    world.output_ended(exit);
    exit
}

/// Apply `plan`'s environment `--env` in `world`, judged with `to`.
fn apply(
    world: &super::World<'_>,
    args: &ApplyArgs,
    plan: &Value,
    to: Option<&str>,
    started: i64,
) -> Exit {
    let planned: BTreeMap<String, &Value> = plan["deployments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?.to_owned(), item)))
        .collect();
    if !plan["environments"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|env| env["name"].as_str() == Some(args.env.as_str()))
    {
        eprintln!(
            "relmap: --env {} names no environment of the plan {}",
            args.env,
            args.plan.display()
        );
        return Exit::Usage;
    }
    if let Err(exit) = world.check_with(&args.with) {
        return exit;
    }
    // The optional follow-ups the plan was made to run, and those asked
    // for here.
    let mut asked: Vec<String> = args.with.clone();
    for env in plan["environments"].as_array().into_iter().flatten() {
        if env["name"].as_str() != Some(args.env.as_str()) {
            continue;
        }
        for follow_up in env["follow_ups"].as_array().into_iter().flatten() {
            if follow_up["with"] == true
                && let Some(action) = follow_up["action"].as_str()
            {
                asked.push(action.to_owned());
            }
        }
    }
    if plan["head"].as_str() != Some(world.head.as_str()) {
        report(
            &diagnostics::DOCUMENT_ELSEWHERE,
            &format!(
                "{} was made at {}, not at HEAD {}",
                args.plan.display(),
                plan["head"].as_str().unwrap_or("no commit"),
                world.head
            ),
            &args.plan.to_string_lossy(),
        );
        return Exit::Findings;
    }
    if let Err(exit) = current(world, args) {
        return exit;
    }
    let deployments: Vec<&Deployment> = world
        .of_env(&args.env)
        .into_iter()
        .filter(|deployment| planned.contains_key(&deployment.id))
        .collect();
    let evidence = match evidence(world, &args.evidence, &args.env) {
        Ok(evidence) => evidence,
        Err(exit) => return exit,
    };
    // Files handed in are checked, before any form runs, against the tag
    // of the version the plan deploys.
    let mut paths: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut refused_files: BTreeMap<String, String> = BTreeMap::new();
    if let Some(dir) = &args.files {
        for deployment in &deployments {
            let Some(candidate) = planned_candidate(deployment, planned.get(&deployment.id)) else {
                continue;
            };
            match files_of(dir, deployment, candidate) {
                Ok(found) => {
                    paths.insert(deployment.id.clone(), found);
                }
                Err(name) => {
                    refused_files.insert(deployment.id.clone(), name);
                }
            }
        }
    }
    let mut outcomes: Vec<Outcome> = Vec::new();
    let mut failed = false;
    if !refused_files.is_empty() {
        for deployment in &deployments {
            let differs = refused_files.contains_key(&deployment.id);
            outcomes.push(Outcome {
                id: deployment.id.clone(),
                outcome: Done::Refused,
                direction: None,
                version: None,
                build: None,
                previous: None,
                live: None,
                reason: Some(if differs {
                    FILE_DIGEST_DIFFERS
                } else {
                    ENVIRONMENT_REFUSED
                }),
                code: differs.then_some("RELMAP-DEP004"),
                tasks: Vec::new(),
            });
        }
        return finish(world, args, started, outcomes, Vec::new(), false);
    }
    // Probe again: the plan's view of what is live is advice only. Each
    // probe is handed the version the plan deploys.
    let mut lives: Vec<Live> = Vec::new();
    let mut tasks: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for deployment in &deployments {
        let candidate = planned_candidate(deployment, planned.get(&deployment.id));
        match form::probe_one(world, deployment, candidate, form::PROBE) {
            Ok((live, (exit, seconds))) => {
                let log = world.log_of(deployment, form::PROBE);
                tasks
                    .entry(deployment.id.clone())
                    .or_default()
                    .push(task("probe", exit, seconds, log));
                lives.push(live);
            }
            Err(()) => return Exit::Withheld,
        }
    }
    let judged = match judged(
        world,
        &deployments,
        &mut lives,
        &Judging {
            to,
            now: started,
            evidence: &evidence,
        },
        &mut tasks,
    ) {
        Ok(judged) => judged,
        Err(exit) => return exit,
    };
    let items: Vec<judge::Item> = deployments
        .iter()
        .zip(&lives)
        .map(|(deployment, live)| deployment.item(Some(live.clone())))
        .collect();
    for (deployment, verdict) in deployments.iter().zip(&judged) {
        super::say(deployment, verdict, &items);
    }
    let mut finished: BTreeMap<String, Done> = BTreeMap::new();
    for ((deployment, verdict), live) in deployments.iter().zip(&judged).zip(&lives) {
        let candidate = verdict.target.map(|at| &deployment.candidates[at]);
        let mut outcome = Outcome {
            id: deployment.id.clone(),
            outcome: Done::Waiting,
            direction: verdict.direction,
            version: candidate.map(|candidate| candidate.version.clone()),
            build: candidate.map(|candidate| candidate.build.clone()),
            previous: None,
            live: Some(live.clone()),
            reason: verdict.reason,
            code: verdict.code,
            tasks: tasks.remove(&deployment.id).unwrap_or_default(),
        };
        match verdict.state {
            State::Live => {
                outcome.outcome = Done::Live;
                outcome.reason = None;
            }
            State::Waiting if verdict.reason == Some(judge::PROBE_PENDING) => {
                outcome.outcome = Done::Pending;
            }
            State::Waiting | State::Unprobed => {}
            State::Deploy if failed => {
                outcome.reason = Some(judge::AFTER);
            }
            State::Deploy
                if verdict.after.iter().any(|need| {
                    finished
                        .get(need)
                        .is_some_and(|done| *done != Done::Deployed)
                }) =>
            {
                outcome.reason = Some(judge::AFTER);
            }
            State::Deploy => {
                let applied = deploy(
                    world,
                    args,
                    &Applying {
                        deployment,
                        verdict,
                        live,
                        planned: planned.get(&deployment.id).copied(),
                        files: paths.get(&deployment.id),
                    },
                    &mut outcome,
                );
                if applied.is_err() {
                    failed = true;
                }
            }
            State::Blocked | State::Error => {
                outcome.outcome = Done::Refused;
            }
        }
        finished.insert(deployment.id.clone(), outcome.outcome);
        outcomes.push(outcome);
    }
    let follow_ups = follow_ups(world, &args.env, &asked, &outcomes, &mut failed);
    finish(world, args, started, outcomes, follow_ups, failed)
}

/// What became of one follow-up action of the environment.
struct FollowedUp {
    action: String,
    outcome: &'static str,
    reason: Option<&'static str>,
    exit: Option<i32>,
    seconds: u64,
}

/// Run the environment's follow-ups, in order, once every deployment is
/// deployed or live: an optional one when asked, any other when this
/// apply deployed something. One that fails stops the rest.
fn follow_ups(
    world: &super::World<'_>,
    env: &str,
    asked: &[String],
    outcomes: &[Outcome],
    failed: &mut bool,
) -> Vec<FollowedUp> {
    let complete = !*failed
        && outcomes
            .iter()
            .all(|outcome| matches!(outcome.outcome, Done::Deployed | Done::Live));
    let deployed = outcomes
        .iter()
        .any(|outcome| outcome.outcome == Done::Deployed);
    let mut stopped = false;
    let mut done = Vec::new();
    for follow_up in world.follow_ups.get(env).into_iter().flatten() {
        let skipped = |reason| FollowedUp {
            action: follow_up.action.clone(),
            outcome: "skipped",
            reason: Some(reason),
            exit: None,
            seconds: 0,
        };
        let wanted = if follow_up.optional {
            asked.iter().any(|name| follow_up.named(name))
        } else {
            deployed
        };
        if !wanted {
            done.push(skipped(if follow_up.optional {
                "not-asked"
            } else {
                "nothing-deployed"
            }));
            continue;
        }
        if !complete {
            done.push(skipped("environment-incomplete"));
            continue;
        }
        if stopped {
            done.push(skipped("follow-up-failed"));
            continue;
        }
        let ran = run_follow_up(world, &follow_up.action);
        if ran.outcome == "failed" {
            stopped = true;
            *failed = true;
        }
        done.push(ran);
    }
    done
}

/// Run one follow-up as `relmap run ACTION` does, its output on stderr
/// so the result document stays the only stdout.
fn run_follow_up(world: &super::World<'_>, action: &str) -> FollowedUp {
    let started = std::time::Instant::now();
    let status = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(["run", action])
            .current_dir(world.root)
            .stdin(std::process::Stdio::null())
            .stdout(std::io::stderr())
            .status()
    });
    let seconds = started.elapsed().as_secs();
    let exit = match &status {
        Ok(status) => status.code(),
        Err(error) => {
            eprintln!("relmap: follow-up {action} cannot be run: {error}");
            None
        }
    };
    if exit != Some(0) {
        eprintln!(
            "relmap: follow-up {action} exited {}",
            exit.map_or("by a signal or not at all".to_owned(), |code| code
                .to_string())
        );
    }
    FollowedUp {
        action: action.to_owned(),
        outcome: if exit == Some(0) { "ran" } else { "failed" },
        reason: None,
        exit,
        seconds,
    }
}

/// What a judgement of the environment is made with.
struct Judging<'a> {
    to: Option<&'a str>,
    now: i64,
    evidence: &'a BTreeMap<String, Live>,
}

/// Judge the environment on what the probes said, with the drift form
/// run for each `drift reconcile` deployment live at its target build:
/// what it finds drifted is applied again.
fn judged(
    world: &super::World<'_>,
    deployments: &[&Deployment],
    lives: &mut [Live],
    judging: &Judging<'_>,
    tasks: &mut BTreeMap<String, Vec<Value>>,
) -> Result<Vec<Judged>, Exit> {
    let judge_all = |lives: &[Live]| {
        let items: Vec<judge::Item> = deployments
            .iter()
            .zip(lives)
            .map(|(deployment, live)| deployment.item(Some(live.clone())))
            .collect();
        judge::judge(&items, judging.to, judging.now, judging.evidence)
            .map_err(|refused| super::undeployable(world, judging.to.unwrap_or_default(), &refused))
    };
    let first = judge_all(lives)?;
    let mut drifted = false;
    for ((deployment, verdict), live) in deployments.iter().zip(&first).zip(lives.iter_mut()) {
        let Some(candidate) = verdict.target.map(|at| &deployment.candidates[at]) else {
            continue;
        };
        if !deployment.reconcile || live.live_build() != Some(candidate.build.as_str()) {
            continue;
        }
        match form::drift(world, deployment, Some(candidate), live) {
            Ok(Some((found, (exit, seconds)))) => {
                live.drift = Some(found);
                drifted |= found;
                let log = world.log_of(deployment, DeployForm::Drift.as_str());
                tasks
                    .entry(deployment.id.clone())
                    .or_default()
                    .push(task("drift", exit, seconds, log));
            }
            Ok(None) => {}
            Err(()) => return Err(Exit::Withheld),
        }
    }
    if drifted { judge_all(lives) } else { Ok(first) }
}

/// The candidate the plan's item deploys: its version, at its build.
fn planned_candidate<'d>(
    deployment: &'d Deployment,
    planned: Option<&&Value>,
) -> Option<&'d Candidate> {
    let planned = planned?;
    let version = planned["version"].as_str()?;
    let build = planned["build"].as_str()?;
    deployment
        .candidates
        .iter()
        .find(|candidate| candidate.version == version && candidate.build == build)
}

/// Each of the candidate's files under `dir`, by name, checked against
/// the tag's sha256 as it is read; `Err` names the first that differs.
fn files_of(
    dir: &Path,
    deployment: &Deployment,
    candidate: &Candidate,
) -> Result<BTreeMap<String, String>, String> {
    let mut found = BTreeMap::new();
    let judge::Tagged::Published { sums, .. } = &candidate.tagged else {
        return Ok(found);
    };
    let Some(shipped) = deployment.shipped.get(&candidate.version) else {
        return Ok(found);
    };
    let mut differs = None;
    for (name, _) in &shipped.files {
        let path = dir.join(name);
        let Some(digest) = sha256_of(&path) else {
            continue;
        };
        let listed = sums.get(name).cloned().unwrap_or_default();
        if digest != listed {
            report(
                &diagnostics::FILE_DIGEST_DIFFERS,
                &format!(
                    "{}: file {name} has sha256 {digest}, but tag {} lists {}",
                    deployment.id,
                    candidate.tag,
                    if listed.is_empty() {
                        "none"
                    } else {
                        listed.as_str()
                    }
                ),
                &path.to_string_lossy(),
            );
            differs.get_or_insert_with(|| name.clone());
        }
        found.insert(name.clone(), absolute(&path).to_string_lossy().into_owned());
    }
    if let Some(name) = differs {
        return Err(name);
    }
    if found.is_empty() && !shipped.files.is_empty() {
        eprintln!(
            "note: {}: --files {} holds none of its files ({}); its forms fetch them from their sources",
            deployment.id,
            dir.display(),
            shipped
                .files
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(found)
}

/// The sha256 of a file, read through a buffer; `None` when it cannot
/// be read.
fn sha256_of(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// One deployment apply deploys: its verdict, what is live, its item of
/// the plan and its files under `--files`.
struct Applying<'a> {
    deployment: &'a Deployment,
    verdict: &'a Judged,
    live: &'a Live,
    planned: Option<&'a Value>,
    files: Option<&'a BTreeMap<String, String>>,
}

/// Deploy one deployment: the target, freshness and prepared-plan
/// checks, the plan form when no plan was prepared, the apply form, the
/// probe after. `Err` when a form failed, which stops the environment.
fn deploy(
    world: &super::World<'_>,
    args: &ApplyArgs,
    applying: &Applying<'_>,
    outcome: &mut Outcome,
) -> Result<(), ()> {
    let Applying {
        deployment,
        verdict,
        live,
        planned,
        files,
    } = *applying;
    let Some(candidate) = verdict.target.map(|at| &deployment.candidates[at]) else {
        outcome.outcome = Done::Refused;
        return Ok(());
    };
    outcome.previous = (live.state == LiveState::Live).then(|| live.clone());
    // What was approved is the plan's version: a release minted since,
    // or another judgement, is a newer plan's to deploy.
    let planned_build = planned.and_then(|item| item["build"].as_str());
    if planned_build != Some(candidate.build.as_str()) {
        report(
            &diagnostics::TARGET_CHANGED,
            &format!(
                "{}: the plan deploys {}, but {} is the target now; plan again",
                deployment.id,
                planned
                    .and_then(|item| item["version"].as_str())
                    .unwrap_or("nothing"),
                candidate.version
            ),
            &deployment.id,
        );
        outcome.refused(TARGET_CHANGED, "RELMAP-DEP013");
        return Ok(());
    }
    // Someone deployed, or handed a build over, between the plan and
    // now.
    let seen = planned.and_then(|item| live_of(&item["live"]));
    let seen_held = seen.as_ref().and_then(Live::held);
    if seen.is_some() && seen_held != live.held() {
        let said = |held: Option<(LiveState, &str)>| match held {
            Some((LiveState::Pending, build)) => format!("{build} pending"),
            Some((_, build)) => build.to_owned(),
            None => "nothing".to_owned(),
        };
        report(
            &diagnostics::LIVE_CHANGED,
            &format!(
                "{}: {} is live now, but the plan saw {}; plan again",
                deployment.id,
                said(live.held()),
                said(seen_held)
            ),
            &deployment.id,
        );
        outcome.refused(LIVE_CHANGED, "RELMAP-DEP006");
        return Ok(());
    }
    let has_plan = form::has_plan(world, deployment);
    let prepared = planned.and_then(|item| item["prepared"].as_str());
    // Kept until the apply form has run: the plan file lies in it.
    let mut scratch: Option<form::Private> = None;
    let plan_file = match (&args.prepared, prepared, has_plan) {
        (Some(dir), Some(path), true) => match prepared_plan(dir, path, deployment, candidate) {
            Ok(file) => Some(file),
            Err(problem) => {
                report(
                    &diagnostics::PREPARED_MISMATCH,
                    &format!("{}: the prepared plan {path} {problem}", deployment.id),
                    &deployment.id,
                );
                outcome.refused(PREPARED_MISMATCH, "RELMAP-DEP010");
                return Ok(());
            }
        },
        (_, _, true) => {
            let dir = match form::Private::new() {
                Ok(dir) => dir,
                Err(why) => {
                    eprintln!("relmap: {}: {why}", deployment.id);
                    outcome.outcome = Done::Failed;
                    outcome.reason = Some(PLAN_FAILED);
                    return Err(());
                }
            };
            let file = dir.path().join("plan");
            let facts = Facts {
                candidate: Some(candidate),
                previous: Some(live),
                direction: verdict.direction,
                plan: Some(file.clone()),
                files,
                kept_as: None,
            };
            let ran = form::run(world, deployment, DeployForm::Plan, &facts);
            scratch = Some(dir);
            let log = world.log_of(deployment, DeployForm::Plan.as_str());
            if !record(outcome, "plan", &ran, log) {
                outcome.outcome = Done::Failed;
                outcome.reason = Some(PLAN_FAILED);
                return Err(());
            }
            Some(file)
        }
        _ => None,
    };
    let facts = Facts {
        candidate: Some(candidate),
        previous: Some(live),
        direction: verdict.direction,
        plan: plan_file,
        files,
        kept_as: None,
    };
    let ran = form::run(world, deployment, DeployForm::Apply, &facts);
    let log = world.log_of(deployment, DeployForm::Apply.as_str());
    let ok = record(outcome, "apply", &ran, log);
    drop(scratch);
    if !ok {
        outcome.outcome = Done::Failed;
        outcome.reason = Some(APPLY_FAILED);
        return Err(());
    }
    let after = match form::probe_one(world, deployment, Some(candidate), form::PROBE_AFTER) {
        Ok((after, (exit, seconds))) => {
            let log = world.log_of(deployment, form::PROBE_AFTER);
            outcome.tasks.push(task("probe", exit, seconds, log));
            after
        }
        Err(()) => {
            let log = world.log_of(deployment, form::PROBE_AFTER);
            outcome.tasks.push(task("probe", None, 0, log));
            outcome.outcome = Done::Failed;
            outcome.reason = Some(PROBE_FAILED);
            return Err(());
        }
    };
    outcome.live = Some(after.clone());
    if after.live_build() == Some(candidate.build.as_str()) && after.drift != Some(true) {
        outcome.outcome = Done::Deployed;
        outcome.reason = None;
        outcome.code = None;
    } else if after.held() == Some((LiveState::Pending, candidate.build.as_str())) {
        // Handed over: the target waits outside the pipeline, as a
        // review or an approval keeps it, and is not live yet.
        outcome.outcome = Done::Pending;
        outcome.reason = Some(judge::PROBE_PENDING);
        outcome.code = None;
    } else {
        report(
            &diagnostics::NOT_LIVE_AFTER_APPLY,
            &format!(
                "{}: after apply the probe answers {}{}, not {} live",
                deployment.id,
                after.state.as_str(),
                after
                    .version
                    .as_ref()
                    .map(|version| format!(" {version}"))
                    .unwrap_or_default(),
                candidate.version
            ),
            &deployment.id,
        );
        outcome.outcome = Done::Unverified;
        outcome.reason = Some(NOT_LIVE_AFTER_APPLY);
        outcome.code = Some("RELMAP-DEP007");
    }
    Ok(())
}

/// The prepared plan file of a deployment under `dir`: the plan names
/// it `<id>/plan` and no other path, and its record says it was
/// prepared for the candidate's build. `Err` says what is wrong.
fn prepared_plan(
    dir: &Path,
    path: &str,
    deployment: &Deployment,
    candidate: &Candidate,
) -> Result<PathBuf, String> {
    let expected = format!("{}/plan", deployment.id);
    if path != expected {
        return Err(format!(
            "is not {expected}, the one place a plan is prepared"
        ));
    }
    let file = dir.join(&expected);
    let record = dir.join(&deployment.id).join("prepared.json");
    if !file.is_file() {
        return Err(format!("{} is missing", file.display()));
    }
    let recorded: Value = std::fs::read(&record)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| format!("has no record {}", record.display()))?;
    if recorded["build"].as_str() != Some(candidate.build.as_str()) {
        return Err(format!(
            "was prepared for {}, not for {}",
            recorded["build"].as_str().unwrap_or("no build"),
            candidate.build
        ));
    }
    Ok(absolute(&file))
}

/// One form's task in the result document, with where its output is kept.
fn task(form: &str, exit: Option<i32>, seconds: u64, log: Value) -> Value {
    json!({ "form": form, "exit": exit, "seconds": seconds, "log": log })
}

/// Add a form's task to the outcome, what it printed shown where it did
/// not exit 0; whether it did.
fn record(
    outcome: &mut Outcome,
    name: &str,
    ran: &Result<form::Ran, form::NotRun>,
    log: Value,
) -> bool {
    match ran {
        Ok(ran) => {
            outcome.tasks.push(task(name, ran.exit, ran.seconds, log));
            if ran.exit != Some(0) {
                form::echo(&ran.redactor.bytes(&ran.stdout));
                form::echo(&ran.stderr);
                eprintln!(
                    "relmap: {}: the {name} form exited {}",
                    outcome.id,
                    ran.exit
                        .map_or("by a signal".to_owned(), |code| code.to_string())
                );
            }
            ran.exit == Some(0)
        }
        Err(why) => {
            eprintln!("relmap: {}: the {name} form {why}", outcome.id);
            outcome.tasks.push(task(name, None, 0, log));
            false
        }
    }
}

fn absolute(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// What the other environments' probe and result documents of this run
/// say is live, by deployment; a result outranks a probe. An entry for
/// a deployment of another environment than its document's is skipped.
fn evidence(
    world: &super::World<'_>,
    dirs: &[PathBuf],
    env: &str,
) -> Result<BTreeMap<String, Live>, Exit> {
    let mut found = BTreeMap::new();
    for (prefix, schema) in [("live-", PROBE_SCHEMA), ("result-", RESULT_SCHEMA)] {
        for (path, document) in read_documents(dirs, prefix)? {
            let of = document["environment"].as_str().unwrap_or_default();
            if !schema_is(&document, schema) || of == env {
                continue;
            }
            if document["head"].as_str() != Some(world.head.as_str()) {
                report(
                    &diagnostics::DOCUMENT_ELSEWHERE,
                    &format!(
                        "{} was made at {}, not at HEAD {}",
                        path.display(),
                        document["head"].as_str().unwrap_or("no commit"),
                        world.head
                    ),
                    &path.to_string_lossy(),
                );
                return Err(Exit::Findings);
            }
            for entry in document["deployments"].as_array().into_iter().flatten() {
                let (Some(id), Some(live)) = (entry["id"].as_str(), live_of(&entry["live"])) else {
                    continue;
                };
                if world
                    .deployment(id)
                    .is_none_or(|deployment| deployment.env != of)
                {
                    eprintln!(
                        "note: {} holds {id}, which is no deployment of {of}; it is skipped",
                        path.display()
                    );
                    continue;
                }
                found.insert(id.to_owned(), live);
            }
        }
    }
    Ok(found)
}

/// Print the result and exit: 3 when a form failed, 1 when an item was
/// refused or is not live after apply, else 0.
fn finish(
    world: &super::World<'_>,
    args: &ApplyArgs,
    started: i64,
    outcomes: Vec<Outcome>,
    follow_ups: Vec<FollowedUp>,
    failed: bool,
) -> Exit {
    let finished = match args.now.as_deref() {
        Some(_) => started,
        None => now_of(None).unwrap_or(started),
    };
    let complete = outcomes
        .iter()
        .all(|outcome| matches!(outcome.outcome, Done::Deployed | Done::Live));
    let deployments: Vec<Value> = outcomes
        .iter()
        .map(|outcome| {
            json!({
                "id": outcome.id,
                "outcome": outcome.outcome.as_str(),
                "direction": if outcome.outcome == Done::Live {
                    None
                } else {
                    outcome.direction.map(Direction::as_str)
                },
                "version": outcome.version,
                "build": outcome.build,
                "previous": outcome.previous.as_ref().map(|live| json!({
                    "version": live.version,
                    "build": live.build,
                })),
                "live": outcome.live.as_ref().map(live_json),
                "reason": outcome.reason,
                "code": outcome.code,
                "tasks": outcome.tasks,
            })
        })
        .collect();
    let document = json!({
        "schema": RESULT_SCHEMA,
        "head": world.head,
        "environment": args.env,
        "started_at": judge::format_time(started),
        "finished_at": judge::format_time(finished),
        "complete": complete,
        "deployments": deployments,
        "follow_ups": follow_ups.iter().map(|follow_up| json!({
            "action": follow_up.action,
            "outcome": follow_up.outcome,
            "reason": follow_up.reason,
            "exit": follow_up.exit,
            "seconds": follow_up.seconds,
        })).collect::<Vec<_>>(),
    });
    if args.common.json {
        if let Err(exit) = super::print(document) {
            return exit;
        }
    } else {
        for outcome in &outcomes {
            outln!(
                "deployment {} {} version {}",
                outcome.id,
                outcome.outcome.as_str(),
                outcome.version.as_deref().unwrap_or("null")
            );
        }
        for follow_up in &follow_ups {
            match follow_up.reason {
                Some(reason) => outln!(
                    "follow-up {} {} reason {reason}",
                    follow_up.action,
                    follow_up.outcome
                ),
                None => outln!("follow-up {} {}", follow_up.action, follow_up.outcome),
            }
        }
        outln!(
            "deploy apply environment={} head={} deployments={} complete={complete}",
            args.env,
            world.head,
            outcomes.len()
        );
    }
    if failed {
        Exit::Withheld
    } else if outcomes.iter().any(|outcome| {
        matches!(
            outcome.outcome,
            Done::Refused | Done::Unverified | Done::Failed
        )
    }) {
        Exit::Findings
    } else {
        Exit::Clean
    }
}
