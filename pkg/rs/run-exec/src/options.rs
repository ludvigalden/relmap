//! What a run is asked to do beside its plan: the command-line flags of
//! the run verbs, and the engine's tunables as data.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use run_model::model::{ActionKind, Ref, Severity};
use run_model::plan::{PlanRequest, Verb};
use run_model::record::{Finding, TaskRecord};
use run_model::scope::Scope;
use run_model::status::Cause;

/// What a run over suites knows before its tasks run and reports beside
/// them: the selection made by the caller, as records and as words.
#[derive(Clone, Debug, Default)]
pub struct CasesContext {
    /// One entry per candidate suite, in name order.
    pub suites: Vec<SuiteContext>,
    /// The records written before the tasks' own (`selection`, `seed`),
    /// each one JSON object.
    pub records: Vec<String>,
    /// The selection as the human view says it, line by line.
    pub explain: Vec<String>,
    /// Why the selection cannot vouch for the request, if it cannot.
    pub selection: Option<Cause>,
    /// The selection is complete and holds no case.
    pub empty: bool,
    /// The requested paths the selection accounted for.
    pub attributed: std::collections::BTreeSet<String>,
    /// Each reason for that, rendered as a diagnostic.
    pub problems: Vec<String>,
    /// The members the summary record gains from the selection, each a
    /// key and its JSON.
    pub summary: Vec<(String, String)>,
    /// The records of selected cases no batch could be made for, and
    /// why none could.
    pub unrun: Vec<run_model::cases::CaseRecord>,
    pub unrun_cause: Option<Cause>,
}

/// One candidate suite of a run.
#[derive(Clone, Debug, Default)]
pub struct SuiteContext {
    pub suite: Ref,
    pub action: Ref,
    /// The members of the suite's record known before the run, each a
    /// key and its JSON: its discovery and its whole-suite flag.
    pub record: Vec<(String, String)>,
    pub discovered: u64,
    pub selected: u64,
    pub unaffected: u64,
    pub excluded: u64,
    pub unresolved: u64,
    /// The suite has no discovery: nothing can show a case was not run.
    pub opaque: bool,
}

/// A check the caller makes once every task has ended: it may add one
/// task record with its findings.
#[derive(Clone)]
pub struct Postlude(
    pub std::sync::Arc<dyn Fn() -> Option<(TaskRecord, Vec<Finding>)> + Send + Sync>,
);

impl std::fmt::Debug for Postlude {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Postlude")
    }
}

/// What the tree guard's arming returns: called once the pass has
/// ended, it says whether the pass changed the work tree, as one task
/// record with its findings.
pub type GuardVerdict = Box<dyn FnOnce() -> Option<(TaskRecord, Vec<Finding>)> + Send>;

/// The tracked-write guard of a reading pass: arming it records the work
/// tree as it stands and returns the verdict to take once the pass has
/// ended; `None` where there is nothing to compare (no git work tree).
#[derive(Clone)]
pub struct TreeGuard(pub std::sync::Arc<dyn Fn() -> Option<GuardVerdict> + Send + Sync>);

impl std::fmt::Debug for TreeGuard {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("TreeGuard")
    }
}

/// What a child process inherits (`--env`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EnvMode {
    /// The caller's environment, minus what the tool drops and the
    /// engine's own variables.
    #[default]
    Inherit,
    /// Only an allowlist: HOME, USER, LANG, the constructed PATH, and
    /// the proxy and certificate-authority variables.
    Clean,
}

/// Time limits for tasks whose action declares none: one per kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeouts {
    pub by_kind: Vec<(ActionKind, u64)>,
    /// For a kind the table does not name.
    pub fallback_secs: u64,
}

impl Default for Timeouts {
    fn default() -> Timeouts {
        Timeouts {
            by_kind: vec![
                (ActionKind::Install, 1800),
                (ActionKind::Generate, 600),
                (ActionKind::Build, 1800),
                (ActionKind::Typecheck, 900),
                (ActionKind::Format, 300),
                (ActionKind::Lint, 900),
                (ActionKind::Test, 1800),
                (ActionKind::Run, 3600),
                (ActionKind::Deploy, 3600),
            ],
            fallback_secs: 900,
        }
    }
}

impl Timeouts {
    pub fn for_kind(&self, kind: ActionKind) -> u64 {
        self.by_kind
            .iter()
            .find(|(candidate, _)| *candidate == kind)
            .map_or(self.fallback_secs, |(_, secs)| *secs)
    }
}

/// The options of a run verb. The first group is the command line; the
/// rest is data the caller may leave at its defaults.
#[derive(Clone, Debug)]
pub struct Options {
    /// `--only NS.A`.
    pub only: Vec<Ref>,
    /// `--kind K`.
    pub kinds: Vec<ActionKind>,
    /// `--with LABEL`.
    pub with: Vec<String>,
    /// `--option NAME[=VALUE]`, and `--filter EXPR` as the option
    /// `filter`: a switch has no value.
    pub options: BTreeMap<String, Option<String>>,
    /// `--dependents`.
    pub dependents: bool,
    /// `--widen`: a fixer wider than the request keeps what it writes.
    pub widen: bool,
    /// `--fail-on SEVERITY`; absent: the repository's, else any finding.
    pub fail_on: Option<Severity>,
    /// `--max-tools N`: the most tool processes alive at once, weighted
    /// by each action's `slots`; by default, [`default_max_tools`].
    pub max_tools: u32,
    /// `--offline`: tools are never fetched.
    pub offline: bool,
    /// `--no-install`: no tool recipe runs.
    pub no_install: bool,
    /// `--frozen`: the local tool lock is not rewritten.
    pub frozen: bool,
    /// `--env clean`.
    pub env_mode: EnvMode,
    /// `--keep-scratch`: the scratch root stays, and its path is printed.
    pub keep_scratch: bool,
    /// `relmap run NAME` of an interactive action, from a terminal: its
    /// task runs on the terminal, uncaptured.
    pub interactive: bool,
    /// Remarks the caller adds to the report's notes.
    pub notes: Vec<String>,
    /// `--json`: records on stdout, one JSON object per line.
    pub json: bool,
    /// `--base REF`: where the range of an action on commits starts.
    pub base: Option<String>,
    /// `--from-root`: the `commits` task reads every commit HEAD
    /// reaches, its root included, in place of a window after a base.
    pub from_root: bool,
    /// `--allow-skip REASON`: prominent skips of these reasons are
    /// listed and do not withhold the verdict.
    pub allow_skip: Vec<String>,
    /// `--platform NAME`: only the actions bound to this platform, which
    /// must be the host's except for `plan`.
    pub platform: Option<String>,

    /// The request came from the hook: paths nothing selects do not fail.
    pub hook: bool,
    /// `--install`: install what a task needs where its install action's
    /// probe does not hold; never for the hook.
    pub install_needed: bool,
    /// The map's `unchecked withhold` policy, for a `check`: a file of
    /// the request no action in effect selects withholds the verdict.
    pub withhold_unchecked: bool,
    /// The request names cases only: an action bound to no suite has
    /// none to run.
    pub cases_only: bool,
    /// The caller's environment: what children inherit from.
    pub env: BTreeMap<String, String>,
    /// More names `--env clean` lets through.
    pub env_allow: Vec<String>,
    pub timeouts: Timeouts,
    /// How long a process group gets between the request to end and the
    /// kill.
    pub grace: Duration,
    /// How long output is still read after the process ended while
    /// something else holds its pipes open.
    pub linger: Duration,
    /// The bytes of one stream kept in memory before it spills to a file.
    pub spill_limit: usize,
    /// The most bytes of one stream read back to be interpreted; a task
    /// whose output is longer is not judged on part of it.
    pub output_limit: usize,
    /// Where the run's scratch root is made; absent: `TMPDIR`, else
    /// `/tmp`. A place inside the repository is refused.
    pub scratch_base: Option<PathBuf>,
    /// Tasks the caller ran before the plan (the check of owned files),
    /// each with its findings: reported first and counted in the
    /// verdict like any other.
    pub prelude: Vec<(TaskRecord, Vec<Finding>)>,
    /// `--only` named built-in tasks alone (`files`, `commits`,
    /// `committed-tests`): the prelude is the run, and no declared
    /// action is planned.
    pub prelude_only: bool,
    /// What each suite-bound action is to run, by the action's name.
    pub suites: BTreeMap<Ref, run_model::cases::SuiteRun>,
    /// The selection of a run over suites.
    pub cases: Option<std::sync::Arc<CasesContext>>,
    /// The evidence tree of a run over suites.
    pub evidence: Option<std::sync::Arc<crate::evidence::Evidence>>,
    /// Checked once every task has ended.
    pub postlude: Option<Postlude>,
    /// `--remember-format`: keep the clean verdict of a format check and
    /// take it for a later one over the same inputs. Off by default.
    pub remember_format: bool,
    /// `--no-cache`: run every format check, taking and keeping no clean
    /// verdict, over `remember_format`.
    pub no_cache: bool,
    /// Armed before each pass that only reads the tree (`check`, `test`,
    /// the re-check of `fix`), and taken when it ends: a reading pass
    /// that changed the work tree is reported and withholds the verdict.
    pub tree_guard: Option<TreeGuard>,
    /// What an earlier run of this invocation finished: a task of the
    /// plan that is one of those is not run again.
    pub earlier: Option<std::sync::Arc<crate::earlier::Earlier>>,
}

/// The `--max-tools` a run takes when none is given: the CPUs available
/// to the process (its affinity and any cgroup quota considered), and 2,
/// the former default, where that cannot be read.
pub fn default_max_tools() -> u32 {
    std::thread::available_parallelism()
        .map_or(2, |cpus| u32::try_from(cpus.get()).unwrap_or(u32::MAX))
        .max(1)
}

impl Default for Options {
    fn default() -> Options {
        Options {
            only: Vec::new(),
            kinds: Vec::new(),
            with: Vec::new(),
            options: BTreeMap::new(),
            dependents: false,
            widen: false,
            fail_on: None,
            max_tools: default_max_tools(),
            offline: false,
            no_install: false,
            frozen: false,
            env_mode: EnvMode::Inherit,
            keep_scratch: false,
            interactive: false,
            notes: Vec::new(),
            json: false,
            base: None,
            from_root: false,
            allow_skip: Vec::new(),
            platform: None,
            hook: false,
            install_needed: false,
            withhold_unchecked: false,
            cases_only: false,
            prelude: Vec::new(),
            prelude_only: false,
            env: std::env::vars_os()
                .filter_map(|(key, value)| {
                    Some((key.into_string().ok()?, value.into_string().ok()?))
                })
                .collect(),
            env_allow: Vec::new(),
            timeouts: Timeouts::default(),
            grace: Duration::from_secs(5),
            linger: Duration::from_secs(2),
            spill_limit: 16 << 20,
            output_limit: 256 << 20,
            scratch_base: None,
            suites: BTreeMap::new(),
            cases: None,
            evidence: None,
            postlude: None,
            tree_guard: None,
            remember_format: false,
            no_cache: false,
            earlier: None,
        }
    }
}

impl Options {
    /// The plan request these options ask for.
    pub fn plan_request(&self, verb: Verb, scope: Scope, repo_root: &Path) -> PlanRequest {
        let mut request = PlanRequest::new(verb, scope);
        request.max_tools = self.max_tools.max(1);
        request.only = self.only.clone();
        request.kinds = self.kinds.clone();
        request.with = self.with.clone();
        request.options = self.options.clone();
        request.dependents = self.dependents;
        request.widen = self.widen;
        request.offline = self.offline;
        request.platform = self
            .platform
            .clone()
            .unwrap_or_else(|| host_platform(&self.env));
        request.platform_only = self.platform.is_some();
        request.hook = self.hook;
        request.install_needed = self.install_needed && !self.hook;
        request.provision = !self.hook && !self.no_install;
        request.base = self.base.clone();
        request.suites = self.suites.clone();
        request.cases_only = self.cases_only;
        if let Some(cases) = &self.cases {
            request.attributed = cases.attributed.clone();
        }
        request.repo_root = repo_root.to_string_lossy().into_owned();
        // `{relmap}`: the executable running now, so that a task can
        // call the same relmap whatever PATH holds.
        request.relmap = std::env::current_exe()
            .map(|exe| exe.to_string_lossy().into_owned())
            .unwrap_or_default();
        request
    }

    /// The store options these options ask for.
    pub fn store_options(
        &self,
        repo_root: &Path,
        read_lock: tool_store::LockReader,
    ) -> tool_store::Options {
        let mut options = tool_store::Options::new(repo_root, read_lock);
        options.env = self.env.clone();
        options.offline = self.offline;
        options.no_install = self.no_install;
        options.frozen = self.frozen;
        // A recipe installs for the options a request gives with a value
        // (a Rust target's standard library).
        options.options = self
            .options
            .iter()
            .filter_map(|(name, value)| Some((name.clone(), value.clone()?)))
            .collect();
        options
    }
}

/// The variable that names the platform a run stands on in place of the
/// host's own: how a fixture stands on another platform.
pub const PLATFORM_VAR: &str = "RELMAP_PLATFORM";

/// The platform this host is, as a map spells it (`linux`, `macos`):
/// [`PLATFORM_VAR`] of the run's environment where it is set.
pub fn host_platform(env: &BTreeMap<String, String>) -> String {
    env.get(PLATFORM_VAR)
        .cloned()
        .unwrap_or_else(|| std::env::consts::OS.to_owned())
}
