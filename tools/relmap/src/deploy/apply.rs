//! `relmap deploy apply`: deploy what one environment of a plan may
//! deploy now. The plan is advice: apply probes again, judges again
//! with the other environments' documents of the run, and applies only
//! what it judges `deploy`, each checked live after.

use std::collections::BTreeMap;
use std::path::PathBuf;

use release_model::deploy::{self as judge, Judged, Live, LiveState, Tagged};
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

/// One deployment's outcome.
struct Outcome {
    id: String,
    outcome: &'static str,
    direction: Option<&'static str>,
    version: Option<String>,
    build: Option<String>,
    previous: Option<Live>,
    live: Option<Live>,
    reason: Option<String>,
    code: Option<&'static str>,
    tasks: Vec<Value>,
}

pub(super) fn run(session: &Session<'_>, args: &ApplyArgs) -> Exit {
    let started = match now_of(args.now.as_deref()) {
        Ok(now) => now,
        Err(exit) => return exit,
    };
    let plan: Value = match std::fs::read(&args.plan)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        Some(plan) => plan,
        None => {
            eprintln!("relmap: --plan {} is no JSON document", args.plan.display());
            return Exit::Usage;
        }
    };
    if !schema_is(&plan, PLAN_SCHEMA) {
        eprintln!(
            "relmap: --plan {} is no {PLAN_SCHEMA} document",
            args.plan.display()
        );
        return Exit::Usage;
    }
    let branch = plan["branch"].as_str().map(str::to_owned);
    let remote = plan["remote"].as_str().unwrap_or("origin").to_owned();
    let world = match super::world(session, branch.as_deref(), &remote) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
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
    let deployments: Vec<&Deployment> = world
        .of_env(&args.env)
        .into_iter()
        .filter(|deployment| planned.contains_key(&deployment.id))
        .collect();
    let evidence = match evidence(&args.evidence, &args.env, &world.head) {
        Ok(evidence) => evidence,
        Err(exit) => return exit,
    };
    // What each deployment would deploy, before anything is probed.
    let blind: Vec<judge::Item> = deployments
        .iter()
        .map(|deployment| deployment.item(None))
        .collect();
    let Ok(targets) = judge::judge(&blind, None, started, &evidence) else {
        return Exit::Withheld;
    };
    // Files handed in are checked against the tag before any form runs.
    let mut paths: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut refused_files: BTreeMap<String, String> = BTreeMap::new();
    if let Some(dir) = &args.files {
        for (deployment, verdict) in deployments.iter().zip(&targets) {
            let Some(candidate) = verdict.target.map(|at| &deployment.candidates[at]) else {
                continue;
            };
            let Tagged::Published { sums, .. } = &candidate.tagged else {
                continue;
            };
            let Some(shipped) = deployment.shipped.get(&candidate.version) else {
                continue;
            };
            let mut found = BTreeMap::new();
            for (name, _) in &shipped.files {
                let path = dir.join(name);
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let digest: String = sha2::Sha256::digest(&bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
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
                    refused_files.insert(deployment.id.clone(), name.clone());
                }
                found.insert(name.clone(), absolute(&path));
            }
            paths.insert(deployment.id.clone(), found);
        }
    }
    let mut outcomes: Vec<Outcome> = Vec::new();
    let mut failed = false;
    if !refused_files.is_empty() {
        for deployment in &deployments {
            let code = refused_files
                .contains_key(&deployment.id)
                .then_some("RELMAP-DEP004");
            outcomes.push(Outcome {
                id: deployment.id.clone(),
                outcome: "refused",
                direction: None,
                version: None,
                build: None,
                previous: None,
                live: None,
                reason: Some(if code.is_some() {
                    "file-digest-differs".to_owned()
                } else {
                    "environment-refused".to_owned()
                }),
                code,
                tasks: Vec::new(),
            });
        }
        return finish(&world, args, started, outcomes, false);
    }
    // Probe again: the plan's view of what is live is advice only.
    let mut lives: Vec<Live> = Vec::new();
    let mut tasks: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (deployment, verdict) in deployments.iter().zip(&targets) {
        let candidate = verdict.target.map(|at| &deployment.candidates[at]);
        match form::probe_one(session, &world, deployment, candidate) {
            Ok((live, (exit, seconds))) => {
                tasks
                    .entry(deployment.id.clone())
                    .or_default()
                    .push(json!({ "form": "probe", "exit": exit, "seconds": seconds }));
                lives.push(live);
            }
            Err(()) => return Exit::Withheld,
        }
    }
    let items: Vec<judge::Item> = deployments
        .iter()
        .zip(&lives)
        .map(|(deployment, live)| deployment.item(Some(live.clone())))
        .collect();
    let judged = match judge::judge(&items, None, started, &evidence) {
        Ok(judged) => judged,
        Err(_) => return Exit::Withheld,
    };
    for (deployment, verdict) in deployments.iter().zip(&judged) {
        super::say(deployment, verdict, &items);
    }
    let mut finished: BTreeMap<String, &'static str> = BTreeMap::new();
    for ((deployment, verdict), live) in deployments.iter().zip(&judged).zip(&lives) {
        let candidate = verdict.target.map(|at| &deployment.candidates[at]);
        let mut outcome = Outcome {
            id: deployment.id.clone(),
            outcome: "waiting",
            direction: verdict.direction,
            version: candidate.map(|candidate| candidate.version.clone()),
            build: candidate.map(|candidate| candidate.build.clone()),
            previous: None,
            live: Some(live.clone()),
            reason: verdict.reason.map(str::to_owned),
            code: verdict.code,
            tasks: tasks.remove(&deployment.id).unwrap_or_default(),
        };
        match verdict.state {
            "live" => {
                outcome.outcome = "live";
                outcome.reason = None;
            }
            "waiting" | "unprobed" => {}
            "deploy" if failed => {
                outcome.reason = Some(judge::AFTER.to_owned());
            }
            "deploy"
                if verdict
                    .after
                    .iter()
                    .any(|need| finished.get(need).is_some_and(|done| *done != "deployed")) =>
            {
                outcome.reason = Some(judge::AFTER.to_owned());
            }
            "deploy" => {
                let applied = deploy(
                    session,
                    &world,
                    args,
                    deployment,
                    verdict,
                    live,
                    planned.get(&deployment.id).copied(),
                    paths.get(&deployment.id),
                    &mut outcome,
                );
                if applied.is_err() {
                    failed = true;
                }
            }
            _ => {
                outcome.outcome = "refused";
            }
        }
        finished.insert(deployment.id.clone(), outcome.outcome);
        outcomes.push(outcome);
    }
    finish(&world, args, started, outcomes, failed)
}

/// Deploy one deployment: the freshness and prepared-plan checks, the
/// plan form when no plan was prepared, the apply form, the probe after.
/// `Err` when a form failed, which stops the environment.
#[allow(clippy::too_many_arguments)]
fn deploy(
    session: &Session<'_>,
    world: &super::World<'_>,
    args: &ApplyArgs,
    deployment: &Deployment,
    verdict: &Judged,
    live: &Live,
    planned: Option<&Value>,
    files: Option<&BTreeMap<String, String>>,
    outcome: &mut Outcome,
) -> Result<(), ()> {
    let Some(candidate) = verdict.target.map(|at| &deployment.candidates[at]) else {
        outcome.outcome = "refused";
        return Ok(());
    };
    outcome.previous = (live.state == LiveState::Live).then(|| live.clone());
    // Someone deployed between the plan and now.
    let seen = planned.and_then(|item| live_of(&item["live"]));
    let seen_build = seen
        .as_ref()
        .and_then(|seen| seen.live_build().map(str::to_owned));
    if seen.is_some() && seen_build.as_deref() != live.live_build() {
        report(
            &diagnostics::LIVE_CHANGED,
            &format!(
                "{}: {} is live now, but the plan saw {}; plan again",
                deployment.id,
                live.live_build().unwrap_or("nothing"),
                seen_build.as_deref().unwrap_or("nothing")
            ),
            &deployment.id,
        );
        outcome.outcome = "refused";
        outcome.reason = Some("live-changed".to_owned());
        outcome.code = Some("RELMAP-DEP006");
        return Ok(());
    }
    let has_plan = form::has_plan(world, deployment);
    let prepared = planned.and_then(|item| item["prepared"].as_str());
    let mut scratch: Option<PathBuf> = None;
    let plan_file = match (&args.prepared, prepared, has_plan) {
        (Some(dir), Some(path), true) => {
            let file = dir.join(path);
            let record = dir.join(&deployment.id).join("prepared.json");
            let recorded: Option<Value> = std::fs::read(&record)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok());
            let problem = match (&recorded, file.is_file()) {
                (_, false) => Some(format!("{} is missing", file.display())),
                (None, true) => Some(format!("has no record {}", record.display())),
                (Some(recorded), true)
                    if recorded["build"].as_str() != Some(candidate.build.as_str()) =>
                {
                    Some(format!(
                        "was prepared for {}, not for {}",
                        recorded["build"].as_str().unwrap_or("no build"),
                        candidate.build
                    ))
                }
                _ => None,
            };
            if let Some(problem) = problem {
                report(
                    &diagnostics::PREPARED_MISMATCH,
                    &format!("{}: the prepared plan {path} {problem}", deployment.id),
                    &deployment.id,
                );
                outcome.outcome = "refused";
                outcome.reason = Some("prepared-mismatch".to_owned());
                outcome.code = Some("RELMAP-DEP010");
                return Ok(());
            }
            Some(absolute_path(&file))
        }
        (_, _, true) => {
            let dir = std::env::temp_dir().join(format!(
                "relmap-deploy-plan-{}-{}",
                std::process::id(),
                outcome.tasks.len() + deployment.id.len()
            ));
            if std::fs::create_dir_all(&dir).is_err() {
                outcome.outcome = "failed";
                return Err(());
            }
            let file = dir.join("plan");
            scratch = Some(dir);
            let facts = Facts {
                candidate: Some(candidate),
                previous: Some(live),
                direction: verdict.direction,
                plan: Some(file.clone()),
                files,
            };
            let ran = form::run(session, world, deployment, DeployForm::Plan, &facts);
            let ok = record(outcome, "plan", &ran);
            if !ok {
                outcome.outcome = "failed";
                outcome.reason = Some("plan-failed".to_owned());
                cleanup(scratch.as_ref());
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
    };
    let ran = form::run(session, world, deployment, DeployForm::Apply, &facts);
    let ok = record(outcome, "apply", &ran);
    cleanup(scratch.as_ref());
    if !ok {
        outcome.outcome = "failed";
        outcome.reason = Some("apply-failed".to_owned());
        return Err(());
    }
    let after = match form::probe_one(session, world, deployment, Some(candidate)) {
        Ok((after, (exit, seconds))) => {
            outcome
                .tasks
                .push(json!({ "form": "probe", "exit": exit, "seconds": seconds }));
            after
        }
        Err(()) => {
            outcome.outcome = "failed";
            outcome.reason = Some("probe-failed".to_owned());
            return Err(());
        }
    };
    outcome.live = Some(after.clone());
    if after.live_build() == Some(candidate.build.as_str()) && after.drift != Some(true) {
        outcome.outcome = "deployed";
        outcome.reason = None;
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
        outcome.outcome = "unverified";
        outcome.reason = Some("not-live-after-apply".to_owned());
        outcome.code = Some("RELMAP-DEP007");
    }
    Ok(())
}

/// Add a form's task to the outcome; whether it exited 0.
fn record(outcome: &mut Outcome, name: &str, ran: &Result<form::Ran, String>) -> bool {
    match ran {
        Ok(ran) => {
            outcome
                .tasks
                .push(json!({ "form": name, "exit": ran.exit, "seconds": ran.seconds }));
            if ran.exit != Some(0) {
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
            eprintln!("relmap: {}: the {name} form did not run: {why}", outcome.id);
            outcome
                .tasks
                .push(json!({ "form": name, "exit": null, "seconds": 0 }));
            false
        }
    }
}

fn cleanup(dir: Option<&PathBuf>) {
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn absolute(path: &std::path::Path) -> String {
    absolute_path(path).to_string_lossy().into_owned()
}

fn absolute_path(path: &std::path::Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// What the other environments' probe and result documents of this run
/// say is live, by deployment; a result outranks a probe.
fn evidence(dirs: &[PathBuf], env: &str, head: &str) -> Result<BTreeMap<String, Live>, Exit> {
    let mut found = BTreeMap::new();
    for (prefix, schema) in [("live-", PROBE_SCHEMA), ("result-", RESULT_SCHEMA)] {
        for (path, document) in read_documents(dirs, prefix)? {
            if !schema_is(&document, schema) || document["environment"].as_str() == Some(env) {
                continue;
            }
            if document["head"].as_str() != Some(head) {
                report(
                    &diagnostics::DOCUMENT_ELSEWHERE,
                    &format!(
                        "{} was made at {}, not at HEAD {head}",
                        path.display(),
                        document["head"].as_str().unwrap_or("no commit")
                    ),
                    &path.to_string_lossy(),
                );
                return Err(Exit::Findings);
            }
            for entry in document["deployments"].as_array().into_iter().flatten() {
                if let (Some(id), Some(live)) = (entry["id"].as_str(), live_of(&entry["live"])) {
                    found.insert(id.to_owned(), live);
                }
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
    failed: bool,
) -> Exit {
    let finished = match args.now.as_deref() {
        Some(_) => started,
        None => now_of(None).unwrap_or(started),
    };
    let complete = outcomes
        .iter()
        .all(|outcome| matches!(outcome.outcome, "deployed" | "live"));
    let deployments: Vec<Value> = outcomes
        .iter()
        .map(|outcome| {
            json!({
                "id": outcome.id,
                "outcome": outcome.outcome,
                "direction": if outcome.outcome == "live" { None } else { outcome.direction },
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
    });
    if args.common.json {
        if let Err(exit) = super::print(document) {
            return exit;
        }
    } else {
        for outcome in &outcomes {
            println!(
                "deployment {} {} version {}",
                outcome.id,
                outcome.outcome,
                outcome.version.as_deref().unwrap_or("null")
            );
        }
        println!(
            "deploy apply environment={} head={} deployments={} complete={complete}",
            args.env,
            world.head,
            outcomes.len()
        );
    }
    if failed {
        Exit::Withheld
    } else if outcomes
        .iter()
        .any(|outcome| matches!(outcome.outcome, "refused" | "unverified" | "failed"))
    {
        Exit::Findings
    } else {
        Exit::Clean
    }
}
