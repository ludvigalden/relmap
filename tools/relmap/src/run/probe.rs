//! `relmap vet map --probe`: each action in effect with a `claim probe`
//! asks its tool what it would touch, and what the tool says is
//! compared with what the action's declared claims keep. A difference
//! is a warning: the claims are a reading of the tool's configuration,
//! and the probe is the tool's own word.

use std::collections::BTreeSet;
use std::path::PathBuf;

use diagnostics::Level;
use run_exec::{Options, Session};
use run_model::model::{ClaimForm, Decls};
use run_model::plan::{PlanRequest, Verb};
use run_model::scope::Scope;
use run_model::status::TaskStatus;

use super::World;
use crate::Exit;

/// The files each probe would have its tool touch, against the files
/// the declared claims keep, for every action in effect that declares
/// a probe.
pub(crate) fn probe(root: Option<PathBuf>) -> Exit {
    let world = match World::open(root, false) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let probed: Vec<String> = world
        .decls
        .actions
        .values()
        .filter(|resolved| {
            resolved.enabled
                && resolved
                    .action
                    .claims
                    .iter()
                    .any(|claim| claim.form == ClaimForm::Probe && claim.probe.is_some())
        })
        .map(|resolved| resolved.action.name.clone())
        .collect();
    if probed.is_empty() {
        println!("ok: vet map --probe actions=0");
        return Exit::Clean;
    }
    let options = Options::default();
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let mut warned = 0usize;
    for name in &probed {
        let declared = declared_files(&world, name);
        let (said, failure) = probe_files(&world, &store, &options, name);
        let report = |what: String| {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Warning,
                    &diagnostics::CLAIM_PROBE_DIFFERS,
                    &format!("{name}: {what}"),
                    world
                        .decls
                        .action(name)
                        .map_or("map", |action| action.site.as_str()),
                    None,
                )
            );
        };
        if let Some(failure) = failure {
            report(format!("its probe did not run to a list: {failure}"));
            warned += 1;
            continue;
        }
        println!("probe {name} tool={} claims={}", said.len(), declared.len());
        let extra: Vec<&String> = said.difference(&declared).collect();
        let missing: Vec<&String> = declared.difference(&said).collect();
        let shown = |files: &[&String]| {
            let more = if files.len() > 1 {
                format!(" (and {} more)", files.len() - 1)
            } else {
                String::new()
            };
            format!("{}{more}", files.first().map_or("", |file| file.as_str()))
        };
        if !extra.is_empty() {
            report(format!(
                "the tool would touch {}, which its claims leave out",
                shown(&extra)
            ));
            warned += 1;
        }
        if !missing.is_empty() {
            report(format!(
                "its claims keep {}, which the tool would not touch",
                shown(&missing)
            ));
            warned += 1;
        }
    }
    println!(
        "ok: vet map --probe actions={} differences={warned}",
        probed.len()
    );
    Exit::Clean
}

/// What the action's claims keep over the whole tree, with no other
/// action and no choice of the map in the way.
fn declared_files(world: &World, name: &str) -> BTreeSet<String> {
    let mut decls = world.decls.clone();
    decls.chooses.clear();
    let index = world.index();
    let mut request = PlanRequest::new(Verb::Check, Scope::whole());
    request.only = vec![name.to_owned()];
    request.repo_root = world.root.to_string_lossy().into_owned();
    let plan = run_model::plan::plan(&decls, &index, &request);
    plan.tasks
        .iter()
        .filter(|task| task.action == name)
        .flat_map(|task| task.members.iter().cloned())
        .collect()
}

/// What the probe of an action lists: it runs in the action's place, over
/// everything the action selects before its claims, and every finding
/// it reads names a file the tool would touch. A probe whose command
/// names `{path}` asks about one file at a time, and a file it reads any
/// record for is one the tool would touch.
fn probe_files(
    world: &World,
    store: &tool_store::Store,
    options: &Options,
    name: &str,
) -> (BTreeSet<String>, Option<String>) {
    let mut decls: Decls = world.decls.clone();
    decls.chooses.clear();
    let Some(resolved) = decls.actions.get_mut(name) else {
        return (
            BTreeSet::new(),
            Some("the action is not declared".to_owned()),
        );
    };
    let action = &mut resolved.action;
    let Some(mut form) = action
        .claims
        .iter()
        .find(|claim| claim.form == ClaimForm::Probe)
        .and_then(|claim| claim.probe.clone())
    else {
        return (BTreeSet::new(), Some("it declares no probe".to_owned()));
    };
    let per_file = form.argv.iter().any(|arg| arg.contains("{path}"));
    if per_file {
        for arg in &mut form.argv {
            if arg == "{path}" {
                *arg = "{files}".to_owned();
            }
        }
        action.batch = Some(1);
    }
    // Any exit is an answer; what the parsers read is the list.
    form.ok = (0..=255).collect();
    form.findings = Vec::new();
    form.outcomes = Vec::new();
    action.check = Some(form);
    action.fix = None;
    action.labels.clear();
    action.concerns.clear();
    action.claims.retain(|claim| claim.form != ClaimForm::Probe);
    let index = world.index();
    let mut request = PlanRequest::new(Verb::Check, Scope::whole());
    request.only = vec![name.to_owned()];
    request.repo_root = world.root.to_string_lossy().into_owned();
    request.byte_limit = 96_000;
    // The probe runs over everything the action selects; its claims
    // still read their files, so it is given the same ignore files.
    request.unclaimed = true;
    let plan = run_model::plan::plan(&decls, &index, &request);
    if let Some(error) = plan.errors.first() {
        return (BTreeSet::new(), Some(error.to_string()));
    }
    let session = Session {
        decls: &decls,
        index: &index,
        store,
        request: &request,
        repo_root: &world.root,
        options,
    };
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let outcome = run_exec::run(&session, &plan, &mut out, &mut err);
    let mut said = BTreeSet::new();
    for task in outcome.tasks.iter().filter(|task| task.action == name) {
        match task.status {
            TaskStatus::Error | TaskStatus::Skipped | TaskStatus::Unverified => {
                let why = task
                    .cause
                    .as_ref()
                    .map_or("it did not run", |cause| cause.as_str());
                let detail = task.detail.clone().unwrap_or_default();
                return (said, Some(format!("{} {why}: {detail}", task.id)));
            }
            TaskStatus::Findings if per_file => {
                said.extend(task.members.iter().cloned());
            }
            _ => {}
        }
    }
    if !per_file {
        said.extend(
            outcome
                .findings
                .iter()
                .filter(|finding| finding.action == name)
                .filter_map(|finding| finding.path.clone()),
        );
    }
    (said, None)
}
