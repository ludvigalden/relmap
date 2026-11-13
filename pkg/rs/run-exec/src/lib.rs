//! Runs a plan.
//!
//! This is the only place run actions are spawned. [`run`] takes a plan
//! (from `run-model`), a tool store and options, and:
//!
//! 1. provisions the tools of every planned task (a tool that cannot be
//!    had is a prominent skip of the tasks that use it);
//! 2. fills the arguments only the executor knows (tool paths, probed
//!    facts, captured values, the scratch directory);
//! 3. runs the tasks phase by phase, bounded by `--max-tools` weighted
//!    by `slots`, with `exclusive` keys, prerequisites on demand, and
//!    gates narrowing or withholding what follows them;
//! 4. spawns each task directly (never through a shell) in its own
//!    process group, with a constructed environment, a time limit, and
//!    both output streams captured without bound on what the tool may
//!    print;
//! 5. for the forms that write, accounts for every write: content
//!    hashes before and after, restoration of what was not the task's
//!    to change, and a re-run of the read forms as the verdict;
//! 6. reports through the record types of `run-model`: JSON lines on
//!    stdout when asked, the human view on stderr, the summary last.
//!
//! SIGINT, SIGTERM and SIGHUP end a run in an orderly way; see
//! [`signals`].

mod engine;
mod env;
mod exec;
pub mod options;
pub mod proc;
pub mod scratch;
pub mod signals;
pub mod tree;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use run_model::codes;
use run_model::index::Index;
use run_model::model::Decls;
use run_model::plan::{self, Plan, PlanRequest, Task, Verb};
use run_model::record::{Counts, Finding, SummaryRecord, TaskRecord, TestCounts};
use run_model::render;
use run_model::status::{Cause, RunState, Skip, SkipReason};
use run_model::verdict::{self, EXIT_USAGE, RunInput};
use tool_store::Store;

pub use options::{EnvMode, Options, Timeouts};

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
}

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
}

impl Outcome {
    /// The process exit code.
    pub fn exit(&self) -> u8 {
        self.summary.exit
    }
}

fn emit(
    session: &Session<'_>,
    outcome: &Outcome,
    unselected: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) {
    let options = session.options;
    if options.json {
        for task in &outcome.tasks {
            let _ = writeln!(stdout, "{}", task.to_json());
        }
        for finding in &outcome.findings {
            let _ = writeln!(stdout, "{}", finding.to_json());
        }
        let _ = writeln!(stdout, "{}", outcome.summary.to_json());
        let _ = stdout.flush();
    }
    if !outcome.tasks.is_empty() || !outcome.summary.skipped.is_empty() {
        let _ = write!(
            stderr,
            "{}",
            render::tasks(&outcome.tasks, &outcome.summary.skipped)
        );
    }
    if !outcome.findings.is_empty() {
        let _ = write!(stderr, "\n{}", render::findings(&outcome.findings));
    }
    let problems = render::problems(
        session.decls,
        &outcome.tasks,
        &outcome.summary,
        unselected,
        options.hook,
    );
    if !problems.is_empty() {
        let _ = write!(stderr, "\n{problems}");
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
    for (code, reason) in &reasons {
        let _ = writeln!(
            stderr,
            "{}",
            diagnostics::render(diagnostics::Level::Error, code, reason, "map", None)
        );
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
        },
        peak_slots: 0,
        scratch: None,
        notes: Vec::new(),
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
/// are planned over the same request and run, and that re-check is the
/// verdict.
pub fn run(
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
    let recheck = (session.request.verb == Verb::Fix).then(|| {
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
    let notes = scratch.notes.clone();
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
    for (name, state) in &tools {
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
    let mut roots = vec![repo.to_string_lossy().into_owned()];
    for spelling in [
        session.repo_root.to_string_lossy().into_owned(),
        session.request.repo_root.clone(),
    ] {
        if !spelling.is_empty() && !roots.contains(&spelling) {
            roots.push(spelling);
        }
    }
    let mut cx = exec::Cx {
        decls,
        index,
        store,
        options,
        request,
        repo,
        roots,
        scratch: &scratch,
        tools,
        captures: Mutex::new(Default::default()),
        notes: Mutex::new(notes),
        limits: proc::Limits {
            spill: options.spill_limit,
            read: options.output_limit,
            grace: options.grace,
            linger: options.linger,
        },
    };
    // With the tools known, arguments that wait for a probed fact or a
    // tool's path expand.
    let expand = |cx: &exec::Cx<'_>, tasks: &[Task]| -> Vec<Task> {
        tasks
            .iter()
            .map(|task| plan::with_members(decls, index, &cx.request, task, task.members.clone()))
            .collect()
    };

    let first = engine::run_pass(&cx, expand(&cx, &plan.tasks));
    let mut tasks = first.records;
    let mut findings = first.findings;
    let mut skips = plan.skips.clone();
    let mut unselected = plan.unselected.clone();
    let mut peak = first.peak;
    if let Some((recheck, request)) = recheck
        && !signals::interrupted()
    {
        cx.request.verb = request.verb;
        let second = engine::run_pass(&cx, expand(&cx, &recheck.tasks));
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

    // A prominent skip the caller allows is only listed: it keeps its
    // name and no longer withholds the verdict. A skip that leaves what
    // was asked unverifiable (no tool, no install, a failed
    // prerequisite) is never allowed, whatever the caller says.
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
    let verdict = verdict::derive(RunInput {
        tasks: &tasks,
        findings,
        skips: &skips,
        unselected: &unselected,
        hook: options.hook,
        interrupted: signals::interrupted(),
        fail_on: options.fail_on.or(decls.fail_on),
        map_local: &decls.map_local,
    });
    let mut notes = cx
        .notes
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let kept = scratch.kept().then(|| scratch.root().to_path_buf());
    if let Some(path) = &kept {
        notes.push(format!("scratch kept at {}", path.display()));
    }
    drop(scratch);
    let outcome = Outcome {
        tasks,
        findings: verdict.findings,
        summary: verdict.summary,
        peak_slots: peak,
        scratch: kept,
        notes,
    };
    emit(session, &outcome, &unselected, stdout, stderr);
    outcome
}

/// The soft limit on the stack of this process, in bytes: what the
/// platform sizes the space for a child's arguments by. `None` when it
/// is unlimited.
pub fn stack_limit() -> Option<u64> {
    rustix::process::getrlimit(rustix::process::Resource::Stack).current
}
