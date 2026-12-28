//! The run verbs: `check`, `fix`, `test`, `run`, `install` and `plan`
//! plan tasks over the map's index for the executor; `tools` and
//! `store` keep what the map pins. Records on stdout, humans on stderr.

mod batching;
mod build;
mod comments;
mod commits;
mod committed;
mod discover;
mod env;
mod exec;
mod expected;
mod guard;
mod log;
mod plan;
mod prerequisites;
mod probe;
mod scan;
mod serve;
mod store;
mod suites;
mod tools;
mod work;
mod workcases;

pub(crate) use build::{builds_of, run_capturing};
pub(crate) use tools::input_findings;
pub(crate) use work::arguments as work_arguments;

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use diagnostics::Level;
use run_exec::{EnvMode, Options, Session};
use run_model::mapped::MapIndex;
use run_model::model::{ActionKind, Decls, Severity};
use run_model::plan::PlanRequest;
pub(crate) use run_model::plan::Verb;
use run_model::record::{Counts, SummaryRecord, TestCounts};
use run_model::scope::{self, Scope};
use run_model::status::{Cause, RunState};
use tool_store::Store;

use crate::Exit;
use crate::vet::{self, Mapped};
use tools::MapView;

pub(crate) use commits::{
    Bounds, git_ok, identity_problems, judged, message_problems, pending_ident, window_of,
};
pub(crate) use discover::{DiscoverFlags, discover};
pub(crate) use env::{EnvArgs, env};
pub(crate) use plan::plan;
pub(crate) use probe::probe;
pub(crate) use store::{StoreCommand, ToolsCommand, store, tools as tools_command};
pub(crate) use suites::{SelectFlags, SuiteFlags};

/// What a child process inherits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum EnvArg {
    /// The caller's environment, minus what each tool drops
    Inherit,
    /// HOME, USER, LANG, PATH, and the proxy and certificate variables
    Clean,
}

/// The kinds `--kind` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum KindArg {
    Typecheck,
    Lint,
    Format,
    Test,
    Generate,
    Build,
    Install,
    Run,
}

impl KindArg {
    fn kind(self) -> ActionKind {
        match self {
            KindArg::Typecheck => ActionKind::Typecheck,
            KindArg::Lint => ActionKind::Lint,
            KindArg::Format => ActionKind::Format,
            KindArg::Test => ActionKind::Test,
            KindArg::Generate => ActionKind::Generate,
            KindArg::Build => ActionKind::Build,
            KindArg::Install => ActionKind::Install,
            KindArg::Run => ActionKind::Run,
        }
    }
}

/// The severities `--fail-on` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum SeverityArg {
    Error,
    Warn,
    Info,
    Hint,
}

impl SeverityArg {
    fn severity(self) -> Severity {
        match self {
            SeverityArg::Error => Severity::Error,
            SeverityArg::Warn => Severity::Warn,
            SeverityArg::Info => Severity::Info,
            SeverityArg::Hint => Severity::Hint,
        }
    }
}

/// `--option NAME[=VALUE]`: an option's name, as an action declares
/// it, and its value where it is given one.
fn option_arg(text: &str) -> Result<(String, Option<String>), String> {
    let (name, value) = match text.split_once('=') {
        Some((name, value)) => (name, Some(value.to_owned())),
        None => (text, None),
    };
    let named = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !named {
        return Err(format!(
            "`{name}` is no option name: an option is named in lower case, digits and -, as NAME or NAME=VALUE"
        ));
    }
    Ok((name.to_owned(), value))
}

/// The options every run verb takes.
#[derive(Clone, Debug, clap::Args)]
pub(crate) struct RunFlags {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    pub(crate) root: Option<PathBuf>,
    /// Run only this action, by its NS.NAME; repeatable
    #[arg(long = "only", value_name = "NS.ACTION")]
    pub(crate) only: Vec<String>,
    /// Run only actions of this kind; repeatable
    #[arg(long = "kind", value_name = "KIND")]
    pub(crate) kinds: Vec<KindArg>,
    /// Also run the actions that carry this label; repeatable, or
    /// comma-separated. A label no action or suite carries is refused
    #[arg(long = "with", value_name = "LABEL", value_delimiter = ',')]
    pub(crate) with: Vec<String>,
    /// Give the actions that take it this option: NAME for a switch,
    /// NAME=VALUE for one that carries a value (`race`, `tags=a,b`,
    /// `goos=darwin`); repeatable, a later one of a name replacing an
    /// earlier
    #[arg(long = "option", value_name = "NAME[=VALUE]", value_parser = option_arg)]
    pub(crate) options: Vec<(String, Option<String>)>,
    /// Also run on every unit that depends on a requested one
    #[arg(long)]
    pub(crate) dependents: bool,
    /// The lowest finding severity that fails the run (default: the
    /// map's fail-on, else any finding)
    #[arg(long, value_name = "SEVERITY")]
    pub(crate) fail_on: Option<SeverityArg>,
    /// The most tool processes alive at once, each weighted by its
    /// action's slots (default: the processors this run may use)
    #[arg(long, value_name = "N", default_value_t = run_exec::default_max_tools(), value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) max_tools: u32,
    /// Fetch nothing: a tool is used only where it is already had
    #[arg(long)]
    pub(crate) offline: bool,
    /// Run no tool recipe: a tool is used only where it is installed
    #[arg(long)]
    pub(crate) no_install: bool,
    /// Install what a task needs first, where an install action's probe
    /// does not hold (as relmap install would), instead of withholding
    /// the verdict with needs-install
    #[arg(long)]
    pub(crate) install: bool,
    /// Do not rewrite map.local/tools.lock.kdl; resolving a tool to
    /// anything it does not record fails
    #[arg(long)]
    pub(crate) frozen: bool,
    /// What a tool inherits of the caller's environment
    #[arg(long, value_name = "MODE", default_value = "inherit")]
    pub(crate) env: EnvArg,
    /// Pass this variable of the caller's environment to every task, in
    /// both modes: one --env clean leaves out, or a credential --env
    /// inherit withholds from the tasks that do not declare it;
    /// repeatable, or comma-separated
    #[arg(long = "env-allow", value_name = "NAME", value_delimiter = ',')]
    pub(crate) env_allow: Vec<String>,
    /// Keep the run's scratch directory and print its path
    #[arg(long)]
    pub(crate) keep_scratch: bool,
    /// Remember each format check that ends clean, and take such a
    /// verdict for a format check over the same inputs in place of
    /// running it; off unless given
    #[arg(long)]
    pub(crate) remember_format: bool,
    /// Run every format check, taking and keeping no clean verdict, even
    /// beside --remember-format
    #[arg(long)]
    pub(crate) no_cache: bool,
    /// Leave the owned files alone: write none git does not keep before
    /// the run plans, and none in fix; one that is not current is
    /// reported instead (RELMAP-FILE001, RELMAP-FILE002)
    #[arg(long)]
    pub(crate) no_owned_writes: bool,
    /// The most of one output stream of a task read back to judge it, in
    /// KiB; a task whose output is longer is withheld (output-truncated)
    #[arg(long, value_name = "KIB", default_value_t = 256 * 1024, value_parser = clap::value_parser!(u64).range(1..))]
    pub(crate) output_limit: u64,
    /// Write one JSON record per task and finding and a summary record
    /// to stdout
    #[arg(long)]
    pub(crate) json: bool,
    /// The revision an action on commits starts its range from (default:
    /// the merge base with the current branch's upstream, else with the
    /// default branch on origin, the one the changelog's stable channel
    /// publishes from; what that branch already has is then left out)
    #[arg(long, value_name = "REF")]
    pub(crate) base: Option<String>,
    /// Have the commits task of check read every commit HEAD reaches,
    /// its root included: each one's author and committer, and each
    /// message after the floor, where the map declares one
    #[arg(long, conflicts_with = "base")]
    pub(crate) from_root: bool,
    /// List a prominent skip of this reason without withholding the
    /// verdict; repeatable. Only network-denied, credentials-missing and
    /// other-platform: any other skip leaves what was asked unverified
    #[arg(
        long = "allow-skip",
        value_name = "REASON",
        value_parser = clap::builder::PossibleValuesParser::new([
            "network-denied",
            "credentials-missing",
            "other-platform"
        ])
    )]
    pub(crate) allow_skip: Vec<String>,
    /// Run only the actions bound to this platform (`platform` on an
    /// action); `plan` plans as a host of it would
    #[arg(
        long,
        value_name = "PLATFORM",
        value_parser = clap::builder::PossibleValuesParser::new(["linux", "macos"])
    )]
    pub(crate) platform: Option<String>,
}

impl RunFlags {
    /// The executor's options these flags ask for.
    pub(crate) fn options(&self) -> Options {
        Options {
            only: self.only.clone(),
            kinds: self.kinds.iter().map(|kind| kind.kind()).collect(),
            with: self.with.clone(),
            options: self.options.iter().cloned().collect(),
            dependents: self.dependents,
            fail_on: self.fail_on.map(SeverityArg::severity),
            max_tools: self.max_tools,
            offline: self.offline,
            no_install: self.no_install,
            install_needed: self.install,
            frozen: self.frozen,
            env_mode: match self.env {
                EnvArg::Inherit => EnvMode::Inherit,
                EnvArg::Clean => EnvMode::Clean,
            },
            keep_scratch: self.keep_scratch,
            remember_format: self.remember_format,
            no_cache: self.no_cache,
            output_limit: usize::try_from(self.output_limit.saturating_mul(1024))
                .unwrap_or(usize::MAX),
            json: self.json,
            base: self.base.clone(),
            from_root: self.from_root,
            allow_skip: self.allow_skip.clone(),
            platform: self.platform.clone(),
            env_allow: self.env_allow.clone(),
            ..Options::default()
        }
    }
}

/// A repository read for a run: its root, the directory the request
/// was typed in, its map and the declarations in effect.
pub(crate) struct World {
    pub(crate) root: PathBuf,
    /// The current directory, from the root; `.` at the root.
    pub(crate) cwd: String,
    pub(crate) mapped: Mapped,
    pub(crate) decls: Decls,
}

/// The declarations in effect of a map read at `root`, each site shown
/// from the root.
pub(crate) fn decls_of<'m>(map: impl Into<MapView<'m>>, root: &Path) -> Decls {
    let map = map.into();
    let mut decls = run_model::convert::decls(map.declared, map.catalog);
    for kind in map.catalog.kind_names() {
        decls.kind_markers.insert(
            kind.to_owned(),
            map.catalog.kind_markers(kind).into_iter().collect(),
        );
    }
    decls.map_local = map.local.to_vec();
    decls.map_local.sort();
    // The files the map's version-file declarations name stand in for
    // the input that names them; with none declared it is kept, and
    // matches nothing.
    let version_files = crate::versions::inputs(map.model);
    if !version_files.is_empty() {
        for resolved in decls.actions.values_mut() {
            let inputs = &mut resolved.action.inputs;
            if let Some(at) = inputs
                .iter()
                .position(|input| input == run_model::model::VERSION_FILES)
            {
                inputs.splice(at..=at, version_files.iter().cloned());
            }
        }
    }
    // Diagnostics show a declaration's place from the root.
    let prefix = format!("{}/", root.display());
    for resolved in decls.actions.values_mut() {
        if let Some(shown) = resolved.action.site.strip_prefix(&prefix) {
            resolved.action.site = shown.to_owned();
        }
        for accept in &mut resolved.action.accepts {
            if let Some(shown) = accept.site.strip_prefix(&prefix) {
                accept.site = shown.to_owned();
            }
        }
    }
    for choose in &mut decls.chooses {
        if let Some(shown) = choose.site.strip_prefix(&prefix) {
            choose.site = shown.to_owned();
        }
    }
    decls
}

/// The store over a map's tools for `decls`, opened as a run opens it.
pub(crate) fn store_of<'m>(
    map: impl Into<MapView<'m>>,
    decls: &Decls,
    options: &Options,
    root: &Path,
) -> Result<Store, Exit> {
    let withholding = run_model::secret::Withholding::of(decls);
    let mut options = options.clone();
    let allowed = options.env_allow.clone();
    options
        .env
        .retain(|name, _| allowed.contains(name) || !withholding.withholds(name));
    tools::open(map, &options, root, false).map_err(|error| store_refusal(options.json, &error))
}

/// The nearest directory at or above `start` that holds `map/`.
fn nearest_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join("map").is_dir())
        .map(Path::to_path_buf)
}

/// A refusal before anything ran: the reason through the registry, and
/// with `--json` the summary record a run always ends with.
pub(crate) fn refuse(
    json: bool,
    code: &'static diagnostics::Code,
    message: &str,
    at: &str,
    cause: Cause,
    exit: Exit,
) -> Exit {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
    refusal_record(json, cause, exit);
    exit
}

/// The summary record of a run that did not start.
pub(crate) fn refusal_record(json: bool, cause: Cause, exit: Exit) {
    if !json {
        return;
    }
    // A request that is malformed is refused as such, whatever stopped
    // it.
    let cause = if exit == Exit::Usage && cause != Cause::MapInvalid {
        Cause::Usage
    } else {
        cause
    };
    let summary = SummaryRecord {
        counts: Counts::default(),
        tests: TestCounts::default(),
        tasks: 0,
        state: RunState::Vacuous,
        cause: Some(cause),
        exit: exit.code(),
        skipped: Vec::new(),
        map_local: Vec::new(),
        failed_by_exit: Vec::new(),
        below_threshold: Vec::new(),
        extra: Vec::new(),
        work: None,
        unchecked: None,
    };
    outln!("{}", summary.to_json());
}

/// Refuses a `--with` label no declared action and no suite carries: a
/// label that matches nothing would leave every opt-in action skipped
/// and the run passing, as though it had run them. `None` when every
/// label is known.
pub(crate) fn refuse_unknown_labels(world: &World, with: &[String], json: bool) -> Option<Exit> {
    let mut known: BTreeSet<&str> = world
        .decls
        .actions
        .values()
        .flat_map(|resolved| resolved.action.labels.iter().map(String::as_str))
        .collect();
    known.extend(
        world
            .mapped
            .tests
            .suites
            .values()
            .flat_map(|suite| suite.labels.iter().map(|label| label.name.as_str())),
    );
    let label = with.iter().find(|label| !known.contains(label.as_str()))?;
    let known = if known.is_empty() {
        "the map declares no label".to_owned()
    } else {
        format!(
            "the labels are {}",
            known.into_iter().collect::<Vec<_>>().join(", ")
        )
    };
    Some(refuse(
        json,
        &diagnostics::UNKNOWN_LABEL,
        &format!("no action or suite carries the label {label:?}; {known}"),
        "--with",
        Cause::Usage,
        Exit::Usage,
    ))
}

impl World {
    /// The repository at `root`, or the one the current directory lies
    /// in. A map that does not read ends the run withheld: nothing can
    /// vouch for the request.
    pub(crate) fn open(root: Option<PathBuf>, json: bool) -> Result<World, Exit> {
        World::over(root, json, None)
    }

    /// The world of `root` over `mapped`, the map a caller already
    /// classified there; the map is classified here when it is `None`.
    pub(crate) fn over(
        root: Option<PathBuf>,
        json: bool,
        mapped: Option<Mapped>,
    ) -> Result<World, Exit> {
        let here = std::env::current_dir()
            .and_then(|dir| dir.canonicalize())
            .map_err(|error| {
                eprintln!("relmap: cannot read the current directory: {error}");
                Exit::Usage
            })?;
        let root = match root {
            Some(root) => root,
            None => nearest_root(&here).unwrap_or_else(|| here.clone()),
        };
        let root = crate::paths::canonical_root(&root)
            .inspect_err(|exit| refusal_record(json, Cause::NoTasks, *exit))?;
        let cwd = match here.strip_prefix(&root) {
            Ok(inside) if inside.as_os_str().is_empty() => ".".to_owned(),
            Ok(inside) => crate::paths::shown(Path::new(""), inside),
            Err(_) => ".".to_owned(),
        };
        // A map that does not read or vet is configuration the run
        // cannot start from: a usage error, its findings already said.
        let mapped = match mapped {
            Some(mapped) => mapped,
            None => vet::classified(Some(root.clone())).map_err(|_| {
                refusal_record(json, Cause::MapInvalid, Exit::Usage);
                Exit::Usage
            })?,
        };
        if mapped.refuses_tests(&root) {
            refusal_record(json, Cause::MapInvalid, Exit::Usage);
            return Err(Exit::Usage);
        }
        let decls = decls_of(&mapped, &root);
        Ok(World {
            root,
            cwd,
            mapped,
            decls,
        })
    }

    /// A path typed in the current directory, from the root.
    pub(crate) fn rooted(&self, path: &str) -> String {
        let joined = if self.cwd == "." {
            path.to_owned()
        } else {
            format!("{}/{path}", self.cwd)
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in joined.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            ".".to_owned()
        } else {
            parts.join("/")
        }
    }

    /// The map's index as the engine reads it.
    pub(crate) fn index(&self) -> MapIndex<'_> {
        MapIndex::new(&self.mapped.index, &self.root)
    }

    /// The store over the map's tools, or the refusal that it cannot
    /// be opened.
    pub(crate) fn store(&self, options: &Options) -> Result<Store, Exit> {
        // A probe or a recipe sees no credential the caller holds,
        // unless --env-allow passes it.
        let withholding = run_model::secret::Withholding::of(&self.decls);
        let mut options = options.clone();
        let allowed = options.env_allow.clone();
        options
            .env
            .retain(|name, _| allowed.contains(name) || !withholding.withholds(name));
        tools::open(&self.mapped, &options, &self.root, false)
            .map_err(|error| store_refusal(options.json, &error))
    }

    /// The store, as [`World::store`] opens it, over the tools of the
    /// carried libraries the map's tools carry too.
    pub(crate) fn store_carrying(
        &self,
        options: &Options,
    ) -> Result<(Store, tools::Carrying), Exit> {
        let withholding = run_model::secret::Withholding::of(&self.decls);
        let mut options = options.clone();
        let allowed = options.env_allow.clone();
        options
            .env
            .retain(|name, _| allowed.contains(name) || !withholding.withholds(name));
        tools::open_carrying(&self.mapped, &options, &self.root, false)
            .map_err(|error| store_refusal(options.json, &error))
    }

    /// The scope `paths` ask for, typed in the current directory; each
    /// path that cannot be honoured is a usage error. `staged` keeps a
    /// path that no longer exists or lies in no area, as the hook's do.
    pub(crate) fn scope(&self, paths: &[String], staged: bool, json: bool) -> Result<Scope, Exit> {
        let index = self.index();
        let cwd = if staged { "." } else { self.cwd.as_str() };
        let inputs: Vec<&str> = self
            .decls
            .actions
            .values()
            .filter(|resolved| resolved.enabled)
            .flat_map(|resolved| resolved.action.inputs.iter().map(String::as_str))
            .collect();
        let inputs = run_model::glob::GlobSet::new(&inputs);
        scope::resolve(&index, &self.root, cwd, paths, staged, &inputs).map_err(|errors| {
            for error in &errors {
                eprintln!(
                    "{}",
                    diagnostics::render(
                        Level::Error,
                        run_model::codes::of_scope_error(error),
                        &error.to_string(),
                        "the request",
                        None,
                    )
                );
            }
            refusal_record(json, Cause::NoTasks, Exit::Usage);
            Exit::Usage
        })
    }
}

/// A store that cannot be opened, through the registry.
pub(crate) fn store_refusal(json: bool, error: &tool_store::StoreError) -> Exit {
    let (code, message, at) = store_refused(error);
    refuse(
        json,
        code,
        &message,
        at,
        Cause::Skip(run_model::status::SkipReason::ToolMissing),
        Exit::Withheld,
    )
}

/// A store that cannot be opened: its code, the first line of what it
/// says, and where it is sited.
pub(crate) fn store_refused(
    error: &tool_store::StoreError,
) -> (&'static diagnostics::Code, String, &'static str) {
    let (code, at) = match error.code {
        "lock-unreadable" => (
            &diagnostics::TOOL_LOCK_UNREADABLE,
            "map.local/tools.lock.kdl",
        ),
        "tool-cycle" => (&diagnostics::TOOL_CYCLE, "map"),
        _ => (&diagnostics::STORE_UNAVAILABLE, "the tool store"),
    };
    let message = match error.code {
        "lock-unreadable" => format!("the local tool lock does not read: {}", error.message),
        "tool-cycle" => error.message.clone(),
        _ => format!("the tool store cannot be used: {}", error.message),
    };
    let message = message.lines().next().unwrap_or_default().to_owned();
    (code, message, at)
}

/// How many bytes of member arguments one invocation may carry: an
/// eighth of the stack limit the platform sizes its argument space by,
/// within bounds that hold on every platform relmap runs on.
fn byte_limit() -> usize {
    const LEAST: u64 = 64_000;
    const MOST: u64 = 512_000;
    let stack = rustix_stack_limit().unwrap_or(8 << 20);
    (stack / 8).clamp(LEAST, MOST) as usize
}

fn rustix_stack_limit() -> Option<u64> {
    run_exec::stack_limit()
}

/// One run verb over `paths`.
pub(crate) struct Request {
    pub(crate) verb: Verb,
    pub(crate) paths: Vec<String>,
    /// `run NAME`: the action.
    pub(crate) action: Option<String>,
    /// `run NAME -- ARGS`: appended to the action's arguments.
    pub(crate) extra: Vec<String>,
    /// `fix --widen`.
    pub(crate) widen: bool,
    /// `test --work`: `paths` are its arguments, each a work-test
    /// directory or a work reference; their work tests run, and nothing
    /// else.
    pub(crate) work: bool,
    /// `test`: the flags that concern suites.
    pub(crate) suites: SuiteFlags,
}

/// The plan request a verb's flags ask for.
pub(crate) fn plan_request(
    world: &World,
    options: &Options,
    request: &Request,
    scope: Scope,
) -> PlanRequest {
    let mut planned = options.plan_request(request.verb, scope, &world.root);
    planned.byte_limit = byte_limit();
    planned.extra_args = request.extra.clone();
    // relmap's own schemas are written out only where a file's class
    // reads it under one of them.
    if world_reads_library_schema(world) {
        let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        if let Some(dir) = crate::library::written(&env) {
            planned.library = dir.to_string_lossy().into_owned();
        }
    }
    if let Some(action) = &request.action {
        planned.only = vec![runner(&world.decls, action)];
    }
    planned
}

/// The action `run NAME` names: the action itself, or, where NAME is a
/// tool no action is named after, the one `run` action of that tool.
fn runner(decls: &Decls, name: &str) -> String {
    if decls.action(name).is_some() || !decls.tools.contains_key(name) {
        return name.to_owned();
    }
    let mut runs = decls.actions.values().filter(|resolved| {
        resolved.action.kind == ActionKind::Run && resolved.action.tool.as_deref() == Some(name)
    });
    match (runs.next(), runs.next()) {
        (Some(only), None) => only.action.name.clone(),
        _ => name.to_owned(),
    }
}

/// Run one verb: plan it over the request's paths and execute the plan.
pub(crate) fn run(flags: &RunFlags, request: Request) -> Exit {
    run_verb(flags, request, false)
}

/// `relmap check`; with `strict_tests`, committed test code the policy
/// leaves alone is reported as warnings.
pub(crate) fn check(flags: &RunFlags, request: Request, strict_tests: bool) -> Exit {
    run_verb(flags, request, strict_tests)
}

fn run_verb(flags: &RunFlags, request: Request, strict_tests: bool) -> Exit {
    if request.work {
        return work::run(flags, request);
    }
    let mut options = flags.options();
    options.widen = request.widen;
    if let Some(platform) = &options.platform {
        let host = run_exec::options::host_platform(&options.env);
        if *platform != host {
            return refuse(
                flags.json,
                &diagnostics::PLATFORM_NOT_HOST,
                &format!(
                    "--platform {platform} runs the actions bound to {platform}, and this host is {host}; relmap plan plans for another platform"
                ),
                "--platform",
                Cause::Usage,
                Exit::Usage,
            );
        }
    }
    let mut world = match World::open(flags.root.clone(), flags.json) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    if let Some(exit) = refuse_unknown_labels(&world, &options.with, flags.json) {
        return exit;
    }
    // A deploy action runs once per deployment, from relmap deploy only.
    if let Some(name) = request
        .action
        .as_deref()
        .map(|name| runner(&world.decls, name))
        && world
            .decls
            .action(&name)
            .is_some_and(|action| action.kind == ActionKind::Deploy)
    {
        eprintln!(
            "{}",
            diagnostics::render(
                diagnostics::Level::Error,
                &diagnostics::DEPLOY_ACTION_NAMED,
                &format!("{name} is a deploy action: only relmap deploy runs it"),
                &name,
                None,
            )
        );
        return Exit::Usage;
    }
    // A tool's name stands for its run action, interactive or not.
    if let Some(name) = request
        .action
        .as_deref()
        .map(|name| runner(&world.decls, name))
        && world
            .decls
            .action(&name)
            .is_some_and(|action| action.interactive)
    {
        if let Some(why) = no_terminal(flags.json) {
            eprintln!(
                "{}",
                diagnostics::render(
                    diagnostics::Level::Error,
                    &diagnostics::NEEDS_TERMINAL,
                    &format!("{name} is interactive: {why}"),
                    &name,
                    None,
                )
            );
            return Exit::Usage;
        }
        options.interactive = true;
    }
    let sourced = match suites::sources(&world, &options, &request, flags.json) {
        Ok(sourced) => sourced,
        Err(exit) => return exit,
    };
    if let Some(why) = sourced.nothing {
        // A change source and no change: the request selects nothing,
        // and says so instead of reading as everything.
        return refuse(
            flags.json,
            &diagnostics::NOTHING_SELECTED,
            why,
            "the request",
            Cause::NothingSelected,
            Exit::Withheld,
        );
    }
    let scope = sourced.scope.clone();
    // A check whose map has files nothing checked withhold its verdict.
    options.withhold_unchecked = request.verb == Verb::Check
        && run_model::policy::unchecked(&world.mapped.declared).value
            == run_model::policy::Unchecked::Withhold;
    let from_root: Vec<String> = request
        .paths
        .iter()
        .map(|path| world.rooted(path))
        .collect();
    // `--only` may name the built-in tasks beside the declared actions.
    let named = if matches!(request.verb, Verb::Check | Verb::Fix) {
        builtins(&mut options)
    } else {
        BTreeSet::new()
    };
    let all = options.only.is_empty() && options.kinds.is_empty() && !options.prelude_only;
    let wants = |name: &str| all || named.contains(name);
    let files_task_runs = matches!(request.verb, Verb::Check | Verb::Fix) && wants("files");
    // Owned files git does not keep are written before any verb plans;
    // fix writes the others before its fixers, and check and fix report
    // the `files` task. --no-owned-writes writes none.
    let prepared = crate::files::prepare(
        &world.mapped,
        &world.root,
        &crate::files::Prepare {
            leave: flags.no_owned_writes,
            json: flags.json,
            covered: files_task_runs.then(|| from_root.clone()),
        },
    );
    // What the verb plans over is the tree as those writes left it: a
    // file they created is checked, as any other.
    if !prepared.is_empty() {
        world = match World::open(flags.root.clone(), flags.json) {
            Ok(world) => world,
            Err(exit) => return exit,
        };
    }
    // A test run's suites: their cases found and selected, and the
    // work tree recorded, before anything of the repository runs.
    if request.verb == Verb::Test
        && let Err(exit) = suites::prepare(&world, &mut options, &request, &sourced, false)
    {
        return exit;
    }
    if request.verb == Verb::Fix
        && files_task_runs
        && !flags.no_owned_writes
        && !crate::files::fix(&world.mapped, &world.root, &from_root).is_empty()
    {
        world = match World::open(flags.root.clone(), flags.json) {
            Ok(world) => world,
            Err(exit) => return exit,
        };
    }
    if files_task_runs {
        // Without an owned file in effect there is nothing to check,
        // and no task.
        let (record, findings) = files_task(&world, &from_root);
        if record.detail.is_some() || !findings.is_empty() {
            options.prelude.push((record, findings));
        }
    }
    // The commit policy, checked over the commits since the base when
    // the whole check runs.
    let lint = all || (options.only.is_empty() && options.kinds.contains(&ActionKind::Lint));
    if request.verb == Verb::Check
        && (lint || named.contains("commits"))
        && let Some(task) = commits::policy_task(&world.root, &world.mapped.declared, &options)
    {
        options.prelude.push(task);
    }
    // What may be committed as a test, over the change being checked:
    // a reading of file text beside the linters, with the same reach.
    if request.verb == Verb::Check && (lint || named.contains(committed::TASK)) {
        let started = std::time::Instant::now();
        // A tracked file the owned-files task already said the
        // generated .gitignore hides is not said twice.
        let hidden: BTreeSet<String> = options
            .prelude
            .iter()
            .flat_map(|(_, findings)| findings)
            .filter(|finding| {
                finding.rule.as_deref() == Some(diagnostics::FILE_TRACKED_IGNORED.code())
            })
            .filter_map(|finding| finding.path.clone())
            .collect();
        let start = commits::start(&world.root, &options).ok();
        let merged = start.as_ref().and_then(|start| start.merged(&world.root));
        let change = committed::Change::Tree {
            base: start.as_ref().map(|start| start.base.as_str()),
            merged: merged.as_ref(),
        };
        if let Some(report) = committed::assess(&world, change, &from_root, strict_tests, &hidden) {
            for warning in &report.warnings {
                eprintln!("{}", warning.render(Level::Warning));
            }
            options.notes.extend(report.lines.iter().cloned());
            if let Some(task) = committed::task(&report, started.elapsed().as_secs_f64()) {
                options.prelude.push(task);
            }
        }
    }
    // The pattern scan, over the whole repository and the window of
    // history the map declares.
    if request.verb == Verb::Check
        && (lint || named.contains(scan::TASK))
        && let Some(task) = scan::task(&world)
    {
        options.prelude.push(task);
    }
    // The comment check, over the mapped files of the request.
    if request.verb == Verb::Check
        && (lint || named.contains(comments::TASK))
        && let Some(task) = comments::task(&world, &from_root)
    {
        options.prelude.push(task);
    }
    execute(&world, &options, &request, scope, &BTreeSet::new())
}

/// The built-in tasks of `check` and `fix` that `--only` may name beside
/// the declared actions.
const BUILTINS: [&str; 5] = [
    "files",
    "commits",
    committed::TASK,
    scan::TASK,
    comments::TASK,
];

/// Takes the built-in task names out of `--only`, and answers them. When
/// `--only` named nothing else, no declared action is planned.
pub(crate) fn builtins(options: &mut Options) -> BTreeSet<&'static str> {
    let named: BTreeSet<&'static str> = BUILTINS
        .into_iter()
        .filter(|name| options.only.iter().any(|only| only == name))
        .collect();
    if !named.is_empty() {
        options.only.retain(|only| !named.contains(only.as_str()));
        options.prelude_only = options.only.is_empty();
    }
    named
}

/// The `files` task: the owned files in effect under the request's
/// paths, checked against what the map declares.
fn files_task(
    world: &World,
    paths: &[String],
) -> (
    run_model::record::TaskRecord,
    Vec<run_model::record::Finding>,
) {
    let started = std::time::Instant::now();
    let (checked, problems, fixed) = crate::files::task_findings(&world.mapped, &world.root, paths);
    let findings: Vec<run_model::record::Finding> = problems
        .iter()
        .map(|problem| crate::files::as_finding(problem, &fixed))
        .collect();
    let record = run_model::record::TaskRecord {
        id: "files".to_owned(),
        action: "files".to_owned(),
        form: "check".to_owned(),
        status: if findings.is_empty() {
            run_model::status::TaskStatus::Clean
        } else {
            run_model::status::TaskStatus::Findings
        },
        cause: None,
        detail: (checked > 0).then(|| format!("{checked} owned file(s)")),
        exit: None,
        members: Vec::new(),
        widened: false,
        blocked: Vec::new(),
        findings: findings.len() as u64,
        tests: TestCounts::default(),
        changed: Vec::new(),
        seconds: started.elapsed().as_secs_f64(),
        argv: Vec::new(),
        provenance: run_model::record::Provenance::default(),
        output: None,
        failed: !findings.is_empty(),
        below_threshold: false,
        partial: false,
        work: Vec::new(),
        env: None,
        suite: None,
        cases: Vec::new(),
        case_counts: Default::default(),
        started: 0,
        case_errors: Vec::new(),
        said: Default::default(),
        acceptances: Vec::new(),
        alone: None,
        expect_key: None,
        expected: None,
        store: None,
    };
    (record, findings)
}

/// Lays out the files a relmap verb wrote whole (`paths`, from the
/// root), so that they read as the checks require: the format actions
/// that select those paths today run their fix form over them, the
/// same forms `relmap fix` runs. `who` names the verb in the one line
/// said when anything is formatted. What the run reports goes to
/// standard error, so a verb's own output stays its own.
pub(crate) fn format_written(root: &Path, paths: &[String], who: &str) {
    // A path no format action selects is not formatted, and fails
    // nothing.
    let options = Options {
        kinds: vec![ActionKind::Format],
        hook: true,
        ..Options::default()
    };
    let Ok(world) = World::open(Some(root.to_path_buf()), false) else {
        return;
    };
    let Ok(scope) = world.scope(paths, true, false) else {
        return;
    };
    let request = Request {
        verb: Verb::Fix,
        paths: paths.to_vec(),
        action: None,
        extra: Vec::new(),
        widen: false,
        work: false,
        suites: SuiteFlags::default(),
    };
    let index = world.index();
    let planned = plan_request(&world, &options, &request, scope.clone());
    let plan = run_model::plan::plan(&world.decls, &index, &planned);
    if plan.tasks.is_empty() {
        return;
    }
    eprintln!("{who}: formatting what was written");
    let Ok(store) = world.store(&options) else {
        return;
    };
    let mut planned = plan_request(&world, &options, &request, scope);
    let gathered = commits::gather(&world.root, &world.decls, &options);
    gathered.apply(&mut planned);
    let mut err = std::io::stderr();
    let mut out = std::io::stderr();
    let _ = execute_planned_to(&world, &options, &store, &planned, &mut out, &mut err);
}

/// Why an interactive action cannot have the terminal here, if it
/// cannot: the records of `--json` would mix with what it draws, and it
/// needs a terminal on standard input and standard output.
fn no_terminal(json: bool) -> Option<&'static str> {
    use std::io::IsTerminal;
    if json {
        Some("its output is the terminal's, so it does not run under --json")
    } else if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        Some("standard input and standard output must be a terminal")
    } else {
        None
    }
}

/// Plan `request` over `scope` and run the plan; `leave_out` names the
/// files no file-level action is given.
pub(crate) fn execute(
    world: &World,
    options: &Options,
    request: &Request,
    scope: Scope,
    leave_out: &BTreeSet<String>,
) -> Exit {
    let store = match world.store(options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let mut planned = plan_request(world, options, request, scope);
    planned.leave_out = leave_out.clone();
    let gathered = commits::gather(&world.root, &world.decls, options);
    gathered.apply(&mut planned);
    execute_planned(world, options, &store, &planned)
}

/// Run the plan of a request already made.
fn execute_planned(world: &World, options: &Options, store: &Store, planned: &PlanRequest) -> Exit {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    // Not locked: a thread of the run that writes there itself (what a
    // tool's build that failed said, an install that begins) would wait
    // for the run to end, and the run for the thread.
    let mut err = std::io::stderr();
    let exit = execute_planned_to(world, options, store, planned, &mut out, &mut err);
    let _ = out.flush();
    exit
}

/// Run the plan of a request already made, its report written to `out`
/// and its diagnostics to `err`.
fn execute_planned_to(
    world: &World,
    options: &Options,
    store: &Store,
    planned: &PlanRequest,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    let index = world.index();
    let mut plan = run_model::plan::plan(&world.decls, &index, planned);
    // The longest ready batches start first, as earlier runs of the same
    // work measured them.
    let parent = match &options.evidence {
        Some(tree) => tree.root().parent().map(std::path::Path::to_path_buf),
        None => run_exec::evidence::default_parent(&options.env),
    };
    expected::expect(&mut plan.tasks, parent.as_deref(), &world.root, Some(store));
    if options.prelude_only {
        // `--only` named built-in tasks alone: they are the run.
        plan.tasks.clear();
        plan.skips.clear();
        plan.unselected.clear();
    }
    // The passes that only read the tree are held to the tracked-write
    // guard: the engine arms it before each and takes it after.
    let mut guarded;
    let options = if options.tree_guard.is_none() {
        guarded = options.clone();
        let root = world.root.clone();
        guarded.tree_guard = Some(run_exec::TreeGuard(std::sync::Arc::new(move || {
            let before = guard::snapshot(&root)?;
            let root = root.clone();
            Some(
                Box::new(move || guard::verdict(&root, &before).map(|record| (record, Vec::new())))
                    as run_exec::GuardVerdict,
            )
        })));
        &guarded
    } else {
        options
    };
    // A writer after one that wrote is planned, and a fix whose fixers
    // changed the tree re-checks, over the index read again; a map that
    // no longer reads has said why.
    let reindex = || -> Option<Box<dyn run_model::index::Index + Send + Sync>> {
        let mapped = vet::classified(Some(world.root.clone())).ok()?;
        Some(Box::new(MapIndex::owned(mapped.index, &world.root)))
    };
    let session = Session {
        decls: &world.decls,
        index: &index,
        store,
        request: planned,
        repo_root: &world.root,
        options,
        reindex: Some(&reindex),
    };
    let outcome = run_exec::run(&session, &plan, out, err);
    let _ = out.flush();
    Exit::from_code(outcome.exit())
}

/// The pre-commit duty: the checks the staged `paths` select, run on
/// the work tree, a tool or a provisioned install they lack installed
/// first as `relmap check` does, and the tests they select
/// where the map's policy says `hook-tests staged`; under `never`, the
/// default, no test runs from the hook. What is staged is also held to
/// the map's committed-tests policy and read by its scan. `conflicted`
/// names the staged
/// files that still hold conflict markers. A staged path no action
/// selects is listed and fails nothing.
pub(crate) fn staged(world: &World, paths: &[String], conflicted: &BTreeSet<String>) -> Exit {
    let options = Options {
        hook: true,
        ..Options::default()
    };
    let root = world.root.as_path();
    let scope = match world.scope(paths, true, false) {
        Ok(scope) => scope,
        Err(exit) => return exit,
    };
    let index = world.index();
    let mut worst = Exit::Clean;
    // Owned files are checked when what is staged could change them: a
    // map document, an owned file, or a file one of their variables
    // reads.
    let watched = crate::files::watched(&world.mapped, root);
    if paths.iter().any(|path| {
        path.starts_with("map/") || path.starts_with("map.local/") || watched.contains(path)
    }) {
        let (_, problems, _) = crate::files::task_findings(&world.mapped, root, &[]);
        for problem in &problems {
            eprintln!("{}", problem.render());
        }
        if problems
            .iter()
            .any(|problem| problem.code.level() == Level::Error)
        {
            worst = Exit::Findings;
        } else {
            eprintln!("hook checks: owned files are current");
        }
    }
    // What may be committed as a test, over what is staged.
    if let Some(report) = committed::assess(
        world,
        committed::Change::Staged,
        &[],
        false,
        &BTreeSet::new(),
    ) {
        for warning in &report.warnings {
            eprintln!("{}", warning.render(Level::Warning));
        }
        for error in &report.errors {
            eprintln!("{}", error.render(Level::Error));
        }
        for line in &report.lines {
            eprintln!("{line}");
        }
        if !report.errors.is_empty() {
            worst = Exit::Findings;
        }
    }
    // What the map's scan refuses to publish, in what is staged.
    if let Some(found) = scan::staged(world, paths)
        && found > 0
    {
        worst = Exit::Findings;
    }
    let hook_tests = run_model::policy::hook_tests(&world.mapped.declared).value;
    // The staged paths neither verb selects, listed once at the end; a
    // path one verb selects is not "selected by nothing" for the other.
    let mut nowhere: Option<BTreeSet<String>> = None;
    for verb in [Verb::Check, Verb::Test] {
        let request = Request {
            verb,
            paths: paths.to_vec(),
            action: None,
            extra: Vec::new(),
            widen: false,
            work: false,
            suites: SuiteFlags::default(),
        };
        let mut planned = plan_request(world, &options, &request, scope.clone());
        planned.leave_out = conflicted.clone();
        let plan = run_model::plan::plan(&world.decls, &index, &planned);
        let unselected: BTreeSet<String> = plan
            .unselected
            .iter()
            .filter(|path| !conflicted.contains(*path))
            .cloned()
            .collect();
        nowhere = Some(match nowhere {
            None => unselected,
            Some(before) => before.intersection(&unselected).cloned().collect(),
        });
        // Tests are run on purpose: the hook plans them only to tell a
        // path a test selects from one nothing selects, unless the map
        // has it run them.
        if verb == Verb::Test && hook_tests == run_model::policy::HookTests::Never {
            if !plan.tasks.is_empty() {
                eprintln!(
                    "hook checks: the staged paths select tests, which the hook does not run (hook-tests never); relmap test runs them"
                );
            }
            continue;
        }
        if plan.tasks.is_empty() && plan.errors.is_empty() {
            // Nothing the verb runs is related to what is staged.
            eprintln!(
                "hook checks: no {} action selects the staged paths",
                verb.as_str()
            );
            continue;
        }
        let exit = execute(world, &options, &request, scope.clone(), conflicted);
        if exit.code() > worst.code() {
            worst = exit;
        }
    }
    let nowhere: Vec<String> = nowhere.unwrap_or_default().into_iter().collect();
    if !nowhere.is_empty() {
        eprintln!("note: no action selects {}", nowhere.join(", "));
    }
    worst
}

/// The commit-msg duty: every action on commits the check verb runs,
/// given the message being committed, a tool they lack installed first.
pub(crate) fn commit_message(root: &Path, message: &Path) -> Exit {
    let options = Options {
        hook: true,
        ..Options::default()
    };
    let world = match World::open(Some(root.to_path_buf()), false) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    // The map's own commit policy and its scan patterns first: a
    // message that breaks either is refused whatever the actions say.
    let (policy_holds, declared) = commits::check_message_file(&world.mapped.declared, message);
    let names: Vec<String> = world
        .decls
        .actions
        .values()
        .filter(|resolved| {
            resolved.enabled
                && resolved.action.on == run_model::model::On::Commits
                && Verb::Check.kinds().contains(&resolved.action.kind)
        })
        .map(|resolved| resolved.action.name.clone())
        .collect();
    if names.is_empty() {
        if !declared {
            eprintln!("hook commit-msg: no action checks commit messages");
        } else if policy_holds {
            eprintln!("hook commit-msg: the message follows the commit policy");
        }
        return if policy_holds {
            Exit::Clean
        } else {
            Exit::Findings
        };
    }
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let request = Request {
        verb: Verb::Check,
        paths: Vec::new(),
        action: None,
        extra: Vec::new(),
        widen: false,
        work: false,
        suites: SuiteFlags::default(),
    };
    let mut planned = plan_request(&world, &options, &request, Scope::whole());
    planned.only = names;
    let message = std::path::absolute(message).unwrap_or_else(|_| message.to_path_buf());
    planned.message = Some(message.to_string_lossy().into_owned());
    match execute_planned(&world, &options, &store, &planned) {
        Exit::Clean if !policy_holds => Exit::Findings,
        exit => exit,
    }
}

/// Whether a file of the map is read under one of relmap's own schemas.
fn world_reads_library_schema(world: &World) -> bool {
    world.mapped.index.files().any(|file| {
        file.schema
            .as_deref()
            .is_some_and(|schema| schema.starts_with("$relmap/"))
    })
}
