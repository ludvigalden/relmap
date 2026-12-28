//! Runs a plan; the only place run actions are spawned. [`run`]
//! provisions tools, runs tasks in phases, accounts for every write,
//! reports via `run-model` records, and releases and redacts secrets.

mod cases;
pub mod deploy;
pub mod discover;
mod earlier;
mod engine;
mod env;
pub mod evidence;
mod exec;
mod memo;
pub mod options;
pub mod outputs;
pub mod proc;
mod providers;
pub mod scratch;
mod secrets;
pub mod signals;
pub mod tree;
mod work;
mod workcases;

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use run_model::codes;
use run_model::index::Index;
use run_model::model::Decls;
use run_model::plan::{self, Plan, PlanRequest, Task, Verb};
use run_model::record::{Counts, Finding, SummaryRecord, TaskRecord, TestCounts};
use run_model::render;
use run_model::status::{Cause, RunState, Skip, SkipReason, TaskStatus};
use run_model::verdict::{self, EXIT_USAGE, RunInput};
use tool_store::Store;

pub use earlier::Earlier;
pub use exec::tool_skip;
pub use options::{
    CasesContext, EnvMode, GuardVerdict, Options, Postlude, SuiteContext, Timeouts, TreeGuard,
    default_max_tools,
};
pub use secrets::{Spending, Spent, spending, spent};

/// Everything a run reads.
pub struct Session<'a> {
    pub decls: &'a Decls,
    pub index: &'a (dyn Index + Sync),
    pub store: &'a Store,
    /// The request the plan was made for.
    pub request: &'a PlanRequest,
    /// The repository root, absolute.
    pub repo_root: &'a Path,
    pub options: &'a Options,
    /// Reads the repository's index again, as the tree is now: a writer
    /// that starts after an earlier writer of its pass wrote is planned
    /// over that index, and a fix whose fixers changed the tree
    /// re-checks over it, not over the one planned before they wrote.
    /// `None` where the index cannot be read; the reader has said why.
    /// A run without it plans every task over [`Session::index`].
    pub reindex: Option<Reindex<'a>>,
}

/// What [`Session::reindex`] holds.
pub type Reindex<'a> = &'a (dyn Fn() -> Option<Box<dyn Index + Send + Sync>> + Sync);

/// What a run came to.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// Every task reported, in plan order; for `fix`, the write pass
    /// first, then the re-check.
    pub tasks: Vec<TaskRecord>,
    /// De-duplicated, in reporting order.
    pub findings: Vec<Finding>,
    pub summary: SummaryRecord,
    /// The most weighted slots in use at once.
    pub peak_slots: u32,
    /// The scratch root, when it was kept.
    pub scratch: Option<PathBuf>,
    /// Remarks: a refused scratch base, spilled output, swept roots.
    pub notes: Vec<String>,
    /// Rendered warnings: a secret source's release that failed, and
    /// the secret sources' commands over the map's budget.
    pub warnings: Vec<String>,
    /// The rows of the work files no task ran: a work test no test name
    /// was found in, and a file of a work-test directory nothing took.
    pub work: Vec<run_model::work::WorkRow>,
    /// The records of selected cases no task was made for.
    pub unrun: Vec<run_model::cases::CaseRecord>,
    /// One `suite` record per candidate suite, as JSON.
    pub suites: Vec<String>,
    /// The files of the request nothing checked, where the map's
    /// `unchecked withhold` policy has them withhold the verdict.
    pub withheld_unchecked: Vec<plan::Unchecked>,
}

impl Outcome {
    /// The process exit code.
    pub fn exit(&self) -> u8 {
        self.summary.exit
    }
}

/// Writes what `write` produces to `out` with every known secret value
/// replaced: records, findings, problems and notes alike.
fn redacted(
    redactor: &run_model::secret::Redactor,
    out: &mut dyn Write,
    write: impl FnOnce(&mut dyn Write),
) {
    let mut buffer: Vec<u8> = Vec::new();
    write(&mut buffer);
    let _ = out.write_all(&redactor.bytes(&buffer));
    let _ = out.flush();
}

fn emit(
    session: &Session<'_>,
    outcome: &Outcome,
    unselected: &[String],
    redactor: &run_model::secret::Redactor,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    emit_plain(session, outcome, unselected, &mut out, &mut err);
    redacted(redactor, stdout, |sink| {
        let _ = sink.write_all(&out);
    });
    redacted(redactor, stderr, |sink| {
        let _ = sink.write_all(&err);
    });
}

fn emit_plain(
    session: &Session<'_>,
    outcome: &Outcome,
    unselected: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) {
    let options = session.options;
    let work_dirs = session
        .request
        .work
        .as_ref()
        .map_or(&[][..], |work| work.index.dirs.as_slice());
    if options.json {
        for record in options.cases.iter().flat_map(|cases| &cases.records) {
            let _ = writeln!(stdout, "{record}");
        }
        for dir in work_dirs {
            let _ = writeln!(stdout, "{}", dir.to_json());
        }
        for task in &outcome.tasks {
            let _ = writeln!(stdout, "{}", task.to_json());
            for row in &task.work {
                let _ = writeln!(stdout, "{}", row.to_json(Some(&task.id)));
            }
            for case in &task.cases {
                let _ = writeln!(stdout, "{}", case.to_json());
            }
        }
        for case in &outcome.unrun {
            let _ = writeln!(stdout, "{}", case.to_json());
        }
        for suite in &outcome.suites {
            let _ = writeln!(stdout, "{suite}");
        }
        for row in &outcome.work {
            let _ = writeln!(stdout, "{}", row.to_json(None));
        }
        for finding in &outcome.findings {
            let _ = writeln!(stdout, "{}", finding.to_json());
        }
        let _ = writeln!(stdout, "{}", outcome.summary.to_json());
        let _ = stdout.flush();
    }
    for line in options.cases.iter().flat_map(|cases| &cases.explain) {
        let _ = writeln!(stderr, "{line}");
    }
    for dir in work_dirs {
        let _ = writeln!(stderr, "{}", dir.line());
    }
    if !outcome.tasks.is_empty() || !outcome.summary.skipped.is_empty() {
        let _ = write!(
            stderr,
            "{}",
            render::tasks(&outcome.tasks, &outcome.summary.skipped)
        );
    }
    let _ = write!(stderr, "{}", render::cases(&outcome.tasks, &outcome.unrun));
    for row in &outcome.work {
        let _ = writeln!(stderr, "{}", row.line());
    }
    if !outcome.findings.is_empty() {
        let _ = write!(stderr, "\n{}", render::findings(&outcome.findings));
    }
    let mut problems = render::problems(
        session.decls,
        &outcome.tasks,
        &outcome.summary,
        unselected,
        &outcome.withheld_unchecked,
        options.hook,
    );
    // Each line goes before the ones so far: the rows are taken last
    // first, to read in their own order.
    for row in outcome.work.iter().rev() {
        let (code, fallback) = match row.reason {
            Some(_) => (&diagnostics::WORK_SKIPPED, "skipped"),
            None => (&diagnostics::VACUOUS, "vacuous"),
        };
        let line = diagnostics::render(
            diagnostics::Level::Error,
            code,
            &format!(
                "{}: {}",
                row.path,
                row.detail.as_deref().unwrap_or(fallback)
            ),
            &row.path,
            None,
        );
        problems = if problems.is_empty() {
            format!("{line}\n")
        } else {
            format!("{line}\n{problems}")
        };
    }
    for line in options.cases.iter().flat_map(|cases| &cases.problems) {
        problems.push_str(line);
        problems.push('\n');
    }
    problems.push_str(&render::unrun(&outcome.tasks, &outcome.unrun));
    if !problems.is_empty() {
        let _ = write!(stderr, "\n{problems}");
    }
    for warning in &outcome.warnings {
        let _ = writeln!(stderr, "{warning}");
    }
    for note in &outcome.notes {
        let _ = writeln!(stderr, "note: {note}");
    }
    let _ = writeln!(stderr, "{}", render::summary(&outcome.summary));
    let _ = stderr.flush();
}

/// A run that could not start still reports: a summary record, and the
/// reasons on stderr.
fn refuse(
    session: &Session<'_>,
    skips: &[Skip],
    reasons: Vec<(&'static diagnostics::Code, String)>,
    cause: Cause,
    exit: u8,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Outcome {
    let redactor = secrets::known(session.decls, &session.options.env);
    for (code, reason) in &reasons {
        let line = diagnostics::render(diagnostics::Level::Error, code, reason, "map", None);
        let _ = writeln!(stderr, "{}", redactor.text(&line));
    }
    let outcome = Outcome {
        tasks: Vec::new(),
        findings: Vec::new(),
        summary: SummaryRecord {
            counts: Counts::default(),
            tests: TestCounts::default(),
            tasks: 0,
            state: RunState::Vacuous,
            cause: Some(cause),
            exit,
            skipped: skips.to_vec(),
            map_local: session.decls.map_local.clone(),
            failed_by_exit: Vec::new(),
            below_threshold: Vec::new(),
            extra: Vec::new(),
            work: session.request.work.as_ref().map(|work| work.scope(&[])),
            unchecked: None,
        },
        peak_slots: 0,
        scratch: None,
        notes: Vec::new(),
        warnings: Vec::new(),
        work: Vec::new(),
        unrun: Vec::new(),
        suites: Vec::new(),
        withheld_unchecked: Vec::new(),
    };
    // The reasons are already said: the human view does not repeat
    // them, and the record carries the cause.
    if session.options.json {
        let _ = writeln!(stdout, "{}", outcome.summary.to_json());
        let _ = stdout.flush();
    }
    let quiet = Options {
        json: false,
        ..session.options.clone()
    };
    let mut silent = outcome.clone();
    if silent.summary.cause == Some(Cause::NoTasks) {
        silent.summary.cause = None;
    }
    emit(
        &Session {
            options: &quiet,
            ..*session
        },
        &silent,
        &[],
        &redactor,
        stdout,
        stderr,
    );
    outcome
}

fn refuse_plan(
    session: &Session<'_>,
    plan: &Plan,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Outcome {
    let usage = plan.errors.iter().any(plan::PlanError::is_usage);
    refuse(
        session,
        &plan.skips,
        plan.errors
            .iter()
            .map(|error| (codes::of_plan_error(error), error.to_string()))
            .collect(),
        if usage {
            Cause::Usage
        } else {
            Cause::MapInvalid
        },
        EXIT_USAGE,
        stdout,
        stderr,
    )
}

/// Runs a plan and reports it: records to `stdout` (with `--json`), the
/// human view to `stderr`.
///
/// For `fix`, the plan's write forms run first; then the check forms
/// are planned over the same request, over the tree as the write forms
/// left it where [`Session::reindex`] reads it, and run, and that
/// re-check is the verdict.
pub fn run(
    session: &Session<'_>,
    plan: &Plan,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Outcome {
    let outcome = run_plan(session, plan, stdout, stderr);
    // The run's tasks have let their caches go: the store is kept to its
    // bound now, the caches they used last, as the most recently used.
    if !plan.errors.is_empty() {
        return outcome;
    }
    let _ = session.store.maintain(&[]);
    outcome
}

fn run_plan(
    session: &Session<'_>,
    plan: &Plan,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Outcome {
    signals::install();
    let _active = signals::Active::enter();
    let Session {
        decls,
        index,
        store,
        options,
        ..
    } = *session;
    if !plan.errors.is_empty() {
        return refuse_plan(session, plan, stdout, stderr);
    }
    // A fix whose `--only` named built-in tasks alone checks nothing
    // again: those tasks are the run.
    let recheck = (session.request.verb == Verb::Fix && !options.prelude_only).then(|| {
        let mut request = session.request.clone();
        request.verb = Verb::Check;
        (plan::plan(decls, index, &request), request)
    });
    if let Some((recheck, _)) = &recheck
        && !recheck.errors.is_empty()
    {
        return refuse_plan(session, recheck, stdout, stderr);
    }
    let repo = std::fs::canonicalize(session.repo_root)
        .unwrap_or_else(|_| session.repo_root.to_path_buf());
    let scratch = match scratch::Scratch::create(
        options.scratch_base.as_deref(),
        &repo,
        &options.env,
        options.keep_scratch,
    ) {
        Ok(scratch) => scratch,
        Err(error) => {
            return refuse(
                session,
                &plan.skips,
                vec![(
                    &diagnostics::SPAWN_FAILED,
                    format!("no scratch directory: {error}"),
                )],
                Cause::SpawnFailed,
                3,
                stdout,
                stderr,
            );
        }
    };

    // Provision: between plan and execution.
    let planned: Vec<&Task> = plan
        .tasks
        .iter()
        .chain(recheck.iter().flat_map(|(recheck, _)| &recheck.tasks))
        .collect();
    let tools = engine::provision(decls, store, &planned, options.max_tools);
    let mut notes = options.notes.clone();
    notes.extend(scratch.notes.iter().cloned());
    notes.extend(engine::unlooked(&tools));
    if let Err(error) = store.write_lock() {
        let _ = writeln!(
            stderr,
            "{}",
            diagnostics::render(
                diagnostics::Level::Warning,
                &diagnostics::TOOL_LOCK_UNWRITABLE,
                &format!("the local tool lock was not written: {}", error.message),
                &store.lock_path().to_string_lossy(),
                None,
            )
        );
    }
    let mut request = session.request.clone();
    resolve_tools(&mut request, store, &tools);
    let mut roots = vec![repo.to_string_lossy().into_owned()];
    for spelling in [
        session.repo_root.to_string_lossy().into_owned(),
        session.request.repo_root.clone(),
    ] {
        if !spelling.is_empty() && !roots.contains(&spelling) {
            roots.push(spelling);
        }
    }
    let limits = proc::Limits {
        spill: options.spill_limit,
        read: options.output_limit,
        grace: options.grace,
        linger: options.linger,
    };
    let vault = secrets::Vault::new(decls, options, store, &repo, &scratch, limits);
    // What each process of the run prints is kept in the store, so a
    // reader can see it after the run has ended.
    let outputs = outputs::Outputs::new(
        outputs::parent(store.root()),
        serde_json::Map::from_iter([
            (
                "verb".to_owned(),
                session.request.verb.as_str().to_owned().into(),
            ),
            (
                "repository".to_owned(),
                repo.to_string_lossy().into_owned().into(),
            ),
            ("relmap".to_owned(), env!("CARGO_PKG_VERSION").into()),
        ]),
    );
    // A fix checks, runs only the fixers the check calls for, and
    // re-checks what they may have changed, each pass told what the
    // earlier ones finished. A caller with finished tasks of its own
    // keeps the plain order.
    let staged_fix = recheck.is_some() && options.earlier.is_none();
    let collected = Arc::new(Earlier::collecting());
    let reading_options = Options {
        earlier: Some(Arc::clone(&collected)),
        ..options.clone()
    };
    let writing_options: Options;
    let rechecking_options: Options;
    // The index the re-check plans over once the fixers changed the
    // tree; it outlives the context that borrows it.
    let mut reread: Option<Box<dyn Index + Send + Sync>> = None;
    let mut cx = exec::Cx {
        decls,
        index,
        store,
        options,
        request,
        repo: repo.clone(),
        roots,
        scratch: &scratch,
        tools,
        // What an earlier run of the invocation captured is there for
        // the tasks that take its finished tasks over.
        captures: Mutex::new(
            options
                .earlier
                .as_ref()
                .map(|earlier| earlier.captures())
                .unwrap_or_default(),
        ),
        notes: Mutex::new(notes),
        limits,
        vault: &vault,
        evidence: options.evidence.as_deref(),
        outputs: Some(&outputs),
        providers: providers::State::default(),
        reindex: session.reindex,
        after_writes: BTreeSet::new(),
    };
    // With the tools known, arguments that wait for a probed fact or a
    // tool's path expand.
    let expand = |cx: &exec::Cx<'_>, tasks: &[Task]| -> Vec<Task> {
        tasks
            .iter()
            .map(|task| {
                plan::with_members(decls, cx.index, &cx.request, task, task.members.clone())
            })
            .collect()
    };

    // A reading pass must leave the tree as it was: a check, a test
    // run (unless the caller guards it), and a fix's check and re-check.
    // A fix's writing pass, an install and a run write by design.
    let arm = || options.tree_guard.as_ref().and_then(|TreeGuard(arm)| arm());
    let mut guarded: Vec<(TaskRecord, Vec<Finding>)> = Vec::new();
    let mut fix_tasks: Vec<Task> = plan.tasks.clone();
    // The fixers a fix leaves out, their check having found nothing.
    let mut left_out: Vec<String> = Vec::new();
    let mut read_first: Option<(engine::PassOutput, Vec<(Task, exec::Finished)>)> = None;
    if staged_fix && let Some((recheck_plan, _)) = &recheck {
        cx.options = &reading_options;
        cx.request.verb = Verb::Check;
        let guard = arm();
        let read = engine::run_pass(&cx, expand(&cx, &recheck_plan.tasks));
        collected.close();
        cx.request.verb = Verb::Fix;
        if let Some(verdict) = guard
            && let Some(changed) = verdict()
        {
            guarded.push(suspected(changed, &recheck_plan.tasks, &read.records));
        }
        let finished = collected.finished();
        let called = fixers_called_for(&plan.tasks, &finished, session.reindex.is_some());
        cx.after_writes = called.after_writes.iter().cloned().collect();
        left_out = called.left_out;
        let kept = called.kept;
        fix_tasks = if signals::interrupted() {
            Vec::new()
        } else {
            kept
        };
        // What the first check finished is taken, not run again, where
        // the write pass plans the same task as a gate or prerequisite.
        writing_options = Options {
            earlier: Some(Arc::new(Earlier::closed(collected.finished()))),
            ..options.clone()
        };
        cx.options = &writing_options;
        read_first = Some((read, finished));
    }
    let guards_first = match session.request.verb {
        Verb::Check => true,
        // A work run places its work tests in the tree and takes them
        // out again; the caller guards it where it hands cases to a
        // suite.
        Verb::Test => options.postlude.is_none() && session.request.work.is_none(),
        _ => false,
    };
    let first_guard = if guards_first { arm() } else { None };
    let first = if read_first.is_some() && fix_tasks.is_empty() {
        engine::PassOutput {
            records: Vec::new(),
            findings: Vec::new(),
            peak: 0,
        }
    } else {
        engine::run_pass(&cx, expand(&cx, &fix_tasks))
    };
    if let Some(earlier) = &options.earlier {
        earlier.keep_captures(&cx.captures);
    }
    let mut tasks = first.records;
    let mut findings = first.findings;
    // A fixer left out runs where a fixer before it wrote what it takes.
    left_out.retain(|id| !tasks.iter().any(|record| &record.id == id));
    if !left_out.is_empty() {
        cx.note(format!(
            "fix: {} fixer(s) not run, their check found nothing to fix: {}",
            left_out.len(),
            shown(&left_out)
        ));
    }
    let mut skips = plan.skips.clone();
    let mut unselected = plan.unselected.clone();
    let mut peak = first.peak;
    if let Some(verdict) = first_guard
        && let Some(changed) = verdict()
    {
        guarded.push(suspected(changed, &plan.tasks, &tasks));
    }
    // An interrupted fix still reports what its first check found.
    if let Some((recheck, request)) = recheck
        && (!signals::interrupted() || read_first.is_some())
    {
        cx.request.verb = request.verb;
        let written: BTreeSet<String> = tasks
            .iter()
            .flat_map(|record| record.changed.iter().cloned())
            .collect();
        // The fixers changed the tree: the re-check is planned again
        // over it as it is now, so a file a fixer removed is no member
        // of a check and a file it created is one.
        let recheck = match session.reindex {
            Some(reindex) if !written.is_empty() => {
                let Some(fresh) = reindex() else {
                    release_before_refusal(&vault, stderr);
                    return refuse(
                        session,
                        &plan.skips,
                        Vec::new(),
                        Cause::MapInvalid,
                        EXIT_USAGE,
                        stdout,
                        stderr,
                    );
                };
                let replanned = plan::plan(decls, &*fresh, &request);
                if !replanned.errors.is_empty() {
                    release_before_refusal(&vault, stderr);
                    return refuse_plan(session, &replanned, stdout, stderr);
                }
                // A tool only the new plan's tasks use is provisioned now.
                let unprovisioned: Vec<&Task> = replanned
                    .tasks
                    .iter()
                    .filter(|task| {
                        let options = store.options_with(&task.options);
                        exec::tool_names(decls, task)
                            .into_iter()
                            .any(|name| !cx.tools.contains_key(&(name, options.clone())))
                    })
                    .collect();
                if !unprovisioned.is_empty() {
                    let more = engine::provision(decls, store, &unprovisioned, options.max_tools);
                    cx.tools.extend(more);
                    resolve_tools(&mut cx.request, store, &cx.tools);
                }
                cx.index = &**reread.insert(fresh);
                replanned
            }
            _ => recheck,
        };
        let second = match read_first {
            // Nothing was written: the first check is the verdict.
            Some((read, _)) if written.is_empty() => read,
            Some((read, finished)) => {
                // What no write can have changed is taken over from the
                // first check; the rest runs again.
                let untouched: Vec<(Task, exec::Finished)> = finished
                    .into_iter()
                    .filter(|(task, _)| untouched(task, &written))
                    .collect();
                peak = peak.max(read.peak);
                rechecking_options = Options {
                    earlier: Some(Arc::new(Earlier::closed(untouched))),
                    ..options.clone()
                };
                cx.options = &rechecking_options;
                let guard = arm();
                let second = engine::run_pass(&cx, expand(&cx, &recheck.tasks));
                if let Some(verdict) = guard
                    && let Some(changed) = verdict()
                {
                    guarded.push(suspected(changed, &recheck.tasks, &second.records));
                }
                second
            }
            None => {
                let guard = arm();
                let second = engine::run_pass(&cx, expand(&cx, &recheck.tasks));
                if let Some(verdict) = guard
                    && let Some(changed) = verdict()
                {
                    guarded.push(suspected(changed, &recheck.tasks, &second.records));
                }
                second
            }
        };
        tasks.extend(second.records);
        // The re-check is the verdict: what the gates of the write pass
        // found is superseded by it.
        findings = second.findings;
        peak = peak.max(second.peak);
        for skip in recheck.skips {
            if !skips.contains(&skip) {
                skips.push(skip);
            }
        }
        for path in recheck.unselected {
            if !unselected.contains(&path) {
                unselected.push(path);
            }
        }
    }

    // What the caller checked before the plan comes first.
    for (record, found) in options.prelude.iter().rev() {
        tasks.insert(0, record.clone());
        findings.extend(found.iter().cloned());
    }
    for (record, found) in guarded {
        tasks.push(record);
        findings.extend(found);
    }
    // What the caller checks once everything ran comes last.
    if let Some(Postlude(check)) = &options.postlude
        && let Some((record, found)) = check()
    {
        tasks.push(record);
        findings.extend(found);
    }
    // A suite whose action made no task: its selected cases did not
    // run, whatever kept the action back.
    let mut unrun: Vec<run_model::cases::CaseRecord> = Vec::new();
    for (action, suite) in &session.request.suites {
        if plan.tasks.iter().any(|task| &task.action == action) {
            continue;
        }
        let reason = skips
            .iter()
            .find(|skip| &skip.action == action)
            .map(|skip| Cause::Skip(skip.reason.clone()));
        for batch in &suite.batches {
            let mut records = run_model::cases::unrun(batch, "", reason.as_ref());
            for record in &mut records {
                record.batch = None;
            }
            unrun.extend(records);
        }
    }
    let batch_skipped = unrun
        .iter()
        .chain(tasks.iter().flat_map(|task| &task.cases))
        .any(|case| case.reason.as_deref() == Some("batch-skipped"));
    // The cases the caller could make no batch for.
    let unplanned = options.cases.as_ref().and_then(|cases| {
        unrun.extend(cases.unrun.iter().cloned());
        cases.unrun_cause.clone()
    });
    let mut case_input = verdict::CaseInput {
        selection: options
            .cases
            .as_ref()
            .and_then(|cases| cases.selection.clone()),
        unrun: batch_skipped.then_some(Cause::BatchSkipped).or(unplanned),
        empty: options.cases.as_ref().is_some_and(|cases| cases.empty),
        extra: Vec::new(),
    };
    let suites = options
        .cases
        .as_ref()
        .map(|cases| suite_records(cases, &tasks, &unrun))
        .unwrap_or_default();
    if let Some(cases) = &options.cases {
        case_input.extra = summary_extra(cases, options, &tasks, &unrun);
        case_input
            .extra
            .push(("plan_id".to_owned(), format!("\"{}\"", plan_id(plan))));
    }

    // An allowed prominent skip is only listed and stops withholding
    // the verdict. A skip leaving the request unverifiable (no tool, no
    // install, a failed prerequisite) is never allowed.
    let allowed = |reason: &mut SkipReason| {
        if reason.prominent()
            && !matches!(
                reason,
                SkipReason::ToolMissing
                    | SkipReason::ToolUnusable
                    | SkipReason::ToolPinMismatch
                    | SkipReason::NeedsInstall
                    | SkipReason::PrerequisiteFailed
            )
            && options
                .allow_skip
                .iter()
                .any(|name| name == reason.as_str())
        {
            *reason = SkipReason::Declared(reason.as_str().to_owned());
        }
    };
    for skip in &mut skips {
        allowed(&mut skip.reason);
    }
    for task in &mut tasks {
        if let Some(Cause::Skip(reason)) = &mut task.cause {
            allowed(reason);
        }
    }
    // Files of the request that no action in effect selects are checked
    // by nothing: said beside the verdict, which they change only where
    // the map's policy has them withhold it.
    let unchecked = matches!(session.request.verb, Verb::Check | Verb::Fix)
        .then(|| run_model::plan::unselected_files(decls, cx.index, &session.request.scope));
    let verdict = verdict::derive(RunInput {
        tasks: &tasks,
        findings,
        skips: &skips,
        unselected: &unselected,
        vacuous_work: plan
            .work_rows
            .iter()
            .filter(|row| row.reason.is_none())
            .count(),
        skipped_work: plan
            .work_rows
            .iter()
            .filter(|row| row.reason.is_some())
            .count(),
        work: session.request.work.as_ref().map(|work| work.scope(&tasks)),
        hook: options.hook,
        interrupted: signals::interrupted(),
        fail_on: options.fail_on.or(decls.fail_on),
        map_local: &decls.map_local,
        cases: case_input,
        test_tasks: plan
            .tasks
            .iter()
            .filter(|task| {
                task.kind == run_model::model::ActionKind::Test
                    && task.role == run_model::plan::Role::Requested
            })
            .map(|task| task.id.clone())
            .collect(),
        unchecked: unchecked.as_ref().map(Vec::len),
        withhold_unchecked: options.withhold_unchecked,
        // Only a `disable` in the map counts: a `default=off` action
        // named and not enabled is skipped as disabled too, and is not.
        disabled_only: session.request.verb == Verb::Test
            && session.request.work.is_none()
            && skips.iter().all(|skip| {
                skip.reason == SkipReason::Disabled
                    && decls
                        .actions
                        .get(&skip.action)
                        .is_some_and(|resolved| resolved.disabled)
            }),
        // An action declared default=off and named but not enabled is
        // skipped as disabled too, though the map did not take it out:
        // what was asked for did not run.
        no_committed_tests: session.request.verb == Verb::Test
            && session.request.work.is_none()
            && decls.no_committed_tests
            && skips.iter().all(|skip| {
                skip.reason != SkipReason::Disabled
                    || decls
                        .actions
                        .get(&skip.action)
                        .is_some_and(|resolved| resolved.disabled)
            }),
    });
    let mut notes = cx
        .notes
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // What sources minted is released now, whether the run ended or was
    // interrupted; a release that fails is a warning.
    let mut warnings = vault.release();
    // What the secret sources cost the process so far, held to the
    // map's budget.
    let spending = secrets::spending();
    notes.extend(spending.note);
    warnings.extend(spending.warning);
    notes.extend(
        vault
            .notes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .drain(..),
    );
    if options.env_mode == EnvMode::Inherit
        && let Some(note) = vault.withheld_note()
    {
        notes.push(note);
    }
    let (untargeted, unselected_only): (Vec<&plan::Unchecked>, Vec<&plan::Unchecked>) = unchecked
        .iter()
        .flatten()
        .partition(|file| !file.untargeted.is_empty());
    if !unselected_only.is_empty() {
        let shown: Vec<&str> = unselected_only
            .iter()
            .take(5)
            .map(|file| file.path.as_str())
            .collect();
        notes.push(format!(
            "{} file(s) of the request are selected by no action in effect, so nothing checked them: {}{}; `relmap plan {} --explain` says what each action leaves out",
            unselected_only.len(),
            shown.join(", "),
            if unselected_only.len() > shown.len() { " …" } else { "" },
            session.request.verb.as_str(),
        ));
    }
    if !untargeted.is_empty() {
        let shown: Vec<String> = untargeted
            .iter()
            .take(5)
            .map(|file| {
                let by: Vec<String> = file
                    .untargeted
                    .iter()
                    .map(|(action, kind)| format!("{action}: no {kind}"))
                    .collect();
                format!("{} ({})", file.path, by.join(", "))
            })
            .collect();
        notes.push(format!(
            "{} file(s) of the request lie under no target of an action that selects them, so that action left them unchecked: {}{}",
            untargeted.len(),
            shown.join(", "),
            if untargeted.len() > shown.len() { " …" } else { "" },
        ));
    }
    let redactor = vault.redactor();
    drop(vault);
    if outputs.kept() {
        notes.push(format!(
            "each task's output is kept in {}; `relmap store log {}` lists it",
            outputs.root().display(),
            outputs.id()
        ));
    }
    let kept = scratch.kept().then(|| scratch.root().to_path_buf());
    if let Some(path) = &kept {
        notes.push(format!("scratch kept at {}", path.display()));
    }
    drop(scratch);
    let outcome = Outcome {
        tasks,
        findings: verdict.findings,
        summary: {
            let mut summary = verdict.summary;
            if let Some(json) = spending.json {
                summary.extra.push(("secret_sources".to_owned(), json));
            }
            summary
        },
        peak_slots: peak,
        scratch: kept,
        notes,
        warnings,
        work: plan.work_rows.clone(),
        unrun,
        suites,
        withheld_unchecked: if options.withhold_unchecked && !options.hook {
            unchecked.unwrap_or_default()
        } else {
            Vec::new()
        },
    };
    emit(session, &outcome, &unselected, &redactor, stdout, stderr);
    // Each task and skip that withholds the verdict, with why: the run
    // log says what the error report said of it.
    let withholding: Vec<serde_json::Value> = outcome
        .tasks
        .iter()
        .filter(|task| match (&task.status, &task.cause) {
            (TaskStatus::Error | TaskStatus::Unverified, _) => true,
            (TaskStatus::Skipped, Some(Cause::Skip(reason))) => reason.prominent(),
            _ => false,
        })
        .map(|task| {
            serde_json::json!({
                "id": task.id,
                "cause": task.cause.as_ref().map(Cause::as_str),
                "detail": task.detail.as_deref().map(|detail| redactor.text(detail)),
            })
        })
        .chain(
            outcome
                .summary
                .skipped
                .iter()
                .filter(|skip| skip.reason.prominent())
                .map(|skip| {
                    serde_json::json!({
                        "id": skip.id,
                        "cause": skip.reason.as_str(),
                        "detail": redactor.text(&skip.evidence),
                    })
                }),
        )
        .collect();
    outputs.finish(&redactor.text(&outcome.summary.to_json()), &withholding);
    if let Some(evidence) = &options.evidence {
        for case in &outcome.unrun {
            evidence.journal(&redactor.text(&case.to_json()));
        }
        for suite in &outcome.suites {
            evidence.journal(&redactor.text(suite));
        }
        for finding in &outcome.findings {
            evidence.journal(&redactor.text(&finding.to_json()));
        }
        let summary = redactor.text(&outcome.summary.to_json());
        evidence.journal(&summary);
        let _ = evidence.finish(&summary);
    }
    outcome
}

/// What sources minted is released when a run is refused after its
/// write pass; a release that fails is a warning.
fn release_before_refusal(vault: &secrets::Vault<'_>, stderr: &mut dyn Write) {
    let redactor = vault.redactor();
    for warning in vault.release() {
        let _ = writeln!(stderr, "{}", redactor.text(&warning));
    }
}

/// Gives `request` the facts and paths of the tools as the request
/// resolves them.
fn resolve_tools(
    request: &mut PlanRequest,
    store: &Store,
    tools: &std::collections::BTreeMap<exec::ToolKey, exec::ToolState>,
) {
    let given = store.options_with(&Default::default());
    for ((name, options), state) in tools {
        if *options != given {
            continue;
        }
        if let Ok(resolved) = state {
            request.facts.insert(name.clone(), resolved.facts.clone());
            if let Some(exe) = resolved.exe() {
                request
                    .tools
                    .insert(name.clone(), exe.to_string_lossy().into_owned());
            }
            for (bin, path) in &resolved.bins {
                request.bins.insert(
                    (name.clone(), bin.clone()),
                    path.to_string_lossy().into_owned(),
                );
            }
        }
    }
}

/// What a fix's write pass runs after its first check.
struct CalledFor {
    /// The tasks to run, in plan order.
    kept: Vec<Task>,
    /// The fixers whose check found nothing to fix.
    left_out: Vec<String>,
    /// The fixers of `left_out` that are kept all the same, to run over
    /// what the fixers before them write, should they write any of it.
    after_writes: Vec<String>,
}

/// The fixers whose group did not check clean, with what they need or
/// are gated by. Where writers are planned anew (`replanned`), one left
/// out after one kept is kept, to run over what they wrote.
fn fixers_called_for(
    fix_tasks: &[Task],
    checked: &[(Task, exec::Finished)],
    replanned: bool,
) -> CalledFor {
    let called_for = |fixer: &Task| {
        let mut counterparts = checked
            .iter()
            .filter(|(task, _)| task.action == fixer.action && task.group == fixer.group)
            .peekable();
        counterparts.peek().is_none()
            || counterparts.any(|(_, finished)| finished.result.status != TaskStatus::Clean)
    };
    let mut left_out = Vec::new();
    let mut after_writes = Vec::new();
    let mut wanted: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&Task> = Vec::new();
    let mut writer_called = false;
    for task in fix_tasks {
        if task.role != plan::Role::Requested {
            continue;
        }
        if task.writer && !called_for(task) {
            left_out.push(task.id.clone());
            if !(replanned && writer_called) {
                continue;
            }
            after_writes.push(task.id.clone());
        } else if task.writer {
            writer_called = true;
        }
        if wanted.insert(task.id.as_str()) {
            stack.push(task);
        }
    }
    while let Some(task) = stack.pop() {
        for id in task.needs.iter().chain(&task.gated_by) {
            if let Some(dep) = fix_tasks.iter().find(|other| &other.id == id)
                && wanted.insert(dep.id.as_str())
            {
                stack.push(dep);
            }
        }
    }
    let kept = fix_tasks
        .iter()
        .filter(|task| wanted.contains(task.id.as_str()))
        .cloned()
        .collect();
    CalledFor {
        kept,
        left_out,
        after_writes,
    }
}

/// Whether the fixers' writes cannot have changed a check task's
/// verdict: only a format of exactly the files it read (and its
/// configuration) leaves the first check standing.
fn untouched(task: &Task, written: &BTreeSet<String>) -> bool {
    if written.is_empty() {
        return true;
    }
    if task.writer
        || task.mode != plan::Mode::Normal
        || task.kind != run_model::model::ActionKind::Format
        || !matches!(
            task.on,
            run_model::model::On::Files | run_model::model::On::Dirs
        )
    {
        return false;
    }
    let read = |path: &str| written.contains(path);
    !(task.members.iter().chain(task.extent.iter()).any(|member| {
        written
            .iter()
            .any(|path| exec::holds(task.on, member, path))
    }) || task.config.as_deref().is_some_and(read)
        || task.claims.values().flatten().any(|path| read(path)))
}

fn shown(ids: &[String]) -> String {
    let some: Vec<&str> = ids.iter().take(6).map(String::as_str).collect();
    if ids.len() > some.len() {
        format!("{} and {} more", some.join(", "), ids.len() - some.len())
    } else {
        some.join(", ")
    }
}

/// The guard's record of a reading pass that changed the tree, naming
/// the tasks that could have written each path. Tasks run side by
/// side, so these are suspects, not a culprit.
fn suspected(
    (mut record, found): (TaskRecord, Vec<Finding>),
    tasks: &[Task],
    records: &[TaskRecord],
) -> (TaskRecord, Vec<Finding>) {
    let ran: BTreeSet<&str> = records
        .iter()
        .filter(|record| record.status != run_model::status::TaskStatus::Skipped)
        .map(|record| record.id.as_str())
        .collect();
    let mut named: Vec<&str> = Vec::new();
    for path in &record.changed {
        let candidates: Vec<&Task> = tasks
            .iter()
            .filter(|task| ran.contains(task.id.as_str()))
            .filter(|task| run_model::glob::under(path, &task.group))
            .collect();
        let given: Vec<&Task> = candidates
            .iter()
            .copied()
            .filter(|task| {
                task.members
                    .iter()
                    .any(|member| run_model::glob::under(path, member))
            })
            .collect();
        for task in if given.is_empty() { candidates } else { given } {
            if !named.contains(&task.id.as_str()) {
                named.push(task.id.as_str());
            }
        }
    }
    if !named.is_empty() {
        let shown: Vec<&str> = named.iter().take(4).copied().collect();
        let more = if named.len() > shown.len() {
            format!(" and {} more", named.len() - shown.len())
        } else {
            String::new()
        };
        let detail = record.detail.take().unwrap_or_default();
        record.detail = Some(format!(
            "{detail} (written while {}{more} ran over it)",
            shown.join(", ")
        ));
    }
    (record, found)
}

/// The `suite` record of each candidate suite: what was known of it
/// before the run, and how many of its cases were handed over, begun
/// and reported.
fn suite_records(
    cases: &CasesContext,
    tasks: &[TaskRecord],
    unrun: &[run_model::cases::CaseRecord],
) -> Vec<String> {
    cases
        .suites
        .iter()
        .map(|suite| {
            let mut counts = run_model::cases::CaseCounts::default();
            let mut started = 0;
            for task in tasks
                .iter()
                .filter(|task| task.suite.as_deref() == Some(suite.suite.as_str()))
            {
                counts.add(task.case_counts);
                started += task.started;
                if suite.opaque {
                    counts.dispatched += task.cases.len() as u64;
                }
            }
            let stranded = unrun
                .iter()
                .filter(|case| case.suite == suite.suite)
                .count() as u64;
            let mut record = format!(
                "{{\"type\":\"suite\",\"suite\":{},\"action\":{}",
                serde_json::Value::String(suite.suite.clone()),
                serde_json::Value::String(suite.action.clone())
            );
            for (key, json) in &suite.record {
                record.push_str(&format!(",{}:{json}", serde_json::Value::String(key.clone())));
            }
            record.push_str(&format!(
                ",\"counts\":{{\"discovered\":{},\"selected\":{},\"unaffected\":{},\"excluded\":{},\"unresolved\":{},\"dispatched\":{},\"started\":{started},\"completed\":{},\"not_run\":{}}}}}",
                suite.discovered,
                suite.selected,
                suite.unaffected,
                suite.excluded,
                suite.unresolved,
                counts.dispatched,
                counts.completed(),
                counts.not_run + stranded,
            ));
            record
        })
        .collect()
}

/// The identity of a plan: a digest over its tasks in plan order, each
/// with the members it is given and, for a batch, the units and cases
/// it hands its engine. Two plans with one identity run the same
/// things; where a tool was found is no part of it.
pub fn plan_id(plan: &Plan) -> String {
    let mut digest = blake3::Hasher::new();
    for task in &plan.tasks {
        let batch = task.batch.as_ref().map(|batch| {
            serde_json::json!([
                batch.suite,
                batch.key,
                batch.units,
                batch
                    .cases
                    .iter()
                    .map(|case| serde_json::json!([case.id, case.selected, case.origin]))
                    .collect::<Vec<_>>(),
                batch.opaque,
                batch.order,
            ])
        });
        digest.update(
            serde_json::json!([
                task.id,
                task.action,
                task.form.as_str(),
                task.members,
                batch
            ])
            .to_string()
            .as_bytes(),
        );
        digest.update(b"\n");
    }
    format!("blake3:{}", digest.finalize().to_hex())
}

/// The members a run over suites adds to its summary: what the caller
/// knew of the selection, then what the cases came to and where the
/// evidence is.
fn summary_extra(
    cases: &CasesContext,
    options: &Options,
    tasks: &[TaskRecord],
    unrun: &[run_model::cases::CaseRecord],
) -> Vec<(String, String)> {
    let mut counts = run_model::cases::CaseCounts::default();
    for task in tasks {
        counts.add(task.case_counts);
    }
    counts.not_run += unrun.len() as u64;
    let mut extra = cases.summary.clone();
    extra.push((
        "execution".to_owned(),
        format!("{{\"cases\":{}}}", counts.to_json()),
    ));
    let unreconciled: Vec<serde_json::Value> = cases
        .suites
        .iter()
        .filter(|suite| suite.opaque)
        .map(|suite| serde_json::Value::String(suite.suite.clone()))
        .collect();
    extra.push((
        "unreconciled_suites".to_owned(),
        serde_json::Value::Array(unreconciled).to_string(),
    ));
    match &options.evidence {
        Some(evidence) => {
            extra.push((
                "run_id".to_owned(),
                serde_json::Value::String(evidence.id().to_owned()).to_string(),
            ));
            extra.push((
                "evidence".to_owned(),
                serde_json::Value::String(evidence.root().to_string_lossy().into_owned())
                    .to_string(),
            ));
        }
        None => extra.push(("evidence".to_owned(), "\"none\"".to_owned())),
    }
    // What the engines said of their standing checks: each check a
    // batch reported, and each opt-out from one, with its reason.
    let mut checks: Vec<serde_json::Value> = Vec::new();
    let mut opt_outs: Vec<serde_json::Value> = Vec::new();
    for task in tasks {
        let Some(suite) = &task.suite else { continue };
        for check in &task.said.checks {
            let mut record = check.to_value();
            record["suite"] = suite.clone().into();
            record["batch"] = task.id.clone().into();
            checks.push(record);
            for (case, reason) in &check.opt_outs {
                opt_outs.push(serde_json::json!({
                    "suite": suite,
                    "check": check.name,
                    "case": case,
                    "reason": reason,
                }));
            }
        }
        for case in &task.cases {
            for sub in &case.sub {
                if matches!(sub.status.as_str(), "not-run" | "skipped") {
                    opt_outs.push(serde_json::json!({
                        "suite": suite,
                        "check": sub.name,
                        "case": case.case,
                        "reason": sub.reason,
                    }));
                }
            }
        }
    }
    extra.push((
        "standing".to_owned(),
        serde_json::json!({ "checks": checks, "opt_outs": opt_outs }).to_string(),
    ));
    extra
}

/// The soft limit on the stack of this process, in bytes: what the
/// platform sizes the space for a child's arguments by. `None` when it
/// is unlimited.
pub fn stack_limit() -> Option<u64> {
    rustix::process::getrlimit(rustix::process::Resource::Stack).current
}

/// Standard error as it was before [`redirect_stderr`]; dropping it
/// puts it back.
pub struct SavedStderr(std::os::fd::OwnedFd);

impl Drop for SavedStderr {
    fn drop(&mut self) {
        let _ = rustix::stdio::dup2_stderr(&self.0);
    }
}

/// Point this process's standard error at `file` until the returned
/// value is dropped. `None` when it cannot be done.
pub fn redirect_stderr(file: &std::fs::File) -> Option<SavedStderr> {
    use std::io::Write as _;
    let _ = std::io::stderr().flush();
    let saved = rustix::io::dup(rustix::stdio::stderr()).ok()?;
    rustix::stdio::dup2_stderr(file).ok()?;
    Some(SavedStderr(saved))
}
