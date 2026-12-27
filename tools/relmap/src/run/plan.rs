//! `relmap plan VERB`: the tasks a verb would run or skip and why, and
//! the files in scope no action selects. Nothing runs; tools are only
//! asked their version where that needs no install or fetch.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use run_model::plan::{Explained, Mode, Plan, Role, Task};
use run_model::status::{Cause, Skip, SkipReason};
use serde_json::json;

use super::{Request, RunFlags, World, plan_request};
use crate::Exit;

fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "normal",
        Mode::Probe => "probe",
        Mode::Drift => "drift",
        Mode::Install => "install",
    }
}

fn role(role: Role) -> &'static str {
    match role {
        Role::Requested => "requested",
        Role::Gate => "gate",
        Role::Prerequisite => "prerequisite",
    }
}

fn argv(task: &Task) -> Vec<String> {
    task.argv.iter().map(ToString::to_string).collect()
}

/// The secrets a task receives, by name, with where each is looked
/// for: never a value.
fn secrets(decls: &run_model::model::Decls, task: &Task) -> Vec<serde_json::Value> {
    let Some(action) = decls.action(&task.action) else {
        return Vec::new();
    };
    let form = action
        .form(task.form)
        .and_then(|form| form.secrets.as_deref());
    action
        .secrets
        .iter()
        .filter(|secret| run_model::secret::form_receives(form, &secret.name))
        .map(|secret| {
            json!({
                "name": secret.name,
                "optional": secret.optional,
                "as": if secret.file { "file" } else { "env" },
                "sources": decls
                    .secrets
                    .sources_of(&secret.name)
                    .iter()
                    .map(run_model::secret::From::describe)
                    .collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// What a task does with work tests under `plan test --work`: how it
/// places them, each work file with where it goes and the test names it
/// runs, and the filter and names its arguments are given.
fn work_record(task: &Task) -> serde_json::Value {
    let Some(work) = task.work.as_deref() else {
        return serde_json::Value::Null;
    };
    json!({
        "method": work.method.as_str(),
        "test_names": work.test_names(),
        "test_filter": work.test_filter(),
        "source_dir": work.source_dir,
        "items": work.items.iter().map(|item| json!({
            "source": item.source,
            "mirror": item.mirror,
            "placed": item.placed,
            "test": item.test,
            "names": item.full_names(),
            "base": item.base,
            "files": item.files.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "files": work.files.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(),
    })
}

/// The lines under a task's row that show its work tests: each work
/// file and where it is placed, then the names and the filter.
fn work_lines(task: &Task, out: &mut String) {
    let Some(work) = task.work.as_deref() else {
        return;
    };
    for item in &work.items {
        // A batch's work files define cases, which its suite names.
        let what = match (item.test, task.batch.is_some()) {
            // A project is run where it lies, as a whole.
            _ if work.method == run_model::work::PlaceMethod::Project => "project",
            (true, true) => "case",
            (true, false) => "test",
            (false, _) => "companion",
        };
        // A project runs where it lies: its file is where it is.
        if work.method == run_model::work::PlaceMethod::Project {
            let _ = writeln!(out, "  work {what} {} (project)", item.source);
            continue;
        }
        let names = item.full_names();
        let names = if names.is_empty() {
            String::new()
        } else {
            format!(" [{}]", names.join(", "))
        };
        let _ = writeln!(
            out,
            "  work {what} {} -> {} ({}){names}",
            item.source,
            item.placed,
            work.method.as_str()
        );
    }
    for (path, _) in &work.files {
        let _ = writeln!(out, "  work file {path}");
    }
    if task.batch.is_none()
        && work.method != run_model::work::PlaceMethod::Project
        && work.tests().next().is_some()
    {
        let _ = writeln!(out, "  work filter {}", work.test_filter());
    }
}

fn task_record(decls: &run_model::model::Decls, task: &Task) -> serde_json::Value {
    let mut record = json!({
        "type": "task",
        "id": task.id,
        "action": task.action,
        "tool": task.tool,
        "kind": task.kind.as_str(),
        "form": task.form.as_str(),
        "mode": mode(task.mode),
        "role": role(task.role),
        "phase": task.phase,
        "cwd": task.cwd,
        "members": task.members,
        "widened": task.widened,
        "config": task.config,
        "vars": task.vars,
        "argv": argv(task),
        "env": task.env.iter().map(|(name, value)| json!([name, value.to_string()])).chain(task.env_join.iter().map(|(name, value, join)| json!([name, value.to_string(), if join.prepend { "prepend" } else { "append" }, join.sep]))).collect::<Vec<_>>(),
        "timeout": task.timeout_secs,
        "slots": task.slots,
        "exclusive": task.exclusive,
        "needs": task.needs,
        "gated_by": task.gated_by,
        "speculative": task.speculative,
        "writer": task.writer,
        "errors": task.errors.iter().map(|error| error.placeholder.clone()).collect::<Vec<_>>(),
        "notes": task.notes,
        "secrets": secrets(decls, task),
    });
    // A batch says which suite it runs and what it hands the engine.
    if let Some(batch) = &task.batch
        && let Some(object) = record.as_object_mut()
    {
        object.insert("suite".to_owned(), batch.suite.clone().into());
        object.insert(
            "batch".to_owned(),
            json!({
                "units": batch.units,
                "opaque": batch.opaque,
                "cases": batch
                    .cases
                    .iter()
                    .map(|case| json!({
                        "case": case.id,
                        "selected": case.selected,
                        "origin": case.origin,
                    }))
                    .collect::<Vec<_>>(),
            }),
        );
        for (key, value) in super::batching::plan_members(batch) {
            object.insert(key.to_owned(), value);
        }
        if let Some(key) = run_model::expect::key(task) {
            object.insert("expect_key".to_owned(), key.into());
        }
        object.insert(
            "expected".to_owned(),
            serde_json::from_str(&run_model::expect::json(task.expected.as_ref()))
                .unwrap_or_default(),
        );
        if let Some(store) = task.store {
            object.insert("store".to_owned(), store.as_str().into());
        }
    }
    // Only a task that places work tests says how.
    if task.work.is_some()
        && let Some(object) = record.as_object_mut()
    {
        object.insert("work".to_owned(), work_record(task));
    }
    record
}

/// One decision of claims or tool choice, as a record.
fn explained_record(explained: &Explained) -> serde_json::Value {
    match explained {
        Explained::Claim {
            action,
            path,
            claim,
            source,
        } => json!({
            "type": "claim",
            "action": action,
            "path": path,
            "claim": claim,
            "source": source,
        }),
        Explained::Choice {
            concern,
            path,
            chosen,
            superseded,
            by,
            evidence,
        } => json!({
            "type": "choice",
            "concern": concern,
            "path": path,
            "chosen": chosen,
            "superseded": superseded,
            "by": by,
            "evidence": evidence,
        }),
    }
}

/// One decision of claims or tool choice, as a line.
fn explained_line(explained: &Explained) -> String {
    match explained {
        Explained::Claim {
            action,
            path,
            claim,
            source,
        } => format!("claim {action} leaves {path}: {claim} ({source})"),
        Explained::Choice {
            concern,
            path,
            chosen,
            superseded,
            by,
            evidence,
        } => {
            let chosen = if chosen.is_empty() {
                "none".to_owned()
            } else {
                chosen.join(" and ")
            };
            format!(
                "choice {concern} {path}: {chosen} over {} ({by}: {evidence})",
                superseded.join(", ")
            )
        }
    }
}

/// The probes laid over the plan as the run would meet them: a tool the
/// run would install keeps its tasks with a note, one it could not have
/// makes them the skip the run would make, as does an unmet `require`.
fn probed(
    decls: &run_model::model::Decls,
    planned: &run_model::plan::PlanRequest,
    unavailable: &BTreeMap<String, tool_store::Unresolved>,
    caller: (bool, bool),
    plan: &mut Plan,
) {
    let (offline, no_install) = caller;
    let mut kept = Vec::new();
    for mut task in std::mem::take(&mut plan.tasks) {
        let Some(tool) = task.tool.clone() else {
            kept.push(task);
            continue;
        };
        let skip = match unavailable.get(&tool) {
            Some(unresolved) => {
                // Planning fetches nothing and installs nothing; the run
                // does both unless the caller forbade it.
                let installed = unresolved.installable && !no_install;
                let fetched = unresolved.kind == tool_store::Failure::OfflineRefused && !offline;
                if installed || fetched {
                    task.notes.push(format!(
                        "{tool} is not had yet: the run {} it first{} ({}: {})",
                        if installed { "installs" } else { "fetches" },
                        if installed && offline {
                            ", unless that needs the network"
                        } else {
                            ""
                        },
                        unresolved.kind.code(),
                        unresolved.cause
                    ));
                    None
                } else {
                    Some(run_exec::tool_skip(unresolved))
                }
            }
            None => planned
                .facts
                .get(&tool)
                .and_then(|facts| run_model::plan::tool_unusable(decls, &task, facts))
                .map(|evidence| (SkipReason::ToolUnusable, evidence)),
        };
        match skip {
            Some((reason, evidence)) => plan.skips.push(Skip {
                id: task.id.clone(),
                action: task.action.clone(),
                reason,
                evidence,
            }),
            None => kept.push(task),
        }
    }
    plan.tasks = kept;
}

/// The human view of a plan: one line per task, one per skipped
/// action, then what the request leaves unchecked.
fn table(
    decls: &run_model::model::Decls,
    plan: &Plan,
    writes: &[crate::files::Change],
    unchecked: usize,
    in_scope: usize,
    out: &mut String,
) {
    let width = plan
        .tasks
        .iter()
        .map(|task| task.id.len())
        .chain(plan.skips.iter().map(|skip| skip.id.len()))
        .chain(writes.iter().map(|_| WRITE_TASK.len()))
        .max()
        .unwrap_or(4)
        .max(4);
    let _ = writeln!(
        out,
        "{:<width$}  {:<5} {:<12} {:>5} {:>5}  command",
        "task", "form", "why", "phase", "n"
    );
    // The owned files git does not keep that the run writes before it
    // plans: phase 0, each with what its write changes.
    for change in writes {
        let _ = writeln!(
            out,
            "{:<width$}  {:<5} {:<12} {:>5} {:>5}  {}, which git does not keep: {}",
            WRITE_TASK,
            "write",
            "owned",
            0,
            1,
            change.path,
            change.summary(false)
        );
    }
    for task in &plan.tasks {
        let mut why = role(task.role).to_owned();
        if task.mode != Mode::Normal {
            why = format!("{why}:{}", mode(task.mode));
        }
        let mut notes: Vec<String> = Vec::new();
        if task.widened {
            notes.push("widened".to_owned());
        }
        if !task.needs.is_empty() {
            notes.push(format!("needs {}", task.needs.join(" ")));
        }
        if !task.gated_by.is_empty() {
            notes.push(format!("after {}", task.gated_by.join(" ")));
        }
        for error in &task.errors {
            notes.push(format!("nothing provides {{{}}}", error.placeholder));
        }
        for secret in secrets(decls, task) {
            let sources: Vec<&str> = secret["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|source| source.as_str())
                .collect();
            notes.push(format!(
                "secret {}{} from {}",
                secret["name"].as_str().unwrap_or_default(),
                if secret["optional"] == json!(true) {
                    " (optional)"
                } else {
                    ""
                },
                sources.join(", ")
            ));
        }
        notes.extend(task.notes.iter().cloned());
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!("  [{}]", notes.join("; "))
        };
        let _ = writeln!(
            out,
            "{:<width$}  {:<5} {:<12} {:>5} {:>5}  {}{notes}",
            task.id,
            task.form.as_str(),
            why,
            task.phase,
            // A batch counts the cases it hands its engine.
            task.batch
                .as_ref()
                .filter(|batch| !batch.opaque)
                .map_or(task.members.len(), |batch| batch.cases.len()),
            argv(task).join(" ")
        );
        if let Some(batch) = &task.batch {
            let widened = batch.cases.iter().filter(|case| !case.selected).count();
            let _ = writeln!(
                out,
                "  batch of {}: {}",
                batch.suite,
                if batch.opaque {
                    "whatever the suite holds".to_owned()
                } else {
                    format!(
                        "{} case(s), {} selected, {} run beside them",
                        batch.cases.len(),
                        batch.cases.len() - widened,
                        widened
                    )
                }
            );
            for line in super::batching::plan_lines(batch) {
                let _ = writeln!(out, "{line}");
            }
            let _ = match &task.expected {
                Some(expected) => {
                    // The store's state is said where it tells runs apart,
                    // and where the run read is of another state.
                    let store = match (task.store, expected.store) {
                        (Some(own), Some(read)) if own == read => {
                            format!(" in a {} store", own.as_str())
                        }
                        (Some(own), Some(read)) => format!(
                            " in a {} store, for this batch's {} one",
                            read.as_str(),
                            own.as_str()
                        ),
                        (Some(own), None) => {
                            format!(
                                " in a store of no said state, for this batch's {} one",
                                own.as_str()
                            )
                        }
                        _ => String::new(),
                    };
                    match expected.basis {
                        run_model::expect::Basis::Work => writeln!(
                            out,
                            "  expected {:.1}s, as run {} measured the same work{store}",
                            expected.seconds, expected.run
                        ),
                        run_model::expect::Basis::Rate => writeln!(
                            out,
                            "  expected {:.1}s, its cases at the seconds per case run {} measured for the suite{store}",
                            expected.seconds, expected.run
                        ),
                    }
                }
                None => writeln!(
                    out,
                    "  expected none: no finished green run did the same work or ran the suite"
                ),
            };
        }
        work_lines(task, out);
    }
    for row in &plan.work_rows {
        let _ = writeln!(out, "{}", row.line());
    }
    for (id, note) in run_model::render::skip_rows(&plan.skips) {
        let _ = writeln!(
            out,
            "{:<width$}  {:<5} {:<12} {:>5} {:>5}  {note}",
            id, "", "skipped", "", ""
        );
    }
    for path in &plan.unselected {
        let _ = writeln!(out, "no action selects {path}");
    }
    let writes = if writes.is_empty() {
        String::new()
    } else {
        format!(" writes={}", writes.len())
    };
    let _ = writeln!(
        out,
        "plan: tasks={} skipped={} files={in_scope} unchecked={unchecked}{writes}",
        plan.tasks.len(),
        plan.skips.len()
    );
}

/// The task a plan lists for a write of an owned file git does not keep.
const WRITE_TASK: &str = "files";

/// Plan `request` and print the plan; `batch` overrides every action's
/// batch size, to show whether a tool's verdict depends on it.
pub(crate) fn plan(flags: &RunFlags, request: Request, batch: Option<u32>, explain: bool) -> Exit {
    let mut options = flags.options();
    options.widen = request.widen;
    // Planning installs nothing: a tool is asked its version only where
    // the host already has it. What the caller asked of the run (its own
    // --offline and --no-install) is kept to plan by.
    let caller = (options.offline, options.no_install);
    // The built-in tasks `--only` may name are no declared action: named
    // alone, they leave no action to plan.
    if matches!(request.verb, super::Verb::Check | super::Verb::Fix) {
        super::builtins(&mut options);
    }
    options.no_install = true;
    options.offline = true;
    options.frozen = true;
    let world = match World::open(flags.root.clone(), flags.json) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    if let Some(exit) = super::refuse_unknown_labels(&world, &options.with, flags.json) {
        return exit;
    }
    // `plan test --work`: the work tests a `test --work` with the same
    // arguments would place, each task's placements and names.
    let mut sources = None;
    let (scope, work) = if request.work {
        match super::work::prepare(flags, &world, &options, None, &request) {
            Ok(prepared) => {
                options.suites = prepared.suites;
                options.cases = prepared.cases.map(std::sync::Arc::new);
                (prepared.scope, Some(prepared.work))
            }
            Err(exit) => return exit,
        }
    } else {
        match super::suites::sources(&world, &options, &request, flags.json) {
            Ok(sourced) if sourced.nothing.is_some() => {
                eprintln!("plan: {}", sourced.nothing.unwrap_or_default());
                sources = Some(sourced);
                (run_model::scope::Scope::whole(), None)
            }
            Ok(sourced) => {
                let scope = sourced.scope.clone();
                sources = Some(sourced);
                (scope, None)
            }
            Err(exit) => return exit,
        }
    };
    if sources
        .as_ref()
        .is_some_and(|sourced| sourced.nothing.is_some())
    {
        if flags.json {
            outln!(
                "{}",
                json!({
                    "type": "plan",
                    "verb": request.verb.as_str(),
                    "tasks": 0,
                    "skipped": 0,
                    "unselected": [],
                    "errors": [],
                    "cause": Cause::NothingSelected.as_str(),
                    "exit": Exit::Clean.code(),
                    "map_local": world.decls.map_local,
                })
            );
        }
        return Exit::Clean;
    }
    // A test plan's suites are selected from what is known without
    // running anything: no discovery command, no probe.
    if request.verb == super::Verb::Test
        && let Some(sourced) = &sources
        && let Err(exit) = super::suites::prepare(&world, &mut options, &request, sourced, true)
    {
        return exit;
    }
    let selection_id: Option<serde_json::Value> = options.cases.as_ref().and_then(|cases| {
        cases
            .summary
            .iter()
            .find(|(key, _)| key == "selection_id")
            .and_then(|(_, value)| serde_json::from_str(value).ok())
    });
    if let Some(cases) = &options.cases {
        for line in &cases.explain {
            eprintln!("{line}");
        }
        for line in &cases.problems {
            eprintln!("{line}");
        }
    }
    // What a run writes before it plans: the owned files git does not
    // keep and that are not current, unless it leaves them alone. A run
    // of the work tests writes none.
    let writes = if flags.no_owned_writes || request.work {
        Vec::new()
    } else {
        crate::files::planned_writes(&world.mapped, &world.root)
    };
    let index = world.index();
    let mut planned = plan_request(&world, &options, &request, scope);
    // An action that needs the network is skipped only where the run
    // would be offline, not because planning fetches nothing.
    planned.offline = caller.0;
    planned.batch = batch;
    planned.work = work;
    let mut plan = run_model::plan::plan(&world.decls, &index, &planned);
    // Probe versions without installing or fetching, so version-gated
    // arguments and `require` show as a run would decide them.
    let tools: BTreeSet<String> = plan
        .tasks
        .iter()
        .filter_map(|task| task.tool.clone())
        .collect();
    let mut unavailable: BTreeMap<String, tool_store::Unresolved> = BTreeMap::new();
    // A plan for another platform than the host's resolves no tool here:
    // what this host has says nothing of what that one has, so the tasks
    // stay planned with their tools late-bound.
    let foreign = options
        .platform
        .as_ref()
        .is_some_and(|platform| *platform != run_exec::options::host_platform(&options.env));
    if !tools.is_empty() && !foreign {
        match world.store(&options) {
            Ok(store) => {
                for tool in &tools {
                    match store.resolve(tool) {
                        Ok(resolved) => {
                            planned.facts.insert(tool.clone(), resolved.facts.clone());
                            if let Some(exe) = resolved.exe() {
                                planned
                                    .tools
                                    .insert(tool.clone(), exe.to_string_lossy().into_owned());
                            }
                            for (bin, path) in &resolved.bins {
                                planned.bins.insert(
                                    (tool.clone(), bin.clone()),
                                    path.to_string_lossy().into_owned(),
                                );
                            }
                        }
                        Err(unresolved) => {
                            unavailable.insert(tool.clone(), unresolved);
                        }
                    }
                }
            }
            Err(exit) => return exit,
        }
        plan = run_model::plan::plan(&world.decls, &index, &planned);
        probed(&world.decls, &planned, &unavailable, caller, &mut plan);
    }
    if request.verb == super::Verb::Test {
        let parent = super::batching::evidence_parent(&request.suites, &options);
        let store = world.store(&options).ok();
        super::expected::expect(
            &mut plan.tasks,
            parent.as_deref(),
            &world.root,
            store.as_ref(),
        );
    }
    if options.prelude_only {
        plan.tasks.clear();
        plan.skips.clear();
        plan.unselected.clear();
    }
    for error in &plan.errors {
        eprintln!(
            "{}",
            diagnostics::render(
                diagnostics::Level::Error,
                run_model::codes::of_plan_error(error),
                &error.to_string(),
                "the request",
                None,
            )
        );
    }
    let in_scope = run_model::index::Index::files(&index)
        .iter()
        .filter(|file| planned.scope.contains(&file.path))
        .count();
    let unchecked = run_model::plan::unselected_files(&world.decls, &index, &planned.scope).len();
    let usage = plan.errors.iter().any(run_model::plan::PlanError::is_usage);
    let exit = if plan.errors.is_empty() {
        Exit::Clean
    } else {
        Exit::Usage
    };
    let mut out = String::new();
    let out = &mut out;
    let work_dirs = planned
        .work
        .as_ref()
        .map_or(&[][..], |work| work.index.dirs.as_slice());
    if flags.json {
        // The selection first: one record per case that is not
        // unaffected, one per changed path, one per candidate suite.
        if let Some(cases) = &options.cases {
            for record in &cases.records {
                let _ = writeln!(out, "{record}");
            }
            for suite in &cases.suites {
                let mut record = serde_json::Map::new();
                record.insert("type".to_owned(), "suite".into());
                record.insert("suite".to_owned(), suite.suite.clone().into());
                record.insert("action".to_owned(), suite.action.clone().into());
                for (key, value) in &suite.record {
                    record.insert(
                        key.clone(),
                        serde_json::from_str(value).unwrap_or(serde_json::Value::Null),
                    );
                }
                record.insert(
                    "counts".to_owned(),
                    json!({
                        "discovered": suite.discovered,
                        "selected": suite.selected,
                        "unaffected": suite.unaffected,
                        "excluded": suite.excluded,
                        "unresolved": suite.unresolved,
                    }),
                );
                let _ = writeln!(out, "{}", serde_json::Value::Object(record));
            }
        }
        for dir in work_dirs {
            let _ = writeln!(out, "{}", dir.to_json());
        }
        for change in &writes {
            let _ = writeln!(out, "{}", change.record(false));
        }
        for task in &plan.tasks {
            let _ = writeln!(out, "{}", task_record(&world.decls, task));
        }
        if explain {
            for explained in &plan.explained {
                let _ = writeln!(out, "{}", explained_record(explained));
            }
        }
        for row in &plan.work_rows {
            let _ = writeln!(out, "{}", row.to_json(None));
        }
        for skip in &plan.skips {
            let _ = writeln!(
                out,
                "{}",
                json!({
                    "type": "skip",
                    "id": skip.id,
                    "action": skip.action,
                    "reason": skip.reason.as_str(),
                    "evidence": skip.evidence,
                })
            );
        }
        let mut record = json!({
            "type": "plan",
            "verb": planned.verb.as_str(),
            "tasks": plan.tasks.len(),
            "skipped": plan.skips.len(),
            "unselected": plan.unselected,
            "files": in_scope,
            "unchecked": unchecked,
            "errors": plan.errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "cause": plan.errors.first().map(|_| if usage {
                Cause::Usage.as_str()
            } else {
                Cause::MapInvalid.as_str()
            }),
            "exit": exit.code(),
            "map_local": world.decls.map_local,
        });
        if !writes.is_empty() {
            record["writes"] = writes.len().into();
        }
        // A plan over suites names itself and the selection it is of;
        // any other plan is the record it always was.
        if options.cases.is_some() {
            record["plan_id"] = run_exec::plan_id(&plan).into();
            record["selection_id"] = selection_id.clone().unwrap_or(serde_json::Value::Null);
        }
        let _ = writeln!(out, "{record}");
    } else {
        if explain {
            for explained in &plan.explained {
                let _ = writeln!(out, "{}", explained_line(explained));
            }
        }
        for dir in work_dirs {
            let _ = writeln!(out, "{}", dir.line());
        }
        table(&world.decls, &plan, &writes, unchecked, in_scope, out);
    }
    // Nothing of a plan is a value; what the caller's environment holds
    // under a credential's name is replaced all the same, should a
    // declaration have put it anywhere.
    let withholding = run_model::secret::Withholding::of(&world.decls);
    let known: Vec<&str> = options
        .env
        .iter()
        .filter(|(name, value)| withholding.withholds(name) && !value.is_empty())
        .map(|(_, value)| value.as_str())
        .collect();
    out!("{}", run_model::secret::Redactor::new(known).text(out));
    exit
}
