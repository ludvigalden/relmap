//! `relmap tools list|install|doctor` and `relmap store path|ls|gc|verify`:
//! what the map pins, what this host installed, and the store's upkeep.
//! `tools path`, `tools exec` and `tools shims` are in `exec.rs`, `store
//! log` in `log.rs`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Subcommand;
use diagnostics::Level;
use run_exec::Options;
use serde_json::json;
use tool_store::{GcOptions, Store, Unresolved};

use run_model::model::Decls;
use run_model::plan::Verb;
use run_model::scope::Scope;

use super::World;
use crate::Exit;

#[derive(Debug, Subcommand)]
pub(crate) enum ToolsCommand {
    /// List every tool the map and its libraries declare: its pin, and
    /// what the local lock records it resolved to on this host
    List(ToolsArgs),
    /// Resolve the named tools, or every tool in use (what a whole-repository
    /// check, fix, test or install would use, and what the map needs outside
    /// its runs), installing what a recipe provides; the local lock records
    /// what was resolved
    Install(ToolsInstallArgs),
    /// Say, for the named tools or every tool in use, whether it can be
    /// had as things stand and why not, installing nothing
    Doctor(ToolsDoctorArgs),
    /// List the versions a tool publishes, newest first, and its named
    /// versions
    Versions(ToolsVersionsArgs),
    /// Compare what the local lock records with the newest version each
    /// pin allows and the newest version published
    Outdated(ToolsArgs),
    /// Resolve the named tools, or every tool in use, as a run does and
    /// print where each of their executables is
    Path(super::exec::ToolsPathArgs),
    /// Run the executable the map of the nearest root resolves for a
    /// name, in the environment a task of its tool gets; relmap's own
    /// failures exit 3
    Exec(super::exec::ToolsExecArgs),
    /// Write a directory of shims, one per executable name the tools of
    /// the named roots provide, each running that name through `tools
    /// exec`
    Shims(super::exec::ToolsShimsArgs),
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsVersionsArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON record per version instead of one line
    #[arg(long)]
    json: bool,
    /// Also list pre-releases
    #[arg(long)]
    pre: bool,
    /// The tool, by its NS.NAME
    #[arg(value_name = "NS.TOOL")]
    tool: String,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON record per tool instead of one line
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsDoctorArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON record per tool instead of one line
    #[arg(long)]
    json: bool,
    /// The tools to ask about, each by its NS.NAME (default: every tool
    /// in use)
    #[arg(value_name = "NS.TOOL")]
    tools: Vec<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsInstallArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Fetch nothing: a tool is installed only from what the store
    /// already holds
    #[arg(long)]
    offline: bool,
    /// Do not rewrite map.local/tools.lock.kdl; resolving a tool to
    /// anything it does not record fails
    #[arg(long)]
    frozen: bool,
    /// Resolve a pin that is no version (such as stable) again
    #[arg(long)]
    refresh: bool,
    /// Write one JSON record per tool instead of one line
    #[arg(long)]
    json: bool,
    /// The tools to install, each by its NS.NAME
    #[arg(value_name = "NS.TOOL")]
    tools: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum StoreCommand {
    /// Print the directory the store lives in
    Path(StoreArgs),
    /// List every installed entry: tool, version, platform, key, size
    /// and the day it was last used
    Ls(StoreArgs),
    /// Remove entries not used for a while, and all but the newest
    /// entries built from a repository's own files; entries an
    /// installer holds are left alone
    Gc(StoreGcArgs),
    /// Hash every entry again, the whole copy where its mark lists every
    /// file and its executables otherwise, and fail when an entry is no
    /// longer what was installed
    Verify(StoreArgs),
    /// Show what the tasks of recent runs printed: the runs kept, newest
    /// first; the files one run kept; or what one task printed
    Log(super::log::StoreLogArgs),
}

#[derive(Debug, clap::Args)]
pub(crate) struct StoreArgs {
    /// Write JSON records instead of lines
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct StoreGcArgs {
    /// Remove entries, and downloads no entry is built from, not used
    /// for this many days
    #[arg(long, value_name = "DAYS", default_value_t = 30)]
    older_than: u64,
    /// Per tool, keep this many of the newest entries built from a
    /// repository's own files
    #[arg(long, value_name = "N", default_value_t = 3)]
    keep_built: usize,
    /// Then remove the least recently used entries until the rest weigh
    /// at most this much (500MB, 2GB); an entry the local lock of the
    /// repository here records is kept
    #[arg(long, value_name = "SIZE", value_parser = parse_max_size)]
    max_size: Option<u64>,
    /// Say what would be removed; remove nothing
    #[arg(long)]
    dry_run: bool,
    /// Write one JSON record instead of lines
    #[arg(long)]
    json: bool,
}

/// The repository and its store, opened under `options` over the map's
/// tools and those of the carried libraries they carry.
fn opened(
    root: Option<PathBuf>,
    options: &Options,
) -> Result<(World, Store, super::tools::Carrying), Exit> {
    let world = World::open(root, false)?;
    let (store, carrying) = world.store_carrying(options)?;
    Ok((world, store, carrying))
}

/// `--max-size`: a size such as 500MB or 2GB.
fn parse_max_size(text: &str) -> Result<u64, String> {
    super::tools::parse_size(text)
        .ok_or_else(|| format!("{text} is not a size; write a number and B, KB, MB or GB"))
}

/// The store entries the local lock of the repository the current
/// directory lies in records; none outside one.
fn locked_keys() -> std::collections::BTreeSet<String> {
    let Ok(here) = std::env::current_dir() else {
        return Default::default();
    };
    let Some(root) = here.ancestors().find(|dir| dir.join("map").is_dir()) else {
        return Default::default();
    };
    let path = root.join("map.local/tools.lock.kdl");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Default::default();
    };
    crate::vet::tool_lock(&path, &text)
        .map(|lock| {
            lock.entries()
                .filter_map(|entry| entry.provenance.strip_prefix("store:").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// A size as people read it.
fn shown_size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes}B"),
        1_000..1_000_000 => format!("{:.0}KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.0}MB", bytes as f64 / 1e6),
        _ => format!("{:.1}GB", bytes as f64 / 1e9),
    }
}

/// The store alone, as the environment places it: its upkeep reads no
/// map.
fn store_alone(options: &Options, json: bool) -> Result<Store, Exit> {
    let here = std::env::current_dir().map_err(|error| {
        eprintln!("relmap: cannot read the current directory: {error}");
        Exit::Usage
    })?;
    Store::open(
        super::tools::options(options, &here, Some(super::tools::no_files())),
        Vec::new(),
    )
    .map_err(|error| super::store_refusal(json, &error))
}

/// A tool that did not resolve, through the registry.
pub(super) fn unresolved(error: &Unresolved) {
    let code = failure_code(error);
    eprintln!(
        "{}",
        diagnostics::render(
            Level::Error,
            code,
            &format!("{}: {}", error.tool, error.cause),
            &error.tool,
            None,
        )
    );
    if !error.detail.is_empty() {
        for line in error.detail.lines() {
            eprintln!("  | {line}");
        }
    }
}

/// The code a tool that was not had is said with.
pub(super) fn failure_code(error: &Unresolved) -> &'static diagnostics::Code {
    run_model::codes::of_tool_failure(error.kind.code()).unwrap_or(&diagnostics::TOOL_MISSING)
}

/// The hints in effect of a tool that did not resolve from the host, one
/// `hint: NS.TOOL: COMMAND` line each on stderr.
fn hint_lines(store: &Store, name: &str) {
    for hint in store.hints(name) {
        eprintln!("hint: {name}: {hint}");
    }
}

/// The tools in use: those a whole-repository `check`, `fix`, `test` or
/// `install` would use, and those the map needs outside its runs, each
/// with the tools it needs. What `tools install`, `tools doctor` and
/// `tools path` take with no tool named.
pub(super) struct InUse {
    /// What the runs use: the records' `used`.
    used: Vec<String>,
    /// What the map declares `outside-runs`: the records'
    /// `outside_runs`.
    outside: Vec<String>,
}

impl InUse {
    /// The tools in use, with the tools of the carried libraries the
    /// map reaches: the program that carries them uses them, outside the
    /// map's runs.
    pub(super) fn carrying(mut self, carrying: &super::tools::Carrying) -> Self {
        self.outside.extend(carrying.names.iter().cloned());
        self.outside.sort();
        self.outside.dedup();
        self
    }

    pub(super) fn of(world: &World) -> Self {
        let decls = &world.decls;
        let outside: Vec<&String> = decls
            .tools
            .values()
            .filter(|tool| tool.outside_runs)
            .map(|tool| &tool.name)
            .collect();
        Self {
            used: with_needs(decls, used(world)),
            outside: with_needs(decls, outside),
        }
    }

    /// Every tool in use, sorted.
    pub(super) fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = self.used.iter().chain(&self.outside).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    fn used(&self, name: &str) -> bool {
        self.used.iter().any(|known| known == name)
    }

    fn outside(&self, name: &str) -> bool {
        self.outside.iter().any(|known| known == name)
    }
}

/// `tools`, each followed by the tools it needs, transitively; sorted.
fn with_needs<'a>(decls: &Decls, tools: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut queue: Vec<String> = tools.into_iter().cloned().collect();
    while let Some(next) = queue.pop() {
        if names.contains(&next) {
            continue;
        }
        if let Some(tool) = decls.tools.get(&next) {
            queue.extend(tool.needs.iter().cloned());
        }
        names.push(next);
    }
    names.sort();
    names
}

/// The tools a whole-repository `check`, `fix`, `test` or `install`
/// would use, without what they need. Actions that select nothing, lack
/// their configuration or run only when named are left out.
fn used(world: &World) -> BTreeSet<&String> {
    let decls = &world.decls;
    let index = world.index();
    let mut labels: Vec<String> = decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled)
        .flat_map(|resolved| resolved.action.labels.iter().cloned())
        .collect();
    labels.sort();
    labels.dedup();
    let options = Options {
        with: labels,
        ..Options::default()
    };
    let mut planned: BTreeSet<String> = BTreeSet::new();
    for verb in [Verb::Check, Verb::Fix, Verb::Test, Verb::Install] {
        let request = options.plan_request(verb, Scope::whole(), &world.root);
        let plan = run_model::plan::plan(decls, &index, &request);
        planned.extend(plan.tasks.iter().map(|task| task.action.clone()));
    }
    let mut tools: BTreeSet<&String> = BTreeSet::new();
    for action in planned.iter().filter_map(|name| decls.action(name)) {
        tools.extend(&action.tool);
        let forms = [&action.check, &action.fix, &action.run];
        for parse in forms.into_iter().flatten().flat_map(|form| &form.parses) {
            tools.extend(
                decls
                    .parsers
                    .get(&parse.parser)
                    .and_then(|parser| parser.adapter_tool.as_ref()),
            );
        }
    }
    tools
}

pub(crate) fn tools(command: ToolsCommand) -> Exit {
    match command {
        ToolsCommand::List(args) => list(args),
        ToolsCommand::Install(args) => install(args),
        ToolsCommand::Doctor(args) => doctor(args),
        ToolsCommand::Versions(args) => versions(args),
        ToolsCommand::Outdated(args) => outdated(args),
        ToolsCommand::Path(args) => super::exec::path(args),
        ToolsCommand::Exec(args) => super::exec::exec(args),
        ToolsCommand::Shims(args) => super::exec::shims(args),
    }
}

/// `tool <name> pin <pin|-> from <source|-> version <version|->
/// provenance <provenance|-> used <yes|no> [outside-runs yes]` for every
/// declared tool.
fn list(args: ToolsArgs) -> Exit {
    let options = Options {
        frozen: true,
        ..Options::default()
    };
    let (world, store, carrying) = match opened(args.root, &options) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let in_use = InUse::of(&world).carrying(&carrying);
    let names: Vec<String> = store.tool_names().map(str::to_owned).collect();
    let repository = repository(&world.root);
    if args.json {
        outln!("{}", header("tools list", &world, &store));
    }
    let mut exit = Exit::Clean;
    for name in names {
        let pin = match store.pin(&name) {
            Ok(pin) => pin,
            Err(why) => {
                let code = run_model::codes::of_tool_failure(why.kind.code())
                    .unwrap_or(&diagnostics::TOOL_DECLARATION);
                eprintln!(
                    "{}",
                    diagnostics::render(Level::Error, code, &format!("{name}: {why}"), &name, None,)
                );
                exit = Exit::Withheld;
                None
            }
        };
        let record = Record::listed(&store, &in_use, &name);
        let version = record.version.as_deref();
        let provenance = record.provenance.as_deref();
        let size = record.size;
        if args.json {
            outln!("{}", record.json(&store, repository.as_deref()));
        } else {
            outln!(
                "tool {name} pin {} from {} version {} provenance {} used {}{}{}",
                pin.as_ref().map_or("-", |(value, _)| value),
                pin.as_ref().map_or("-", |(_, source)| source),
                version.unwrap_or("-"),
                provenance.unwrap_or("-"),
                if in_use.used(&name) { "yes" } else { "no" },
                if in_use.outside(&name) {
                    " outside-runs yes"
                } else {
                    ""
                },
                size.map(|size| format!(" size {}", shown_size(size)))
                    .unwrap_or_default()
            );
        }
    }
    exit
}

/// The schema of the stream the tools verbs write under `--json`.
const TOOLS_SCHEMA: &str = "relmap-tools/1";

/// The first line of a tools verb's `--json` stream: the schema of the
/// records that follow, the verb, and what it ran against.
pub(super) fn header(query: &str, world: &World, store: &Store) -> serde_json::Value {
    json!({
        "type": "header",
        "schema": TOOLS_SCHEMA,
        "query": query,
        "root": world.root,
        "repository": repository(&world.root),
        "platform": store.platform().id(),
        "store": store.root(),
        "map_local": world.decls.map_local,
    })
}

/// The git common directory of the checkout `root` lies in: what every
/// work tree of one repository shares. `None` outside every checkout.
pub(crate) fn repository(root: &std::path::Path) -> Option<PathBuf> {
    tool_store::repository_of(root)
}

/// The hints in effect for a tool: what the map says to run where
/// relmap does not install it, as the store renders them for this
/// host. Every record is built through it, so the `hints` field is
/// always present.
fn hints(store: &Store, name: &str) -> Vec<String> {
    store.hints(name)
}

/// One tool record of the `relmap-tools/1` stream: every field of the
/// contract, each always written (`reference/tools_and_store.md` in the
/// usage profile holds the table).
pub(super) struct Record {
    name: String,
    used: bool,
    outside_runs: bool,
    pin: Option<(String, String)>,
    state: &'static str,
    version: Option<String>,
    provenance: Option<String>,
    bins: Vec<(String, PathBuf)>,
    installed: bool,
    size: Option<u64>,
    seconds: Option<f64>,
    cause: Option<String>,
    detail: Option<String>,
    notes: Vec<String>,
    inputs: Option<tool_store::InputsKey>,
}

impl Record {
    /// The record of `name` before anything is known of how it
    /// resolves: its pin as declared and whether it is in use.
    fn of(store: &Store, in_use: &InUse, name: &str) -> Self {
        Self {
            name: name.to_owned(),
            used: in_use.used(name),
            outside_runs: in_use.outside(name),
            pin: store.pin(name).ok().flatten(),
            state: "recorded",
            version: None,
            provenance: None,
            bins: Vec::new(),
            installed: false,
            size: None,
            seconds: None,
            cause: None,
            detail: None,
            notes: Vec::new(),
            inputs: None,
        }
    }

    /// The record of `name` as the local lock records it, resolving
    /// nothing: what `tools list` writes.
    pub(super) fn listed(store: &Store, in_use: &InUse, name: &str) -> Self {
        let mut record = Self::of(store, in_use, name);
        let locked = store.locked(name);
        record.version = locked
            .as_ref()
            .map(|entry| entry.version.clone())
            .filter(|version| !version.is_empty());
        record.provenance = locked.as_ref().map(|entry| entry.provenance.clone());
        record.size = locked
            .as_ref()
            .and_then(|entry| entry.size)
            .or_else(|| store.declared_size(name));
        record
    }

    /// The record's state.
    pub(super) fn state(&self) -> &'static str {
        self.state
    }

    /// The record with another state: `unrecorded`, a listed tool the
    /// local lock records no version of.
    pub(super) fn with_state(mut self, state: &'static str) -> Self {
        self.state = state;
        self
    }

    /// The record of what resolving `name` answered.
    pub(super) fn resolved(
        store: &Store,
        in_use: &InUse,
        name: &str,
        outcome: &Result<std::sync::Arc<tool_store::Resolved>, Unresolved>,
    ) -> Self {
        let mut record = Self::of(store, in_use, name);
        match outcome {
            Ok(resolved) => {
                record.state = "ok";
                record.version.clone_from(&resolved.version);
                record.provenance = Some(resolved.provenance.to_string());
                record.bins.clone_from(&resolved.bins);
                record.installed = resolved.installed;
                record.size = resolved.size;
                record.seconds = Some(resolved.seconds);
                record.notes.clone_from(&resolved.notes);
                record.inputs.clone_from(&resolved.inputs);
                // A pin no source of the store's yields (an override) is
                // still the pin the tool satisfies.
                if record.pin.is_none()
                    && let Some(pin) = &resolved.pin
                {
                    record.pin = Some((pin.clone(), "declared".to_owned()));
                }
            }
            Err(error) => {
                record.state = if error.installable {
                    "installable"
                } else {
                    error.kind.code()
                };
                record.cause = Some(error.cause.clone());
                record.detail = Some(error.detail.clone()).filter(|detail| !detail.is_empty());
            }
        }
        record
    }

    /// The record as one JSON object, fields in the contract's order;
    /// `repository` is the git common directory of the root.
    pub(super) fn json(
        &self,
        store: &Store,
        repository: Option<&std::path::Path>,
    ) -> serde_json::Value {
        let from_host = self
            .provenance
            .as_deref()
            .is_some_and(|provenance| provenance.starts_with("host:"));
        json!({
            "type": "tool",
            "name": self.name,
            "used": self.used,
            "pin": self.pin.as_ref().map(|(value, _)| value),
            "pin_source": self.pin.as_ref().map(|(_, source)| source),
            "state": self.state,
            "version": self.version,
            "provenance": self.provenance,
            "key": self.provenance.as_deref().and_then(|provenance| provenance.strip_prefix("store:")),
            "bins": self
                .bins
                .iter()
                .map(|(name, path)| json!({"name": name, "path": path}))
                .collect::<Vec<_>>(),
            "installed": self.installed,
            "size": self.size,
            "seconds": self.seconds,
            "cause": self.cause,
            "detail": self.detail,
            "notes": self.notes,
            "inputs": self.inputs.as_ref().map(|key| json!({"files": key.files, "digest": key.digest})),
            "hints": if from_host { Vec::new() } else { hints(store, &self.name) },
            "outside_runs": self.outside_runs,
            "repository": repository,
        })
    }
}

/// Resolve `names` one by one and print each; the exit is withheld when
/// one does not resolve. `in_use` is what the records' `used` and
/// `outside_runs` read.
fn resolve_each(
    store: &Store,
    names: &[String],
    in_use: &InUse,
    json: bool,
    repository: Option<&std::path::Path>,
) -> Exit {
    let mut exit = Exit::Clean;
    for name in names {
        if run_exec::signals::interrupted() {
            break;
        }
        let outcome = store.resolve(name);
        if json {
            outln!(
                "{}",
                Record::resolved(store, in_use, name, &outcome).json(store, repository)
            );
        }
        match outcome {
            Ok(resolved) => {
                if !json {
                    outln!(
                        "tool {name} ok version {} provenance {}{}{}{}",
                        resolved.version.as_deref().unwrap_or("-"),
                        resolved.provenance,
                        if resolved.installed { " installed" } else { "" },
                        resolved
                            .size
                            .map(|size| format!(" size {}", shown_size(size)))
                            .unwrap_or_default(),
                        resolved
                            .inputs
                            .as_ref()
                            .map(|key| format!(" inputs {} digest {}", key.files, key.digest))
                            .unwrap_or_default()
                    );
                }
                for note in &resolved.notes {
                    eprintln!("note: {name}: {note}");
                }
                if !matches!(resolved.provenance, tool_store::Provenance::Host(_)) {
                    hint_lines(store, name);
                }
            }
            // Asked without installing (doctor), a tool a recipe would
            // install can be had: said so, and no failure.
            Err(error) if error.installable => {
                if !json {
                    outln!("tool {name} installable: {}", error.cause);
                }
                hint_lines(store, name);
            }
            Err(error) => {
                exit = Exit::Withheld;
                if !json {
                    outln!("tool {name} {}", error.kind.code());
                }
                unresolved(&error);
                hint_lines(store, name);
            }
        }
    }
    exit
}

fn install(args: ToolsInstallArgs) -> Exit {
    let options = Options {
        offline: args.offline,
        frozen: args.frozen,
        json: args.json,
        ..Options::default()
    };
    let world = match World::open(args.root, false) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let (store, carrying) =
        match super::tools::open_carrying(&world.mapped, &options, &world.root, args.refresh) {
            Ok(found) => found,
            Err(error) => return super::store_refusal(args.json, &error),
        };
    let in_use = InUse::of(&world).carrying(&carrying);
    let names = match named(&store, &args.tools) {
        Ok(names) if names.is_empty() => in_use.all(),
        Ok(names) => names,
        Err(exit) => return exit,
    };
    if args.json {
        outln!("{}", header("tools install", &world, &store));
    }
    let repository = repository(&world.root);
    let exit = run_exec::signals::ending(|| {
        resolve_each(&store, &names, &in_use, args.json, repository.as_deref())
    });
    write_lock(&store);
    if carrying.failed && exit == Exit::Clean {
        return Exit::Withheld;
    }
    exit
}

/// Writes what was resolved into the local lock; a lock that cannot be
/// written is a warning, since the tools resolved all the same.
pub(super) fn write_lock(store: &Store) {
    if let Err(error) = store.write_lock() {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Warning,
                &diagnostics::TOOL_LOCK_UNWRITABLE,
                &format!("the local tool lock was not written: {}", error.message),
                &store.lock_path().to_string_lossy(),
                None,
            )
        );
    }
}

/// The tools named on the command line, each declared; a name no tool
/// has is a usage error.
fn named(store: &Store, names: &[String]) -> Result<Vec<String>, Exit> {
    let known: Vec<&str> = store.tool_names().collect();
    for name in names {
        if !known.contains(&name.as_str()) {
            eprintln!("relmap: no tool is named {name}");
            return Err(Exit::Usage);
        }
    }
    Ok(names.to_vec())
}

fn doctor(args: ToolsDoctorArgs) -> Exit {
    // Whether a tool can be had is no question of the lock: doctor never
    // writes it, so it does not hold the host to what it records either.
    let options = Options {
        no_install: true,
        frozen: false,
        json: args.json,
        ..Options::default()
    };
    let (world, store, carrying) = match opened(args.root, &options) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let in_use = InUse::of(&world).carrying(&carrying);
    let names = match named(&store, &args.tools) {
        Ok(names) if names.is_empty() => in_use.all(),
        Ok(names) => names,
        Err(exit) => return exit,
    };
    if args.json {
        outln!("{}", header("tools doctor", &world, &store));
    } else {
        outln!("store {}", store.root().display());
        outln!("platform {}", store.platform().id());
    }
    let repository = repository(&world.root);
    let exit = resolve_each(&store, &names, &in_use, args.json, repository.as_deref());
    if carrying.failed && exit == Exit::Clean {
        return Exit::Withheld;
    }
    exit
}

/// `relmap tools versions NAME`: what the tool lists, newest first.
fn versions(args: ToolsVersionsArgs) -> Exit {
    let options = Options {
        frozen: true,
        json: args.json,
        ..Options::default()
    };
    let (_, store, _) = match opened(args.root, &options) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    if !store.tool_names().any(|name| name == args.tool) {
        eprintln!("relmap: no tool is named {}", args.tool);
        return Exit::Usage;
    }
    let listing = match store.versions(&args.tool) {
        Ok(listing) => listing,
        Err(cause) => {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::TOOL_NO_VERSION,
                    &format!("{}: {cause}", args.tool),
                    &args.tool,
                    None,
                )
            );
            return Exit::Withheld;
        }
    };
    for listed in listing
        .versions
        .iter()
        .filter(|listed| args.pre || !listed.pre)
    {
        let aliases: Vec<&str> = listing
            .aliases
            .iter()
            .filter(|(_, version)| **version == listed.version)
            .map(|(name, _)| name.as_str())
            .collect();
        if args.json {
            outln!(
                "{}",
                json!({
                    "type": "version",
                    "tool": args.tool,
                    "version": listed.version,
                    "raw": listed.raw,
                    "pre": listed.pre,
                    "aliases": aliases,
                })
            );
        } else {
            outln!(
                "{}{}{}{}",
                listed.version,
                if listed.raw == listed.version {
                    String::new()
                } else {
                    format!(" raw {}", listed.raw)
                },
                if listed.pre { " pre" } else { "" },
                if aliases.is_empty() {
                    String::new()
                } else {
                    format!(" alias {}", aliases.join(","))
                }
            );
        }
    }
    Exit::Clean
}

/// `relmap tools outdated`: the lock against what each tool lists.
fn outdated(args: ToolsArgs) -> Exit {
    let options = Options {
        frozen: true,
        json: args.json,
        ..Options::default()
    };
    let (_, store, _) = match opened(args.root, &options) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let mut exit = Exit::Clean;
    for row in store.outdated() {
        match row {
            Ok(row) => {
                let behind = match (&row.locked, &row.wanted) {
                    (Some(locked), Some(wanted)) => locked != wanted,
                    _ => false,
                };
                if behind && exit == Exit::Clean {
                    exit = Exit::Findings;
                }
                if args.json {
                    outln!(
                        "{}",
                        json!({
                            "type": "outdated",
                            "tool": row.tool,
                            "pin": row.pin,
                            "locked": row.locked,
                            "wanted": row.wanted,
                            "latest": row.latest,
                            "behind": behind,
                        })
                    );
                } else {
                    outln!(
                        "tool {} pin {} locked {} wanted {} latest {}{}",
                        row.tool,
                        row.pin.as_deref().unwrap_or("-"),
                        row.locked.as_deref().unwrap_or("-"),
                        row.wanted.as_deref().unwrap_or("-"),
                        row.latest.as_deref().unwrap_or("-"),
                        if behind { " behind" } else { "" }
                    );
                }
            }
            Err((tool, cause)) => {
                exit = Exit::Withheld;
                eprintln!(
                    "{}",
                    diagnostics::render(
                        Level::Error,
                        &diagnostics::TOOL_NO_VERSION,
                        &format!("{tool}: {cause}"),
                        &tool,
                        None,
                    )
                );
            }
        }
    }
    exit
}

/// The day a time falls on, as `YYYY-MM-DD`, in UTC.
fn day(at: SystemTime) -> String {
    let days = at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 86_400) as i64;
    // Civil date from a day count (the proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn entry_json(entry: &tool_store::Entry) -> serde_json::Value {
    json!({
        "type": "entry",
        "tool": entry.tool,
        "version": entry.version,
        "resolved": entry.resolved,
        "platform": entry.platform,
        "key": entry.key,
        "prefix": entry.prefix,
        "bytes": entry.bytes,
        "files": entry.files,
        "last_used": day(entry.last_used),
        "built_from_repository": entry.input_keyed,
    })
}

fn entry_line(entry: &tool_store::Entry) -> String {
    format!(
        "entry {} version {} platform {} key {} bytes {} last-used {}{}",
        entry.tool,
        entry
            .resolved
            .as_deref()
            .or(entry.version.as_deref())
            .unwrap_or("-"),
        entry.platform,
        entry.key,
        entry.bytes,
        day(entry.last_used),
        if entry.input_keyed { " built" } else { "" }
    )
}

pub(crate) fn store(command: StoreCommand) -> Exit {
    let options = Options {
        no_install: true,
        frozen: true,
        ..Options::default()
    };
    match command {
        StoreCommand::Path(args) => {
            let store = match store_alone(&options, args.json) {
                Ok(store) => store,
                Err(exit) => return exit,
            };
            if args.json {
                outln!("{}", json!({"type": "store", "path": store.root()}));
            } else {
                outln!("{}", store.root().display());
            }
            Exit::Clean
        }
        StoreCommand::Ls(args) => {
            let store = match store_alone(&options, args.json) {
                Ok(store) => store,
                Err(exit) => return exit,
            };
            let entries = store.entries();
            for entry in &entries {
                if args.json {
                    outln!("{}", entry_json(entry));
                } else {
                    outln!("{}", entry_line(entry));
                }
            }
            if !args.json {
                outln!("store: entries={}", entries.len());
            }
            Exit::Clean
        }
        StoreCommand::Verify(args) => {
            let store = match store_alone(&options, args.json) {
                Ok(store) => store,
                Err(exit) => return exit,
            };
            let checked = store.verify();
            let mut damaged = 0usize;
            for (entry, intact, whole) in &checked {
                if !intact {
                    damaged += 1;
                    eprintln!(
                        "{}",
                        diagnostics::render(
                            Level::Error,
                            &diagnostics::TOOL_STORE_CORRUPT,
                            &format!(
                                "{}: the entry {} is not what was installed; the next run that uses it rebuilds it",
                                entry.tool, entry.key
                            ),
                            &entry.prefix.to_string_lossy(),
                            None,
                        )
                    );
                }
                let checked = if whole.is_some() {
                    "whole"
                } else {
                    "executables"
                };
                if args.json {
                    let mut record = entry_json(entry);
                    record["intact"] = json!(intact);
                    record["checked"] = json!(checked);
                    record["files"] = json!(whole);
                    outln!("{record}");
                } else {
                    outln!(
                        "{} {} checked {}",
                        entry_line(entry),
                        if *intact { "intact" } else { "damaged" },
                        match whole {
                            Some(files) => format!("whole files={files}"),
                            None => checked.to_owned(),
                        }
                    );
                }
            }
            if !args.json {
                outln!("store: entries={} damaged={damaged}", checked.len());
            }
            if damaged == 0 {
                Exit::Clean
            } else {
                Exit::Findings
            }
        }
        StoreCommand::Log(args) => {
            let store = match store_alone(&options, args.json()) {
                Ok(store) => store,
                Err(exit) => return exit,
            };
            super::log::log(store.root(), &args)
        }
        StoreCommand::Gc(args) => {
            let store = match store_alone(&options, args.json) {
                Ok(store) => store,
                Err(exit) => return exit,
            };
            let report = match store.gc(&GcOptions {
                older_than: Some(Duration::from_secs(args.older_than.saturating_mul(86_400))),
                keep_input_keyed: Some(args.keep_built),
                max_bytes: args.max_size,
                keep: locked_keys(),
                work_copies: work_copies_dir(),
                dry_run: args.dry_run,
                spare_shared: false,
                keep_caches: Vec::new(),
            }) {
                Ok(report) => report,
                Err(error) => return super::store_refusal(args.json, &error),
            };
            if args.json {
                outln!(
                    "{}",
                    json!({
                        "type": "gc",
                        "dry_run": args.dry_run,
                        "removed": report.removed.iter().map(entry_json).collect::<Vec<_>>(),
                        "busy": report.busy.iter().map(entry_json).collect::<Vec<_>>(),
                        "downloads": report.downloads,
                        "leftovers": report.leftovers,
                        "caches": report.caches.iter().map(|(name, bytes)| json!({"cache": name, "bytes": bytes, "reason": report.reasons.get(name), "checkout_gone": report.gone.get(name).filter(|_| report.reasons.get(name) == Some(&"checkout-gone")), "repository_gone": report.gone.get(name).filter(|_| report.reasons.get(name) == Some(&"repository-gone"))})).collect::<Vec<_>>(),
                        "busy_caches": report.busy_caches,
                        "work_copies": report.work.iter().map(|(dir, checkout, bytes)| json!({"dir": dir, "checkout_gone": checkout, "bytes": bytes})).collect::<Vec<_>>(),
                        "busy_work_copies": report.busy_work,
                        "exec": report.answers.iter().map(|(name, checkout)| json!({"file": name, "checkout_gone": checkout})).collect::<Vec<_>>(),
                        "bytes": report.bytes,
                        "over_limit": report.over_limit,
                    })
                );
            } else {
                let verb = if args.dry_run {
                    "would-remove"
                } else {
                    "removed"
                };
                for entry in &report.removed {
                    outln!("{verb} {}", entry_line(entry));
                }
                for entry in &report.busy {
                    outln!("busy {}", entry_line(entry));
                }
                for (name, bytes) in &report.caches {
                    let reason = report.reasons.get(name).copied().unwrap_or("age");
                    match report.gone.get(name) {
                        Some(gone) => outln!("{verb} cache {name} bytes={bytes} {reason}={gone}"),
                        None => outln!("{verb} cache {name} bytes={bytes} reason={reason}"),
                    }
                }
                for name in &report.busy_caches {
                    outln!("busy cache {name}");
                }
                for (dir, checkout, bytes) in &report.work {
                    outln!("{verb} work-copy {dir} bytes={bytes} checkout-gone={checkout}");
                }
                for dir in &report.busy_work {
                    outln!("busy work-copy {dir}");
                }
                for (name, checkout) in &report.answers {
                    outln!("{verb} exec {name} checkout-gone={checkout}");
                }
                if let (Some(left), Some(limit)) = (report.over_limit, args.max_size) {
                    outln!(
                        "store: over the bound: bytes={left} max-size={limit}; what is in use stays"
                    );
                }
                outln!(
                    "store: {verb}={} busy={} downloads={} leftovers={} bytes={} caches={} busy-caches={} work-copies={} busy-work-copies={} exec={}",
                    report.removed.len(),
                    report.busy.len(),
                    report.downloads,
                    report.leftovers,
                    report.bytes,
                    report.caches.len(),
                    report.busy_caches.len(),
                    report.work.len(),
                    report.busy_work.len(),
                    report.answers.len()
                );
            }
            Exit::Clean
        }
    }
}

/// Where work copies are kept: `$XDG_CACHE_HOME/relmap/work`, else
/// `~/.cache/relmap/work`, as the runs that make them put them.
fn work_copies_dir() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| std::path::PathBuf::from(home).join(".cache"))
        })?;
    Some(base.join("relmap").join("work"))
}
