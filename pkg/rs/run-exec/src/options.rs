//! What a run is asked to do beside its plan: the command-line flags of
//! the run verbs, and the engine's tunables as data.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use run_model::model::{ActionKind, Ref, Severity};
use run_model::plan::{PlanRequest, Verb};
use run_model::record::{Finding, TaskRecord};
use run_model::scope::Scope;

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
    /// `--dependents`.
    pub dependents: bool,
    /// `--widen`: a fixer wider than the request keeps what it writes.
    pub widen: bool,
    /// `--fail-on SEVERITY`; absent: the repository's, else any finding.
    pub fail_on: Option<Severity>,
    /// `--max-tools N`: the most tool processes alive at once, weighted
    /// by each action's `slots`.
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
    /// `--allow-skip REASON`: prominent skips of these reasons are
    /// listed and do not withhold the verdict.
    pub allow_skip: Vec<String>,

    /// The request came from the hook: paths nothing selects do not fail.
    pub hook: bool,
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
}

impl Default for Options {
    fn default() -> Options {
        Options {
            only: Vec::new(),
            kinds: Vec::new(),
            with: Vec::new(),
            dependents: false,
            widen: false,
            fail_on: None,
            max_tools: 2,
            offline: false,
            no_install: false,
            frozen: false,
            env_mode: EnvMode::Inherit,
            keep_scratch: false,
            interactive: false,
            notes: Vec::new(),
            json: false,
            base: None,
            allow_skip: Vec::new(),
            hook: false,
            prelude: Vec::new(),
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
        }
    }
}

impl Options {
    /// The plan request these options ask for.
    pub fn plan_request(&self, verb: Verb, scope: Scope, repo_root: &Path) -> PlanRequest {
        let mut request = PlanRequest::new(verb, scope);
        request.only = self.only.clone();
        request.kinds = self.kinds.clone();
        request.with = self.with.clone();
        request.dependents = self.dependents;
        request.widen = self.widen;
        request.offline = self.offline;
        request.hook = self.hook;
        request.base = self.base.clone();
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
        options
    }
}
