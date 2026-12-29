//! `relmap tools path|exec|shims`: the map's tools outside a run. A
//! name's path, the tool run in relmap's place, and shims; `tools exec`
//! answers from a per-checkout file while its inputs are unchanged.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use changelog_model::Families;
use diagnostics::Level;
use run_exec::Options;
use serde_json::{Value, json};
use tool_store::{Provenance, Resolved, SHIM_ROOT, SHIM_TOOL, Store, TaskEnv};

use super::World;
use super::store::{InUse, Record, header, unresolved, write_lock};
use crate::session::Session;
use crate::vet::Documents;
use crate::{Exit, Indexing};

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsPathArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    pub(super) root: Option<PathBuf>,
    /// Install nothing: a tool only a recipe provides resolves only when
    /// the store holds it already
    #[arg(long)]
    pub(super) no_install: bool,
    /// Write the header and one tool record per tool (relmap-tools/1)
    /// instead of one line per executable
    #[arg(long)]
    pub(super) json: bool,
    /// Serve the requests from a carried library: a run library of tools
    /// the program asking for them passes, read from FILE, or from
    /// standard input for `-`; repeatable, one per namespace. No map is
    /// needed, and the requests are NS.TOOL[@RANGE][:EXE]
    #[arg(long, value_name = "FILE|-")]
    pub(super) library: Vec<String>,
    /// Serve the requests from relmap's built-in libraries, each read as
    /// a carried library is: a tool is served through its recipes that
    /// only fetch and unpack, each download with a digest, from any
    /// directory and with or without a map; the requests are
    /// NS.TOOL[@RANGE][:EXE]
    #[arg(long)]
    pub(super) builtin: bool,
    /// With --library or --builtin: take the executable on PATH where the
    /// tool's version probe finds it in the effective range, unchecked by
    /// any digest (provenance host:PATH); otherwise serve as without it
    #[arg(long)]
    pub(super) prefer_host: bool,
    /// With --library or --builtin: serve from the store alone and record nothing,
    /// even inside a root
    #[arg(long)]
    pub(super) no_root: bool,
    /// With --library or --builtin: list the tool anew and serve the newest version
    /// in range, past what the lock and the store hold
    #[arg(long)]
    pub(super) refresh: bool,
    /// With --library or --builtin: fetch nothing; serve what the store holds, or
    /// build from the download cache
    #[arg(long)]
    pub(super) offline: bool,
    /// With --library or --builtin: refuse a resolution that differs from what the
    /// local lock records, before anything is fetched
    #[arg(long)]
    pub(super) frozen: bool,
    /// With --library or --builtin: `full` rehashes every file of the entry at the
    /// serve, not only the executables served
    #[arg(long, value_name = "full")]
    pub(super) verify: Option<String>,
    /// The tools, each by its NS.NAME or by the name of an executable it
    /// provides (default: every tool in use: what a check, fix, test or
    /// install of the whole repository would use, and what the map
    /// needs outside its runs); with --library or --builtin,
    /// NS.TOOL[@RANGE][:EXE]
    #[arg(value_name = "NS.TOOL|EXE")]
    pub(super) names: Vec<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsExecArgs {
    /// Set nothing but PATH: none of the tool's declared environment,
    /// dropped variables and cache locations
    #[arg(long)]
    plain: bool,
    /// What a shim asks for: outside any root, or where the root's map
    /// provides no such executable, run the next one of that name on
    /// PATH instead of failing
    #[arg(long)]
    shim: bool,
    /// The executable, by its name or by the NS.NAME of its tool
    #[arg(value_name = "EXE")]
    exe: String,
    /// The tool's arguments; write -- before them
    #[arg(
        value_name = "ARGS",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    args: Vec<OsString>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ToolsShimsArgs {
    /// The directory the shims are written to, created when missing
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// A repository root whose tools get a shim; repeatable (default:
    /// the nearest directory at or above the current one that holds
    /// map/)
    #[arg(long = "root", value_name = "DIR")]
    roots: Vec<PathBuf>,
    /// Roots named by a pattern: an absolute path with exactly one `*`,
    /// matching the directories that hold map/; repeatable
    #[arg(long = "roots", value_name = "PATTERN")]
    patterns: Vec<String>,
}

/// What an executable name means in a map.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Provided {
    /// One tool provides it. `exe` is the executable's name; `None`
    /// (the tool was named, not an executable) is the tool's own.
    One { tool: String, exe: Option<String> },
    /// Several tools provide it at the step that decides.
    Ambiguous(Vec<String>),
    /// Several tools provide it and all came to one version
    /// ([`agreed`]): the one that runs, then the others. Only an answer
    /// file says so, beside the answer that holds while they agree.
    Same(Vec<String>),
    /// Several declared tools provide it, and which of them are in use
    /// decides: that takes the files of the repository, so it is asked
    /// only for a name that needs it.
    Unsettled(Vec<String>),
}

/// Every name `tools path` and `tools exec` take: a tool's `NS.TOOL`,
/// and an executable's by the one tool in use that provides it, else
/// the one that declares it. Without `used`, a name several tools
/// declare is left unsettled.
fn provided(store: &Store, used: Option<&[String]>) -> BTreeMap<String, Provided> {
    let mut by_name: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    let tools: Vec<String> = store.tool_names().map(str::to_owned).collect();
    for tool in &tools {
        for name in store.executables(tool) {
            let (in_use, declared) = by_name.entry(name).or_default();
            if used.is_some_and(|used| used.contains(tool)) {
                in_use.push(tool.clone());
            }
            declared.push(tool.clone());
        }
    }
    let mut out: BTreeMap<String, Provided> = by_name
        .into_iter()
        .map(|(name, (in_use, declared))| {
            let candidates = if in_use.is_empty() { declared } else { in_use };
            let meaning = match candidates.as_slice() {
                [tool] => Provided::One {
                    tool: tool.clone(),
                    exe: Some(name.clone()),
                },
                _ if used.is_none() => Provided::Unsettled(candidates),
                _ => Provided::Ambiguous(candidates),
            };
            (name, meaning)
        })
        .collect();
    // `NS.TOOL` always settles it, whatever executable has that name.
    for tool in tools {
        out.insert(tool.clone(), Provided::One { tool, exe: None });
    }
    out
}

/// What several tools that provide one name resolve to, where all come
/// to one version: the one that runs, and the others. Those that differ
/// are asked once more: one may have been listed before a release that
/// another has found since.
fn compared(store: &Store, name: &str, tools: &[String]) -> Result<Agreed, Differing> {
    match compared_once(store, name, tools) {
        Err(differing) if differing.missing.is_empty() => {
            for tool in tools {
                store.forget(tool);
            }
            compared_once(store, name, tools)
        }
        outcome => outcome,
    }
}

/// One try of [`compared`].
fn compared_once(store: &Store, name: &str, tools: &[String]) -> Result<Agreed, Differing> {
    let outcomes: Vec<_> =
        run_exec::signals::ending(|| tools.iter().map(|tool| store.resolve(tool)).collect());
    let mut same: Vec<Arc<Resolved>> = Vec::new();
    let mut differing = Differing::default();
    for (tool, outcome) in tools.iter().zip(outcomes) {
        match outcome {
            Ok(one) => {
                differing.said.push(match &one.version {
                    Some(version) => format!("{tool} {version}"),
                    None => format!("{tool} of no known version"),
                });
                same.push(one);
            }
            Err(error) => {
                differing.said.push(format!(
                    "{tool}, which cannot be had ({})",
                    error.kind.code()
                ));
                differing.missing.push(error);
            }
        }
    }
    let version = same.first().and_then(|one| one.version.clone());
    if version.is_none()
        || !differing.missing.is_empty()
        || same.iter().any(|one| one.version != version)
    {
        return Err(differing);
    }
    // One that holds the executable goes before a host tool that has to
    // look it up on PATH, where it may be of neither's version.
    let runs = same
        .iter()
        .position(|one| one.bins.iter().any(|(known, _)| known == name))
        .or_else(|| {
            same.iter()
                .position(|one| located(store, one, Some(name)).is_ok())
        })
        .unwrap_or(0);
    let first = same.remove(runs);
    Ok((first, same))
}

/// The tool that runs, and the others of its version.
type Agreed = (Arc<Resolved>, Vec<Arc<Resolved>>);

/// Why several tools do not stand for each other.
#[derive(Default)]
struct Differing {
    /// Each tool with what it came to.
    said: Vec<String>,
    /// Those that could not be had.
    missing: Vec<tool_store::Unresolved>,
}

/// [`compared`], with the request error said where they do not agree:
/// withheld where one could not be had, else a usage error. The local
/// lock is written either way: resolving may have installed them.
fn agreed(store: &Store, name: &str, tools: &[String]) -> Result<Agreed, Exit> {
    let outcome = compared(store, name, tools);
    write_lock(store);
    outcome.map_err(|differing| {
        for error in &differing.missing {
            eprintln!(
                "relmap: {name}: {} cannot be had ({}): {}",
                error.tool,
                error.kind.code(),
                error.cause
            );
        }
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::AMBIGUOUS_EXECUTABLE,
                &format!(
                    "{name} is an executable several tools provide, not all at one version ({}); name one as NS.TOOL",
                    differing.said.join(", ")
                ),
                "the request",
                None,
            )
        );
        if differing.missing.is_empty() {
            eprintln!(
                "  help: where one was resolved before a release, `relmap tools install --refresh` resolves them again"
            );
            Exit::Usage
        } else {
            Exit::Withheld
        }
    })
}

/// The path of a resolved tool's executable `exe` (`None`: its own). A
/// recipe-only name of a host tool is looked up on the invoking PATH
/// without shim directories. `Err` says why there is none.
fn located(store: &Store, resolved: &Resolved, exe: Option<&str>) -> Result<PathBuf, String> {
    let Some(name) = exe else {
        return resolved.exe().cloned().ok_or_else(|| {
            format!(
                "{} resolved to {} and holds no executable",
                resolved.tool, resolved.provenance
            )
        });
    };
    if let Some((_, path)) = resolved.bins.iter().find(|(known, _)| known == name) {
        return Ok(path.clone());
    }
    match &resolved.provenance {
        Provenance::Host(_) => {
            tool_store::which_without_shims(name, store.host_path()).ok_or_else(|| {
                format!(
                    "{} was resolved from the host ({}), and {name} is not on PATH",
                    resolved.tool, resolved.provenance
                )
            })
        }
        provenance => Err(format!(
            "{} was resolved from {provenance}, which holds no {name}",
            resolved.tool
        )),
    }
}

/// `relmap tools path`: one `exe NAME tool NS.TOOL version V provenance
/// P path PATH` line per executable of the named tools, or of every
/// tool in use.
pub(super) fn path(args: ToolsPathArgs) -> Exit {
    if !args.library.is_empty() || args.builtin {
        return super::serve::path(args);
    }
    if args.no_root
        || args.refresh
        || args.offline
        || args.frozen
        || args.verify.is_some()
        || args.prefer_host
    {
        eprintln!(
            "relmap: --no-root, --refresh, --offline, --frozen, --verify and --prefer-host serve a request; give --library or --builtin"
        );
        return Exit::Usage;
    }
    let options = Options {
        no_install: args.no_install,
        json: args.json,
        ..Options::default()
    };
    let world = match World::open(args.root, false) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let in_use = InUse::of(&world);
    // What to print: a tool with one of its executables, or with all.
    let mut wanted: Vec<(String, Option<String>)> = Vec::new();
    if args.names.is_empty() {
        wanted.extend(in_use.all().into_iter().map(|tool| (tool, None)));
    } else {
        let names = provided(&store, Some(&in_use.all()));
        for name in &args.names {
            match names.get(name) {
                Some(Provided::One { tool, exe }) => wanted.push((tool.clone(), exe.clone())),
                Some(
                    Provided::Ambiguous(tools) | Provided::Same(tools) | Provided::Unsettled(tools),
                ) => match agreed(&store, name, tools) {
                    Ok((first, _)) => wanted.push((first.tool.clone(), Some(name.clone()))),
                    Err(exit) => return exit,
                },
                None => {
                    eprintln!("relmap: no tool or executable is named {name}");
                    return Exit::Usage;
                }
            }
        }
    }
    let repository = super::store::repository(&world.root);
    if args.json {
        outln!("{}", header("tools path", &world, &store));
    }
    let mut exit = Exit::Clean;
    let mut recorded: BTreeSet<String> = BTreeSet::new();
    for (tool, exe) in &wanted {
        let outcome = run_exec::signals::ending(|| store.resolve(tool));
        if args.json && recorded.insert(tool.clone()) {
            outln!(
                "{}",
                Record::resolved(&store, &in_use, tool, &outcome)
                    .json(&store, repository.as_deref())
            );
        }
        let resolved = match outcome {
            Ok(resolved) => resolved,
            Err(error) => {
                exit = Exit::Withheld;
                unresolved(&error);
                continue;
            }
        };
        let bins: Vec<(String, PathBuf)> = match exe {
            None => resolved.bins.clone(),
            Some(name) => match located(&store, &resolved, Some(name)) {
                Ok(path) => vec![(name.clone(), path)],
                Err(why) => {
                    eprintln!("relmap: {name}: {why}");
                    exit = Exit::Withheld;
                    continue;
                }
            },
        };
        if !args.json {
            for (name, path) in &bins {
                outln!(
                    "exe {name} tool {tool} version {} provenance {} path {}",
                    resolved.version.as_deref().unwrap_or("-"),
                    resolved.provenance,
                    path.display()
                );
            }
        }
        for note in &resolved.notes {
            eprintln!("note: {tool}: {note}");
        }
    }
    write_lock(&store);
    exit
}

/// The schema of the answer file.
const ANSWERS_SCHEMA: &str = "relmap-exec/4";

/// The variables besides those a `provide env` names that decide what a
/// tool resolves to.
const RESOLUTION_VARIABLES: [&str; 5] = [
    "RELMAP_PLATFORM",
    "RELMAP_OS_RELEASE",
    "RELMAP_CPUINFO",
    "RELMAP_LIBC",
    "RELMAP_SYSTEM_VERSION",
];

/// The size and modification time (nanoseconds since the epoch) of what
/// is at `path`; `None` when nothing is.
fn stat(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
        });
    Some((meta.len(), modified))
}

/// What an executable is: the file its path resolves to, links
/// followed, with that file's inode, size and modification time; null
/// for a path nothing is at.
fn exe_id(path: &Path) -> Value {
    let Ok(real) = std::fs::canonicalize(path) else {
        return Value::Null;
    };
    let inode = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(&real).map_or(0, |meta| meta.ino())
        }
        #[cfg(not(unix))]
        {
            0
        }
    };
    match stat(&real) {
        Some((size, modified)) => json!([real, inode, size, modified]),
        None => Value::Null,
    }
}

/// A stamp entry: the path with its size and modification time, nulls
/// for a path nothing is at.
fn stamped(path: &Path) -> Value {
    match stat(path) {
        Some((size, modified)) => json!([path, size, modified]),
        None => json!([path, null, null]),
    }
}

/// Whether a stamp entry still describes what is at its path.
fn stamp_holds(entry: &Value) -> bool {
    let Some(path) = entry.get(0).and_then(Value::as_str) else {
        return false;
    };
    let now = stat(Path::new(path));
    let then = entry
        .get(1)
        .and_then(Value::as_u64)
        .zip(entry.get(2).and_then(Value::as_u64));
    now == then
}

/// What a checkout's answers derive from: relmap itself, the invoking
/// PATH without shim directories, the steering variables, and each file
/// and directory read. Each PATH has an answer file of its own; any
/// other change voids the file.
struct Stamp {
    /// The PATH tools are looked up on.
    path: String,
    /// Each variable's value, `None` when unset.
    env: BTreeMap<String, Option<String>>,
    /// Stamp entries, see [`stamped`].
    files: Vec<Value>,
}

impl Stamp {
    /// The stamp of the checkout at `root` as things stand: relmap's
    /// executable, every directory and file under `map/` and
    /// `map.local/`, `sources.kdl`, and each pin file a declared tool
    /// reads.
    fn taken(root: &Path, store: &Store) -> Self {
        let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
        if let Ok(own) = std::env::current_exe() {
            paths.insert(own);
        }
        for dir in ["map", "map.local"] {
            let mut pending = vec![root.join(dir)];
            while let Some(dir) = pending.pop() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.flatten() {
                        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                            pending.push(entry.path());
                        } else {
                            paths.insert(entry.path());
                        }
                    }
                }
                paths.insert(dir);
            }
        }
        paths.insert(root.join("sources.kdl"));
        let mut env: BTreeMap<String, Option<String>> = RESOLUTION_VARIABLES
            .iter()
            .map(|name| ((*name).to_owned(), std::env::var(name).ok()))
            .collect();
        let tools: Vec<String> = store.tool_names().map(str::to_owned).collect();
        for tool in &tools {
            paths.extend(store.pin_files(tool));
            for name in store.env_names(tool) {
                let value = std::env::var(&name).ok();
                env.insert(name, value);
            }
        }
        Self {
            path: store.host_path().to_owned(),
            env,
            files: paths.iter().map(|path| stamped(path)).collect(),
        }
    }
}

/// The answer file of one checkout under one PATH, as read or as about
/// to be written.
struct Answers {
    /// Where it is kept.
    file: PathBuf,
    /// The document: schema, root, relmap's version, the stamp, the
    /// names the map provides and the answers resolved so far.
    document: Value,
}

impl Answers {
    /// The answer file of the checkout at `root`, when it reads and its
    /// stamp still holds. Nothing of the map is read.
    fn valid(file: &Path, root: &Path, path: &str) -> Option<Self> {
        let text = std::fs::read_to_string(file).ok()?;
        let document: Value = serde_json::from_str(&text).ok()?;
        let text_at = |key: &str| document.get(key).and_then(Value::as_str);
        if text_at("schema") != Some(ANSWERS_SCHEMA)
            || text_at("relmap") != Some(env!("CARGO_PKG_VERSION"))
            || text_at("root").map(Path::new) != Some(root)
            || text_at("path") != Some(path)
        {
            return None;
        }
        let env = document.get("env")?.as_object()?;
        if !env
            .iter()
            .all(|(name, value)| std::env::var(name).ok().as_deref() == value.as_str())
        {
            return None;
        }
        if !document.get("files")?.as_array()?.iter().all(stamp_holds) {
            return None;
        }
        Some(Self {
            file: file.to_path_buf(),
            document,
        })
    }

    /// A new answer file for the checkout at `root`: the stamp, what
    /// each name means, and no answer yet.
    fn fresh(file: &Path, root: &Path, stamp: Stamp, names: &BTreeMap<String, Provided>) -> Self {
        Self {
            file: file.to_path_buf(),
            document: json!({
                "schema": ANSWERS_SCHEMA,
                "root": root,
                "relmap": env!("CARGO_PKG_VERSION"),
                "path": stamp.path,
                "env": stamp.env,
                "files": stamp.files,
                "provided": Self::meanings(names),
                "answers": {},
            }),
        }
    }

    fn meanings(names: &BTreeMap<String, Provided>) -> Value {
        names
            .iter()
            .map(|(name, meaning)| (name.clone(), Self::meant(meaning)))
            .collect::<serde_json::Map<String, Value>>()
            .into()
    }

    /// Records what `name` means now; the others keep what they were
    /// answered by.
    fn mean(&mut self, name: &str, meaning: &Provided) {
        let names = self.document.get_mut("provided");
        if let Some(names) = names.and_then(Value::as_object_mut) {
            names.insert(name.to_owned(), Self::meant(meaning));
        }
    }

    fn meant(meaning: &Provided) -> Value {
        match meaning {
            Provided::One { tool, exe } => json!({"tool": tool, "exe": exe}),
            Provided::Ambiguous(tools) => json!({"ambiguous": tools}),
            Provided::Same(tools) => json!({"same": tools}),
            Provided::Unsettled(tools) => json!({"unsettled": tools}),
        }
    }

    /// What `name` means in the checkout's map; `None` when the map
    /// provides no such executable.
    fn meaning(&self, name: &str) -> Option<Provided> {
        let entry = self.document.get("provided")?.get(name)?;
        let several = |key: &str| -> Option<Vec<String>> {
            let tools = entry.get(key)?.as_array()?.iter();
            Some(
                tools
                    .filter_map(|tool| tool.as_str().map(str::to_owned))
                    .collect(),
            )
        };
        if let Some(tools) = several("ambiguous") {
            return Some(Provided::Ambiguous(tools));
        }
        if let Some(tools) = several("same") {
            return Some(Provided::Same(tools));
        }
        if let Some(tools) = several("unsettled") {
            return Some(Provided::Unsettled(tools));
        }
        Some(Provided::One {
            tool: entry.get("tool")?.as_str()?.to_owned(),
            exe: entry.get("exe").and_then(Value::as_str).map(str::to_owned),
        })
    }

    /// The answer kept for `name`, when what it names is still there:
    /// the executable, and each store entry and cache it was resolved
    /// with.
    fn answer(&self, name: &str) -> Option<Answer> {
        let entry = self.document.get("answers")?.get(name)?;
        let texts = |key: &str| -> Option<Vec<String>> {
            entry
                .get(key)?
                .as_array()?
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect()
        };
        let answer = Answer {
            exe: PathBuf::from(entry.get("exe")?.as_str()?),
            exe_id: entry.get("exe_id")?.clone(),
            dirs: texts("dirs")?.into_iter().map(PathBuf::from).collect(),
            set: entry
                .get("set")?
                .as_object()?
                .iter()
                .map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect::<Option<Vec<_>>>()?,
            drop: texts("drop")?,
            caches: texts("caches")?.into_iter().map(PathBuf::from).collect(),
            cache_vars: texts("cache_vars")?,
            markers: entry
                .get("markers")?
                .as_array()?
                .iter()
                .map(|marker| {
                    Some((
                        PathBuf::from(marker.get(0)?.as_str()?),
                        marker.get(1)?.as_u64()?,
                    ))
                })
                .collect::<Option<Vec<_>>>()?,
            inputs: entry.get("inputs")?.as_array()?.clone(),
            recheck: entry.get("recheck").and_then(Value::as_u64),
            hosts: entry
                .get("hosts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            others: entry
                .get("others")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        };
        // The executable it named is still the one resolved: a host
        // binary replaced or relinked since is probed and pinned again.
        let executable = std::fs::metadata(&answer.exe).is_ok_and(|meta| meta.is_file())
            && exe_id(&answer.exe) == answer.exe_id;
        let entries = answer
            .markers
            .iter()
            .all(|(marker, size)| stat(marker).is_some_and(|(now, _)| now == *size));
        let caches = answer.caches.iter().all(|dir| dir.is_dir());
        let root = Path::new(self.document.get("root")?.as_str()?);
        let inputs = answer.inputs.iter().all(|entry| input_holds(root, entry));
        let current = answer.recheck.is_none_or(|due| unix_now() < due);
        let path = self.document.get("path")?.as_str()?;
        let hosts = answer.hosts.iter().all(|entry| host_holds(path, entry));
        let others = answer.others.iter().all(|entry| {
            let path = entry.get(0).and_then(Value::as_str);
            path.is_some_and(|path| entry.get(1) == Some(&exe_id(Path::new(path))))
        });
        (executable && entries && caches && inputs && current && hosts && others).then_some(answer)
    }

    /// Keeps `answer` for `name`.
    fn keep(&mut self, name: &str, answer: &Answer) {
        let markers: Vec<Value> = answer
            .markers
            .iter()
            .map(|(marker, size)| json!([marker, size]))
            .collect();
        let set: serde_json::Map<String, Value> = answer
            .set
            .iter()
            .map(|(name, value)| (name.clone(), json!(value)))
            .collect();
        if let Some(answers) = self
            .document
            .get_mut("answers")
            .and_then(Value::as_object_mut)
        {
            answers.insert(
                name.to_owned(),
                json!({
                    "exe": answer.exe,
                    "exe_id": answer.exe_id,
                    "dirs": answer.dirs,
                    "set": set,
                    "drop": answer.drop,
                    "caches": answer.caches,
                    "cache_vars": answer.cache_vars,
                    "markers": markers,
                    "inputs": answer.inputs,
                    "recheck": answer.recheck,
                    "hosts": answer.hosts,
                    "others": answer.others,
                }),
            );
        }
    }

    /// Writes the file, whole or not at all. A file that cannot be
    /// written costs the next call a reading of the map and nothing
    /// else, so the failure is not said.
    fn write(&self) {
        let Some(dir) = self.file.parent() else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let mut staged = self.file.clone().into_os_string();
        staged.push(format!(".{}.tmp", std::process::id()));
        if std::fs::write(&staged, format!("{}\n", self.document)).is_err() {
            return;
        }
        if std::fs::rename(&staged, &self.file).is_err() {
            let _ = std::fs::remove_file(&staged);
            return;
        }
        // A file of a `PATH` not seen before: the checkout's oldest go
        // once it has more than it keeps.
        tool_store::trim_exec_answers(&self.file);
    }
}

/// How one executable is run: what the answer file keeps per name.
#[derive(Clone)]
struct Answer {
    /// The executable.
    exe: PathBuf,
    /// What the executable was when it was resolved ([`exe_id`]).
    exe_id: Value,
    /// The directories that lead the tool's PATH.
    dirs: Vec<PathBuf>,
    /// The variables set: the tools' `env` and each cache's variable.
    set: Vec<(String, String)>,
    /// The variables of the caller the tool does not inherit.
    drop: Vec<String>,
    /// The store caches the variables point at.
    caches: Vec<PathBuf>,
    /// The variables in `set` that point at a cache: the caller's own
    /// value of one stands.
    cache_vars: Vec<String>,
    /// The completion marker of each store entry the answer was
    /// resolved with, and its size.
    markers: Vec<(PathBuf, u64)>,
    /// For a tool built from the repository's files, the stamp of each
    /// path whose stat speaks for its inputs ([`Store::input_paths`]),
    /// relative to the root, taken before it was resolved.
    inputs: Vec<Value>,
    /// When a moving pin of the tools it was resolved with is next
    /// listed again, in seconds since the epoch ([`Store::recheck_due`]):
    /// the answer holds until then.
    recheck: Option<u64>,
    /// What PATH found then for each host that may stand for a tool of
    /// a `latest` pin ([`Store::newest_hosts`]): `[name, path, exe_id]`,
    /// nulls for none. Another host there voids the answer.
    hosts: Vec<Value>,
    /// The executables of the tools that provide the name at one version,
    /// where they are not the host's (those are in `hosts`): `[path,
    /// exe_id]`. Another file there voids the answer: they may differ now.
    others: Vec<Value>,
}

/// What PATH finds for a host executable: `[name, path, exe_id]`, nulls
/// for none.
fn host_stamped(path: &str, name: &str) -> Value {
    match tool_store::which_without_shims(name, path) {
        Some(found) => json!([name, found, exe_id(&found)]),
        None => json!([name, null, null]),
    }
}

/// Whether PATH still finds what a host stamp says.
fn host_holds(path: &str, entry: &Value) -> bool {
    entry
        .get(0)
        .and_then(Value::as_str)
        .is_some_and(|name| host_stamped(path, name) == *entry)
}

/// Now, in seconds since the epoch.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A stamp entry of a path relative to `root`.
fn input_stamped(root: &Path, path: &str) -> Value {
    match stat(&root.join(path)) {
        Some((size, modified)) => json!([path, size, modified]),
        None => json!([path, null, null]),
    }
}

/// Whether a stamp entry of a path relative to `root` still describes
/// what is there.
fn input_holds(root: &Path, entry: &Value) -> bool {
    let Some(path) = entry.get(0).and_then(Value::as_str) else {
        return false;
    };
    input_stamped(root, path) == *entry
}

/// Replaces relmap with `exe`, PATH led by `answer`'s directories
/// (`None`: the caller's). Unless `plain`, the tool's variables apply
/// and its caches are held while it runs. Returns if it cannot start.
fn become_tool(
    name: &str,
    exe: &Path,
    args: &[OsString],
    answer: Option<&Answer>,
    plain: bool,
    owner: Option<(&Path, &str)>,
) -> Exit {
    // A shim runs relmap again for the same name: a tool that resolves
    // to one would loop, so it fails here at once.
    if tool_store::is_shim(exe) {
        eprintln!(
            "relmap: {name}: resolves to {}, a relmap shim, which would run relmap again; the tool's own executable is needed",
            exe.display()
        );
        return Exit::Withheld;
    }
    let mut command = Command::new(exe);
    command.args(args);
    // What the tool runs of itself, through a shim from another
    // directory, is still this root's tool (see `inherited`).
    if let Some((root, tool)) = owner {
        command.env(SHIM_ROOT, root).env(SHIM_TOOL, tool);
    }
    if let Some(answer) = answer {
        // A slot of a repository's cache the answer recorded is lent
        // again: the checkout may have lost it to another since, and is
        // then lent the one its pool gives now.
        let mut answer = answer.clone();
        if !plain && let Some((root, _)) = owner {
            let size = tool_store::pool_size(&std::env::vars().collect());
            for dir in answer.caches.clone() {
                // One whose variable the caller sets is not used.
                let dir_text = dir.to_string_lossy();
                let callers_own = answer.set.iter().any(|(name, value)| {
                    *value == dir_text
                        && answer.cache_vars.contains(name)
                        && !answer.drop.contains(name)
                        && std::env::var_os(name).is_some_and(|value| !value.is_empty())
                });
                if callers_own {
                    continue;
                }
                let Some(lent) = tool_store::lend_again(&dir, root, size) else {
                    continue;
                };
                if lent.dir != dir {
                    let (from, to) = (dir.to_string_lossy(), lent.dir.to_string_lossy());
                    for (_, value) in &mut answer.set {
                        if *value == from {
                            *value = to.clone().into_owned();
                        }
                    }
                    for cache in &mut answer.caches {
                        if *cache == dir {
                            cache.clone_from(&lent.dir);
                        }
                    }
                }
                // Held from here: the hold below shares the lock.
                if tool_store::keep_across_exec(&lent.lock).is_ok() {
                    std::mem::forget(lent.lock);
                }
            }
        }
        let answer = &answer;
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let env = TaskEnv {
            path: answer.dirs.clone(),
            ..TaskEnv::default()
        };
        command.env("PATH", env.path_var(&inherited.to_string_lossy()));
        if !plain {
            for name in &answer.drop {
                command.env_remove(name);
            }
            // The caller's build directory or package cache is where the
            // caller wants the tool's output: a cache is relmap's choice
            // only where the caller made none. A dropped variable is not
            // the caller's to keep.
            let callers = |name: &String| {
                answer.cache_vars.contains(name)
                    && !answer.drop.contains(name)
                    && std::env::var_os(name).is_some_and(|value| !value.is_empty())
            };
            let mut unused: Vec<&str> = Vec::new();
            for (name, value) in &answer.set {
                if callers(name) {
                    unused.push(value);
                } else {
                    command.env(name, value);
                }
            }
            for dir in answer
                .caches
                .iter()
                .filter(|dir| !unused.contains(&dir.to_string_lossy().as_ref()))
            {
                // The lock goes with the tool: its file stays open in
                // the program relmap becomes.
                if let Some(lock) = tool_store::hold_cache(dir)
                    && tool_store::keep_across_exec(&lock).is_ok()
                {
                    std::mem::forget(lock);
                }
            }
        }
        for (marker, _) in &answer.markers {
            tool_store::mark_entry_used(marker);
            // The entry is held while the tool runs from it.
            if let Some(hold) = tool_store::hold_entry(&marker.with_extension(""))
                && tool_store::keep_across_exec(&hold).is_ok()
            {
                std::mem::forget(hold);
            }
        }
    }
    // The tool takes signals as if relmap had never blocked any.
    run_exec::signals::clear_in_child(&mut command);
    let error = replace(&mut command);
    eprintln!("relmap: {name}: cannot run {}: {error}", exe.display());
    Exit::Withheld
}

/// `exec`: the process becomes `command`. The error when it cannot.
#[cfg(unix)]
fn replace(command: &mut Command) -> std::io::Error {
    use std::os::unix::process::CommandExt as _;
    command.exec()
}

#[cfg(not(unix))]
fn replace(_command: &mut Command) -> std::io::Error {
    std::io::Error::other("the tool store supports Linux and macOS only")
}

/// What a shim does where no map answers: the next executable of that
/// name on PATH, directories of shims left out, in the caller's own
/// environment; a failure when there is none.
fn fall_through(name: &str, args: &[OsString], here: &Path) -> Exit {
    let path = std::env::var_os("PATH").unwrap_or_default();
    match tool_store::which_without_shims(name, &path.to_string_lossy()) {
        Some(exe) => become_tool(name, &exe, args, None, true, None),
        None => {
            eprintln!(
                "relmap: {name}: no map at or above {} provides it, and no other {name} is on PATH",
                here.display()
            );
            Exit::Withheld
        }
    }
}

/// `relmap tools exec`: the executable the map of the nearest root
/// resolves for a name, run in place of relmap. Every failure of
/// relmap's own is one line and exit 3; 1 and 2 are the tool's.
pub(super) fn exec(args: ToolsExecArgs) -> Exit {
    let name = args.exe.as_str();
    if args.shim
        && let Some(depth) = shim_depth().filter(|depth| *depth > MAX_SHIM_DEPTH)
    {
        eprintln!(
            "relmap: {name}: {depth} shims run inside each other ({SHIM_DEPTH}), more than {MAX_SHIM_DEPTH}: a tool resolves back to a shim"
        );
        return Exit::Withheld;
    }
    let here = match std::env::current_dir().and_then(|dir| dir.canonicalize()) {
        Ok(here) => here,
        Err(error) => {
            eprintln!("relmap: {name}: cannot read the current directory: {error}");
            return Exit::Withheld;
        }
    };
    let options = Options::default();
    // A shim the tool relmap became runs for one of that tool's own
    // executables, from whatever directory, keeps to that root and to
    // the environment the tool hands it.
    let inherited = args.shim.then(|| inherited(name, &options)).flatten();
    let found = match &inherited {
        Some(root) => Some(root.clone()),
        None if args.shim && in_cargo_sources(&here, &options) => None,
        None => super::nearest_root(&here),
    };
    let Some(root) = found else {
        if args.shim {
            return fall_through(name, &args.args, &here);
        }
        eprintln!("relmap: {name}: no map at or above {}", here.display());
        return Exit::Withheld;
    };
    let plain = args.plain || inherited.is_some();
    let path = tool_store::without_shims(options.env.get("PATH").map_or("", String::as_str));
    let file = match tool_store::exec_answers(&options.env, &root, &path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!(
                "relmap: {name}: the tool store cannot be used: {}",
                error.message
            );
            return Exit::Withheld;
        }
    };
    // Stamp unchanged: straight from the file, the map unread.
    if let Some(answers) = Answers::valid(&file, &root, &path) {
        let tool = match answers.meaning(name) {
            None if args.shim => return fall_through(name, &args.args, &here),
            Some(Provided::One { tool, .. }) => Some(tool),
            Some(Provided::Same(tools)) => tools.into_iter().next(),
            // Said below, where the map is read: the errors are rare
            // and need not be fast.
            None | Some(Provided::Ambiguous(_) | Provided::Unsettled(_)) => None,
        };
        if let Some(tool) = tool
            && let Some(answer) = answers.answer(name)
        {
            return become_tool(
                name,
                &answer.exe,
                &args.args,
                Some(&answer),
                plain,
                Some((&root, &tool)),
            );
        }
    }
    resolve_and_exec(&args, &here, &root, &file, &path, &options, plain)
}

/// Whether a shim runs inside another, or for a crate under cargo,
/// which replays a compiler's stderr on every later build: it says
/// nothing of the map there, whose diagnostics go to a log.
fn quiet_shim(options: &Options) -> bool {
    shim_depth().is_some_and(|depth| depth > 1)
        || ["CARGO_PKG_NAME", "CARGO_CRATE_NAME"].iter().any(|name| {
            options
                .env
                .get(*name)
                .is_some_and(|value| !value.is_empty())
        })
}

/// The map of a root as its documents say it, and its files only once
/// something asks for them: starting a tool costs the same in a
/// repository of any size.
struct Reading<'a> {
    root: &'a Path,
    options: &'a Options,
    session: Session<'static>,
    documents: Documents,
}

impl<'a> Reading<'a> {
    fn open(root: &'a Path, options: &'a Options) -> Result<Self, Exit> {
        let session = Session::new(Some(root.to_path_buf()), &UNTRACED, Families::All);
        let documents = saying(options, || Ok(crate::vet::documents_of(&session)?))?;
        Ok(Self {
            root,
            options,
            session,
            documents,
        })
    }

    /// The store over the map's tools. A recipe keyed by the files of a
    /// unit is refused by it: [`Self::world`] knows the units.
    fn store(&self) -> Result<Store, Exit> {
        let decls = super::decls_of(&self.documents, self.root);
        super::store_of(&self.documents, &decls, self.options, self.root)
    }

    /// The map classified against every file of the repository.
    fn world(self) -> Result<World, Exit> {
        let (root, session) = (self.root.to_path_buf(), self.session);
        saying(self.options, || {
            World::over(Some(root), false, Some(session.into_mapped()?))
        })
    }
}

/// How the changelog configuration is read beside the map.
static UNTRACED: Indexing = Indexing {
    jobs: 1,
    trace: false,
};

/// `open`, which writes the map's diagnostics to stderr; in a shim that
/// is [`quiet_shim`], to `shim-diagnostics.log` in relmap's state
/// directory instead, replaced at each reading.
fn saying<T>(options: &Options, open: impl FnOnce() -> Result<T, Exit>) -> Result<T, Exit> {
    if !quiet_shim(options) {
        return open();
    }
    let log = run_exec::evidence::default_parent(&options.env).and_then(|runs| {
        runs.parent()
            .map(|state| state.join("shim-diagnostics.log"))
    });
    let file = log
        .as_ref()
        .and_then(|log| {
            std::fs::create_dir_all(log.parent()?).ok()?;
            std::fs::File::create(log).ok()
        })
        .or_else(|| {
            std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/null")
                .ok()
        });
    match file.and_then(|file| run_exec::redirect_stderr(&file)) {
        Some(saved) => {
            let world = open();
            drop(saved);
            world
        }
        None => open(),
    }
}

/// The root of the tool relmap became, or of the task that runs, when
/// `name` is one of its tools' own: cargo runs rustc from each
/// dependency's directory, and another map there must not pick another
/// compiler for one build.
fn inherited(name: &str, options: &Options) -> Option<PathBuf> {
    let root = PathBuf::from(options.env.get(SHIM_ROOT)?);
    let tools: Vec<&str> = options.env.get(SHIM_TOOL)?.split_whitespace().collect();
    if !root.join("map").is_dir() {
        return None;
    }
    let path = tool_store::without_shims(options.env.get("PATH").map_or("", String::as_str));
    let meaning = match tool_store::exec_answers(&options.env, &root, &path)
        .ok()
        .and_then(|file| Answers::valid(&file, &root, &path))
    {
        // Several tools agree only while the answer kept for them holds.
        Some(answers) => match answers.meaning(name) {
            Some(Provided::Same(of)) if answers.answer(name).is_none() => {
                Some(Provided::Unsettled(of))
            }
            Some(Provided::Ambiguous(of)) => Some(Provided::Unsettled(of)),
            meaning => meaning,
        },
        None => {
            let store = Reading::open(&root, options).ok()?.store().ok()?;
            provided(&store, None).remove(name)
        }
    };
    let meaning = match meaning {
        Some(Provided::Unsettled(of)) if of.iter().any(|tool| tools.contains(&tool.as_str())) => {
            let world = Reading::open(&root, options).ok()?.world().ok()?;
            let store = world.store(options).ok()?;
            match provided(&store, Some(&InUse::of(&world).all())).remove(name) {
                Some(Provided::Ambiguous(of)) if compared(&store, name, &of).is_ok() => {
                    Some(Provided::Same(of))
                }
                meaning => meaning,
            }
        }
        meaning => meaning,
    };
    let own = |of: &String| tools.contains(&of.as_str());
    match meaning {
        Some(Provided::One { tool, .. }) => own(&tool),
        Some(Provided::Same(of)) => of.iter().any(own),
        _ => false,
    }
    .then_some(root)
}

/// Whether `here` lies in cargo's fetched sources under `CARGO_HOME`
/// (git checkouts, unpacked registry crates): a map there is the
/// dependency's, so a shim run there never takes its pins.
fn in_cargo_sources(here: &Path, options: &Options) -> bool {
    let home = match options
        .env
        .get("CARGO_HOME")
        .filter(|home| !home.is_empty())
    {
        Some(home) => PathBuf::from(home),
        None => match options.env.get("HOME").filter(|home| !home.is_empty()) {
            Some(home) => Path::new(home).join(".cargo"),
            None => return false,
        },
    };
    let home = home.canonicalize().unwrap_or(home);
    [
        home.join("git").join("checkouts"),
        home.join("registry").join("src"),
    ]
    .iter()
    .any(|sources| here.starts_with(sources))
}

/// The slow way of `tools exec`: the map is read and the tool resolved
/// as a run resolves it (installed when a recipe has to, the local lock
/// written), the answer file is rewritten, and relmap becomes the tool.
fn resolve_and_exec(
    args: &ToolsExecArgs,
    here: &Path,
    root: &Path,
    file: &Path,
    path: &str,
    options: &Options,
    plain: bool,
) -> Exit {
    let name = args.exe.as_str();
    let unread = || {
        // A shim stands for every name the roots it was written for
        // provide, so with the map unread it cannot tell whether this
        // root pins the name: it runs the next one on PATH, saying so,
        // so that the tools that would fix the map still run.
        if args.shim {
            if !quiet_shim(options) {
                eprintln!(
                    "relmap: {name}: the map at {} does not read, so the {name} it pins is unknown; running the next {name} on PATH",
                    root.display()
                );
            }
            return fall_through(name, &args.args, here);
        }
        eprintln!(
            "relmap: {name}: the map at {} does not read",
            root.display()
        );
        Exit::Withheld
    };
    let Ok(reading) = Reading::open(root, options) else {
        return unread();
    };
    let Ok(mut store) = reading.store() else {
        return Exit::Withheld;
    };
    // What was kept for other names stays while the stamp holds; a void
    // file starts again. What the name means is asked anew: the files
    // that settled it before are not in the stamp.
    let stamp = Stamp::taken(root, &store);
    let mut names = provided(&store, None);
    let mut answers = Answers::valid(file, root, path)
        .unwrap_or_else(|| Answers::fresh(file, root, stamp, &names));
    let mut meaning = names.remove(name);
    // The files are read only where the name or its tool asks for them:
    // one several tools declare, or one a unit's files key.
    let by_files = match &meaning {
        Some(Provided::Unsettled(_)) => true,
        Some(Provided::One { tool, .. }) => store
            .closure_names(tool)
            .iter()
            .any(|tool| store.keyed_by_units(tool)),
        _ => false,
    };
    if by_files {
        let Ok(world) = reading.world() else {
            return unread();
        };
        store = match world.store(options) {
            Ok(store) => store,
            Err(_) => return Exit::Withheld,
        };
        if matches!(meaning, Some(Provided::Unsettled(_))) {
            meaning = provided(&store, Some(&InUse::of(&world).all())).remove(name);
        }
    }
    // A name no longer provided stays in the table, to be asked anew: a
    // document outside map/ may declare it again, unseen by the stamp.
    if let Some(meaning) = &meaning {
        answers.mean(name, meaning);
    }
    // Several tools that provide the name are all resolved: where they
    // agree on the version, the first of them runs.
    let (tools, exe) = match meaning {
        Some(Provided::One { tool, exe }) => (vec![tool], exe),
        Some(Provided::Ambiguous(tools) | Provided::Same(tools) | Provided::Unsettled(tools)) => {
            (tools, Some(name.to_owned()))
        }
        None => {
            answers.write();
            if args.shim {
                return fall_through(name, &args.args, here);
            }
            eprintln!(
                "relmap: {name}: the map at {} provides no executable of that name",
                root.display()
            );
            return Exit::Withheld;
        }
    };
    // Inside a root that provides the name, a tool that cannot be had
    // is an error, for a shim as for anyone: never another version.
    let cannot = |error: &tool_store::Unresolved| {
        eprintln!(
            "relmap: {name}: {} cannot be had ({}): {}",
            error.tool,
            error.kind.code(),
            error.cause
        );
        Exit::Withheld
    };
    // A tool built from the repository's files keeps its answer with
    // the stat of its inputs, taken before they are hashed so that an
    // edit while it builds voids it; one built by a build action is
    // resolved anew each time.
    let closure: BTreeSet<String> = tools
        .iter()
        .flat_map(|tool| store.closure_names(tool))
        .collect();
    let inputs: Option<Vec<Value>> = closure
        .iter()
        .filter(|tool| store.built_from_repository(tool))
        .try_fold(BTreeSet::new(), |mut all, tool| {
            all.extend(store.input_paths(tool)?);
            Some(all)
        })
        .map(|paths| paths.iter().map(|path| input_stamped(root, path)).collect());
    let (resolved, others) = if let [tool] = tools.as_slice() {
        match run_exec::signals::ending(|| store.resolve(tool)) {
            Ok(resolved) => (resolved, Vec::new()),
            Err(error) if tool == OWN_TOOL => return own_unmet(&error, &args.args),
            Err(error) => return cannot(&error),
        }
    } else {
        let Ok((first, others)) = agreed(&store, name, &tools) else {
            answers.write();
            return Exit::Withheld;
        };
        // The answer below holds while all of them stay as they are.
        let same = std::iter::once(&first).chain(&others);
        let same = same.map(|one| one.tool.clone()).collect();
        answers.mean(name, &Provided::Same(same));
        (first, others)
    };
    let tool = resolved.tool.clone();
    if let Some(unlooked) = &resolved.unlooked
        && !quiet_shim(options)
    {
        eprintln!("relmap: note: {tool}: {unlooked}");
    }
    let located = match located(&store, &resolved, exe.as_deref()) {
        Ok(path) => path,
        Err(why) => {
            eprintln!("relmap: {name}: {why}");
            return Exit::Withheld;
        }
    };
    let env = match store.tool_env(&[tool.as_str()]) {
        Ok(env) => env,
        Err(error) => return cannot(&error),
    };
    write_lock(&store);
    let entries: Vec<Arc<Resolved>> = closure
        .iter()
        .filter_map(|tool| store.resolve(tool).ok())
        .collect();
    // What decides that several tools agree: each one's executables and
    // the program its version was read from, by name where PATH finds
    // them, else by path.
    let mut by_name: BTreeSet<String> = BTreeSet::new();
    let mut by_path: BTreeSet<PathBuf> = BTreeSet::new();
    if !others.is_empty() {
        for one in std::iter::once(&resolved).chain(&others) {
            let host = matches!(one.provenance, Provenance::Host(_));
            for (name, path) in &one.bins {
                if host {
                    by_name.insert(name.clone());
                } else {
                    by_path.insert(path.clone());
                }
            }
            // A program none of them is, the probe takes from beside them
            // before PATH.
            if let Some(program) = store.probe_program(&one.tool)
                && !one.bins.iter().any(|(name, _)| name == program)
            {
                let beside = one.bins.iter().filter_map(|(_, path)| path.parent());
                by_path.extend(beside.map(|dir| dir.join(program)));
                by_name.insert(program.to_owned());
            }
        }
    }
    let answer = Answer {
        exe_id: exe_id(&located),
        exe: located,
        dirs: env.path.clone(),
        set: env.vars.clone(),
        drop: env.drop.clone(),
        caches: env.caches.clone(),
        cache_vars: env.cache_vars.clone(),
        markers: entries
            .iter()
            .filter_map(|resolved| Store::entry_marker(resolved))
            .filter_map(|marker| stat(&marker).map(|(size, _)| (marker, size)))
            .collect(),
        inputs: inputs.clone().unwrap_or_default(),
        recheck: closure
            .iter()
            .filter_map(|tool| store.recheck_due(tool))
            .min(),
        hosts: closure
            .iter()
            .flat_map(|tool| store.newest_hosts(tool))
            .chain(by_name)
            .collect::<BTreeSet<String>>()
            .iter()
            .map(|name| host_stamped(store.host_path(), name))
            .collect(),
        others: by_path
            .iter()
            .map(|exe| json!([exe, exe_id(exe)]))
            .collect(),
    };
    // The store is kept to its bound before the tool runs, the caches it
    // is about to use spared.
    let _ = store.maintain(&env.caches);
    // The task environment's locks are kept until relmap becomes the
    // tool, which takes its own again first, to be inherited: no moment
    // passes in which upkeep could take a cache or entry from under it.
    let _held = env;
    if inputs.is_some() {
        // Resolving wrote the local lock, which lies under map.local/:
        // the stamp is of the tree as it is now.
        let stamp = Stamp::taken(root, &store);
        if let Some(document) = answers.document.as_object_mut() {
            document.insert("files".to_owned(), json!(stamp.files));
            document.insert("env".to_owned(), json!(stamp.env));
        }
        answers.keep(name, &answer);
    }
    answers.write();
    become_tool(
        name,
        &answer.exe,
        &args.args,
        Some(&answer),
        plain,
        Some((root, &tool)),
    )
}

/// relmap's own tool, as the library of its name declares it.
const OWN_TOOL: &str = "relmap.relmap";

/// Where the relmap a root pins cannot be had: a verb that only reads
/// runs with this relmap, the one the shim calls, so the map can be
/// read and its pin corrected; any other is refused. Both say how to
/// meet the pin.
fn own_unmet(error: &tool_store::Unresolved, args: &[OsString]) -> Exit {
    let host = env!("CARGO_PKG_VERSION");
    let (verb, reads) = crate::verb_reads(args);
    let ways = format!(
        "pin the relmap this host has (configure {OWN_TOOL} {{ pin \"{host}\" }}); or, where the release is a private repository's, give the store a read-only token for GitHub's API (GH_TOKEN or GITHUB_TOKEN, or gh signed in), or put the pinned release on PATH by hand; or have the recipe fetch from a base this host can read (configure {OWN_TOOL} {{ provide recipe from=relmap.release {{ arg base \"URL\"; bin relmap \"relmap\" }} }})"
    );
    let level = if reads { Level::Warning } else { Level::Error };
    let code =
        run_model::codes::of_tool_failure(error.kind.code()).unwrap_or(&diagnostics::TOOL_MISSING);
    eprintln!(
        "{}",
        diagnostics::render(
            level,
            code,
            &format!(
                "{} cannot be had ({}): {}",
                error.tool,
                error.kind.code(),
                error.cause
            ),
            // The pin is the map's, wherever in it.
            "map",
            None,
        )
    );
    if !reads {
        eprintln!("relmap: `{verb}` runs with the relmap the map pins; to run it, {ways}");
        return Exit::Withheld;
    }
    eprintln!(
        "relmap: `{verb}` only reads, so this relmap ({host}) runs it with the pin unmet; to meet the pin, {ways}"
    );
    match std::env::current_exe() {
        Ok(exe) => become_tool("relmap", &exe, args, None, true, None),
        Err(why) => {
            eprintln!("relmap: relmap: cannot find this relmap's own executable: {why}");
            Exit::Withheld
        }
    }
}

/// A shim's first lines, before the path of the relmap that wrote it.
/// Bash, since dash drops variables whose names are no shell identifiers
/// (cargo's `CARGO_BIN_EXE_my-tool`); `-p` keeps `BASH_ENV` out.
const SHIM_HEAD: &str = "#!/bin/bash -p\nRELMAP_SHIM_DEPTH=$((${RELMAP_SHIM_DEPTH:-0} + 1))\nexport RELMAP_SHIM_DEPTH\nexec '";

/// The same lines for `/bin/sh`: a shim on a system without `/bin/bash`,
/// and every counted shim written before.
const SHIM_HEAD_SH: &str = "#!/bin/sh\nRELMAP_SHIM_DEPTH=$((${RELMAP_SHIM_DEPTH:-0} + 1))\nexport RELMAP_SHIM_DEPTH\nexec '";

/// The first two lines of a shim as relmap wrote them before shims
/// counted their depth: still a shim of relmap's, rewritten.
const SHIM_HEAD_UNCOUNTED: &str = "#!/bin/sh\nexec '";

/// How many shims run inside each other, as each one counts itself.
const SHIM_DEPTH: &str = "RELMAP_SHIM_DEPTH";

/// The most shims that may run inside each other: a tool may run itself
/// through its shim, as recursive make does, but a chain this deep is a
/// shim that resolves back to a shim.
const MAX_SHIM_DEPTH: u32 = 16;

/// The depth the shims that led here set; `None` outside a shim.
fn shim_depth() -> Option<u32> {
    std::env::var(SHIM_DEPTH).ok()?.trim().parse().ok()
}

/// `text` as it stands between single quotes in a shell script.
fn quoted(text: &str) -> String {
    text.replace('\'', "'\\''")
}

/// The shim of `name`, calling the relmap at `relmap`.
fn shim(relmap: &str, name: &str) -> String {
    let head = if Path::new("/bin/bash").is_file() {
        SHIM_HEAD
    } else {
        SHIM_HEAD_SH
    };
    format!(
        "{head}{}' tools exec --shim '{}' -- \"$@\"\n",
        quoted(relmap),
        quoted(name)
    )
}

/// Whether `text` is the shim of `name` as some relmap wrote it.
fn is_shim(text: &str, name: &str) -> bool {
    let tail = text.ends_with(&format!(
        "' tools exec --shim '{}' -- \"$@\"\n",
        quoted(name)
    ));
    let counted = text.starts_with(SHIM_HEAD) || text.starts_with(SHIM_HEAD_SH);
    tail && ((counted && text.lines().count() == 4)
        || (text.starts_with(SHIM_HEAD_UNCOUNTED) && text.lines().count() == 2))
}

/// Whether an executable name can be a file of the shim directory.
fn shimmable(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\0', '\n'])
}

/// Writes `text` to `path` as an executable file, whole or not at all.
fn write_executable(path: &Path, text: &str) -> std::io::Result<()> {
    let mut staged = path.as_os_str().to_owned();
    staged.push(format!(".{}.tmp", std::process::id()));
    let staged = PathBuf::from(staged);
    std::fs::write(&staged, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&staged, path)
}

/// The root to read the tools of: the one given, else the nearest that
/// holds `map/`.
fn shims_root(root: Option<PathBuf>) -> Result<PathBuf, Exit> {
    let root = match root {
        Some(root) => root,
        None => {
            let here = std::env::current_dir().map_err(|error| {
                eprintln!("relmap: cannot read the current directory: {error}");
                Exit::Usage
            })?;
            super::nearest_root(&here).unwrap_or(here)
        }
    };
    crate::paths::canonical_root(&root)
}

/// `relmap tools shims --out DIR`: one shim per executable name a tool
/// of the named roots provides that relmap can deliver (a tool with a
/// recipe or an environment provider; a name only host tools provide
/// gets none and is counted), the marker that keeps the directory out
/// of every tool lookup, and nothing else: shims of names that get none
/// any more are removed, and a file relmap did not write is left alone
/// and said.
pub(super) fn shims(args: ToolsShimsArgs) -> Exit {
    // One shim directory serves every root named: the roots are read
    // here, in this process, and never fanned out to one run each.
    let roots: Vec<Option<PathBuf>> = if args.roots.is_empty() && args.patterns.is_empty() {
        vec![None]
    } else {
        match crate::roots::expand(&args.roots, &args.patterns, crate::roots::Marker::Map) {
            Ok(roots) => roots.into_iter().map(Some).collect(),
            Err(exit) => return exit,
        }
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut host_only: BTreeSet<String> = BTreeSet::new();
    let options = Options {
        no_install: true,
        frozen: true,
        ..Options::default()
    };
    for root in roots {
        let root = match shims_root(root) {
            Ok(root) => root,
            Err(exit) => return exit,
        };
        let store = match Reading::open(&root, &options).and_then(|reading| reading.store()) {
            Ok(store) => store,
            Err(exit) => return exit,
        };
        let tools: Vec<String> = store.tool_names().map(str::to_owned).collect();
        for tool in &tools {
            let provided = store
                .executables(tool)
                .into_iter()
                .filter(|name| shimmable(name));
            if store.deliverable(tool) {
                names.extend(provided);
            } else {
                host_only.extend(provided);
            }
        }
    }
    // A name only host tools provide gets no shim: relmap could only
    // hand back the host's own executable, at the price of standing
    // between the caller and every `sh` and `grep` of the machine.
    host_only.retain(|name| !names.contains(name));
    let relmap = match std::env::current_exe() {
        Ok(relmap) => relmap.to_string_lossy().into_owned(),
        Err(error) => {
            eprintln!("relmap: cannot tell where relmap itself is: {error}");
            return Exit::Withheld;
        }
    };
    let dir = &args.out;
    let marker = dir.join(tool_store::SHIM_MARKER);
    let held: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut held: Vec<String> = entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            held.sort();
            held
        }
        Err(_) => Vec::new(),
    };
    if !held.is_empty() && !marker.is_file() {
        eprintln!(
            "relmap: {} is not empty and holds no {} marker: it is not a directory of shims; name an empty or a new directory",
            dir.display(),
            tool_store::SHIM_MARKER
        );
        return Exit::Usage;
    }
    let failed = |what: &str, path: &Path, error: &std::io::Error| {
        eprintln!("relmap: cannot {what} {}: {error}", path.display());
        Exit::Withheld
    };
    if let Err(error) = std::fs::create_dir_all(dir) {
        return failed("create", dir, &error);
    }
    if !marker.is_file()
        && let Err(error) = std::fs::write(
            &marker,
            "Shims written by relmap tools shims. No tool is looked up in this directory.\n",
        )
    {
        return failed("write", &marker, &error);
    }
    let (mut written, mut unchanged, mut removed, mut foreign) = (0usize, 0usize, 0usize, 0usize);
    let mut blocked = false;
    // What is there: a shim of a name no root provides any more goes; a
    // file relmap did not write stays, and is said.
    for name in held.iter().filter(|name| *name != tool_store::SHIM_MARKER) {
        let path = dir.join(name);
        let own = std::fs::read_to_string(&path).is_ok_and(|text| is_shim(&text, name));
        if !own {
            foreign += 1;
            let wanted = names.contains(name);
            blocked |= wanted;
            outln!("foreign {name}");
            eprintln!(
                "relmap: {} was not written by relmap tools shims; it is left alone{}",
                path.display(),
                if wanted {
                    ", and no shim stands for that name: remove it and run this again"
                } else {
                    ""
                }
            );
        } else if !names.contains(name) {
            if let Err(error) = std::fs::remove_file(&path) {
                return failed("remove", &path, &error);
            }
            removed += 1;
            outln!("removed {name}");
        }
    }
    for name in &names {
        let path = dir.join(name);
        let text = shim(&relmap, name);
        match std::fs::read_to_string(&path) {
            Ok(old) if old == text => unchanged += 1,
            Ok(old) if !is_shim(&old, name) => {}
            // Anything else at that name (a directory, a file that does
            // not read as text) was said above as foreign.
            Err(_) if path.exists() => {}
            _ => {
                if let Err(error) = write_executable(&path, &text) {
                    return failed("write", &path, &error);
                }
                written += 1;
                outln!("shim {name}");
            }
        }
    }
    outln!(
        "shims: dir={} names={} written={written} unchanged={unchanged} removed={removed} foreign={foreign} host-only={}",
        dir.display(),
        names.len(),
        host_only.len()
    );
    if blocked { Exit::Findings } else { Exit::Clean }
}
