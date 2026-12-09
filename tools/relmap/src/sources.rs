//! `relmap sources place | verify | path`: the trees a `kdlith.lock`
//! pins, put in kdlith's store and renamed into place only when their
//! digest is the pin. kdlith never fetches; this does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use diagnostics::{Code, Level};
use serde_json::{Value, json};
use source_store::{
    Cache, Item, LockedSource, Options, Placement, Refusal, Standing, Status, is_commit,
    place_source, read_lock, sweep, target, verify_source,
};

use crate::Exit;

/// Where kdlith's store is below the root, unless `--store` names one:
/// a path both the placing and a vet action can spell. `map.local/` is
/// git-ignored, and the map's reading skips this directory.
const DEFAULT_STORE: &str = "map.local/kdlith-store";

/// The directory of `map.local/` that holds the store.
pub(crate) const STORE_DIR: &str = "kdlith-store";

#[derive(Debug, Subcommand)]
pub(crate) enum SourcesCommand {
    /// Place the trees each kdlith.lock pins in kdlith's store, fetched
    /// from git and renamed into place only when their digest is the
    /// pin: a mismatch is a refusal (exit 1), a fetch that cannot be had
    /// withholds (exit 3)
    Place(PlaceArgs),
    /// Re-digest each tree the store holds for a kdlith.lock against its
    /// pin; reads only, fetches and repairs nothing. Exit 1 when a tree
    /// is absent or not what its pin names
    Verify(VerifyArgs),
    /// Print the directory kdlith's store is read from
    Path(PathArgs),
}

#[derive(Debug, clap::Args)]
pub(crate) struct PlaceArgs {
    /// The kdlith.lock files, read from the current directory (default:
    /// every tracked kdlith.lock below it)
    #[arg(value_name = "LOCK")]
    locks: Vec<PathBuf>,
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/); the map is not read
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// kdlith's store (default: map.local/kdlith-store below the root)
    #[arg(long, value_name = "DIR")]
    store: Option<PathBuf>,
    /// Fetch nothing, for any URL: serve what the store holds, or place
    /// from what an earlier fetch left in the cache; otherwise exit 3
    #[arg(long)]
    offline: bool,
    /// Place only pinned entries: an unpinned one is refused (exit 3)
    /// before anything is fetched for it
    #[arg(long)]
    frozen: bool,
    /// Replace a tree at a pin's target that digests to something else
    /// with one fetched and checked now; without it that is a refusal
    /// (RELMAP-SRC007, exit 1) and the tree is left as found
    #[arg(long)]
    repair: bool,
    /// Write one JSON record per placement instead of lines
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct VerifyArgs {
    /// The kdlith.lock files, read from the current directory (default:
    /// every tracked kdlith.lock below it)
    #[arg(value_name = "LOCK")]
    locks: Vec<PathBuf>,
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// kdlith's store (default: map.local/kdlith-store below the root)
    #[arg(long, value_name = "DIR")]
    store: Option<PathBuf>,
    /// An unpinned entry is a failure too
    #[arg(long)]
    frozen: bool,
    /// Write one JSON record per source instead of lines
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct PathArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// kdlith's store (default: map.local/kdlith-store below the root)
    #[arg(long, value_name = "DIR")]
    store: Option<PathBuf>,
}

pub(crate) fn run(command: SourcesCommand) -> Exit {
    match command {
        SourcesCommand::Place(args) => place(args),
        SourcesCommand::Verify(args) => verify(args),
        SourcesCommand::Path(args) => match store_of(args.root.as_deref(), args.store.as_deref()) {
            Ok(store) => {
                outln!("{}", store.display());
                Exit::Clean
            }
            Err(exit) => exit,
        },
    }
}

/// kdlith's store: `--store`, else below the root, which is `--root`,
/// else the nearest directory at or above here that holds `map/`.
fn store_of(root: Option<&Path>, store: Option<&Path>) -> Result<PathBuf, Exit> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|error| {
            eprintln!("relmap: cannot resolve {}: {error}", path.display());
            Exit::Usage
        })
    };
    if let Some(store) = store {
        return absolute(store);
    }
    let root = match root {
        Some(root) => crate::paths::canonical_root(root)?,
        None => {
            let here = std::env::current_dir().map_err(|error| {
                eprintln!("relmap: cannot read the current directory: {error}");
                Exit::Usage
            })?;
            let Some(root) = here.ancestors().find(|dir| dir.join("map").is_dir()) else {
                eprintln!(
                    "relmap: no repository root: no directory at or above {} holds map/; name --root, or --store",
                    here.display()
                );
                return Err(Exit::Usage);
            };
            root.to_path_buf()
        }
    };
    Ok(root.join(DEFAULT_STORE))
}

/// The locks a verb covers: those named (each must exist), else every
/// tracked `kdlith.lock` below the current directory (every one found
/// there, where no git says which are tracked).
fn locks_of(named: &[PathBuf], store: Option<&Path>) -> Result<Vec<PathBuf>, Exit> {
    if !named.is_empty() {
        for lock in named {
            if !lock.is_file() {
                eprintln!("relmap: {} is not a file", lock.display());
                return Err(Exit::Usage);
            }
        }
        return Ok(named.to_vec());
    }
    let here = std::env::current_dir().map_err(|error| {
        eprintln!("relmap: cannot read the current directory: {error}");
        Exit::Usage
    })?;
    let listed = crate::git::command(&here)
        .args(["ls-files", "-z", "--", ":(glob)**/kdlith.lock"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success());
    let mut found: Vec<PathBuf> = match listed {
        Some(output) => output
            .stdout
            .split(|&byte| byte == 0)
            .filter(|name| !name.is_empty())
            .map(|name| PathBuf::from(String::from_utf8_lossy(name).into_owned()))
            .filter(|path| here.join(path).is_file())
            .collect(),
        None => {
            let mut found = Vec::new();
            walk(&here, Path::new(""), store, &mut found);
            found
        }
    };
    found.sort();
    Ok(found)
}

/// Every `kdlith.lock` below `base`, where git cannot list them; the
/// store (`skip`) and `map.local/` are not entered.
fn walk(base: &Path, relative: &Path, skip: Option<&Path>, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(base.join(relative)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let at = relative.join(&name);
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let name = name.to_string_lossy();
            let skipped = name.starts_with('.')
                || name == "target"
                || name == "node_modules"
                || name == "map.local"
                || skip.is_some_and(|dir| base.join(&at) == dir);
            if !skipped {
                walk(base, &at, skip, found);
            }
        } else if kind.is_file() && name == "kdlith.lock" {
            found.push(at);
        }
    }
}

/// A lock read: how it is shown, and its sources in name order.
struct Loaded {
    shown: String,
    sources: Vec<LockedSource>,
}

fn site(shown: &str, line: u32, column: u32) -> String {
    format!("{shown}:{line}:{column}")
}

fn say(code: &'static Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}

/// Reads every lock. A lock that does not read is `RELMAP-SRC001`, each
/// reason at its node, and is counted in the second value.
fn load(locks: &[PathBuf], json: bool) -> (Vec<Loaded>, usize) {
    let mut loaded = Vec::new();
    let mut unreadable = 0;
    for lock in locks {
        let shown = lock.to_string_lossy().replace('\\', "/");
        let text = std::fs::read(lock)
            .map_err(|error| error.to_string())
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8".to_owned()));
        let errors = match text {
            Ok(text) => match read_lock(&text, &shown) {
                Ok(mut sources) => {
                    sources.sort_by(|a, b| a.name.cmp(&b.name));
                    loaded.push(Loaded { shown, sources });
                    continue;
                }
                Err(errors) => errors,
            },
            Err(why) => vec![source_store::LockError {
                line: 1,
                column: 1,
                subject: shown.clone(),
                reason: format!("it cannot be read: {why}"),
            }],
        };
        unreadable += 1;
        for error in &errors {
            say(
                &diagnostics::SOURCES_LOCK_INVALID,
                &format!("{shown}: {}: {}", error.subject, error.reason),
                &site(&shown, error.line, error.column),
            );
        }
        if json {
            outln!(
                "{}",
                json!({"source": null, "lock": shown, "status": "refused",
                       "code": diagnostics::SOURCES_LOCK_INVALID.code()})
            );
        }
    }
    (loaded, unreadable)
}

fn origin_json(source: &LockedSource) -> Value {
    let mut origin = serde_json::Map::new();
    origin.insert("git".to_owned(), json!(source.git));
    if let Some(path) = &source.path {
        origin.insert("path".to_owned(), json!(path));
    }
    if let Some(rev) = &source.rev {
        origin.insert("rev".to_owned(), json!(rev));
    }
    Value::Object(origin)
}

fn target_of(source: &LockedSource) -> String {
    target(
        &source.git,
        source.path.as_deref(),
        source.rev.as_deref(),
        source.pinned.as_deref(),
    )
}

fn worse(a: Exit, b: Exit) -> Exit {
    match (a, b) {
        (Exit::Withheld, _) | (_, Exit::Withheld) => Exit::Withheld,
        (Exit::Findings, _) | (_, Exit::Findings) => Exit::Findings,
        _ => Exit::Clean,
    }
}

fn spelled(status: Status) -> &'static str {
    match status {
        Status::Placed => "placed",
        Status::Present => "present",
        Status::Replaced => "replaced",
    }
}

/// The directory as one types it from here: relative below the current
/// directory, else absolute.
fn typed(path: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|here| path.strip_prefix(here).ok().map(Path::to_path_buf))
        .filter(|relative| !relative.as_os_str().is_empty())
        .unwrap_or_else(|| path.to_path_buf())
        .display()
        .to_string()
}

fn where_of(source: &LockedSource) -> String {
    format!(
        "{}@{}{}",
        source.git,
        source
            .rev
            .as_deref()
            .filter(|rev| !rev.is_empty())
            .unwrap_or("HEAD"),
        match source.path.as_deref() {
            Some(path) if !path.is_empty() => format!(" path {path}"),
            _ => String::new(),
        }
    )
}

/// What a refusal says, its code and the stratum it ends the run in.
fn refusal(
    source: &LockedSource,
    shown: &str,
    store: &Path,
    at: &str,
    why: &Refusal,
) -> (&'static Code, String, Exit) {
    let name = &source.name;
    let moving = !source.rev.as_deref().is_some_and(is_commit);
    match why {
        Refusal::PinMismatch { digest } => {
            let mut message = format!(
                "source {name} of {shown}: {} digests to {digest}, not the pin {}; nothing was placed",
                where_of(source),
                source.pinned.as_deref().unwrap_or("")
            );
            if moving {
                message.push_str(&format!(
                    " ({} is a branch or tag name, or none, and may have moved)",
                    source
                        .rev
                        .as_deref()
                        .filter(|rev| !rev.is_empty())
                        .unwrap_or("HEAD")
                ));
            }
            (&diagnostics::SOURCE_PIN_MISMATCH, message, Exit::Findings)
        }
        Refusal::NoDigest(reason) => (
            &diagnostics::SOURCE_NO_DIGEST,
            format!(
                "source {name} of {shown}: the tree at {} has no digest: {reason}; nothing was placed",
                where_of(source)
            ),
            Exit::Findings,
        ),
        Refusal::HeldNoDigest(reason) => (
            &diagnostics::SOURCE_NO_DIGEST,
            format!(
                "source {name} of {shown}: the store copy at {}/{at} has no digest: {reason}; it was left as it is",
                store.display()
            ),
            Exit::Findings,
        ),
        Refusal::Tampered { found } => (
            &diagnostics::SOURCE_TREE_TAMPERED,
            format!(
                "source {name} of {shown}: {}/{at} digests to {found}, not the pin {}; it was left as it is, and relmap sources place --repair replaces it",
                store.display(),
                source.pinned.as_deref().unwrap_or("")
            ),
            Exit::Findings,
        ),
        Refusal::Failed(reason) => (
            &diagnostics::SOURCE_FETCH_FAILED,
            format!("source {name} of {shown}: {reason}"),
            Exit::Withheld,
        ),
        Refusal::Offline => (
            &diagnostics::SOURCE_OFFLINE,
            format!(
                "source {name} of {shown}: --offline, and neither {}/{} nor the fetch cache holds {}",
                store.display(),
                target_of(source),
                source
                    .rev
                    .as_deref()
                    .filter(|rev| !rev.is_empty())
                    .unwrap_or("HEAD")
            ),
            Exit::Withheld,
        ),
        Refusal::Frozen => (
            &diagnostics::SOURCE_UNPINNED_FROZEN,
            format!(
                "source {name} of {shown} is not pinned, and --frozen places only pinned trees; pin it with kdlith sources lock"
            ),
            Exit::Withheld,
        ),
        Refusal::NoPath { commit } => (
            &diagnostics::SOURCE_PATH_ABSENT,
            format!(
                "source {name} of {shown}: {}@{commit} holds no directory at {}",
                source.git,
                source
                    .path
                    .as_deref()
                    .filter(|path| !path.is_empty())
                    .unwrap_or(".")
            ),
            Exit::Findings,
        ),
    }
}

fn place(args: PlaceArgs) -> Exit {
    let store = match store_of(args.root.as_deref(), args.store.as_deref()) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let locks = match locks_of(&args.locks, Some(&store)) {
        Ok(locks) => locks,
        Err(exit) => return exit,
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let cache = match tool_store::location(None, &env) {
        Ok(location) => Cache::new(location.join("v1/sources/git")),
        Err(error) => {
            say(
                &diagnostics::STORE_UNAVAILABLE,
                &format!("the tool store cannot be used: {}", error.message),
                &store.display().to_string(),
            );
            return Exit::Withheld;
        }
    };
    if locks.is_empty() {
        eprintln!("relmap: no kdlith.lock to place");
        return Exit::Clean;
    }
    let (mut loaded, mut unreadable) = load(&locks, args.json);
    // An empty rev= keys (kdlith's store contract writes `rev=` for it)
    // but names nothing to fetch: the lock is refused for it, before
    // anything is fetched.
    for lock in &mut loaded {
        let shown = lock.shown.clone();
        lock.sources.retain(|source| {
            if source.rev.as_deref() != Some("") {
                return true;
            }
            unreadable += 1;
            say(
                &diagnostics::SOURCES_LOCK_INVALID,
                &format!(
                    "{shown}: {}: origin rev= is empty; name a commit, a branch or a tag, or leave rev= out for HEAD",
                    source.name
                ),
                &site(&shown, source.line, source.column),
            );
            if args.json {
                outln!(
                    "{}",
                    json!({"source": source.name, "lock": shown, "status": "refused",
                           "code": diagnostics::SOURCES_LOCK_INVALID.code()})
                );
            }
            false
        });
    }
    let mut exit = if unreadable > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    };
    // The store is made, and held against another placer, only when
    // something is to be placed: a frozen refusal leaves it untouched.
    let work = loaded.iter().any(|lock| {
        lock.sources
            .iter()
            .any(|source| !(args.frozen && source.pinned.is_none()))
    });
    let _held = if work {
        match hold(&store) {
            Ok(held) => Some(held),
            Err(error) => {
                say(
                    &diagnostics::SOURCE_FETCH_FAILED,
                    &format!("{} cannot be used as a store: {error}", store.display()),
                    &store.display().to_string(),
                );
                return Exit::Withheld;
            }
        }
    } else {
        None
    };
    for lock in &loaded {
        let options = Options {
            store: &store,
            cache: &cache,
            offline: args.offline,
            frozen: args.frozen,
            // `kdlith sources lock` reads every entry at its origin/<key>,
            // pinned ones included; a lock with an unpinned entry is one
            // that is about to be locked.
            origins: lock.sources.iter().any(|source| source.pinned.is_none()),
            repair: args.repair,
        };
        for source in &lock.sources {
            for Item { target, result } in place_source(source, &options) {
                match result {
                    Ok(placement) => {
                        report(source, &lock.shown, &store, &placement, args.json);
                    }
                    Err(why) => {
                        let (code, message, class) =
                            refusal(source, &lock.shown, &store, &target, &why);
                        say(
                            code,
                            &message,
                            &site(&lock.shown, source.line, source.column),
                        );
                        if args.json {
                            let digest = match &why {
                                Refusal::PinMismatch { digest } => json!(digest),
                                _ => Value::Null,
                            };
                            outln!(
                                "{}",
                                json!({"source": source.name, "lock": lock.shown,
                                       "origin": origin_json(source), "commit": null,
                                       "pinned": pinned_json(source), "target": target,
                                       "status": "refused", "digest": digest,
                                       "code": code.code()})
                            );
                        }
                        exit = worse(exit, class);
                    }
                }
            }
        }
    }
    if work {
        sweep(&store);
    }
    exit
}

fn pinned_json(source: &LockedSource) -> Value {
    source
        .pinned
        .as_deref()
        .map_or(json!(false), |pin| json!(pin))
}

/// One placement, as a line or a record.
fn report(source: &LockedSource, shown: &str, store: &Path, placement: &Placement, as_json: bool) {
    let pinned_target = placement.target.starts_with("sha256/");
    if placement.status == Status::Replaced {
        eprintln!(
            "relmap: sources place: {}/{} of source {} digested to {}, not what it should be; replaced it with a tree fetched and checked now",
            store.display(),
            placement.target,
            source.name,
            placement.found.as_deref().unwrap_or("nothing"),
        );
    }
    if as_json {
        outln!(
            "{}",
            json!({"source": source.name, "lock": shown, "origin": origin_json(source),
                   "commit": placement.commit, "pinned": pinned_json(source),
                   "target": placement.target, "status": spelled(placement.status),
                   "digest": placement.digest, "code": null})
        );
        return;
    }
    let mut line = format!(
        "{} {} {} digest={}",
        spelled(placement.status),
        source.name,
        placement.target,
        placement.digest
    );
    if let Some(commit) = &placement.commit {
        line.push_str(&format!(
            " from {}@{commit}{}",
            source.git,
            match source.path.as_deref() {
                Some(path) if !path.is_empty() => format!(" path {path}"),
                _ => String::new(),
            }
        ));
    }
    if let Some(found) = &placement.found {
        line.push_str(&format!(" (it digested to {found})"));
    }
    if !pinned_target && source.pinned.is_none() {
        line.push_str(&format!(
            "; unpinned, pin it as {} with kdlith sources lock --lock {shown} --store {}",
            placement.digest,
            typed(store)
        ));
    }
    outln!("{line} ({shown})");
}

/// Makes the store and holds its lock against another placer, until
/// the returned file is dropped. The lock file is not a target:
/// kdlith reads only exact names.
fn hold(store: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(store)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(store.join(".lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn verify(args: VerifyArgs) -> Exit {
    let store = match store_of(args.root.as_deref(), args.store.as_deref()) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let locks = match locks_of(&args.locks, Some(&store)) {
        Ok(locks) => locks,
        Err(exit) => return exit,
    };
    let (loaded, unreadable) = load(&locks, args.json);
    let mut exit = if unreadable > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    };
    for lock in &loaded {
        for source in &lock.sources {
            let found = verify_source(source, &store);
            let at = site(&lock.shown, source.line, source.column);
            let status = match found.standing {
                Standing::Verified => "verified",
                Standing::Unpinned => "unpinned",
                Standing::Absent => "absent",
                Standing::Mismatch => "mismatch",
            };
            // An absent tree is the plain "not placed yet", and says
            // nothing on stderr; the exit code carries it.
            let mut failed = found.standing == Standing::Absent;
            if found.standing == Standing::Mismatch
                || (found.standing == Standing::Unpinned && found.digest.is_none())
            {
                failed = true;
                let seen = found.digest.clone().unwrap_or_else(|| {
                    format!(
                        "no digest ({})",
                        found.why.as_deref().unwrap_or("it cannot be read")
                    )
                });
                say(
                    &diagnostics::SOURCE_TREE_TAMPERED,
                    &format!(
                        "{}/{} of source {} digests to {seen}, not the pin {}",
                        store.display(),
                        found.target,
                        source.name,
                        source.pinned.as_deref().unwrap_or("it needs")
                    ),
                    &at,
                );
            }
            if args.frozen && source.pinned.is_none() {
                failed = true;
                say(
                    &diagnostics::SOURCE_UNPINNED_FROZEN,
                    &format!(
                        "source {} of {} is not pinned, and --frozen places only pinned trees; pin it with kdlith sources lock",
                        source.name, lock.shown
                    ),
                    &at,
                );
            }
            if failed {
                exit = worse(exit, Exit::Findings);
            }
            if args.json {
                outln!(
                    "{}",
                    json!({"source": source.name, "lock": lock.shown, "target": found.target,
                           "pinned": pinned_json(source), "status": status, "digest": found.digest})
                );
            } else {
                outln!(
                    "{status} {} {} digest={} ({})",
                    source.name,
                    found.target,
                    found.digest.as_deref().unwrap_or("none"),
                    lock.shown
                );
            }
        }
    }
    exit
}
