//! One task, from its planned form to a record: late arguments filled,
//! the process run, its output interpreted, and for the forms that
//! write, what they wrote accounted for.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use run_model::expand::{self, Arg, Late};
use run_model::fix::{self, WriteScope, Written};
use run_model::gate::GateState;
use run_model::glob::{GlobSet, parent, under};
use run_model::index::Index;
use run_model::model::{ActionKind, Decls, FormName, Format, On, Ref, Stream};
use run_model::outcome::{self, Interpret, Kill, Observed, Reading, TaskResult};
use run_model::plan::{self, Mode, PlanRequest, Task};
use run_model::record::TaskRecord;
use run_model::status::{Cause, SkipReason, TaskStatus};
use tool_store::{Failure, Resolved, Store, Unresolved};

use crate::env::{self, Exposure};
use crate::options::Options;
use crate::proc::{self, Cancel, Echo, Ended, Limits, Spec};
use crate::scratch::{Scratch, TaskDirs};
use crate::secrets::{Refused, TaskFiles, Vault};
use crate::tree::{self, Backup};

/// A tool as provisioning left it: ready, or the skip it causes.
pub(crate) type ToolState = Result<Arc<Resolved>, (SkipReason, String)>;

/// A tool as tasks use it: its name, and the options it is resolved for
/// ([`Store::options_with`]).
pub(crate) type ToolKey = (Ref, BTreeMap<String, String>);

/// What every task of a run shares.
pub(crate) struct Cx<'a> {
    pub decls: &'a Decls,
    pub index: &'a (dyn Index + Sync),
    pub store: &'a Store,
    pub options: &'a Options,
    /// The request, with the facts and paths of the provisioned tools.
    pub request: PlanRequest,
    /// The repository root, canonical.
    pub repo: PathBuf,
    /// Every spelling of the root a tool may print.
    pub roots: Vec<String>,
    pub scratch: &'a Scratch,
    pub tools: BTreeMap<ToolKey, ToolState>,
    /// Values captured from prerequisite output, by action and key.
    pub captures: Mutex<BTreeMap<(Ref, String), String>>,
    /// Remarks for the report.
    pub notes: Mutex<Vec<String>>,
    pub limits: Limits,
    /// The run's secrets.
    pub vault: &'a Vault<'a>,
    /// The run's evidence tree, for a run over suites.
    pub evidence: Option<&'a crate::evidence::Evidence>,
    /// Where each process's output is kept after the run.
    pub outputs: Option<&'a crate::outputs::Outputs>,
    /// What the run knows of its providers and of the host's memory.
    pub providers: crate::providers::State,
    /// Reads the repository's index again, as the tree is now: a writer
    /// that starts after an earlier writer of its pass wrote is planned
    /// over it. `None` where the run has no reader.
    pub reindex: Option<crate::Reindex<'a>>,
    /// The writers of the pass that run only over what the writers
    /// before them wrote: fixers whose check found nothing to fix.
    pub after_writes: BTreeSet<String>,
}

/// An index read again after a writer of the pass wrote.
pub(crate) type Reread = Arc<dyn Index + Send + Sync>;

thread_local! {
    /// The index the task running on this thread was planned over, where
    /// it is not the run's: [`over`] sets it for the task's thread.
    static PLANNED_OVER: RefCell<Option<Reread>> = const { RefCell::new(None) };
}

/// Runs `run` on this thread with `index` as the tree the task reads:
/// what [`Cx::tree`] answers until it returns.
pub(crate) fn over<T>(index: Option<Reread>, run: impl FnOnce() -> T) -> T {
    let previous = PLANNED_OVER.with(|held| held.replace(index));
    let out = run();
    PLANNED_OVER.with(|held| *held.borrow_mut() = previous);
    out
}

/// The index a task reads: the run's, or the one it was planned over.
pub(crate) enum TreeIndex<'a> {
    Run(&'a (dyn Index + Sync)),
    Reread(Reread),
}

impl<'a> std::ops::Deref for TreeIndex<'a> {
    type Target = dyn Index + Sync + 'a;

    fn deref(&self) -> &Self::Target {
        match self {
            TreeIndex::Run(index) => *index,
            TreeIndex::Reread(index) => &**index,
        }
    }
}

impl Cx<'_> {
    /// The index of the tree as the task on this thread was planned over
    /// it: the run's, unless an earlier writer of the pass changed the
    /// tree before the task started.
    pub(crate) fn tree(&self) -> TreeIndex<'_> {
        PLANNED_OVER
            .with(|held| held.borrow().clone())
            .map_or(TreeIndex::Run(self.index), TreeIndex::Reread)
    }

    /// The tool `name` as `task` uses it: resolved for the options its
    /// action fixes, over the request's.
    pub(crate) fn tool(&self, task: &Task, name: &Ref) -> Option<&ToolState> {
        self.tools
            .get(&(name.clone(), self.store.options_with(&task.options)))
    }

    /// The run's threshold: the request's, else the map's.
    pub(crate) fn fail_on(&self) -> Option<run_model::model::Severity> {
        self.options.fail_on.or(self.decls.fail_on)
    }

    /// Writes a finished batch's records to the journal as they are
    /// produced: its task record, then each of its cases.
    pub(crate) fn journal(&self, record: &TaskRecord) {
        let Some(evidence) = self.evidence.filter(|_| record.suite.is_some()) else {
            return;
        };
        let redactor = self.vault.redactor();
        evidence.journal(&redactor.text(&record.to_json()));
        for case in &record.cases {
            evidence.journal(&redactor.text(&case.to_json()));
        }
    }

    pub(crate) fn note(&self, text: String) {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text);
    }
}

/// How a store failure reads as a skip, on one line. The evidence ends
/// with the last line of an installer's that speaks of an error (else
/// its last), where the cause does not hold it, as `it said: LINE`, and the
/// hints in effect of the tool that failed, each as
/// `hint: NS.TOOL: COMMAND`: what would make the host provide it.
pub fn tool_skip(unresolved: &Unresolved) -> (SkipReason, String) {
    let reason = match unresolved.kind {
        Failure::PinMismatch => SkipReason::ToolPinMismatch,
        Failure::Unusable
        | Failure::Declaration
        | Failure::LicenceRefused
        | Failure::PinUnresolved => SkipReason::ToolUnusable,
        Failure::Missing
        | Failure::OfflineRefused
        | Failure::LockMismatch
        | Failure::ChecksumMismatch
        | Failure::StoreCorrupt
        | Failure::InstallFailed
        | Failure::InputUndeclared
        | Failure::BuildFailed
        | Failure::DigestUntrusted
        | Failure::SignatureInvalid
        | Failure::VerifierMissing
        | Failure::NoVersion => SkipReason::ToolMissing,
    };
    // Another process is installing it: it is busy, not missing.
    let reason = if unresolved.busy {
        SkipReason::ResourceBusy
    } else {
        reason
    };
    let evidence = if unresolved.kind.code() == reason.as_str() || unresolved.busy {
        format!("{}: {}", unresolved.tool, unresolved.cause)
    } else {
        format!(
            "{}: {}: {}",
            unresolved.tool,
            unresolved.kind.code(),
            unresolved.cause
        )
    };
    let mut evidence = one_line(&evidence);
    if matches!(
        unresolved.kind,
        Failure::InstallFailed | Failure::BuildFailed
    ) && let Some(said) = last_words(&unresolved.detail)
        && !evidence.contains(said)
    {
        let said: String = said.chars().take(200).collect();
        evidence.push_str(&format!("; it said: {said}"));
    }
    for hint in &unresolved.hints {
        evidence.push_str(&format!("; hint: {}: {}", unresolved.tool, one_line(hint)));
    }
    // What only refusing to install or to fetch kept from it, or an
    // install or a listing of versions that failed, relmap
    // has another go at when asked again.
    let retry = matches!(
        unresolved.kind,
        Failure::InstallFailed | Failure::NoVersion | Failure::OfflineRefused
    );
    if (unresolved.installable || retry) && !unresolved.busy {
        evidence.push_str(&format!(
            "; hint: {}: relmap tools install {}",
            unresolved.tool, unresolved.tool
        ));
    }
    (reason, evidence)
}

/// The last line of an output that speaks of an error, else its last.
fn last_words(output: &str) -> Option<&str> {
    let lines = || {
        output
            .lines()
            .rev()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    lines()
        .find(|line| {
            let line = line.to_ascii_lowercase();
            line.contains("error") || line.contains("fatal")
        })
        .or_else(|| lines().next())
}

/// A text of several lines as one.
fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The tools a task uses: its own, those its arguments name, and those
/// of the adapters that read its output.
pub(crate) fn tool_names(decls: &Decls, task: &Task) -> Vec<Ref> {
    let mut names: Vec<Ref> = task.tool.iter().cloned().collect();
    // The tools `needs-tool` puts on the task's PATH where it holds.
    names.extend(task.tools.iter().cloned());
    for late in task.lates() {
        match late {
            Late::Tool(name) | Late::Bin { tool: name, .. } => names.push(name),
            Late::Fact {
                tool: Some(name), ..
            } => names.push(name),
            _ => {}
        }
    }
    if let Some(action) = decls.action(&task.action) {
        let forms = [&action.check, &action.fix, &action.run];
        for parse in forms.into_iter().flatten().flat_map(|form| &form.parses) {
            if let Some(tool) = decls
                .parsers
                .get(&parse.parser)
                .and_then(|parser| parser.adapter_tool.clone())
            {
                names.push(tool);
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// A finished task.
pub(crate) struct Finished {
    pub record: TaskRecord,
    pub result: TaskResult,
    /// The task was cancelled: its result is not to be used.
    pub discarded: bool,
}

/// What running one form of a task came to.
pub(crate) struct Ran {
    pub(crate) result: TaskResult,
    pub(crate) exit: Option<i32>,
    argv: Vec<String>,
    changed: Vec<String>,
    discarded: bool,
    /// Everything the process wrote to stdout and stderr, kept for a
    /// task whose output goes into the evidence tree.
    pub(crate) streams: Option<(Vec<u8>, Vec<u8>)>,
    /// Whether the process was started at all.
    pub(crate) started: bool,
    /// What the adapters of a protocol-speaking batch printed: records
    /// of the case protocol may be among it.
    pub(crate) adapter: Vec<u8>,
}

impl Ran {
    /// A format check whose inputs are those of one that ended clean:
    /// clean, and not run.
    fn remembered(task: &Task) -> Ran {
        let mut result = TaskResult::new(String::new());
        result.detail = Some("clean on these inputs before: not run again".to_string());
        Ran {
            result,
            exit: Some(0),
            argv: task.argv.iter().map(ToString::to_string).collect(),
            changed: Vec::new(),
            discarded: false,
            streams: None,
            started: false,
            adapter: Vec::new(),
        }
    }

    pub(crate) fn refused(result: TaskResult) -> Ran {
        Ran {
            result,
            exit: None,
            argv: Vec::new(),
            changed: Vec::new(),
            discarded: false,
            streams: None,
            started: false,
            adapter: Vec::new(),
        }
    }
}

struct Launched {
    output: proc::Output,
    argv: Vec<String>,
    kill: Option<Kill>,
    env: BTreeMap<String, String>,
    cwd: PathBuf,
    timeout: Duration,
    /// The files of the task's `as file` secrets, removed with it.
    _files: Option<TaskFiles>,
}

fn at(root: &Path, path: &str) -> PathBuf {
    if path == "." {
        root.to_path_buf()
    } else {
        root.join(path)
    }
}

/// The key of a task's checkout-scoped caches: `work` in a work copy,
/// so the checkout's builds stay its own, and a work project's own
/// directory too, so no two projects share a build.
fn cache_key(task: &Task, root: &Path, repo: &Path) -> Option<String> {
    let work = task.work.as_deref()?;
    if root == repo {
        return None;
    }
    if work.method != run_model::work::PlaceMethod::Project {
        return Some("work".to_owned());
    }
    let dir = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
    Some(format!("work-{}", &dir[..16]))
}

/// Fills the late arguments of a form and runs it. `root` stands for the
/// repository root: the tree itself, or a scratch copy of part of it.
fn launch(
    cx: &Cx<'_>,
    task: &Task,
    argv: &[Arg],
    dirs: &TaskDirs,
    cancel: &Cancel,
    root: &Path,
    stem: &str,
) -> Result<Launched, Box<TaskResult>> {
    let fill = |late: &Late| -> Option<String> {
        let tool = |name: &Ref| cx.tool(task, name).and_then(|state| state.as_ref().ok());
        match late {
            Late::Capture { action, key } => cx
                .captures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&(action.clone(), key.clone()))
                .cloned(),
            Late::Tool(name) => tool(name)
                .and_then(|resolved| resolved.exe())
                .map(|exe| exe.to_string_lossy().into_owned()),
            Late::Bin {
                tool: name,
                name: bin,
            } => tool(name).and_then(|resolved| {
                resolved
                    .bins
                    .iter()
                    .find(|(known, _)| known == bin)
                    .map(|(_, path)| path.to_string_lossy().into_owned())
            }),
            Late::Fact {
                tool: name,
                name: fact,
            } => name
                .as_ref()
                .and_then(tool)
                .and_then(|resolved| resolved.facts.get(fact).cloned()),
            Late::Scratch => Some(dirs.scratch.to_string_lossy().into_owned()),
            Late::InScratch(path) => Some(dirs.scratch.join(path).to_string_lossy().into_owned()),
            Late::Slots => Some(task.slots.clamp(1, cx.options.max_tools.max(1)).to_string()),
        }
    };
    let missing = |late: Late| match &late {
        Late::Capture { .. } => TaskResult::skipped(
            SkipReason::PrerequisiteFailed,
            &format!("{late} was not produced"),
        ),
        // Each names the tool the value was to come from.
        Late::Tool(name) => TaskResult::skipped(
            SkipReason::ToolMissing,
            &format!("{late} is not available: {name} was had without an executable"),
        ),
        Late::Bin { tool, name } => TaskResult::skipped(
            SkipReason::ToolMissing,
            &format!("{late} is not available: {tool} was had without the executable {name}"),
        ),
        Late::Fact {
            tool: Some(tool),
            name,
        } => TaskResult::skipped(
            SkipReason::ToolMissing,
            &format!("{late} is not available: the version probe of {tool} yields no {name}"),
        ),
        _ => TaskResult::skipped(SkipReason::ToolMissing, &format!("{late} is not available")),
    };
    let mut resolved = Vec::with_capacity(argv.len());
    for arg in argv {
        resolved.push(arg.resolve(&fill).map_err(missing)?);
    }
    let mut declared = Vec::with_capacity(task.env.len());
    for (name, value) in &task.env {
        declared.push((name.clone(), value.resolve(&fill).map_err(missing)?));
    }
    let mut joined = Vec::with_capacity(task.env_join.len());
    for (name, value, join) in &task.env_join {
        joined.push((
            name.clone(),
            value.resolve(&fill).map_err(missing)?,
            join.clone(),
        ));
    }
    let Some(program) = resolved.first().cloned() else {
        return Err(Box::new(TaskResult::spawn_failed(
            "the form names no program",
        )));
    };
    // The task's secrets, resolved now if no task asked for them yet.
    let given = match cx.decls.action(&task.action) {
        Some(action) => cx
            .vault
            .give(
                action,
                action
                    .form(task.form)
                    .and_then(|form| form.secrets.as_deref()),
            )
            .map_err(|refused| match refused {
                Refused::Missing(evidence) => {
                    TaskResult::skipped(SkipReason::CredentialsMissing, &evidence)
                }
                Refused::Failed(why) => TaskResult::spawn_failed(&why),
            })?,
        None => crate::secrets::Given {
            env: Vec::new(),
            declared: BTreeSet::new(),
            files: None,
        },
    };
    // Whatever route a value took into an argument, the task does not
    // start with it there.
    let redactor = cx.vault.redactor();
    if let Some(at) = resolved.iter().position(|arg| redactor.holds(arg)) {
        return Err(Box::new(TaskResult::new(String::new()).fail(
            Cause::SecretInArgv,
            format!(
                "argument {at} would carry the value of a secret; a secret reaches a task through its environment only, so the task was not started"
            ),
        )));
    }

    let names = tool_names(cx.decls, task);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let key = cache_key(task, root, &cx.repo);
    let mut tools = cx
        .store
        .task_env_with(
            &names,
            Some(&dirs.root),
            key.as_deref(),
            &cx.store.options_with(&task.options),
        )
        .map_err(|unresolved| {
            let (reason, evidence) = tool_skip(&unresolved);
            TaskResult::skipped(reason, &evidence)
        })?;
    // An install and a build work on what they make, not in the
    // repository a hook's git names: their own `git init` or `git
    // commit` would write there.
    if matches!(task.kind, ActionKind::Install | ActionKind::Build) {
        tools
            .drop
            .extend(tool_store::CALLERS_REPOSITORY.map(str::to_owned));
    }
    let (mut env, withheld) = env::build(
        cx.options,
        &tools,
        &dirs.tmp,
        &declared,
        &Exposure {
            withholding: &cx.vault.withholding,
            declared: &given.declared,
            secrets: &given.env,
        },
    );
    cx.vault.withheld(withheld);
    // A shim the task's tool runs from another directory (cargo runs
    // rustc from each dependency's checkout, which may hold a map of its
    // own) keeps to the root and the tools the task was resolved for.
    if !names.is_empty() {
        env.insert(
            tool_store::SHIM_ROOT.to_string(),
            cx.repo.to_string_lossy().into_owned(),
        );
        env.insert(tool_store::SHIM_TOOL.to_string(), names.join(" "));
    }
    for (name, value, join) in &joined {
        let held = join.apply(env.get(name).map(String::as_str), value);
        env.insert(name.clone(), held);
    }
    // A task handed relmap's executable (`{relmap}`) asks it with the
    // run's store, so what it is served is what the run sees, unless the
    // action or the map sets the store itself.
    if let Ok(exe) = std::env::current_exe() {
        let exe = exe.to_string_lossy();
        let given_relmap = declared
            .iter()
            .any(|(_, value)| value.contains(exe.as_ref()))
            || resolved.iter().any(|arg| arg.contains(exe.as_ref()));
        if given_relmap
            && !declared.iter().any(|(name, _)| name == "RELMAP_STORE")
            && let Some(base) = cx.store.root().parent()
        {
            env.insert(
                "RELMAP_STORE".to_string(),
                base.to_string_lossy().into_owned(),
            );
        }
    }
    // An interactive task is the caller's session: it keeps the
    // terminal's description and the caller's temporary directory.
    let interactive = cx.options.interactive
        && task.kind == ActionKind::Run
        && cx
            .decls
            .action(&task.action)
            .is_some_and(|action| action.interactive);
    if interactive {
        for name in [
            "TERM",
            "COLORTERM",
            "TERMINFO",
            "COLUMNS",
            "LINES",
            "TMPDIR",
        ] {
            if let Some(value) = cx.options.env.get(name) {
                env.insert(name.to_string(), value.clone());
            }
        }
    }
    let cwd = at(root, &task.cwd);
    let path = env.get("PATH").map_or("", String::as_str);
    // A program that is an executable of the task's own tool is the
    // one that tool resolved to: another tool on the task's PATH with an
    // executable of that name (a runtime that bundles a package manager)
    // does not stand in for it.
    let own = task
        .tool
        .as_deref()
        .and_then(|tool| {
            cx.store
                .resolve_with(tool, &cx.store.options_with(&task.options))
                .ok()
        })
        .and_then(|resolved| {
            resolved
                .bins
                .iter()
                .find(|(name, _)| *name == program)
                .map(|(_, path)| path.clone())
        });
    let Some(exe) = own.or_else(|| env::which(&program, &cwd, path)) else {
        let mut evidence = if program.contains('/') {
            format!("{program} is not an executable file")
        } else {
            format!("{program} is not on the task's PATH")
        };
        // The task's own tool, had, is not what provides it.
        if let Some(tool) = &task.tool {
            evidence.push_str(&format!(", and {tool} has no executable of that name"));
        }
        return Err(Box::new(TaskResult::skipped(
            SkipReason::ToolMissing,
            &evidence,
        )));
    };
    let (limit, source) = match task.timeout_secs {
        Some(secs) => (secs, "the action's declaration".to_string()),
        None => (
            cx.options.timeouts.for_kind(task.kind),
            format!("the default for {} actions", task.kind.as_str()),
        ),
    };
    let timeout = Duration::from_secs(limit);
    let spec = Spec {
        exe: &exe,
        argv: &resolved,
        cwd: &cwd,
        env: &env,
        stdin: None,
        timeout: Some(timeout),
        spill_dir: &dirs.out,
        spill_stem: stem,
        // A run action is a tool the user runs by hand: its output is
        // shown as it comes (on stderr under --json, or when a deploy
        // form needs it, where stdout is relmap's) and it reads the
        // caller's input.
        echo: (task.kind == ActionKind::Run).then_some(
            if cx.options.json || cx.request.verb == plan::Verb::Deploy {
                Echo::Stderr
            } else {
                Echo::Stdout
            },
        ),
        redact: (!redactor.is_empty()).then_some(&redactor),
        interruptible: true,
        // An install or a build that asked for a password would be stopped
        // at the question, which nobody sees.
        terminal: !matches!(task.kind, ActionKind::Install | ActionKind::Build),
    };
    // A commit that waits for an install says what for.
    if cx.options.hook && task.kind == ActionKind::Install && task.form == FormName::Run {
        eprintln!("hook checks: installing with {}", task.id);
    }
    let limits = crate::providers::limits(cx, task);
    let output = if interactive {
        proc::run_interactive(spec, limits.grace, cancel)
    } else {
        proc::run(spec, limits, cancel)
    }
    .map_err(|error| TaskResult::spawn_failed(&format!("{program}: {error}")))?;
    // An interactive process's output went to the caller's terminal
    // and was not read: there is nothing of it to keep.
    if !interactive
        && let Some(outputs) = cx.outputs
        && let Err(error) = outputs.keep(&task.id, stem, &output.stdout, &output.stderr)
    {
        cx.note(format!(
            "{}: its output could not be kept in {}: {error}",
            task.id,
            outputs.root().display()
        ));
    }
    if output.spilled {
        cx.note(format!(
            "{}: {} byte(s) of output went through a spill file",
            task.id,
            output.stdout.len() + output.stderr.len()
        ));
    }
    for missing in &output.truncated {
        cx.note(format!("{}: output not all read: {missing}", task.id));
    }
    if output.abandoned {
        cx.note(format!(
            "{}: a process outside its group kept its output open; reading stopped",
            task.id
        ));
    }
    let kill = (output.ended == Some(Ended::Timeout)).then_some(Kill {
        limit_secs: limit,
        source,
    });
    Ok(Launched {
        output,
        argv: resolved,
        kill,
        env,
        cwd,
        timeout,
        _files: given.files,
    })
}

/// Runs the adapter sub-processes of a form: each gets the output its
/// parser reads on standard input and writes records.
fn adapters(
    cx: &Cx<'_>,
    task: &Task,
    form: FormName,
    launched: &Launched,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> BTreeMap<Ref, Vec<u8>> {
    let mut out = BTreeMap::new();
    let Some(form) = cx
        .decls
        .action(&task.action)
        .and_then(|action| action.form(form))
    else {
        return out;
    };
    let mut values: BTreeMap<String, String> = outcome::parser_vars(cx.decls, &*cx.tree(), task);
    values.insert("repo".to_string(), cx.repo.to_string_lossy().into_owned());
    values.insert(
        "scratch".to_string(),
        dirs.scratch.to_string_lossy().into_owned(),
    );
    if let Ok(exe) = std::env::current_exe() {
        values.insert("relmap".to_string(), exe.to_string_lossy().into_owned());
    }
    if task.batch.is_some() {
        for (name, file) in [
            ("cases.file", run_model::cases::CASES_FILE),
            ("records.file", run_model::cases::RECORDS_FILE),
        ] {
            values.insert(
                name.to_string(),
                dirs.scratch.join(file).to_string_lossy().into_owned(),
            );
        }
    }
    for (number, parse) in form.parses.iter().enumerate() {
        let Some(parser) = cx.decls.parsers.get(&parse.parser) else {
            continue;
        };
        if parser.format != Format::Adapter || parser.adapter.is_empty() {
            continue;
        }
        // The adapter's tool and the tools that one needs, each by its
        // name in its namespace and by the executables its recipes name.
        let mut values = values.clone();
        let mut provided: Vec<&Ref> = parser.adapter_tool.iter().collect();
        if let Some(tool) = parser
            .adapter_tool
            .as_ref()
            .and_then(|tool| cx.decls.tools.get(tool))
        {
            provided.extend(&tool.needs);
        }
        for name in provided {
            let Some(Ok(resolved)) = cx.tool(task, name) else {
                continue;
            };
            if let Some(exe) = resolved.exe() {
                values.insert(
                    format!("tool.{}", run_model::model::local_name(name)),
                    exe.to_string_lossy().into_owned(),
                );
            }
            for (bin, path) in &resolved.bins {
                values
                    .entry(format!("tool.{bin}"))
                    .or_insert_with(|| path.to_string_lossy().into_owned());
            }
        }
        // The adapter of a batch may be told what the batch was handed:
        // `{cases}` is one argument per unit, as in the action's own
        // command.
        let mut argv: Vec<String> = Vec::with_capacity(parser.adapter.len());
        for arg in &parser.adapter {
            match (&task.batch, expand::sole_placeholder(arg).as_deref()) {
                (Some(batch), Some("cases")) => argv.extend(batch.units.iter().cloned()),
                _ => argv.push(expand::substitute(arg, &values)),
            }
        }
        if argv.is_empty() {
            continue;
        }
        // An adapter reads output; it declares no secret, so it is
        // handed none of those the task's action receives, by value or
        // by file.
        let mut env = launched.env.clone();
        if let Some(action) = cx.decls.action(&task.action) {
            for secret in &action.secrets {
                env.remove(&secret.name);
            }
        }
        for (name, value) in &parser.adapter_env {
            env.insert(name.clone(), expand::substitute(value, &values));
        }
        let input = match parse.stream.unwrap_or(form.stream) {
            Stream::Stdout => launched.output.stdout.clone(),
            Stream::Stderr => launched.output.stderr.clone(),
            Stream::Both => {
                let mut both = launched.output.stdout.clone();
                both.push(b'\n');
                both.extend_from_slice(&launched.output.stderr);
                both
            }
        };
        let path = launched.env.get("PATH").map_or("", String::as_str);
        let Some(exe) = env::which(&argv[0], &launched.cwd, path) else {
            cx.note(format!(
                "{}: adapter {} of {} is not on the task's PATH",
                task.id, argv[0], parser.name
            ));
            continue;
        };
        let stem = format!("adapter{number}");
        let redactor = cx.vault.redactor();
        let spec = Spec {
            exe: &exe,
            argv: &argv,
            cwd: &launched.cwd,
            env: &env,
            stdin: Some(input),
            timeout: Some(launched.timeout),
            spill_dir: &dirs.out,
            spill_stem: &stem,
            echo: None,
            redact: (!redactor.is_empty()).then_some(&redactor),
            interruptible: true,
            terminal: true,
        };
        match proc::run(spec, cx.limits, cancel) {
            Ok(output) if output.exit == Some(0) => {
                out.insert(parser.name.clone(), output.stdout);
            }
            Ok(output) => cx.note(format!(
                "{}: adapter {} ended with {}",
                task.id,
                parser.name,
                output
                    .exit
                    .map_or("a signal".to_string(), |code| format!("exit {code}"))
            )),
            Err(error) => cx.note(format!("{}: adapter {}: {error}", task.id, parser.name)),
        }
    }
    out
}

/// The most files looked at in the directories a write form made.
const NEW_DIR_FILES: usize = 10_000;

/// Which form of a task to run, how to read it, and where.
pub(crate) struct How<'a> {
    pub(crate) form: FormName,
    pub(crate) reading: Reading,
    /// What stands for the repository root, and every spelling of it.
    pub(crate) place: (&'a Path, &'a [String]),
    /// Names the files output spills to.
    pub(crate) stem: &'a str,
}

/// Runs one form of a task and interprets its output.
pub(crate) fn run_form(
    cx: &Cx<'_>,
    task: &Task,
    argv: &[Arg],
    how: How<'_>,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> Ran {
    let How {
        form,
        reading,
        place: (root, roots),
        stem,
    } = how;
    let launched = match launch(cx, task, argv, dirs, cancel, root, stem) {
        Ok(launched) => launched,
        Err(result) => return Ran::refused(*result),
    };
    let adapter = if reading == Reading::Verdict && launched.output.ended.is_none() {
        adapters(cx, task, form, &launched, dirs, cancel)
    } else {
        BTreeMap::new()
    };
    let piped: Vec<u8> = if task.batch.as_ref().is_some_and(|batch| batch.protocol) {
        adapter
            .values()
            .flat_map(|bytes| bytes.iter().copied().chain(std::iter::once(b'\n')))
            .collect()
    } else {
        Vec::new()
    };
    let interrupted = launched.output.ended == Some(Ended::Interrupt);
    // An interrupted task is read as a killed one: what it said before
    // is kept, marked partial.
    let kill = launched.kill.clone().or_else(|| {
        interrupted.then(|| Kill {
            limit_secs: launched.output.seconds as u64,
            source: "the run's interrupt".to_string(),
        })
    });
    let observed = Observed {
        stdout: &launched.output.stdout,
        stderr: &launched.output.stderr,
        exit: launched.output.exit,
        kill,
        adapter,
    };
    let tree = cx.tree();
    let interpret = Interpret {
        decls: cx.decls,
        index: &*tree,
        roots,
        scope: &cx.request.scope,
        fail_on: cx.fail_on(),
        no_committed_tests: cx.decls.no_committed_tests
            && cx.request.verb == plan::Verb::Test
            && cx.request.work.is_none(),
    };
    let mut result = outcome::interpret(&interpret, task, form, reading, &observed);
    if interrupted {
        let mut ended = TaskResult::new(std::mem::take(&mut result.excerpt)).fail(
            Cause::Interrupted,
            "ended when the run was interrupted".to_string(),
        );
        if reading == Reading::Verdict {
            ended.partial = true;
            ended.findings = std::mem::take(&mut result.findings);
            ended.all_findings = std::mem::take(&mut result.all_findings);
            ended.tests = std::mem::take(&mut result.tests);
        }
        result = ended;
    }
    // A verdict read from part of the output is no verdict: what was
    // read is kept and marked partial.
    if reading == Reading::Verdict
        && !interrupted
        && !launched.output.truncated.is_empty()
        && result.status != TaskStatus::Skipped
    {
        let detail = format!(
            "the output is not all there ({})",
            launched.output.truncated.join("; ")
        );
        let mut cut = TaskResult::new(std::mem::take(&mut result.excerpt))
            .fail(Cause::OutputTruncated, detail);
        cut.partial = true;
        cut.findings = std::mem::take(&mut result.findings);
        cut.all_findings = std::mem::take(&mut result.all_findings);
        cut.tests = std::mem::take(&mut result.tests);
        for finding in cut.findings.iter_mut().chain(cut.all_findings.iter_mut()) {
            finding.partial = true;
        }
        result = cut;
    }
    if reading == Reading::Verdict && result.status.ran() && !result.captures.is_empty() {
        // A value captured from a task that holds credentials is
        // redacted before any other task's argument can carry it.
        let credentialed = cx
            .decls
            .action(&task.action)
            .is_some_and(|action| !action.secrets.is_empty());
        let redactor = cx.vault.redactor();
        let mut captures = cx.captures.lock().unwrap_or_else(PoisonError::into_inner);
        for (key, value) in &result.captures {
            let value = if credentialed {
                redactor.text(value)
            } else {
                value.clone()
            };
            captures.insert((task.action.clone(), key.clone()), value);
        }
    }
    let streams = (task.batch.is_some() && cx.evidence.is_some()).then(|| {
        (
            launched.output.stdout.clone(),
            launched.output.stderr.clone(),
        )
    });
    Ran {
        result,
        exit: launched.output.exit,
        argv: launched.argv,
        changed: Vec::new(),
        discarded: launched.output.ended == Some(Ended::Cancel),
        streams,
        started: true,
        adapter: piped,
    }
}

/// Whether a file belongs to a member of an action on `on`.
pub(crate) fn holds(on: On, member: &str, file: &str) -> bool {
    match on {
        On::Files => member == file,
        On::Dirs => parent(file) == member,
        On::Units | On::Workspaces => under(file, member),
        On::Repo | On::Commits => true,
    }
}

fn some(paths: &[String]) -> String {
    let shown: Vec<&str> = paths.iter().take(4).map(String::as_str).collect();
    format!(
        "{}{}",
        shown.join(", "),
        if paths.len() > 4 { " …" } else { "" }
    )
}

/// The files a write form may have touched: those given, those directly
/// in given directories, and a generator's outputs. New directories are
/// not walked: build output is not the tree.
fn survey(
    repo: &Path,
    files: &BTreeSet<String>,
    dirs: &BTreeSet<String>,
    outputs: &[String],
) -> BTreeSet<String> {
    let mut all = files.clone();
    all.extend(tree::list(repo, dirs));
    all.extend(tree::matching(repo, outputs));
    all
}

/// The directories a task made directly in `listed` (a tool's own
/// `prune` directories aside), with every file in them, however deep
/// and up to a bound, added to `after_paths`: each is a write.
fn made_dirs(
    cx: &Cx<'_>,
    task: &Task,
    listed: &BTreeSet<String>,
    subdirs_before: &BTreeSet<String>,
    after_paths: &mut BTreeSet<String>,
) -> BTreeSet<String> {
    let pruned: BTreeSet<&str> = cx
        .decls
        .tools
        .values()
        .flat_map(|tool| tool.prune.iter().map(String::as_str))
        .collect();
    let made: BTreeSet<String> = tree::subdirs(&cx.repo, listed)
        .difference(subdirs_before)
        .filter(|dir| !pruned.contains(dir.rsplit('/').next().unwrap_or(dir)))
        .cloned()
        .collect();
    let (inside_made, cut) = tree::walk_bounded(&cx.repo, &made, NEW_DIR_FILES);
    after_paths.extend(inside_made);
    if cut {
        cx.note(format!(
            "{}: the directories it made hold more than {NEW_DIR_FILES} files; the rest were not looked at",
            task.id
        ));
    }
    made
}

/// Whether something exists at `path` of the repository at `repo`.
fn present(repo: &Path, path: &str) -> bool {
    path == "." || std::fs::symlink_metadata(repo.join(path)).is_ok()
}

/// The fix guard: after a fixer changed members, its gates run again
/// over them. A member that now fails is put back.
fn guard(
    cx: &Cx<'_>,
    task: &Task,
    guards: &[(Task, bool)],
    changed: &[String],
    backup: &Backup,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> Option<(Vec<String>, String)> {
    let mut state = GateState::new();
    let mut unknown: Option<String> = None;
    for (number, (gate, judged)) in guards.iter().enumerate() {
        let members: Vec<String> = gate
            .members
            .iter()
            .filter(|member| changed.iter().any(|file| holds(gate.on, member, file)))
            // A member the fixer removed is no member of the gate now:
            // the gate reads the tree as the fixer left it.
            .filter(|member| present(&cx.repo, member))
            .cloned()
            .collect();
        if gate.on != On::Repo && members.is_empty() {
            continue;
        }
        let narrowed = plan::with_members(cx.decls, &*cx.tree(), &cx.request, gate, members);
        let ran = run_form(
            cx,
            &narrowed,
            &narrowed.argv,
            How {
                form: narrowed.form,
                reading: Reading::Verdict,
                place: (&cx.repo, &cx.roots),
                stem: &format!("guard{number}"),
            },
            dirs,
            cancel,
        );
        let readable = match ran.result.status {
            TaskStatus::Clean | TaskStatus::Findings => true,
            TaskStatus::Unverified => ran.result.cause == Some(Cause::OutsideRequest),
            _ => false,
        };
        if readable {
            state.learn(cx.decls, &*cx.tree(), &narrowed, &ran.result);
        } else if *judged && unknown.is_none() {
            unknown = Some(format!(
                "{} could not be run again after the fix ({})",
                gate.id,
                ran.result
                    .cause
                    .as_ref()
                    .map_or("no verdict", |cause| cause.as_str())
            ));
        }
    }
    let blocked = state.blocked(cx.decls, &*cx.tree(), task);
    let files: Vec<String> = if unknown.is_some() {
        changed.to_vec()
    } else {
        changed
            .iter()
            .filter(|file| {
                blocked
                    .iter()
                    .any(|entry| task.on == On::Repo || holds(task.on, &entry.member, file))
            })
            .cloned()
            .collect()
    };
    if files.is_empty() {
        return None;
    }
    for file in &files {
        backup.restore(file);
    }
    let why = unknown.unwrap_or_else(|| {
        format!(
            "{} fails after the fix",
            blocked.first().map_or("a gate", |entry| entry.by.as_str())
        )
    });
    Some((files, why))
}

/// A write form: a fix form, or a generator writing in place. Members
/// and their surroundings are hashed before and after; what changed is
/// classified, and what the task had no right to change, or changed
/// outside the request, is put back.
fn write(
    cx: &Cx<'_>,
    task: &Task,
    guards: &[(Task, bool)],
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> Ran {
    let repo = &cx.repo;
    let generator = task.kind == ActionKind::Generate;
    let outputs: Vec<String> = if generator {
        task.outputs.clone()
    } else {
        Vec::new()
    };
    // The tree as the task was planned over it: a file an earlier writer
    // of the pass created is watched, one it removed is not.
    let index = cx.tree();
    let mut files: BTreeSet<String> = WriteScope::new(cx.decls, &*index, task)
        .watch(&*index)
        .into_iter()
        .collect();
    files.extend(
        index
            .files()
            .iter()
            .filter(|file| under(&file.path, &task.group))
            .map(|file| file.path.clone()),
    );
    let mut listed: BTreeSet<String> = files.iter().map(|path| parent(path).to_string()).collect();
    listed.insert(task.group.clone());
    if matches!(task.on, On::Dirs | On::Units | On::Workspaces) {
        listed.extend(task.members.iter().cloned());
    }
    let before_paths = survey(repo, &files, &listed, &outputs);
    let before = tree::digests(repo, &before_paths);
    let backup = Backup::take(repo, &dirs.work.join("before"), before.keys());
    let subdirs_before = tree::subdirs(repo, &listed);
    let beside_before = tree::beside(repo);

    let launched = match launch(cx, task, &task.argv, dirs, cancel, repo, "write") {
        Ok(launched) => launched,
        Err(result) => return Ran::refused(*result),
    };

    let mut after_paths = survey(repo, &files, &listed, &outputs);
    after_paths.extend(before_paths);
    // Directories the task made beside what it was given: every file in
    // them is a write, however deep, up to a bound.
    // A directory a tool declares as its own output (`prune`) is build
    // output, not the tree.
    let made = made_dirs(cx, task, &listed, &subdirs_before, &mut after_paths);
    // Files beside the repository it made or changed: writes outside it,
    // which cannot be put back.
    let beside_after = tree::beside(repo);
    let outside: Vec<String> = beside_after
        .iter()
        .filter(|(name, stamp)| beside_before.get(*name) != Some(*stamp))
        .map(|(name, _)| format!("../{name}"))
        .collect();
    let after = tree::digests(repo, &after_paths);
    let changed = tree::changed(&before, &after);
    let out = String::from_utf8_lossy(&launched.output.stdout);
    let err = String::from_utf8_lossy(&launched.output.stderr);
    let written = Written {
        exit: launched.output.exit,
        kill: launched.kill.clone(),
        changed: &changed,
        excerpt: outcome::excerpt(&out, &err),
    };
    let settled = fix::settle_write(
        cx.decls,
        &*index,
        &cx.request.scope,
        task,
        cx.request.widen,
        &written,
    );
    let mut result = settled.result;
    let lost: Vec<String> = settled
        .restore
        .iter()
        .chain(&settled.escaped)
        .filter(|path| !backup.restore(path))
        .cloned()
        .collect();
    if !lost.is_empty() {
        let detail = result.detail.take().unwrap_or_default();
        result.detail = Some(format!("{detail}; could not put back {}", some(&lost)));
    } else if !settled.escaped.is_empty() {
        let detail = result.detail.take().unwrap_or_default();
        result.detail = Some(format!("{detail}; put back"));
    }
    let mut kept = settled.changed;
    if !outside.is_empty() {
        let what = format!("wrote outside the repository: {}", some(&outside));
        result = if result.status == TaskStatus::Error {
            let detail = result.detail.take().unwrap_or_default();
            result.detail = Some(format!("{detail}; {what}"));
            result
        } else {
            TaskResult::new(std::mem::take(&mut result.excerpt)).fail(Cause::FixEscape, what)
        };
    }
    if launched.output.ended == Some(Ended::Interrupt) {
        // What it wrote before the interrupt is half a fix: put back, as
        // a fix guard would.
        let mut put_back = Vec::new();
        let mut lost = Vec::new();
        for path in &kept {
            if backup.restore(path) {
                put_back.push(path.clone());
            } else {
                lost.push(path.clone());
            }
        }
        kept = lost.clone();
        let mut detail = "ended when the run was interrupted".to_string();
        if !put_back.is_empty() {
            detail.push_str(&format!(
                "; put back {} file(s) it had written: {}",
                put_back.len(),
                some(&put_back)
            ));
        }
        if !lost.is_empty() {
            detail.push_str(&format!("; could not put back {}", some(&lost)));
        }
        result =
            TaskResult::new(std::mem::take(&mut result.excerpt)).fail(Cause::Interrupted, detail);
    } else if result.status == TaskStatus::Changed
        && !generator
        && let Some((reverted, why)) = guard(cx, task, guards, &kept, &backup, dirs, cancel)
    {
        kept.retain(|path| !reverted.contains(path));
        result = TaskResult::new(std::mem::take(&mut result.excerpt)).fail(
            Cause::FixReverted,
            format!(
                "put back {} file(s): {why}: {}",
                reverted.len(),
                some(&reverted)
            ),
        );
    }
    // A directory it made that the putting back emptied goes too.
    tree::remove_empty(repo, &made);
    Ran {
        result,
        exit: launched.output.exit,
        argv: launched.argv,
        changed: kept,
        discarded: launched.output.ended == Some(Ended::Cancel),
        streams: None,
        started: true,
        adapter: Vec::new(),
    }
}

/// Whether a generator's drift check can run in a scratch copy: its
/// action says what it reads.
pub(crate) fn drifts_in_copy(decls: &Decls, task: &Task) -> bool {
    decls
        .action(&task.action)
        .is_some_and(|action| !action.inputs.is_empty())
}

/// A generator without a compare mode: its outputs as committed against
/// what it writes now. In a scratch copy of its inputs and outputs when
/// it declares its inputs; otherwise in place, with the outputs
/// snapshotted and put back.
fn drift(cx: &Cx<'_>, task: &Task, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    let Some(action) = cx.decls.action(&task.action) else {
        return Ran::refused(TaskResult::spawn_failed("the action is not declared"));
    };
    let repo = &cx.repo;
    let globs = GlobSet::new(&task.outputs);
    let committed_paths = tree::matching(repo, &task.outputs);
    let committed = tree::digests(repo, &committed_paths);
    let (mut ran, drifted, escaped, note);
    if drifts_in_copy(cx.decls, task) {
        let copy = dirs.work.join("tree");
        let mut subset = tree::matching(repo, &action.inputs);
        subset.extend(committed_paths.iter().cloned());
        subset.extend(task.config.iter().cloned());
        for path in &subset {
            tree::copy(repo, &copy, path);
        }
        let _ = std::fs::create_dir_all(at(&copy, &task.cwd));
        let mut request = cx.request.clone();
        request.repo_root = copy.to_string_lossy().into_owned();
        let moved = plan::with_members(cx.decls, &*cx.tree(), &request, task, task.members.clone());
        let mut roots = cx.roots.clone();
        roots.push(request.repo_root.clone());
        let mut before_paths = BTreeSet::new();
        tree::walk(&copy, ".", &mut before_paths);
        let before = tree::digests(&copy, &before_paths);
        ran = run_form(
            cx,
            &moved,
            &moved.argv,
            How {
                form: moved.form,
                reading: Reading::Verdict,
                place: (&copy, &roots),
                stem: "run",
            },
            dirs,
            cancel,
        );
        let mut after_paths = BTreeSet::new();
        tree::walk(&copy, ".", &mut after_paths);
        let after = tree::digests(&copy, &after_paths);
        let mut outside: Vec<String> = tree::changed(&before, &after)
            .into_iter()
            .filter(|path| !globs.matches(path))
            .collect();
        // Run in a copy, the generator has no business in the tree.
        let real = tree::digests(repo, &tree::matching(repo, &task.outputs));
        outside.extend(
            tree::changed(&committed, &real)
                .into_iter()
                .map(|path| format!("{path} (in the repository)")),
        );
        let generated: BTreeMap<String, tree::Digest> = after
            .into_iter()
            .filter(|(path, _)| globs.matches(path))
            .collect();
        drifted = fix::drift(task, &committed, &generated);
        escaped = outside;
        note = format!("compared in a scratch copy of {} file(s)", subset.len());
    } else {
        // In place, the generator may write anywhere: every file of the
        // index is kept beside its outputs, so that the tree can be
        // left as it was.
        let indexed: Vec<String> = cx
            .index
            .files()
            .iter()
            .map(|file| file.path.clone())
            .collect();
        // As for a fixer: the files directly in each directory the index
        // has files in, and the directories made beside them, so that a
        // file it adds outside its outputs is seen and removed again.
        let mut listed: BTreeSet<String> = indexed
            .iter()
            .map(|path| parent(path).to_string())
            .collect();
        listed.insert(".".to_string());
        let mut before_paths: BTreeSet<String> = indexed.iter().cloned().collect();
        before_paths.extend(tree::list(repo, &listed));
        let kept: BTreeSet<&String> = committed_paths.iter().chain(&before_paths).collect();
        let backup = Backup::take(repo, &dirs.work.join("before"), kept);
        let before = tree::digests(repo, &before_paths);
        let subdirs_before = tree::subdirs(repo, &listed);
        ran = run_form(
            cx,
            task,
            &task.argv,
            How {
                form: task.form,
                reading: Reading::Verdict,
                place: (repo, &cx.roots),
                stem: "run",
            },
            dirs,
            cancel,
        );
        let generated = tree::digests(repo, &tree::matching(repo, &task.outputs));
        drifted = fix::drift(task, &committed, &generated);
        let mut lost = Vec::new();
        for path in tree::changed(&committed, &generated) {
            if !backup.restore(&path) {
                lost.push(path);
            }
        }
        let mut after_paths = before_paths.clone();
        after_paths.extend(tree::list(repo, &listed));
        let made = made_dirs(cx, task, &listed, &subdirs_before, &mut after_paths);
        let after = tree::digests(repo, &after_paths);
        escaped = tree::changed(&before, &after)
            .into_iter()
            .filter(|path| !globs.matches(path))
            .collect();
        for path in &escaped {
            if !backup.restore(path) {
                lost.push(path.clone());
            }
        }
        tree::remove_empty(repo, &made);
        note = if lost.is_empty() {
            format!(
                "compared in place, the action declares no inputs: {} output file(s) snapshotted and put back",
                committed.len()
            )
        } else {
            format!("compared in place; could not put back {}", some(&lost))
        };
    }
    let interrupted = ran.result.cause == Some(Cause::Interrupted);
    if !interrupted {
        ran.result = fix::settle_drift(task, ran.result, drifted, &escaped);
    }
    ran.result.detail = Some(match ran.result.detail.take() {
        Some(detail) => format!("{detail}; {note}"),
        None => note,
    });
    ran
}

/// `install`: probe, run when not satisfied, probe again.
fn install(cx: &Cx<'_>, task: &Task, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    let place = (cx.repo.as_path(), cx.roots.as_slice());
    let probe = |stem: &str| {
        task.probe_argv.as_ref().map(|argv| {
            run_form(
                cx,
                task,
                argv,
                How {
                    form: FormName::Check,
                    reading: Reading::Probe,
                    place,
                    stem,
                },
                dirs,
                cancel,
            )
        })
    };
    if let Some(mut first) = probe("probe") {
        if first.result.satisfied == Some(true) {
            first.result.detail = Some("already satisfied".to_string());
            return first;
        }
        if first.result.satisfied.is_none() {
            return first;
        }
    }
    let mut ran = run_form(
        cx,
        task,
        &task.argv,
        How {
            form: task.form,
            reading: Reading::Verdict,
            place,
            stem: "run",
        },
        dirs,
        cancel,
    );
    if !ran.result.status.ran() {
        return ran;
    }
    if ran.result.failure {
        ran.result = TaskResult::new(std::mem::take(&mut ran.result.excerpt)).fail(
            Cause::WriterFailed,
            "the install reported a failure".to_string(),
        );
        return ran;
    }
    match probe("probe-again") {
        Some(again) if again.result.satisfied == Some(true) => {
            ran.result.status = TaskStatus::Changed;
            ran.result.detail = Some("installed; the probe confirms".to_string());
        }
        Some(again) => {
            // The install's output is the excerpt; why the probe still
            // fails is the probe's own last word.
            let why = probe_reason(&again.result.excerpt)
                .map_or_else(String::new, |why| format!(": {why}"));
            ran.result = TaskResult::new(std::mem::take(&mut ran.result.excerpt)).fail(
                Cause::WriterFailed,
                format!("installed, but the probe still fails{why}"),
            );
        }
        None => {
            ran.result.status = TaskStatus::Changed;
            ran.result.detail = Some("installed; the action declares no probe".to_string());
        }
    }
    ran
}

/// The last line a failed probe printed: what it says is wrong. Past 190
/// characters, which a diagnostic's line holds beside the rest, its
/// middle is left out, as its end names what differs.
fn probe_reason(excerpt: &str) -> Option<String> {
    let line = excerpt
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())?;
    let chars: Vec<char> = line.chars().collect();
    Some(if chars.len() > 190 {
        let head: String = chars[..90].iter().collect();
        let tail: String = chars[chars.len() - 100..].iter().collect();
        format!("{head}…{tail}")
    } else {
        line.to_owned()
    })
}

/// Runs one task to its record. `guards` are the gating tasks a fixer's
/// changes are checked against, each with whether it gave a verdict
/// before the fixer ran.
pub(crate) fn execute(
    cx: &Cx<'_>,
    task: &Task,
    guards: &[(Task, bool)],
    cancel: &Cancel,
) -> Finished {
    let started = Instant::now();
    let mut record = TaskRecord::planned(task);
    let mut rows: Vec<run_model::work::WorkRow> = Vec::new();
    let mut reconciled: Option<(run_model::cases::Reconciled, run_model::records::Said)> = None;
    let done = |mut record: TaskRecord, ran: Ran, rows: Vec<run_model::work::WorkRow>| {
        // A work task that never ran still has a row per work test.
        record.work = if rows.is_empty() && task.work.is_some() {
            run_model::work::settle(task, ran.result.clone(), "").1
        } else {
            rows
        };
        record.settle(&ran.result);
        record.exit = ran.exit;
        if !ran.argv.is_empty() {
            record.argv = ran.argv;
        }
        record.changed = ran.changed;
        record.seconds = started.elapsed().as_secs_f64();
        Finished {
            record,
            result: ran.result,
            discarded: ran.discarded,
        }
    };
    for name in tool_names(cx.decls, task) {
        if let Some(Err((reason, evidence))) = cx.tool(task, &name) {
            return done(
                record,
                Ran::refused(TaskResult::skipped(reason.clone(), evidence)),
                Vec::new(),
            );
        }
    }
    if let Some(tool) = &task.tool
        && let Some(Ok(resolved)) = cx.tool(task, tool)
    {
        record.provenance.binary = Some(resolved.provenance.to_string());
        record.provenance.version = resolved.version.clone();
        if let Some(why) = plan::tool_unusable(cx.decls, task, &resolved.facts) {
            return done(
                record,
                Ran::refused(TaskResult::skipped(SkipReason::ToolUnusable, &why)),
                Vec::new(),
            );
        }
    }
    if let Some(result) = TaskResult::unresolved(task) {
        return done(record, Ran::refused(result), Vec::new());
    }
    let dirs = match cx.scratch.task_dirs(&task.id) {
        Ok(dirs) => dirs,
        Err(error) => {
            let result = TaskResult::spawn_failed(&format!("no scratch directory: {error}"));
            return done(record, Ran::refused(result), Vec::new());
        }
    };
    let place = (cx.repo.as_path(), cx.roots.as_slice());
    // What the task asks of the host: a provider that is not ready,
    // memory that is not there or a lock that is held ends it here.
    let mut held = crate::providers::admit(cx, task, &dirs);
    if let Some(result) = held.refusal.take() {
        cx.scratch.release(&dirs);
        let mut finished = done(record, Ran::refused(result), Vec::new());
        held.report(&mut finished.record);
        crate::cases::unrun(task, &mut finished.record);
        cx.journal(&finished.record);
        return finished;
    }
    let mut ran = match task.mode {
        Mode::Probe => run_form(
            cx,
            task,
            &task.argv,
            How {
                form: task.form,
                reading: Reading::Probe,
                place,
                stem: "probe",
            },
            &dirs,
            cancel,
        ),
        Mode::Install => install(cx, task, &dirs, cancel),
        Mode::Drift => drift(cx, task, &dirs, cancel),
        Mode::Normal if task.work.is_some() && task.batch.is_some() => {
            let (ran, batch, placed) = crate::workcases::run(cx, task, &dirs, cancel);
            rows = placed;
            reconciled = batch;
            ran
        }
        Mode::Normal if task.work.is_some() => {
            let (ran, placed) = crate::work::run(cx, task, &dirs, cancel);
            rows = placed;
            ran
        }
        Mode::Normal if task.batch.is_some() => {
            let (ran, batch) = crate::cases::run(cx, task, &dirs, cancel);
            reconciled = batch;
            ran
        }
        Mode::Normal if task.writer => write(cx, task, guards, &dirs, cancel),
        Mode::Normal => {
            // A format check over the same inputs as one that ended clean
            // is clean: it is not run again.
            let memo = if crate::memo::eligible(cx, task) {
                crate::memo::key(cx, task)
            } else {
                None
            };
            match memo {
                Some(key) if crate::memo::clean_before(cx, &key) => Ran::remembered(task),
                memo => {
                    let ran = run_form(
                        cx,
                        task,
                        &task.argv,
                        How {
                            form: task.form,
                            reading: Reading::Verdict,
                            place,
                            stem: "run",
                        },
                        &dirs,
                        cancel,
                    );
                    if let Some(key) = memo
                        && ran.started
                        && !ran.discarded
                        && ran.result.status == TaskStatus::Clean
                        && !ran.result.failure
                        && ran.result.detail.is_none()
                    {
                        crate::memo::keep_clean(cx, &key);
                    }
                    ran
                }
            }
        }
    };
    held.settle(cx, task, &dirs, &mut ran);
    cx.scratch.release(&dirs);
    let mut finished = done(record, ran, rows);
    if task.batch.is_some() {
        finished.record.provenance.binaries = crate::cases::binaries(cx, task);
    }
    match reconciled {
        Some((batch, said)) => {
            finished.record.cases = batch.cases;
            finished.record.case_counts = batch.counts;
            finished.record.started = batch.started;
            finished.record.case_errors = batch.errors;
            finished.record.said = said;
        }
        None => crate::cases::unrun(task, &mut finished.record),
    }
    held.report(&mut finished.record);
    cx.journal(&finished.record);
    finished
}

/// What one deploy form printed and how it ended.
pub(crate) struct DeployOutput {
    pub exit: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub seconds: f64,
    pub timed_out: bool,
    /// What of its output was not read.
    pub missing: Vec<String>,
}

/// Runs a deploy form's task in the repository: its late arguments
/// filled, its secrets given, its output kept whole. `Err` says why it
/// did not start.
pub(crate) fn run_deploy(
    cx: &Cx<'_>,
    task: &Task,
    cancel: &Cancel,
) -> Result<DeployOutput, String> {
    let dirs = cx
        .scratch
        .task_dirs(&task.id)
        .map_err(|error| format!("no scratch directory for {}: {error}", task.id))?;
    let launched = launch(cx, task, &task.argv, &dirs, cancel, &cx.repo, "deploy");
    cx.scratch.release(&dirs);
    let launched = launched.map_err(|result| {
        let cause = result.cause.map(|cause| cause.as_str().to_owned());
        match (cause, result.detail) {
            (Some(cause), Some(detail)) => format!("{cause}: {detail}"),
            (Some(cause), None) => cause,
            (None, Some(detail)) => detail,
            (None, None) => "the task did not start".to_owned(),
        }
    })?;
    let mut missing = launched.output.truncated;
    if launched.output.abandoned {
        missing
            .push("a process outside its group kept its output open; reading stopped".to_owned());
    }
    Ok(DeployOutput {
        exit: launched.output.exit,
        stdout: launched.output.stdout,
        stderr: launched.output.stderr,
        seconds: launched.output.seconds,
        timed_out: launched.kill.is_some(),
        missing,
    })
}
