//! The store handle: resolving tools through their providers, the
//! version probe, the local lock, and a task's PATH and caches.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use regex::Regex;

use crate::decl::{CacheDecl, CacheScope, Provide, ToolDecl};
use crate::lock::{LockEntry, LockFile};
use crate::moving;
use crate::pin::{self, Pin, Stands, Unlisted};
use crate::platform::{Distro, Platform};
use crate::template::Template;
use crate::versions::{self, Listing, PinKind};
use crate::{
    Failure, FetchRecord, Options, Provenance, Resolved, StoreError, Unresolved, hash, proc, sys,
};

/// The pattern of a probe that declares none.
const DEFAULT_VERSION: &str = r"(?<version>\d+\.\d+(?:\.\d+)?)";

/// The variables that name the repository git runs in: those it sets
/// for a hook, and those that would take git to another one. The list is
/// `git rev-parse --local-env-vars` but for the configuration a caller
/// passes on (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`), and with
/// `GIT_NAMESPACE`. What installs or builds a tool is given none.
pub const CALLERS_REPOSITORY: [&str; 14] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_CONFIG",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
];

/// Why one provider did not provide.
pub(crate) struct Fail {
    pub(crate) kind: Failure,
    pub(crate) cause: String,
    pub(crate) detail: String,
    /// A hard failure ends the search through the providers.
    pub(crate) hard: bool,
    /// The provider would have installed it: only `no_install` refused.
    pub(crate) installable: bool,
    /// Another process holds the entry: see `Unresolved::busy`.
    pub(crate) busy: bool,
}

impl Fail {
    pub(crate) fn soft(kind: Failure, cause: impl Into<String>) -> Self {
        Self {
            kind,
            cause: cause.into(),
            detail: String::new(),
            hard: false,
            installable: false,
            busy: false,
        }
    }

    pub(crate) fn hard(kind: Failure, cause: impl Into<String>) -> Self {
        Self {
            hard: true,
            ..Self::soft(kind, cause)
        }
    }

    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}

/// A version no tool has: what tells a tool that reads a variable from
/// one that does not.
const NO_VERSION: &str = "relmap-none";

/// What a host provider's variables come to.
#[derive(Default)]
struct HostEnv {
    env: Vec<(String, String)>,
    /// Those that steer the tool to a version: a task's alone, for the
    /// answer a tool run in the caller's place is remembered by does not
    /// see a toolchain go.
    task_env: Vec<(String, String)>,
    note: Option<String>,
}

/// What a provider found, before the tool-level checks.
pub(crate) struct Draft {
    pub(crate) version: Option<String>,
    pub(crate) provenance: Provenance,
    pub(crate) bins: Vec<(String, PathBuf)>,
    pub(crate) facts: BTreeMap<String, String>,
    pub(crate) prefix: Option<PathBuf>,
    /// The recipe's task variables, the prefix filled in.
    pub(crate) env: Vec<(String, String)>,
    /// As `env`, for tasks alone.
    pub(crate) task_env: Vec<(String, String)>,
    pub(crate) recipe: Option<String>,
    pub(crate) installed: bool,
    pub(crate) fetches: Vec<FetchRecord>,
    pub(crate) notes: Vec<String>,
    pub(crate) size: Option<u64>,
    pub(crate) resolved: Vec<(String, String)>,
    pub(crate) inputs: Option<crate::InputsKey>,
    /// The key the same entry had before map entries were keyed by what
    /// they hold: a lock that records it records this entry.
    pub(crate) legacy: Option<String>,
}

pub(crate) type Facts = BTreeMap<String, String>;
type Outcome = Result<Arc<Resolved>, Unresolved>;

pub(crate) struct LockState {
    pub(crate) file: LockFile,
    pub(crate) dirty: BTreeMap<String, LockEntry>,
}

/// What a task that uses some tools gets in its environment.
#[derive(Clone, Debug, Default)]
pub struct TaskEnv {
    /// Directories to put first on PATH: those of each tool, then of the
    /// tools it needs.
    pub path: Vec<PathBuf>,
    /// Variables to set: the tools' declared `env`, and each declared
    /// cache's variable pointing at its directory.
    pub vars: Vec<(String, String)>,
    /// Variables of the caller the task does not inherit: what the
    /// tools and the tools they need drop (outside a run, their
    /// `env-drop` alone: a `task-env-drop` is the caller's to keep).
    pub drop: Vec<String>,
    /// The locks that keep the task's caches from being collected while
    /// it runs: held (shared) as long as this lives.
    pub held: Vec<Arc<dyn std::any::Any + Send + Sync>>,
    /// The store caches the variables point at: those a lock in `held`
    /// guards.
    pub caches: Vec<PathBuf>,
    /// The variables in `vars` that point at a cache.
    pub cache_vars: Vec<String>,
}

impl TaskEnv {
    /// The PATH value: these directories, then `inherited`.
    pub fn path_var(&self, inherited: &str) -> String {
        join_path(&self.path, inherited)
    }
}

pub(crate) fn join_path(dirs: &[PathBuf], inherited: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for dir in dirs {
        let dir = dir.to_string_lossy().into_owned();
        if !parts.contains(&dir) {
            parts.push(dir);
        }
    }
    for dir in inherited.split(':').filter(|dir| !dir.is_empty()) {
        if !parts.iter().any(|known| known == dir) {
            parts.push(dir.to_owned());
        }
    }
    parts.join(":")
}

/// The file that marks a directory of shims (`relmap tools shims`): a
/// directory holding it is never searched for a tool, so that no tool
/// resolves to the shim that stands for it.
pub const SHIM_MARKER: &str = ".relmap-shims";

/// Set on a tool relmap runs (a task's, or one a shim became): the root
/// it was resolved for. A shim run beneath it for an executable of one
/// of [`SHIM_TOOL`]'s tools resolves in that root, wherever it runs.
pub const SHIM_ROOT: &str = "RELMAP_SHIM_ROOT";

/// Beside [`SHIM_ROOT`]: the tools resolved there, `NS.TOOL` names
/// separated by spaces.
pub const SHIM_TOOL: &str = "RELMAP_SHIM_TOOL";

/// `path` (a `PATH` value) without the directories that hold the shim
/// marker, in the order written.
pub fn without_shims(path: &str) -> String {
    path.split(':')
        .filter(|dir| !dir.is_empty() && !Path::new(dir).join(SHIM_MARKER).is_file())
        .collect::<Vec<_>>()
        .join(":")
}

/// Whether the executable at `path` is a relmap shim: a file of a
/// directory holding the shim marker, as written or as its links
/// resolve. Running one runs relmap again, so no tool resolves to it.
pub fn is_shim(path: &Path) -> bool {
    let marked = |file: &Path| {
        file.parent()
            .is_some_and(|dir| dir.join(SHIM_MARKER).is_file())
    };
    marked(path) || fs::canonicalize(path).is_ok_and(|real| marked(&real))
}

/// The first executable called `name` in the directories of `path`,
/// directories of shims left out.
pub fn which_without_shims(name: &str, path: &str) -> Option<PathBuf> {
    sys::which(name, &without_shims(path))
}

/// The answer file of `relmap tools exec` for the checkout at `repo`,
/// called with `path` as the `PATH` tools are looked up on:
/// `exec/co-KEY-LOOKUP.json` under the store, `KEY` the key the
/// checkout's caches have and `LOOKUP` a key of the `PATH`. A file per
/// `PATH`, since a package manager hands each package's scripts a `PATH`
/// of their own: one file would be voided by each of them in turn.
pub fn exec_answers(
    env: &BTreeMap<String, String>,
    repo: &Path,
    path: &str,
) -> Result<PathBuf, StoreError> {
    let repo = fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    let checkout = hash::blake3_text(&repo.to_string_lossy());
    let lookup = hash::blake3_text(path);
    Ok(location(None, env)?.join("v1").join("exec").join(format!(
        "co-{}-{}.json",
        &checkout[..16],
        &lookup[..16]
    )))
}

/// The most answer files `relmap tools exec` keeps for one checkout.
pub const EXEC_ANSWERS_KEPT: usize = 256;

/// Removes the oldest answer files of the checkout `file` is an answer
/// file of, until at most [`EXEC_ANSWERS_KEPT`] are left: a `PATH` that
/// is never seen again (a session's own directories lead it) would
/// otherwise leave its file for as long as the checkout lives.
pub fn trim_exec_answers(file: &Path) {
    let (Some(dir), Some(name)) = (
        file.parent(),
        file.file_name().and_then(|name| name.to_str()),
    ) else {
        return;
    };
    let Some((checkout, _)) = name.rsplit_once('-') else {
        return;
    };
    let prefix = format!("{checkout}-");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(&prefix) && name.ends_with(".json")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    if kept.len() <= EXEC_ANSWERS_KEPT {
        return;
    }
    kept.sort();
    let over = kept.len() - EXEC_ANSWERS_KEPT;
    for (_, path) in kept.into_iter().take(over) {
        if path != file {
            let _ = fs::remove_file(path);
        }
    }
}

/// Marks a store cache as used now and takes the lock that keeps
/// `store gc` from collecting it, as a task that uses it does; `None`
/// when the lock file cannot be had.
pub fn hold_cache(dir: &Path) -> Option<crate::pool::InUse> {
    cache_in_use(dir)
}

/// Has `file` stay open in the program this process becomes (`exec`),
/// so a lock held through it lasts as long as that program runs.
pub fn keep_across_exec(file: &File) -> std::io::Result<()> {
    sys::keep_across_exec(file)
}

/// Holds the store entry at `prefix` in use, as a program a served
/// entry's path is handed to does: a shared lock on its hold file
/// (`PREFIX.hold`), which `store gc` must take exclusively to remove the
/// entry. `None` when the file cannot be had.
pub fn hold_entry(prefix: &Path) -> Option<File> {
    let hold = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(prefix.with_extension("hold"))
        .ok()?;
    sys::lock_shared(&hold).ok()?;
    Some(hold)
}

/// Marks a store entry as used today, by its completion marker, as
/// resolving it does: the age `store gc` collects by is the time since
/// the last use, to the day.
pub fn mark_entry_used(marker: &Path) {
    if let Ok(file) = File::open(marker)
        && file
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age.as_secs() > 86_400))
    {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

/// A name as one path component.
pub(crate) fn safe(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._+-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    match out.as_str() {
        "" | "." | ".." => "_".to_owned(),
        _ => out,
    }
}

/// A store, the declared tools, and what this process resolved so far.
pub struct Store {
    pub(crate) opts: Options,
    pub(crate) root: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) platform: Platform,
    pub(crate) tools: BTreeMap<String, ToolDecl>,
    /// The invoking PATH, without the directories of shims
    /// ([`SHIM_MARKER`]): what every host lookup, probe and installer
    /// searches.
    pub(crate) path: String,
    lock_path: PathBuf,
    memo: Mutex<HashMap<String, Arc<OnceLock<Outcome>>>>,
    pub(crate) listings: Mutex<HashMap<String, Listing>>,
    /// The host's distribution.
    pub(crate) distro: Option<Distro>,
    /// The host CPU's feature flags, read once, when a condition asks.
    cpu: OnceLock<BTreeSet<String>>,
    /// The version of the host's GNU C library, read once, when a
    /// condition asks.
    libc_version: OnceLock<Option<String>>,
    /// The macOS release, read once, when a condition asks.
    macos_version: OnceLock<Option<String>>,
    probes: Mutex<HashMap<String, Result<Facts, String>>>,
    pub(crate) lock: Mutex<LockState>,
    /// What the serve-time check of each served entry did, by key.
    pub(crate) verified: Mutex<HashMap<String, crate::recipe::Verified>>,
    /// The pool slots lent to this store's tasks, each held (shared)
    /// until the store is dropped: a later task of the run may still
    /// run what an ended one built there, by a path it captured.
    slots: Mutex<BTreeMap<PathBuf, Arc<crate::pool::InUse>>>,
}

impl Store {
    /// Opens the store for a repository and its declared tools.
    ///
    /// Fails when the platform is unsupported, when no store location
    /// can be derived, when the lock does not parse, or when the tools'
    /// `needs` and `requires` form a cycle or name an undeclared tool.
    pub fn open(opts: Options, tools: Vec<ToolDecl>) -> Result<Self, StoreError> {
        let platform = match opts.platform {
            Some(platform) => platform,
            None => Platform::detect()?,
        };
        let absolute = |path: &Path| {
            std::path::absolute(path).map_err(|e| StoreError::new("store-location", e.to_string()))
        };
        let base = location(opts.store.as_deref(), &opts.env)?;
        let repo = fs::canonicalize(&opts.repo).or_else(|_| absolute(&opts.repo))?;
        let lock_path = match &opts.lock {
            Some(path) => absolute(path)?,
            None => repo.join("map.local/tools.lock.kdl"),
        };
        let file = match fs::read_to_string(&lock_path) {
            Ok(text) => (opts.read_lock)(&lock_path, &text).map_err(|e| {
                StoreError::new("lock-unreadable", format!("{}: {e}", lock_path.display()))
            })?,
            // A checkout without a lock starts one (nothing is there, or
            // map.local is no directory to hold one); a lock that is
            // there and does not read is never written over.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                LockFile::default()
            }
            Err(error) => {
                return Err(StoreError::new(
                    "lock-unreadable",
                    format!("{}: {error}", lock_path.display()),
                ));
            }
        };
        let tools: BTreeMap<String, ToolDecl> = tools
            .into_iter()
            .map(|tool| (tool.name.clone(), tool))
            .collect();
        check_graph(&tools)?;
        // No tool resolves to a shim that stands for it: the store's
        // copy of PATH, and the one its probes, fetchers and installers
        // inherit, leave the directories of shims out.
        let mut opts = opts;
        let path = without_shims(opts.env.get("PATH").map_or("", String::as_str));
        if let Some(inherited) = opts.env.get_mut("PATH") {
            inherited.clone_from(&path);
        }
        // Nor does one work in the caller's repository: git gives a hook
        // the repository and the index being committed in variables, and
        // an installer's own `git clone` or `cargo install --git` would
        // read and write those.
        for name in CALLERS_REPOSITORY {
            opts.env.remove(name);
        }
        Ok(Self {
            root: base.join("v1"),
            repo,
            platform,
            path,
            lock_path,
            tools,
            distro: Distro::read(Path::new(
                opts.env
                    .get("RELMAP_OS_RELEASE")
                    .map_or("/etc/os-release", String::as_str),
            )),
            cpu: OnceLock::new(),
            libc_version: OnceLock::new(),
            macos_version: OnceLock::new(),
            opts,
            memo: Mutex::new(HashMap::new()),
            listings: Mutex::new(HashMap::new()),
            probes: Mutex::new(HashMap::new()),
            lock: Mutex::new(LockState {
                file,
                dirty: BTreeMap::new(),
            }),
            verified: Mutex::new(HashMap::new()),
            slots: Mutex::new(BTreeMap::new()),
        })
    }

    /// The version of the host's GNU C library (`2.39`), from the
    /// banner its `libc.so.6` carries (`release version 2.39.`), found
    /// in the system's library directories; RELMAP_LIBC may name
    /// another file that carries one. `None` on macOS, with musl, or
    /// where no banner is found.
    pub(crate) fn libc_version(&self) -> Option<&str> {
        self.libc_version
            .get_or_init(|| {
                let named = self.opts.env.get("RELMAP_LIBC").map(PathBuf::from);
                if named.is_none() && self.platform.libc_name() != Some("gnu") {
                    return None;
                }
                let candidates = named.map_or_else(
                    || {
                        LIBC_DIRS
                            .iter()
                            .map(|dir| Path::new(dir).join("libc.so.6"))
                            .collect::<Vec<_>>()
                    },
                    |path| vec![path],
                );
                candidates.iter().find_map(|path| {
                    let bytes = std::fs::read(path).ok()?;
                    glibc_banner(&bytes)
                })
            })
            .as_deref()
    }

    /// The macOS release (`15.1`), the `ProductVersion` of the system's
    /// SystemVersion.plist; RELMAP_SYSTEM_VERSION may name another file
    /// of that form. `None` on Linux.
    pub(crate) fn macos_version(&self) -> Option<&str> {
        self.macos_version
            .get_or_init(|| {
                let named = self.opts.env.get("RELMAP_SYSTEM_VERSION");
                if named.is_none() && self.platform.os_name() != "macos" {
                    return None;
                }
                let path = named.map_or(
                    "/System/Library/CoreServices/SystemVersion.plist",
                    String::as_str,
                );
                product_version(&std::fs::read_to_string(path).ok()?)
            })
            .as_deref()
    }

    /// The host CPU's feature flags, lower case: the `flags` (x86) or
    /// `Features` (arm) line of /proc/cpuinfo on Linux, where
    /// RELMAP_CPUINFO may name another file of that form; on macOS what
    /// `sysctl` reports in machdep.cpu.features and
    /// machdep.cpu.leaf7_features, and each hw.optional key set to 1, by
    /// its last part (`hw.optional.arm.FEAT_SHA3` is `feat_sha3`).
    pub(crate) fn cpu_features(&self) -> &BTreeSet<String> {
        self.cpu.get_or_init(|| {
            let mut found = BTreeSet::new();
            if self.platform.os_name() == "macos" && !self.opts.env.contains_key("RELMAP_CPUINFO") {
                let sysctl = |args: &[&str]| {
                    let mut command = Command::new("sysctl");
                    command.args(args).stdin(Stdio::null());
                    proc::run(command, proc::limit::PROBE)
                        .ok()
                        .filter(|done| done.ok())
                        .map(|done| String::from_utf8_lossy(&done.stdout).into_owned())
                        .unwrap_or_default()
                };
                let text = sysctl(&["-n", "machdep.cpu.features", "machdep.cpu.leaf7_features"]);
                found.extend(text.split_whitespace().map(str::to_ascii_lowercase));
                for line in sysctl(&["hw.optional"]).lines() {
                    if let Some((key, value)) = line.split_once(':')
                        && value.trim() == "1"
                        && let Some(name) = key.trim().rsplit('.').next()
                    {
                        found.insert(name.to_ascii_lowercase());
                    }
                }
                return found;
            }
            let path = self
                .opts
                .env
                .get("RELMAP_CPUINFO")
                .map_or("/proc/cpuinfo", String::as_str);
            let text = std::fs::read_to_string(path).unwrap_or_default();
            for line in text.lines() {
                if let Some((key, value)) = line.split_once(':')
                    && matches!(key.trim(), "flags" | "Features")
                {
                    found.extend(value.split_whitespace().map(str::to_ascii_lowercase));
                    break;
                }
            }
            found
        })
    }

    /// The store's directory (the versioned root everything lives under).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The platform entries are built for.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Where the local lock is.
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// The pin of a declared tool, and where it is written: the first
    /// pin source that yields a value. `None` for an unpinned tool.
    pub fn pin(&self, tool: &str) -> Result<Option<(String, String)>, crate::PinError> {
        if let Some(value) = self.opts.pins.get(tool) {
            return Ok(Some((value.clone(), "override".to_owned())));
        }
        let Some(decl) = self.tools.get(tool) else {
            return Ok(None);
        };
        Ok(self.declared_pin(decl)?.map(|pin| (pin.value, pin.source)))
    }

    /// The first pin source that yields a value, else the declared
    /// default version. Pin sources the repository wrote without a
    /// default of its own must yield one: the library's default
    /// version is not the version the repository says it uses.
    fn declared_pin(&self, decl: &ToolDecl) -> Result<Option<Pin>, crate::PinError> {
        if let Some(value) = self.opts.pins.get(&decl.name) {
            return Ok(Some(Pin::new(value.clone(), "override")));
        }
        let resolution = pin::resolve(&decl.pins, &self.repo).map_err(|cause| crate::PinError {
            kind: Failure::Declaration,
            cause,
        })?;
        if let Some(pin) = resolution.pin {
            return Ok(Some(pin));
        }
        if decl.pins_required && !resolution.misses.is_empty() {
            return Err(crate::PinError {
                kind: Failure::PinUnresolved,
                cause: format!(
                    "no pin source the repository declares yields a version, and it declares no default-version: {}",
                    resolution.misses.join("; ")
                ),
            });
        }
        Ok(decl
            .default_version
            .as_ref()
            .map(|value| Pin::new(value.clone(), "default")))
    }

    /// The version a pin stands for: a version as written; a moving pin
    /// or range resolves to the lock's record, else the newest allowed.
    /// Offline, an unrecorded pin falls back to the default version.
    fn target(&self, decl: &ToolDecl, pin: Pin) -> Result<Pin, Fail> {
        let kind = if pin.range {
            PinKind::Range
        } else {
            versions::pin_kind(&pin.value)
        };
        let locked = self.locked(&decl.name).filter(|_| !self.opts.refresh);
        if kind == PinKind::Literal {
            let mut pin = pin;
            if needs_raw(decl) {
                pin.raw = match &locked {
                    Some(entry)
                        if entry.listed.as_deref().unwrap_or(&entry.version) == pin.value
                            && entry.raw.is_some() =>
                    {
                        entry.raw.clone()
                    }
                    _ if decl.versions.is_some() && !self.opts.offline => self
                        .listing(decl)?
                        .find(&pin.value)
                        .map(|listed| listed.raw.clone()),
                    _ => None,
                };
            }
            return Ok(pin);
        }
        if decl.versions.is_none() {
            if kind == PinKind::Range {
                return Err(Fail::hard(
                    Failure::Declaration,
                    format!(
                        "the pin {} is a range, and the tool declares no versions to resolve it against",
                        pin.value
                    ),
                ));
            }
            // A moving pin of a tool that lists nothing is resolved by
            // installing it.
            return Ok(pin);
        }
        let resolved = |version: String, raw: Option<String>| Pin {
            requested: Some(pin.value.clone()),
            raw,
            range: false,
            ..Pin::new(version, pin.source.clone())
        };
        if let Some(entry) = &locked
            && entry.pin.as_deref() == Some(&pin.value)
            && let Some(listed) = &entry.listed
        {
            // A moving pin the lock settled moves on by itself once its
            // re-check interval has passed and a newer version is out.
            let newer = match kind {
                PinKind::Moving => self.newer_release(decl, &pin, listed),
                _ => Ok(None),
            };
            return Ok(match newer {
                Ok(Some((version, raw))) => Pin {
                    moved: Some(format!("listed again, newer than the lock's {listed}")),
                    ..resolved(version, Some(raw))
                },
                Ok(None) => resolved(listed.clone(), entry.raw.clone()),
                // It stays where the lock has it, and says so.
                Err(why) => Pin {
                    unlisted: moving::follows_newest(&pin.value).then_some(Unlisted {
                        why,
                        stands: Stands::Lock,
                    }),
                    ..resolved(listed.clone(), entry.raw.clone())
                },
            });
        }
        let text = if pin.range && versions::pin_kind(&pin.value) == PinKind::Literal {
            format!("{}.x", pin.value)
        } else {
            pin.value.clone()
        };
        // A range the lock does not settle takes the newest version the
        // store holds in it before the newest listed: one copy serves
        // every repository that allows it. --refresh lists anew.
        if kind == PinKind::Range
            && !self.opts.refresh
            && let Some((version, raw)) = self.installed_in_range(decl, &text)
        {
            return Ok(Pin {
                installed: true,
                ..resolved(version, raw)
            });
        }
        // The newest version cannot be looked up: the tool is had as it
        // can be without the lookup, and says so.
        let newest = kind == PinKind::Moving && moving::follows_newest(&pin.value);
        let instead = |why: String, asked: bool| {
            self.without_listing(decl, asked)
                .map(|(version, raw, stands)| Pin {
                    unlisted: Some(Unlisted { why, stands }),
                    ..resolved(version, raw)
                })
        };
        if self.opts.offline {
            if newest && let Some(pin) = instead(moving::unasked("offline"), false) {
                return Ok(pin);
            }
            let fallback = decl.default_version.as_ref().filter(|default| {
                kind == PinKind::Moving
                    || versions::Range::parse(&text)
                        .is_ok_and(|range| range.allows(default, versions::is_pre(default)))
            });
            return match fallback {
                Some(default) => Ok(resolved(default.clone(), None)),
                None => Err(Fail::soft(
                    Failure::OfflineRefused,
                    format!(
                        "offline, and the lock records no version for the pin {}",
                        pin.value
                    ),
                )),
            };
        }
        // A listing that fails, and a declaration that is wrong, are said
        // and not passed over where a new listing is what was asked for.
        let passable = newest && !self.opts.refresh;
        if passable
            && let Some(pin) = self
                .failed_lately(decl, &pin.value)
                .and_then(|why| instead(why, false))
        {
            return Ok(pin);
        }
        let pass = |fail: Fail| {
            if !passable || fail.kind == Failure::Declaration {
                return Err(fail);
            }
            let why = moving::unasked(&fail.cause);
            // A run that installs nothing (a diagnosis) tried no download
            // and puts none off.
            if !self.opts.no_install {
                self.keep_checked(decl, &pin.value, Err(&why));
            }
            instead(why, true).ok_or(fail)
        };
        let limit = match passable {
            true => proc::limit::LOOKUP,
            false => proc::limit::LIST,
        };
        let listing = match self.listing_within(decl, limit) {
            Ok(listing) => listing,
            Err(fail) => return pass(fail),
        };
        // A name the listing does not know (a channel such as nightly)
        // is the installer's to resolve, as for a tool that lists
        // nothing.
        if kind == PinKind::Moving && !listing.names(&pin.value) {
            return Ok(pin.clone());
        }
        let candidates = listing
            .matching(&text)
            .map_err(|e| Fail::hard(Failure::Declaration, e))?;
        if candidates.is_empty() {
            return Err(Fail::hard(
                Failure::NoVersion,
                format!("no listed version satisfies the pin {}", pin.value),
            ));
        }
        match self.with_asset(decl, &candidates, &pin.source, newest) {
            Ok(Ok(listed)) => {
                if kind == PinKind::Moving {
                    let found = Some((listed.version.as_str(), listed.raw.as_str()));
                    self.keep_checked(decl, &pin.value, Ok(found));
                }
                Ok(resolved(listed.version.clone(), Some(listed.raw.clone())))
            }
            Ok(Err(tried)) => pass(Fail::hard(
                Failure::NoVersion,
                moving::no_download(&pin.value, &tried),
            )),
            Err(fail) => pass(fail),
        }
    }

    /// What stands for a newest version not looked up: the newest accepted
    /// one the store holds, else the default version, which a run that
    /// has just `asked` in vain takes before an older one of the store.
    fn without_listing(
        &self,
        decl: &ToolDecl,
        asked: bool,
    ) -> Option<(String, Option<String>, Stands)> {
        let held = self
            .installed_in_range(decl, decl.accept.as_deref().unwrap_or("*"))
            .map(|(version, raw)| (version, raw, Stands::Store));
        let default = decl
            .default_version
            .clone()
            .map(|version| (version, None, Stands::Default));
        match (held, default) {
            (Some(held), Some(default))
                if asked && moving::precedence(&default.0, &held.0) == Ordering::Greater =>
            {
                Some(default)
            }
            (held, default) => held.or(default),
        }
    }

    /// What stands for a newest version that could not be had (`error`):
    /// what the lock lists, the newest the store holds, an accepted host.
    /// None where the failure is of another kind, or the caller asked
    /// for the newest itself.
    fn stand_ins(&self, decl: &ToolDecl, pin: &Pin, error: &Unresolved) -> Vec<Pin> {
        let Some(requested) = pin
            .requested
            .as_ref()
            .filter(|requested| moving::follows_newest(requested))
        else {
            return Vec::new();
        };
        if self.opts.frozen
            || self.opts.refresh
            || error.installable
            || error.busy
            || !matches!(
                error.kind,
                Failure::InstallFailed | Failure::OfflineRefused | Failure::NoVersion
            )
        {
            return Vec::new();
        }
        let why = match &pin.unlisted {
            Some(unlisted) => unlisted.why.clone(),
            None => format!("could not be had at {} ({})", pin.value, error.cause),
        };
        // One that already stood in is not put off again.
        if !self.opts.offline && pin.unlisted.is_none() {
            self.keep_checked(decl, requested, Err(&why));
        }
        let instead = |version: String, raw: Option<String>, stands: Stands| Pin {
            requested: Some(requested.clone()),
            raw,
            unlisted: Some(Unlisted {
                why: why.clone(),
                stands,
            }),
            ..Pin::new(version, pin.source.clone())
        };
        let locked = self
            .locked(&decl.name)
            .filter(|entry| entry.pin.as_ref() == Some(requested))
            .and_then(|entry| Some(instead(entry.listed?, entry.raw, Stands::Lock)));
        let held = self
            .installed_in_range(decl, decl.accept.as_deref().unwrap_or("*"))
            .map(|(version, raw)| instead(version, raw, Stands::Store));
        let default = decl
            .default_version
            .clone()
            .map(|version| instead(version, None, Stands::Default));
        [
            locked.filter(|locked| locked.value != pin.value),
            held.filter(|held| held.value != pin.value),
            default,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The first of the candidates (newest first) whose download exists,
    /// where the tool's versions say `require-asset`; else the first.
    /// `Err` holds the versions tried when none of the first twenty has
    /// its download yet. A download that could not be asked for is a
    /// failure where the newest is wanted (`strict`), so that an older
    /// version never stands for it unsaid; elsewhere the next candidate
    /// is taken.
    pub(crate) fn with_asset<'a>(
        &self,
        decl: &ToolDecl,
        candidates: &[&'a versions::Listed],
        source: &str,
        strict: bool,
    ) -> Result<Result<&'a versions::Listed, Vec<String>>, Fail> {
        let require_asset = decl
            .versions
            .as_ref()
            .is_some_and(|source| source.require_asset);
        let Some(first) = candidates.first() else {
            return Ok(Err(Vec::new()));
        };
        if !require_asset {
            return Ok(Ok(first));
        }
        let mut tried = Vec::new();
        for listed in candidates.iter().take(20) {
            let candidate = Pin {
                raw: Some(listed.raw.clone()),
                ..Pin::new(listed.version.clone(), source.to_owned())
            };
            let recipe = decl.provides.iter().find_map(|provide| match provide {
                Provide::Recipe(recipe)
                    if recipe.when.as_deref().is_none_or(|when| {
                        self.holds(when, Some(&listed.version)).unwrap_or(false)
                    }) =>
                {
                    Some(recipe)
                }
                _ => None,
            });
            let Some(recipe) = recipe else {
                return Ok(Ok(listed));
            };
            match self.first_download(decl, recipe, &candidate)? {
                Some(url) => match self.is_absent(&url) {
                    Ok(false) => return Ok(Ok(listed)),
                    Err(fail) if strict => return Err(fail),
                    Ok(true) | Err(_) => tried.push(listed.version.clone()),
                },
                None => return Ok(Ok(listed)),
            }
        }
        Ok(Err(tried))
    }

    /// The size the first recipe of a tool declares.
    pub fn declared_size(&self, tool: &str) -> Option<u64> {
        self.tools
            .get(tool)?
            .provides
            .iter()
            .find_map(|provide| match provide {
                Provide::Recipe(recipe) => recipe.size,
                _ => None,
            })
    }

    /// The names of the declared tools.
    pub fn tool_names(&self) -> impl Iterator<Item = &str> {
        self.tools.keys().map(String::as_str)
    }

    /// The invoking PATH as tools are looked up on it: without the
    /// directories of shims.
    pub fn host_path(&self) -> &str {
        &self.path
    }

    /// The executable names a declared tool provides: those of its
    /// `provide host` nodes (one that names none, as a tool with no
    /// provider at all, means the first word of the version probe, else
    /// the tool's short name; so does `provide env`), then the `bin`
    /// names of its recipes. In that order, each once.
    ///
    /// The tool's own name (the probe's first word, else its short name)
    /// is left out where a provider says `names=#false`, and where a tool
    /// it needs, directly or through others, provides that name: a
    /// package probed through `python3 -c "import …"` that needs the
    /// interpreter's tool does not claim `python3`.
    pub fn executables(&self, tool: &str) -> Vec<String> {
        let Some(decl) = self.tools.get(tool) else {
            return Vec::new();
        };
        let (mut names, own) = Self::declared_names(decl);
        if let Some(own) = own
            && self.needed_names(decl).contains(&own)
        {
            names.retain(|name| *name != own);
        }
        names
    }

    /// The program the tool's version probe runs; `None` without one.
    pub fn probe_program(&self, tool: &str) -> Option<&str> {
        let probe = self.tools.get(tool)?.version.as_ref()?;
        probe.argv.first().map(String::as_str)
    }

    /// The names a declaration provides, each once and in order, and the
    /// tool's own name where it is among them only because a provider
    /// lists none (no listed name or `bin` spells it).
    fn declared_names(decl: &ToolDecl) -> (Vec<String>, Option<String>) {
        let own = Self::exe_name(decl);
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        };
        let mut by_default = decl.provides.is_empty();
        if by_default {
            add(&own);
        }
        let mut named = false;
        for provide in &decl.provides {
            match provide {
                Provide::Host { names, .. } if !names.is_empty() => {
                    named |= names.contains(&own);
                    names.iter().for_each(|name| add(name));
                }
                Provide::Host { unnamed: true, .. } | Provide::Env { unnamed: true, .. } => {}
                Provide::Host { .. } | Provide::Env { .. } | Provide::Build { .. } => {
                    by_default = true;
                    add(&own);
                }
                Provide::Recipe(_) => {}
            }
        }
        for provide in &decl.provides {
            if let Provide::Recipe(recipe) = provide {
                named |= recipe.bins.iter().any(|bin| bin.name == own);
                recipe.bins.iter().for_each(|bin| add(&bin.name));
            }
        }
        let own = (by_default && !named).then_some(own);
        (names, own)
    }

    /// The names the tools a declaration needs provide, through `needs`
    /// at any depth, as their declarations give them.
    fn needed_names(&self, decl: &ToolDecl) -> BTreeSet<String> {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut queue: Vec<&str> = decl.needs.iter().map(String::as_str).collect();
        let mut names = BTreeSet::new();
        while let Some(tool) = queue.pop() {
            if tool == decl.name || !seen.insert(tool) {
                continue;
            }
            let Some(needed) = self.tools.get(tool) else {
                continue;
            };
            names.extend(Self::declared_names(needed).0);
            queue.extend(needed.needs.iter().map(String::as_str));
        }
        names
    }

    /// Whether relmap can deliver the tool from somewhere other than
    /// the caller's PATH: it has a `provide recipe`, `env` or `build`.
    /// A tool whose providers are all `host`, or that has none (which
    /// means the host), is only ever the host's own executable.
    pub fn deliverable(&self, tool: &str) -> bool {
        self.tools.get(tool).is_some_and(|decl| {
            decl.provides.iter().any(|provide| {
                matches!(
                    provide,
                    Provide::Recipe(_) | Provide::Env { .. } | Provide::Build { .. }
                )
            })
        })
    }

    /// The files of the repository a declared tool reads its pin from,
    /// whether or not they exist.
    pub fn pin_files(&self, tool: &str) -> Vec<PathBuf> {
        self.tools.get(tool).map_or_else(Vec::new, |decl| {
            decl.pins
                .iter()
                .filter_map(|pin| match pin {
                    crate::decl::PinSource::File { path, .. } => Some(self.repo.join(path)),
                    crate::decl::PinSource::Literal(_) => None,
                })
                .collect()
        })
    }

    /// The environment variables a declared tool's `provide env` nodes
    /// name.
    pub fn env_names(&self, tool: &str) -> Vec<String> {
        self.tools.get(tool).map_or_else(Vec::new, |decl| {
            decl.provides
                .iter()
                .filter_map(|provide| match provide {
                    Provide::Env { var, .. } => Some(var.clone()),
                    _ => None,
                })
                .collect()
        })
    }

    /// The tool itself, then every tool it needs and every tool a
    /// recipe of one of them requires: all that resolving it resolves.
    pub fn closure_names(&self, tool: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let mut queue = vec![tool.to_owned()];
        while let Some(next) = queue.pop() {
            if names.contains(&next) {
                continue;
            }
            if let Some(decl) = self.tools.get(&next) {
                queue.extend(decl.needs.iter().cloned());
                for provide in &decl.provides {
                    if let Provide::Recipe(recipe) = provide {
                        queue.extend(recipe.requires.iter().cloned());
                        queue.extend(recipe.bins.iter().filter_map(|bin| bin.via.clone()));
                    }
                }
            }
            names.push(next);
        }
        names
    }

    /// Whether the tool is built from the files of the repository: a
    /// recipe keys its entry by them (`inputs`), or a build action of
    /// the map builds it in the checkout. What it resolves to then
    /// follows those files' content.
    pub fn built_from_repository(&self, tool: &str) -> bool {
        self.tools.get(tool).is_some_and(|decl| {
            decl.provides.iter().any(|provide| match provide {
                Provide::Recipe(recipe) => !recipe.inputs.is_empty(),
                Provide::Build { .. } => true,
                _ => false,
            })
        })
    }

    /// Whether a recipe of the tool is keyed by the files of a unit of
    /// the map (`inputs unit=`), which only the classified tree tells.
    pub fn keyed_by_units(&self, tool: &str) -> bool {
        self.tools.get(tool).is_some_and(|decl| {
            decl.provides
                .iter()
                .any(|provide| matches!(provide, Provide::Recipe(recipe) if recipe.units))
        })
    }

    /// What a stat of the repository can tell of a tool built from its
    /// files, relative to the repository: each file its recipes'
    /// `inputs` select, every directory looked in for them (a file added
    /// or removed there changes it), and the ignore files that decide
    /// which files the repository has. While none of them changes size
    /// or modification time, the inputs hash as they did. `None` for a
    /// tool no stat can speak for: one a build action of the map builds,
    /// or any where the repository's files cannot be listed.
    pub fn input_paths(&self, tool: &str) -> Option<BTreeSet<String>> {
        let decl = self.tools.get(tool)?;
        let list = self.opts.files.as_ref()?;
        let mut paths = BTreeSet::from([".git/info/exclude".to_owned()]);
        for provide in &decl.provides {
            match provide {
                Provide::Recipe(recipe) if !recipe.inputs.is_empty() => {
                    let listing = list(&recipe.inputs).ok()?;
                    let selected =
                        crate::hash::selected_inputs(&recipe.inputs, &listing.files).ok()?;
                    paths.extend(selected);
                    paths.extend(listing.looked);
                }
                Provide::Build { .. } => return None,
                _ => {}
            }
        }
        Some(paths)
    }

    /// The completion marker of the store entry a tool resolved to;
    /// `None` for a tool that is no store entry.
    pub fn entry_marker(resolved: &Resolved) -> Option<PathBuf> {
        match resolved.provenance {
            Provenance::Store(_) => resolved
                .prefix
                .as_ref()
                .map(|prefix| prefix.with_extension("ok")),
            _ => None,
        }
    }

    /// Resolves a tool: probes, checks the pin, installs if a recipe has
    /// to. The answer is remembered for the life of this handle.
    pub fn resolve(&self, tool: &str) -> Result<Arc<Resolved>, Unresolved> {
        self.resolve_with(tool, &self.opts.options)
    }

    /// Has `tool` resolved anew the next time it is asked for: what
    /// another tool resolved to since may move its pin.
    pub fn forget(&self, tool: &str) {
        let mut memo = self.memo.lock().unwrap_or_else(PoisonError::into_inner);
        memo.retain(|key, _| key.split('\0').next() != Some(tool));
    }

    /// The options a task's tools are resolved for: the request's, with
    /// `own` over them (the options its action fixes for its tasks).
    pub fn options_with(&self, own: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut given = self.opts.options.clone();
        given.extend(
            own.iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        given
    }

    /// Resolves a tool as [`Store::resolve`] does, for `options` in
    /// place of the request's: the options one action fixes for its own
    /// tasks. Only those a recipe of the tool, or of a tool it needs or
    /// requires, runs a step for tell one resolution from another.
    pub fn resolve_with(
        &self,
        tool: &str,
        options: &BTreeMap<String, String>,
    ) -> Result<Arc<Resolved>, Unresolved> {
        let mut named = BTreeSet::new();
        self.option_names(tool, &mut BTreeSet::new(), &mut named);
        let options: BTreeMap<String, String> = options
            .iter()
            .filter(|(name, _)| named.contains(*name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let mut key = tool.to_owned();
        for (name, value) in &options {
            key.push_str(&format!("\0{name}={value}"));
        }
        let cell = {
            let mut memo = self.memo.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(memo.entry(key).or_default())
        };
        cell.get_or_init(|| {
            self.resolve_fresh(tool, &options)
                .map_err(|mut unresolved| {
                    // A failure of a needed tool carries that tool's hints.
                    if unresolved.hints.is_empty() && !unresolved.cause.starts_with("needs ") {
                        unresolved.hints = self.hints(tool);
                    }
                    unresolved
                })
        })
        .clone()
    }

    /// The hints of a tool in effect on this host, rendered, in the
    /// order written: those whose `when` holds or that have none. A hint
    /// that names `{version}` is left out while the tool has no pin
    /// that says a version (none at all, or a moving pin or range the
    /// lock has not recorded): no command is better than a wrong one.
    /// What is asked is what the declaration says, whatever the tool
    /// resolved from; nothing is probed and nothing is fetched.
    pub fn hints(&self, tool: &str) -> Vec<String> {
        let Some(decl) = self.tools.get(tool) else {
            return Vec::new();
        };
        if decl.hints.is_empty() {
            return Vec::new();
        }
        let version = self.hint_version(decl);
        let exe = Self::exe_name(decl);
        let mut out = Vec::new();
        for hint in &decl.hints {
            if let Some(when) = &hint.when
                && !self.holds(when, version.as_deref()).unwrap_or(false)
            {
                continue;
            }
            let Ok(template) = Template::parse(&hint.command) else {
                continue;
            };
            let lookup = |name: &str| match name {
                "version" => version.clone(),
                "exe" => Some(exe.clone()),
                _ => None,
            };
            if let Ok(command) = template.finish(&lookup) {
                out.push(command);
            }
        }
        out
    }

    /// The version a hint's `{version}` stands for: the pin as written
    /// when it is a version, else what the lock recorded for it.
    fn hint_version(&self, decl: &ToolDecl) -> Option<String> {
        let pin = self.declared_pin(decl).ok()??;
        if !pin.range && versions::pin_kind(&pin.value) == PinKind::Literal {
            return Some(pin.value);
        }
        self.locked(&decl.name)
            .filter(|entry| entry.pin.as_deref() == Some(&pin.value))
            .and_then(|entry| entry.listed.or(Some(entry.version)))
            .filter(|version| !version.is_empty())
    }

    /// The options a recipe step of `tool`, or of a tool it needs or a
    /// recipe of it requires, names, into `named`.
    fn option_names(&self, tool: &str, seen: &mut BTreeSet<String>, named: &mut BTreeSet<String>) {
        if !seen.insert(tool.to_owned()) {
            return;
        }
        let Some(decl) = self.tools.get(tool) else {
            return;
        };
        let mut next: Vec<&String> = decl.needs.iter().collect();
        for provide in &decl.provides {
            if let Provide::Recipe(recipe) = provide {
                for step in &recipe.steps {
                    if let crate::decl::Step::Run(run) = step {
                        named.extend(crate::recipe::run_options(run));
                    }
                }
                next.extend(&recipe.requires);
            }
        }
        for other in next {
            self.option_names(other, seen, named);
        }
    }

    fn resolve_fresh(&self, tool: &str, options: &BTreeMap<String, String>) -> Outcome {
        let fail = |kind, cause: String, detail: String| Unresolved {
            tool: tool.to_owned(),
            kind,
            cause,
            detail,
            installable: false,
            busy: false,
            hints: Vec::new(),
        };
        let Some(decl) = self.tools.get(tool) else {
            return Err(fail(
                Failure::Declaration,
                "the tool is not declared".to_owned(),
                String::new(),
            ));
        };
        // A tool of a carried library a map reaches is had as a request
        // for it is served, the map's pin narrowing what it accepts.
        if let Some(library) = &decl.carried {
            return self
                .serve(tool, None, library, true)
                .map(|served| served.resolved);
        }
        let pin = match self
            .declared_pin(decl)
            .map_err(|e| fail(e.kind, e.cause, String::new()))?
        {
            Some(pin) => Some(
                self.target(decl, pin)
                    .map_err(|e| fail(e.kind, e.cause, e.detail))?,
            ),
            None => None,
        };
        let outcome = self.resolve_at(decl, pin.clone(), options, true);
        let (Some(pin), Err(error)) = (&pin, &outcome) else {
            return outcome;
        };
        for instead in self.stand_ins(decl, pin, error) {
            // What could not be had is not tried again: only a host.
            let recipes = instead.value != pin.value;
            let had = self.resolve_at(decl, Some(instead), options, recipes);
            if had.is_ok() {
                return had;
            }
        }
        outcome
    }

    /// Resolves a tool at the version its pin resolved to; without
    /// `recipes`, from this host alone.
    fn resolve_at(
        &self,
        decl: &ToolDecl,
        pin: Option<Pin>,
        options: &BTreeMap<String, String>,
        recipes: bool,
    ) -> Outcome {
        let started = Instant::now();
        let tool = decl.name.as_str();
        let fail = |kind, cause: String, detail: String| Unresolved {
            tool: tool.to_owned(),
            kind,
            cause,
            detail,
            installable: false,
            busy: false,
            hints: Vec::new(),
        };
        for need in &decl.needs {
            if let Err(error) = self.resolve_with(need, options) {
                return Err(Unresolved {
                    installable: error.installable,
                    busy: error.busy,
                    hints: error.hints,
                    ..fail(
                        error.kind,
                        format!("needs {need}: {}", error.cause),
                        error.detail,
                    )
                });
            }
        }
        let host_only = [Provide::Host {
            names: Vec::new(),
            unnamed: false,
            when: None,
            env: Vec::new(),
        }];
        let provides = if decl.provides.is_empty() {
            &host_only[..]
        } else {
            &decl.provides[..]
        };
        let mut causes: Vec<(Failure, String)> = Vec::new();
        let mut detail = String::new();
        let mut found = None;
        let mut installable = false;
        let mut busy = false;
        // An option the request gives that the recipe installs for (a
        // target's standard library) is known to be had by that recipe's
        // entry only: no host or variable stands in for it.
        let given = options;
        let options = self.recipe_options(decl, given);
        for provide in provides {
            if !options.is_empty() && !matches!(provide, Provide::Recipe(_)) {
                continue;
            }
            if !recipes && matches!(provide, Provide::Recipe(_)) {
                continue;
            }
            let when = match provide {
                Provide::Host { when, .. }
                | Provide::Env { when, .. }
                | Provide::Build { when, .. } => when.as_deref(),
                Provide::Recipe(recipe) => recipe.when.as_deref(),
            };
            if let Some(when) = when {
                let version = pin.as_ref().map(|pin| pin.value.as_str());
                match self.holds(when, version) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(why) => {
                        return Err(fail(
                            Failure::Declaration,
                            format!("when: {why}"),
                            String::new(),
                        ));
                    }
                }
            }
            let (label, result) = match provide {
                Provide::Host { names, env, .. } => {
                    ("host", self.host(decl, names, env, pin.as_ref()))
                }
                Provide::Env { var, .. } => ("env", self.env(decl, var, pin.as_ref())),
                Provide::Recipe(recipe) => {
                    ("recipe", self.recipe(decl, recipe, pin.as_ref(), given))
                }
                Provide::Build {
                    action, capture, ..
                } => ("build", self.build(decl, action, capture, pin.as_ref())),
            };
            match result {
                Ok(draft) => {
                    found = Some(draft);
                    break;
                }
                Err(error) => {
                    installable |= error.installable;
                    busy |= error.busy;
                    causes.push((error.kind, format!("{label}: {}", error.cause)));
                    if !error.detail.is_empty() {
                        detail = error.detail;
                    }
                    if error.hard {
                        let kind = error.kind;
                        let cause = join_causes(&causes);
                        return Err(fail(kind, cause, detail));
                    }
                }
            }
        }
        let Some(mut draft) = found else {
            if causes.is_empty() {
                return Err(fail(
                    Failure::Missing,
                    "no provider's condition holds on this host".to_owned(),
                    String::new(),
                ));
            }
            let kind = [Failure::OfflineRefused, Failure::PinMismatch]
                .into_iter()
                .find(|kind| causes.iter().any(|(k, _)| k == kind))
                .unwrap_or(Failure::Missing);
            return Err(Unresolved {
                installable,
                busy,
                ..fail(kind, join_causes(&causes), detail)
            });
        };
        let mut unlooked = None;
        for (_, cause) in &causes {
            draft.notes.push(format!("not {cause}"));
        }
        if let Some(pin) = &pin
            && (pin.source != "declared" || pin.requested.is_some())
        {
            let note = match &pin.requested {
                Some(requested) => format!(
                    "pin {requested} from {} resolved to {}{}",
                    pin.source,
                    pin.value,
                    if pin.installed {
                        ", the newest the store holds in it"
                    } else {
                        ""
                    }
                ),
                None => format!("pin {} from {}", pin.value, pin.source),
            };
            draft.notes.insert(0, note);
            if let (Some(unlisted), Some(requested)) = (&pin.unlisted, &pin.requested) {
                let version = draft.version.as_deref().unwrap_or(&pin.value);
                let used = match &draft.provenance {
                    Provenance::Store(_) if unlisted.stands == Stands::Default => {
                        format!("the default version {version}")
                    }
                    Provenance::Store(_) => format!("{version} from the store"),
                    Provenance::Env(var) => format!("{version} from {var}"),
                    Provenance::Host(path) => format!("{version} from {}", path.display()),
                    Provenance::Build(action) => format!("{version} from {action}"),
                };
                let said = format!(
                    "the pin {requested} {}: using {used}, which may not be the newest",
                    unlisted.why
                );
                draft.notes.insert(1, said.clone());
                unlooked = Some(said);
            }
            if let Some(moved) = &pin.moved {
                draft.notes.insert(1, moved.clone());
            }
        }
        if let Err(why) = self.check_requires(decl, &draft.facts) {
            return Err(fail(Failure::Unusable, why.0, why.1));
        }
        // What stood for want of a listing was not listed, and is not
        // recorded: the next run looks the pin up, a frozen one too.
        let stood_in = pin
            .as_ref()
            .and_then(|pin| pin.unlisted.as_ref())
            .is_some_and(|unlisted| unlisted.stands != Stands::Lock);
        let entry = LockEntry {
            tool: tool.to_owned(),
            platform: self.platform.id(),
            version: draft.version.clone().unwrap_or_default(),
            pin: pin
                .as_ref()
                .map(|pin| pin.requested.clone().unwrap_or_else(|| pin.value.clone())),
            provenance: draft.provenance.to_string(),
            recipe: draft.recipe.clone(),
            fetches: draft.fetches.clone(),
            listed: pin
                .as_ref()
                .filter(|pin| pin.requested.is_some())
                .map(|pin| pin.value.clone()),
            raw: pin
                .as_ref()
                .and_then(|pin| pin.raw.clone())
                .filter(|raw| Some(raw) != pin.as_ref().map(|pin| &pin.value)),
            size: draft.size,
            resolved: draft.resolved.clone(),
            accept: None,
            library: None,
            chosen: None,
        };
        if !options.is_empty() {
            draft
                .notes
                .push(format!("the entry for the option {}", options.join(", ")));
        }
        // The lock records the tool as every request resolves it; an
        // entry an option asked for is not that, nor a build of this
        // checkout, which is had anew each time.
        if options.is_empty() && !matches!(draft.provenance, Provenance::Build(_)) {
            let mut lock = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            let recorded = lock.file.get(tool, &entry.platform);
            // A lock written before map entries were keyed by what they
            // hold records the entry by its old key: the same entry.
            let same = recorded.is_some_and(|old| {
                draft
                    .legacy
                    .as_ref()
                    .is_some_and(|legacy| old.provenance == format!("store:{legacy}"))
                    && *old
                        == LockEntry {
                            provenance: old.provenance.clone(),
                            ..entry.clone()
                        }
            });
            // A lock an earlier relmap wrote where the entry's directory
            // led PATH spells the entry as the host path into it: the
            // same entry, at the same version and pin.
            let spelled = recorded.is_some_and(|old| {
                old.provenance.starts_with("host:")
                    && matches!(&draft.provenance, Provenance::Store(key)
                        if self.entry_key(&old.provenance).as_deref() == Some(key.as_str()))
                    && old.version == entry.version
                    && old.pin == entry.pin
            });
            if same && self.opts.frozen {
                draft.notes.push(format!(
                    "the frozen lock records this entry by its key before entries were keyed by their downloads' digests ({})",
                    recorded.map_or("", |old| old.provenance.as_str())
                ));
            } else if spelled && self.opts.frozen {
                draft.notes.push(format!(
                    "the frozen lock records this store entry by the host path into it ({})",
                    recorded.map_or("", |old| old.provenance.as_str())
                ));
            } else if recorded != Some(&entry) {
                // Frozen, the lock is neither rewritten nor overruled: a
                // tool it records must resolve as recorded; a tool it
                // does not record (a fresh checkout has no lock) resolves
                // as usual and stays unrecorded.
                if self.opts.frozen {
                    if let Some(old) = recorded {
                        let cause = format!(
                            "the frozen lock records {} {}, this run resolved {} {}",
                            old.version, old.provenance, entry.version, entry.provenance
                        );
                        return Err(fail(Failure::LockMismatch, cause, String::new()));
                    }
                } else if !stood_in {
                    lock.dirty.insert(tool.to_owned(), entry);
                }
            }
        }
        Ok(Arc::new(Resolved {
            tool: tool.to_owned(),
            version: draft.version,
            pin: pin.map(|pin| pin.requested.unwrap_or(pin.value)),
            provenance: draft.provenance,
            bins: draft.bins,
            facts: draft.facts,
            prefix: draft.prefix,
            env: draft.env,
            task_env: draft.task_env,
            recipe: draft.recipe,
            installed: draft.installed,
            fetches: draft.fetches,
            notes: draft.notes,
            unlooked,
            size: draft.size,
            seconds: started.elapsed().as_secs_f64(),
            inputs: draft.inputs,
        }))
    }

    /// The name a tool's own executable is called by.
    pub(crate) fn exe_name(decl: &ToolDecl) -> String {
        match decl.version.as_ref().and_then(|probe| probe.argv.first()) {
            Some(name) => name.clone(),
            None => decl
                .name
                .rsplit('.')
                .next()
                .unwrap_or(&decl.name)
                .to_owned(),
        }
    }

    pub(crate) fn host(
        &self,
        decl: &ToolDecl,
        names: &[String],
        env: &[(String, String)],
        pin: Option<&Pin>,
    ) -> Result<Draft, Fail> {
        let own = [Self::exe_name(decl)];
        let names = if names.is_empty() { &own[..] } else { names };
        // A store entry's directory on PATH, as a task's PATH is led by
        // its tool's, holds the store's executable, never the host's.
        let entries = self.root.join("entries");
        let path: Vec<&str> = self
            .path
            .split(':')
            .filter(|dir| !Path::new(dir).starts_with(&entries))
            .collect();
        let path = path.join(":");
        let mut bins = Vec::new();
        for name in names {
            match sys::which(name, &path) {
                // A shim linked from outside its directory is still one.
                Some(path) if is_shim(&path) => {
                    return Err(Fail::soft(
                        Failure::Missing,
                        format!(
                            "the {name} on PATH, {}, is a relmap shim, which would run relmap again",
                            path.display()
                        ),
                    ));
                }
                Some(path) => bins.push((name.clone(), path)),
                None => {
                    return Err(Fail::soft(
                        Failure::Missing,
                        format!("{name} is not on PATH"),
                    ));
                }
            }
        }
        let facts = self
            .probe(decl, &bins, &self.needs_dirs(decl), false)
            .map_err(|e| Fail::soft(Failure::Missing, format!("the version probe failed: {e}")))?;
        let version = facts
            .as_ref()
            .and_then(|facts| facts.get("version").cloned());
        let mut notes = self
            .check_pin(decl, pin, version.as_deref())
            .map_err(|e| Fail::soft(Failure::PinMismatch, e))?;
        // Every other executable the host must hold has to run: a shim
        // that stands for a missing component answers with an error.
        for (name, path) in bins.iter().skip(1) {
            self.answers(decl, path, &[])
                .map_err(|e| Fail::soft(Failure::Missing, format!("{name} does not run: {e}")))?;
        }
        let env = self.host_env(decl, &bins, env, pin, version.as_deref())?;
        notes.extend(env.note);
        Ok(Draft {
            version,
            provenance: Provenance::Host(bins[0].1.clone()),
            bins,
            facts: facts.unwrap_or_default(),
            prefix: None,
            env: env.env,
            task_env: env.task_env,
            recipe: None,
            installed: false,
            fetches: Vec::new(),
            notes,
            size: None,
            resolved: Vec::new(),
            inputs: None,
            legacy: None,
        })
    }

    /// The variables of a host provider, those that steer the tool to a
    /// version set only where it holds.
    fn host_env(
        &self,
        decl: &ToolDecl,
        bins: &[(String, PathBuf)],
        env: &[(String, String)],
        pin: Option<&Pin>,
        version: Option<&str>,
    ) -> Result<HostEnv, Fail> {
        let filled = |stands: Option<&str>| {
            env.iter()
                .map(|(name, value)| {
                    let lookup = |key: &str| match key {
                        "version" => stands.map(str::to_owned),
                        _ => None,
                    };
                    Template::parse(value)
                        .and_then(|template| {
                            template
                                .finish(&lookup)
                                .map_err(|e| format!("`{value}`: {e}"))
                        })
                        .map(|filled| (name.clone(), filled))
                        .map_err(|e| Fail::hard(Failure::Declaration, format!("host: {e}")))
                })
                .collect::<Result<Vec<_>, _>>()
        };
        // A variable the tool takes from no caller (`env-drop`) steers
        // it: one that names a version (its value is not the same
        // whatever stands there) is set only where the tool holds.
        let set = filled(version)?;
        let none = filled(Some(NO_VERSION))?;
        let (steers, plain): (Vec<_>, Vec<_>) = set
            .into_iter()
            .zip(none)
            .partition(|(set, none)| set != none && decl.env_drop.contains(&set.0));
        let mut out = HostEnv {
            env: plain.into_iter().map(|(set, _)| set).collect(),
            ..HostEnv::default()
        };
        // The declaration's own `env` stands before it.
        let none: Vec<(String, String)> = steers
            .into_iter()
            .map(|(_, none)| none)
            .filter(|(name, _)| !decl.env.iter().any(|(own, _)| own == name))
            .collect();
        // Only a pin a file of the repository writes is a name to hold
        // the tool to; any other matched the version of what the tool
        // picked, whose name is not known.
        let Some(pin) = pin.filter(|pin| Self::written_by_a_file(decl, pin)) else {
            return Ok(out);
        };
        if none.is_empty() {
            return Ok(out);
        }
        let mut held = filled(Some(pin.requested.as_deref().unwrap_or(&pin.value)))?;
        held.retain(|(name, _)| none.iter().any(|(steers, _)| steers == name));
        // One that answers under a name no version has does not read it,
        // and its answers do not vouch for what it starts.
        if self.holds_with(decl, bins, &none, version).is_ok() {
            return Ok(out);
        }
        match self.holds_with(decl, bins, &held, version) {
            Ok(()) => out.task_env = held,
            Err(why) => {
                let names: Vec<&str> = held.iter().map(|(name, _)| name.as_str()).collect();
                out.note = Some(format!(
                    "{} not set for the host's {}: {why}",
                    names.join(", "),
                    bins[0].0
                ));
            }
        }
        Ok(out)
    }

    /// Whether `pin` was read from a file of the repository.
    fn written_by_a_file(decl: &ToolDecl, pin: &Pin) -> bool {
        decl.pins.iter().any(|source| {
            matches!(source, crate::decl::PinSource::File { path, .. } if *path == pin.source)
        })
    }

    /// Whether the host's executables answer with `env` set as they did
    /// without it: the first with the same version, each other one at
    /// all.
    fn holds_with(
        &self,
        decl: &ToolDecl,
        bins: &[(String, PathBuf)],
        env: &[(String, String)],
        version: Option<&str>,
    ) -> Result<(), String> {
        let mut told = decl.clone();
        told.env.extend(env.iter().cloned());
        let facts = self.probe(&told, bins, &self.needs_dirs(decl), false)?;
        let answered = facts.as_ref().and_then(|facts| facts.get("version"));
        if answered.map(String::as_str) != version {
            return Err(format!(
                "with it the version is {}",
                answered.map_or("none", String::as_str)
            ));
        }
        for (name, path) in bins.iter().skip(1) {
            self.answers(decl, path, env)
                .map_err(|e| format!("with it {name} does not run: {e}"))?;
        }
        Ok(())
    }

    /// The executable a build action of the map builds in the checkout,
    /// built now: the store's builder runs the action and says what it
    /// captured. A build that fails ends the search; no earlier build
    /// stands in.
    fn build(
        &self,
        decl: &ToolDecl,
        action: &str,
        capture: &str,
        pin: Option<&Pin>,
    ) -> Result<Draft, Fail> {
        let Some(builder) = &self.opts.builder else {
            return Err(Fail::hard(
                Failure::Declaration,
                format!("{action} builds it, and nothing here runs a build"),
            ));
        };
        let path = builder(self, action, capture)
            .map_err(|why| Fail::hard(Failure::BuildFailed, format!("{action}: {why}")))?;
        let path = if path.is_absolute() {
            path
        } else {
            self.repo.join(path)
        };
        if !sys::is_executable(&path) {
            return Err(Fail::hard(
                Failure::BuildFailed,
                format!(
                    "{action} captured {} under {capture}, which is not an executable file",
                    path.display()
                ),
            ));
        }
        let bins = vec![(Self::exe_name(decl), path)];
        let facts = self
            .probe(decl, &bins, &self.needs_dirs(decl), false)
            .map_err(|e| {
                Fail::hard(
                    Failure::BuildFailed,
                    format!("the version probe of what {action} built failed: {e}"),
                )
            })?;
        let version = facts
            .as_ref()
            .and_then(|facts| facts.get("version").cloned());
        let mut notes = self
            .check_pin(decl, pin, version.as_deref())
            .map_err(|e| Fail::hard(Failure::PinMismatch, format!("{action}: {e}")))?;
        notes.push(format!("built by {action} in the checkout"));
        Ok(Draft {
            version,
            provenance: Provenance::Build(action.to_owned()),
            bins,
            facts: facts.unwrap_or_default(),
            prefix: None,
            env: Vec::new(),
            task_env: Vec::new(),
            recipe: None,
            installed: false,
            fetches: Vec::new(),
            notes,
            size: None,
            resolved: Vec::new(),
            inputs: None,
            legacy: None,
        })
    }

    fn env(&self, decl: &ToolDecl, var: &str, pin: Option<&Pin>) -> Result<Draft, Fail> {
        let Some(value) = self.opts.env.get(var).filter(|value| !value.is_empty()) else {
            return Err(Fail::soft(Failure::Missing, format!("{var} is not set")));
        };
        let path = self.repo.join(value);
        if !sys::is_executable(&path) {
            return Err(Fail::hard(
                Failure::Missing,
                format!("{var} names {value}, which is not an executable file"),
            ));
        }
        if is_shim(&path) {
            return Err(Fail::hard(
                Failure::Missing,
                format!(
                    "{var} names {value}, a relmap shim ({} holds {SHIM_MARKER}), which would run relmap again; name the tool's own executable",
                    path.parent()
                        .map_or_else(String::new, |dir| dir.display().to_string())
                ),
            ));
        }
        let bins = vec![(Self::exe_name(decl), path)];
        let facts = self
            .probe(decl, &bins, &self.needs_dirs(decl), false)
            .map_err(|e| Fail::hard(Failure::Missing, format!("the version probe failed: {e}")))?;
        let version = facts
            .as_ref()
            .and_then(|facts| facts.get("version").cloned());
        let notes = self
            .check_pin(decl, pin, version.as_deref())
            .map_err(|e| Fail::hard(Failure::PinMismatch, format!("{var}: {e}")))?;
        Ok(Draft {
            version,
            provenance: Provenance::Env(var.to_owned()),
            bins,
            facts: facts.unwrap_or_default(),
            prefix: None,
            env: Vec::new(),
            task_env: Vec::new(),
            recipe: None,
            installed: false,
            fetches: Vec::new(),
            notes,
            size: None,
            resolved: Vec::new(),
            inputs: None,
            legacy: None,
        })
    }

    /// Whether a host or environment executable of `version` satisfies
    /// the pin; `Err` says why not.
    fn check_pin(
        &self,
        decl: &ToolDecl,
        pin: Option<&Pin>,
        version: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let Some(pin) = pin else {
            return Ok(Vec::new());
        };
        let Some(version) = version else {
            // A tool that prints no version, where nothing but its
            // default names one: the version the repository leaves
            // open is any.
            if decl.version.is_none() && pin.source == "default" {
                return Ok(vec![format!(
                    "{} prints no version; the default {} is no pin",
                    decl.name, pin.value
                )]);
            }
            return Err(format!(
                "there is no version probe to check the pin {} with",
                pin.value
            ));
        };
        // A host at or above what a pin that follows the newest version
        // resolved to stands for it: it is that version or a newer one.
        // A frozen lock is held to what it records, and to nothing where
        // it records no listing of the pin.
        let held = self.opts.frozen
            && pin.unlisted.is_none()
            && self
                .locked_resolution(&decl.name, pin.requested.as_ref().unwrap_or(&pin.value))
                .is_some();
        let newer_host =
            |resolved: &str| !held && moving::precedence(version, resolved) != Ordering::Less;
        if !pin.moving() {
            if pin::satisfies(version, &pin.value) {
                return Ok(Vec::new());
            }
            return match &pin.requested {
                Some(requested) if moving::follows_newest(requested) && newer_host(&pin.value) => {
                    Ok(vec![format!(
                        "the host's {version} is at or above {}, which the pin {requested} resolved to",
                        pin.value
                    )])
                }
                // Where the newest version could not be looked up and the
                // store holds none, a host the declaration accepts is
                // better than nothing.
                _ if pin
                    .unlisted
                    .as_ref()
                    .is_some_and(|unlisted| unlisted.stands == Stands::Default)
                    && !held
                    && decl.accept.as_deref().is_some_and(|accept| {
                        versions::Range::parse(accept)
                            .is_ok_and(|range| range.allows(version, versions::is_pre(version)))
                    }) =>
                {
                    Ok(vec![format!(
                        "the host's {version} is one the declaration accepts"
                    )])
                }
                _ => Err(match (&pin.unlisted, &decl.accept) {
                    (Some(unlisted), Some(accept)) if unlisted.stands == Stands::Default => {
                        format!(
                            "it is {version}, the declaration accepts {accept} (its pin {} {})",
                            pin.requested.as_ref().unwrap_or(&pin.value),
                            unlisted.why
                        )
                    }
                    _ => format!("it is {version}, the pin wants {}", pin.value),
                }),
            };
        }
        match self.locked_resolution(&decl.name, &pin.value) {
            Some(locked) if locked == version => Ok(Vec::new()),
            Some(locked) if moving::follows_newest(&pin.value) && newer_host(&locked) => {
                Ok(vec![format!(
                    "the host's {version} is at or above {locked}, which the lock records for the pin {}",
                    pin.value
                )])
            }
            Some(locked) => Err(format!(
                "it is {version}, the moving pin {} is locked to {locked}",
                pin.value
            )),
            None if decl
                .provides
                .iter()
                .any(|provide| matches!(provide, Provide::Recipe(_))) =>
            {
                Err(format!(
                    "the moving pin {} has no resolved version yet; a recipe resolves it",
                    pin.value
                ))
            }
            None => Ok(vec![format!(
                "moving pin {} resolved to {version}",
                pin.value
            )]),
        }
    }

    /// The version the lock resolved a moving pin to.
    pub(crate) fn locked_resolution(&self, tool: &str, pin: &str) -> Option<String> {
        if self.opts.refresh {
            return None;
        }
        self.locked(tool)
            .filter(|entry| entry.pin.as_deref() == Some(pin) && !entry.version.is_empty())
            .map(|entry| entry.version)
    }

    /// The key of the store entry a lock's provenance names: `store:KEY`,
    /// or a `host:` path into one of this store's entries, as a relmap
    /// that took an entry leading PATH for a host tool recorded it.
    pub(crate) fn entry_key(&self, provenance: &str) -> Option<String> {
        if let Some(key) = provenance.strip_prefix("store:") {
            return Some(key.to_owned());
        }
        let path = Path::new(provenance.strip_prefix("host:")?);
        // entries/OWNER/VERSION/PLATFORM/KEY/…
        let key = path
            .strip_prefix(self.root.join("entries"))
            .ok()?
            .components()
            .nth(3)?;
        Some(key.as_os_str().to_string_lossy().into_owned())
    }

    /// The lock's entry for a tool on this platform, as read at open.
    pub fn locked(&self, tool: &str) -> Option<LockEntry> {
        let lock = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        lock.file.get(tool, &self.platform.id()).cloned()
    }

    /// The PATH directories of the tools `decl` needs, resolved already.
    pub(crate) fn needs_dirs(&self, decl: &ToolDecl) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        for need in &decl.needs {
            if let Ok(resolved) = self.resolve(need) {
                dirs.extend(resolved.path_dirs());
            }
        }
        dirs
    }

    /// The caller's environment as the tool sees it: without what its
    /// `env-drop` names, which no task of it gets either.
    fn told<'a>(&'a self, decl: &'a ToolDecl) -> impl Iterator<Item = (&'a String, &'a String)> {
        self.opts
            .env
            .iter()
            .filter(|(name, _)| !decl.env_drop.contains(name))
    }

    /// Whether a host executable answers `--version`, with the tool's
    /// environment and `env`, from the repository root.
    fn answers(&self, decl: &ToolDecl, exe: &Path, env: &[(String, String)]) -> Result<(), String> {
        let mut command = Command::new(exe);
        command
            .arg("--version")
            .env_clear()
            .envs(self.told(decl))
            .env("RUST_BACKTRACE", "0")
            .env("PATH", &self.path)
            .envs(decl.env.iter().map(|(k, v)| (k, v)))
            .envs(env.iter().map(|(k, v)| (k, v)))
            .env("PWD", &self.repo)
            .current_dir(&self.repo)
            .stdin(Stdio::null());
        let done = proc::run(command, proc::limit::PROBE).map_err(|e| e.to_string())?;
        if done.ok() {
            Ok(())
        } else {
            Err(format!("{}: {}", done.status(), done.gist(300)))
        }
    }

    /// Runs the version probe. `Ok(None)`: the tool declares none.
    ///
    /// `bins` are the tool's executables; their directories and `extra`
    /// lead the probe's PATH. The answer is remembered per executable and
    /// what is asked of it, unless `fresh`.
    pub(crate) fn probe(
        &self,
        decl: &ToolDecl,
        bins: &[(String, PathBuf)],
        extra: &[PathBuf],
        fresh: bool,
    ) -> Result<Option<Facts>, String> {
        let Some(probe) = &decl.version else {
            return Ok(None);
        };
        let Some(first) = probe.argv.first() else {
            return Err("the version probe has no command".to_owned());
        };
        let mut dirs: Vec<PathBuf> = bins
            .iter()
            .filter_map(|(_, path)| path.parent().map(Path::to_path_buf))
            .collect();
        dirs.extend(extra.iter().cloned());
        let path = join_path(&dirs, &self.path);
        let exe = match bins.iter().find(|(name, _)| name == first) {
            Some((_, exe)) => exe.clone(),
            None => sys::which(first, &path).ok_or_else(|| format!("{first} was not found"))?,
        };
        let memo_key = format!(
            "{}\0{:?}\0{:?}\0{:?}\0{path}",
            exe.display(),
            probe.argv,
            probe.pattern,
            decl.env
        );
        if !fresh {
            let probes = self.probes.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(known) = probes.get(&memo_key) {
                return known.clone().map(Some);
            }
        }
        let run = || -> Result<Facts, String> {
            let pattern = probe.pattern.as_deref().unwrap_or(DEFAULT_VERSION);
            let regex = Regex::new(pattern).map_err(|e| format!("version pattern: {e}"))?;
            let mut command = Command::new(&exe);
            command
                .args(&probe.argv[1..])
                .env_clear()
                .envs(self.told(decl))
                // A probe that panics says why in a line, not a backtrace.
                .env("RUST_BACKTRACE", "0")
                .env("PATH", &path)
                .envs(decl.env.iter().map(|(k, v)| (k, v)))
                .env("PWD", &self.repo)
                .current_dir(&self.repo)
                .stdin(Stdio::null());
            let done = proc::run(command, proc::limit::PROBE).map_err(|e| e.to_string())?;
            if !done.ok() {
                return Err(format!("{}: {}", done.status(), done.gist(300)));
            }
            let text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&done.stdout),
                String::from_utf8_lossy(&done.stderr)
            );
            let Some(found) = regex.captures(&text) else {
                return Err(format!(
                    "its output does not match `{pattern}`: {}",
                    done.gist(200)
                ));
            };
            let mut facts = Facts::new();
            for name in regex.capture_names().flatten() {
                if let Some(hit) = found.name(name) {
                    facts.insert(name.to_owned(), hit.as_str().to_owned());
                }
            }
            Ok(facts)
        };
        let result = run();
        self.probes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(memo_key, result.clone());
        result.map(Some)
    }

    /// Checks the tool's `require` nodes; `Err` is (why, what was seen).
    fn check_requires(&self, decl: &ToolDecl, facts: &Facts) -> Result<(), (String, String)> {
        let lookup = |name: &str| -> Option<String> {
            if let Some(fact) = name.strip_prefix("fact.") {
                facts.get(fact).cloned()
            } else if let Some(var) = name.strip_prefix("var.") {
                self.opts.vars.get(var).cloned()
            } else {
                None
            }
        };
        let expand =
            |text: &str| -> Result<String, String> { Template::parse(text)?.finish(&lookup) };
        for require in &decl.requires {
            let why = |seen: String| (require.why.clone(), seen);
            let value = expand(&require.value).map_err(|e| why(format!("require: {e}")))?;
            if let Some(bound) = &require.at_least {
                let bound = expand(bound).map_err(|e| why(format!("require: {e}")))?;
                if pin::compare_versions(&value, &bound).is_lt() {
                    return Err(why(format!("{value} is older than {bound}")));
                }
            }
            if let Some(bound) = &require.at_most {
                let bound = expand(bound).map_err(|e| why(format!("require: {e}")))?;
                if pin::compare_versions(&value, &bound).is_gt() {
                    return Err(why(format!("{value} is newer than {bound}")));
                }
            }
            if let Some(wanted) = &require.equals {
                let wanted = expand(wanted).map_err(|e| why(format!("require: {e}")))?;
                if value != wanted {
                    return Err(why(format!("{value} is not {wanted}")));
                }
            }
        }
        Ok(())
    }

    /// Writes what this process resolved into the local lock and answers
    /// with the tools whose entry changed. Frozen, nothing is written
    /// (differences were reported as each tool's failure).
    ///
    /// The lock's directory is created when missing, with a `.gitignore`
    /// that ignores everything in it.
    pub fn write_lock(&self) -> Result<Vec<String>, StoreError> {
        let io = |e: std::io::Error| StoreError::new("lock-unwritable", e.to_string());
        let mut state = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        if state.dirty.is_empty() || self.opts.frozen {
            return Ok(Vec::new());
        }
        let dir = self.lock_path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(io)?;
        // Nothing beside the lock is committed either, unless its
        // owner already said what is.
        let ignore = dir.join(".gitignore");
        if !ignore.exists() {
            fs::write(ignore, "*\n").map_err(io)?;
        }
        let mut guard_name = self.lock_path.clone().into_os_string();
        guard_name.push(".flock");
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&guard_name)
            .map_err(io)?;
        sys::lock_exclusive(&guard, true).map_err(io)?;
        let mut file = match fs::read_to_string(&self.lock_path) {
            Ok(text) => (self.opts.read_lock)(&self.lock_path, &text).map_err(|e| {
                StoreError::new(
                    "lock-unreadable",
                    format!("{}: {e}", self.lock_path.display()),
                )
            })?,
            Err(_) => LockFile::default(),
        };
        let mut changed = Vec::new();
        for (tool, entry) in std::mem::take(&mut state.dirty) {
            if file.get(&tool, &entry.platform) != Some(&entry) {
                file.insert(entry);
                changed.push(tool);
            }
        }
        if !changed.is_empty() {
            let mut staged = self.lock_path.clone().into_os_string();
            staged.push(format!(".{}.tmp", std::process::id()));
            fs::write(&staged, file.render()).map_err(io)?;
            fs::rename(&staged, &self.lock_path).map_err(io)?;
        }
        state.file = file;
        Ok(changed)
    }

    /// The directory of a declared cache, created.
    ///
    /// A store cache has a lock file beside it, `DIR.lock`: a task holds
    /// it shared while it runs, `store gc` takes it exclusive to remove
    /// the cache, and its modification time is when a task last used it.
    ///
    /// `checkout`: under the store, keyed by the BLAKE3 of the canonical
    /// checkout path. `user`: under the store, shared. `run`: under
    /// `scratch`, which must then be given.
    pub fn cache_dir(
        &self,
        tool: &str,
        cache: &CacheDecl,
        scratch: Option<&Path>,
    ) -> Result<PathBuf, StoreError> {
        self.cache_dir_keyed(tool, cache, scratch, None)
    }

    /// [`Self::cache_dir`], a checkout's cache keyed further by `key`: a
    /// task that runs in a work copy of the checkout uses the checkout's
    /// caches under the key `work`, so it never disturbs what the
    /// checkout's own tasks built.
    pub fn cache_dir_keyed(
        &self,
        tool: &str,
        cache: &CacheDecl,
        scratch: Option<&Path>,
        key: Option<&str>,
    ) -> Result<PathBuf, StoreError> {
        let base = self
            .root
            .join("cache")
            .join(safe(tool))
            .join(safe(&cache.name));
        let dir = match cache.scope {
            CacheScope::User => base.join("shared"),
            // A repository's cache outside git is the checkout's own.
            CacheScope::Checkout | CacheScope::Repository => {
                let checkout = hash::blake3_text(&self.repo.to_string_lossy());
                match key {
                    Some(key) => base.join(format!("co-{}-{}", &checkout[..16], safe(key))),
                    None => base.join(format!("co-{}", &checkout[..16])),
                }
            }
            CacheScope::Run => match scratch {
                Some(scratch) => scratch
                    .join("cache")
                    .join(safe(tool))
                    .join(safe(&cache.name)),
                None => {
                    return Err(StoreError::new(
                        "cache-scope",
                        format!(
                            "cache {} of {tool} is scoped to a run, and there is no scratch directory",
                            cache.name
                        ),
                    ));
                }
            },
        };
        fs::create_dir_all(&dir)
            .map_err(|e| StoreError::new("cache-dir", format!("{}: {e}", dir.display())))?;
        if matches!(cache.scope, CacheScope::Checkout | CacheScope::Repository) {
            record_checkout(&checkout_marker_path(&dir), &self.repo)
                .map_err(|e| StoreError::new("cache-dir", format!("{}: {e}", dir.display())))?;
        }
        Ok(dir)
    }

    /// Whether the store caches `tools` and the tools they need use hold
    /// anything yet, which tells a run in a cold store from one in a
    /// warm one: `Some(false)` where one of them holds nothing (no
    /// slot, key or shared directory of it has an entry), `Some(true)`
    /// where each holds something, `None` where they declare no cache
    /// that outlives a run.
    pub fn caches_warm(&self, tools: &[&str]) -> Option<bool> {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for tool in tools {
            names.extend(self.closure_names(tool));
        }
        let mut warm = None;
        for name in &names {
            let Some(decl) = self.tools.get(name) else {
                continue;
            };
            for cache in decl
                .caches
                .iter()
                .filter(|cache| cache.scope != CacheScope::Run)
            {
                let base = self
                    .root
                    .join("cache")
                    .join(safe(name))
                    .join(safe(&cache.name));
                let holds = fs::read_dir(&base).is_ok_and(|entries| {
                    entries.flatten().any(|entry| {
                        entry.file_type().is_ok_and(|kind| kind.is_dir())
                            && fs::read_dir(entry.path())
                                .is_ok_and(|mut inside| inside.next().is_some())
                    })
                });
                if !holds {
                    return Some(false);
                }
                warm = Some(true);
            }
        }
        warm
    }

    /// What a task that uses `tools` gets: PATH directories (each tool's,
    /// then those of the tools it needs, in declaration order) and
    /// variables (declared `env` and cache locations; a tool's own win
    /// over those of the tools it needs).
    pub fn task_env(&self, tools: &[&str], scratch: Option<&Path>) -> Result<TaskEnv, Unresolved> {
        self.task_env_keyed(tools, scratch, None)
    }

    /// [`Self::task_env`] for a tool run outside a run (`relmap tools
    /// exec`): there is no run, so a cache scoped to one is left to the
    /// tool's own default instead of being refused, and a
    /// `task-env-drop` drops nothing: the command is the caller's own.
    pub fn tool_env(&self, tools: &[&str]) -> Result<TaskEnv, Unresolved> {
        self.env_of(tools, None, None, true, &self.opts.options)
    }

    /// [`Self::task_env`] with the checkout's caches keyed by `key` (see
    /// [`Self::cache_dir_keyed`]).
    pub fn task_env_keyed(
        &self,
        tools: &[&str],
        scratch: Option<&Path>,
        key: Option<&str>,
    ) -> Result<TaskEnv, Unresolved> {
        self.env_of(tools, scratch, key, false, &self.opts.options)
    }

    /// As [`Store::task_env_keyed`], with the tools resolved for
    /// `options` ([`Store::resolve_with`]).
    pub fn task_env_with(
        &self,
        tools: &[&str],
        scratch: Option<&Path>,
        key: Option<&str>,
        options: &BTreeMap<String, String>,
    ) -> Result<TaskEnv, Unresolved> {
        self.env_of(tools, scratch, key, false, options)
    }

    fn env_of(
        &self,
        tools: &[&str],
        scratch: Option<&Path>,
        key: Option<&str>,
        outside_run: bool,
        options: &BTreeMap<String, String>,
    ) -> Result<TaskEnv, Unresolved> {
        let mut order: Vec<Arc<Resolved>> = Vec::new();
        for tool in tools {
            self.closure(tool, &mut order, options)?;
        }
        let mut env = TaskEnv::default();
        // Each store entry the task runs from is held while it runs, so
        // no `store gc` or upkeep removes it under the task.
        for resolved in &order {
            if let Some(hold) = resolved.prefix.as_deref().and_then(hold_entry) {
                env.held.push(Arc::new(hold));
            }
        }
        let mut vars = BTreeMap::new();
        for resolved in order.iter().rev() {
            let decl = &self.tools[&resolved.tool];
            let task_env = if outside_run {
                &[][..]
            } else {
                &resolved.task_env[..]
            };
            for (key, value) in decl.env.iter().chain(&resolved.env).chain(task_env) {
                vars.insert(key.clone(), value.clone());
                env.cache_vars.retain(|name| name != key);
            }
            let task_drop = if outside_run {
                &[][..]
            } else {
                &decl.task_env_drop[..]
            };
            for name in decl.env_drop.iter().chain(task_drop) {
                if !env.drop.contains(name) {
                    env.drop.push(name.clone());
                }
            }
            for cache in &decl.caches {
                if outside_run && cache.scope == CacheScope::Run {
                    continue;
                }
                let failed = |e: StoreError| Unresolved {
                    tool: resolved.tool.clone(),
                    kind: Failure::Declaration,
                    cause: e.message,
                    detail: String::new(),
                    installable: false,
                    busy: false,
                    hints: Vec::new(),
                };
                let lent = if cache.scope == CacheScope::Repository {
                    self.repository_cache(resolved, cache, key)
                        .map_err(failed)?
                } else {
                    None
                };
                let dir = match lent {
                    Some(lent) => {
                        let lock = Arc::new(lent.lock);
                        self.slots
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .entry(lent.dir.clone())
                            .or_insert_with(|| Arc::clone(&lock));
                        env.held.push(lock);
                        env.caches.push(lent.dir.clone());
                        lent.dir
                    }
                    None => {
                        let dir = self
                            .cache_dir_keyed(&resolved.tool, cache, scratch, key)
                            .map_err(failed)?;
                        if cache.scope != CacheScope::Run
                            && let Some(lock) = cache_in_use(&dir)
                        {
                            env.held.push(Arc::new(lock));
                            env.caches.push(dir.clone());
                        }
                        dir
                    }
                };
                vars.insert(cache.env.clone(), dir.to_string_lossy().into_owned());
                if !env.cache_vars.contains(&cache.env) {
                    env.cache_vars.push(cache.env.clone());
                }
            }
        }
        for resolved in &order {
            for dir in resolved.path_dirs() {
                if !env.path.contains(&dir) {
                    env.path.push(dir);
                }
            }
        }
        env.vars = vars.into_iter().collect();
        Ok(env)
    }

    /// The slot of `resolved`'s repository cache `cache` lent to this
    /// checkout (with `key`, its work copy), from the pool of the
    /// repository and the tool's version and executable. `None` outside
    /// git, where the cache is the checkout's own.
    fn repository_cache(
        &self,
        resolved: &Resolved,
        cache: &CacheDecl,
        key: Option<&str>,
    ) -> Result<Option<crate::pool::Lent>, StoreError> {
        let Some(repository) = crate::pool::repository_of(&self.repo) else {
            return Ok(None);
        };
        let base = self
            .root
            .join("cache")
            .join(safe(&resolved.tool))
            .join(safe(&cache.name));
        let build = format!(
            "{}\n{}",
            resolved.version.as_deref().unwrap_or_default(),
            resolved
                .bins
                .first()
                .map(|(_, path)| path.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        let prefix = crate::pool::pool_prefix(&repository, &build);
        let borrower = crate::pool::Borrower {
            path: self.repo.clone(),
            key: key.map(str::to_owned),
        };
        let held: Vec<PathBuf> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        let lent = crate::pool::lend(&crate::pool::Request {
            base: &base,
            repository: &repository,
            prefix: &prefix,
            borrower: &borrower,
            size: crate::pool::pool_size(&self.opts.env),
            handover: cache.handover,
            wait: crate::pool::SLOT_WAIT,
            held: &held,
        })
        .map_err(|e| StoreError::new("cache-dir", format!("{}: {e}", base.display())))?;
        if let Some(note) = &lent.note {
            let name = lent.dir.file_name().unwrap_or_default().to_string_lossy();
            self.event(
                "cache-lend",
                &format!("{}/{}/{name}", safe(&resolved.tool), safe(&cache.name)),
                &format!("checkout={} {note}", self.repo.display()),
            );
        }
        Ok(Some(lent))
    }

    fn closure(
        &self,
        tool: &str,
        order: &mut Vec<Arc<Resolved>>,
        options: &BTreeMap<String, String>,
    ) -> Result<(), Unresolved> {
        if order.iter().any(|known| known.tool == tool) {
            return Ok(());
        }
        let resolved = self.resolve_with(tool, options)?;
        order.push(resolved);
        for need in &self.tools[tool].needs {
            self.closure(need, order, options)?;
        }
        Ok(())
    }

    /// Appends a line to the store's event log; failures are ignored.
    pub(crate) fn event(&self, kind: &str, tool: &str, detail: &str) {
        let dir = self.root.join("log");
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let Ok(mut log) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("events.log"))
        {
            let line = format!(
                "{} pid={} {kind} {tool} {detail}\n",
                sys::now(),
                std::process::id()
            );
            let _ = log.write_all(line.as_bytes());
        }
    }

    pub(crate) fn say(&self, message: &str) {
        if let Some(progress) = &self.opts.progress {
            progress(message);
        }
    }

    /// Opens (creating) the lock file of an entry key.
    pub(crate) fn lock_file(&self, key: &str) -> std::io::Result<File> {
        let dir = self.root.join("locks");
        fs::create_dir_all(&dir)?;
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(format!("{key}.lock")))
    }

    /// Whether another process holds the entry lock of `key` now: one
    /// installing the entry, or collecting it. Creates nothing: an entry
    /// no process ever locked is held by none.
    pub(crate) fn entry_held(&self, key: &str) -> bool {
        let path = self.root.join("locks").join(format!("{key}.lock"));
        OpenOptions::new()
            .read(true)
            .open(path)
            .is_ok_and(|lock| matches!(sys::lock_exclusive(&lock, false), Ok(false)))
    }
}

fn join_causes(causes: &[(Failure, String)]) -> String {
    causes
        .iter()
        .map(|(_, cause)| cause.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Refuses references to undeclared tools and cycles among `needs` and
/// recipe `requires`.
fn check_graph(tools: &BTreeMap<String, ToolDecl>) -> Result<(), StoreError> {
    // What resolving a tool resolves first: what it needs, and the tools
    // a recipe requires or runs a `bin` through.
    fn edges(decl: &ToolDecl) -> impl Iterator<Item = &String> {
        decl.needs
            .iter()
            .chain(decl.provides.iter().flat_map(|provide| {
                let recipe = match provide {
                    Provide::Recipe(recipe) => Some(recipe),
                    _ => None,
                };
                recipe.into_iter().flat_map(|recipe| {
                    recipe
                        .requires
                        .iter()
                        .chain(recipe.bins.iter().filter_map(|bin| bin.via.as_ref()))
                })
            }))
    }
    fn visit<'a>(
        name: &'a str,
        tools: &'a BTreeMap<String, ToolDecl>,
        done: &mut Vec<&'a str>,
        stack: &mut Vec<&'a str>,
    ) -> Result<(), StoreError> {
        if done.contains(&name) {
            return Ok(());
        }
        if stack.contains(&name) {
            return Err(StoreError::new(
                "tool-cycle",
                format!(
                    "tools depend on each other: {} -> {name}",
                    stack.join(" -> ")
                ),
            ));
        }
        stack.push(name);
        for next in edges(&tools[name]) {
            if !tools.contains_key(next) {
                return Err(StoreError::new(
                    "tool-undeclared",
                    format!("{name} refers to {next}, which is not declared"),
                ));
            }
            visit(next, tools, done, stack)?;
        }
        stack.pop();
        done.push(name);
        Ok(())
    }
    let mut done = Vec::new();
    for name in tools.keys() {
        visit(name, tools, &mut done, &mut Vec::new())?;
    }
    Ok(())
}

/// Whether a recipe of the tool names the version as published.
fn needs_raw(decl: &ToolDecl) -> bool {
    use crate::decl::Step;
    let names = |text: &str| text.contains("{version.raw}");
    decl.provides.iter().any(|provide| {
        let Provide::Recipe(recipe) = provide else {
            return false;
        };
        recipe.bins.iter().any(|bin| names(&bin.path))
            || recipe.steps.iter().any(|step| match step {
                Step::Fetch(fetch) => {
                    names(&fetch.url)
                        || fetch.urls.iter().any(|(_, url)| names(url))
                        || fetch
                            .sha256_from
                            .as_ref()
                            .is_some_and(|from| names(&from.url))
                        || fetch
                            .sha512_from
                            .as_ref()
                            .is_some_and(|from| names(&from.url))
                }
                Step::Unpack(unpack) => {
                    unpack.strip_prefix.as_deref().is_some_and(names)
                        || unpack.name.as_deref().is_some_and(names)
                }
                Step::Run(run) => run.argv.iter().any(|arg| names(arg)),
                Step::Resolve(resolve) => {
                    names(&resolve.url) || resolve.values.iter().any(|(_, path)| names(path))
                }
            })
    })
}

/// Marks a store cache as used now and in use while the answered lock
/// is held; `None` when the lock file cannot be had (the cache is then
/// used unguarded, as before there were locks).
fn cache_in_use(dir: &Path) -> Option<crate::pool::InUse> {
    let path = cache_lock_path(dir);
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .ok()?;
    sys::lock_shared(&lock).ok()?;
    Some(crate::pool::InUse::new(lock))
}

/// The lock file beside a cache directory.
/// The file beside a checkout-scoped cache that records the checkout it
/// belongs to: `co-KEY.checkout`, holding the checkout's path.
pub(crate) fn checkout_marker_path(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(".checkout");
    dir.with_file_name(name)
}

/// Where the store is: `explicit`, else `RELMAP_STORE`, else
/// `$XDG_CACHE_HOME/relmap/store`, else `$HOME/.cache/relmap/store`.
pub fn location(
    explicit: Option<&Path>,
    env: &BTreeMap<String, String>,
) -> Result<PathBuf, StoreError> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|e| StoreError::new("store-location", e.to_string()))
    };
    let set = |name: &str| env.get(name).filter(|value| !value.is_empty());
    if let Some(path) = explicit {
        absolute(path)
    } else if let Some(path) = set("RELMAP_STORE") {
        absolute(Path::new(path))
    } else if let Some(cache) = set("XDG_CACHE_HOME").filter(|dir| Path::new(dir).is_absolute()) {
        Ok(Path::new(cache).join("relmap/store"))
    } else if let Some(home) = set("HOME") {
        Ok(Path::new(home).join(".cache/relmap/store"))
    } else {
        Err(StoreError::new(
            "store-location",
            "no store location: none of RELMAP_STORE, XDG_CACHE_HOME and HOME is set",
        ))
    }
}

/// The directory under the store where `owner` keeps `name` for the
/// checkout at `repo`: the place of a cache scoped to a checkout, so
/// `store gc` removes it once the checkout is gone. With `create` the
/// directory is made and the checkout recorded beside it; without,
/// nothing is written and the directory may not exist.
pub fn checkout_cache(
    env: &BTreeMap<String, String>,
    repo: &Path,
    owner: &str,
    name: &str,
    create: bool,
) -> Result<PathBuf, StoreError> {
    let repo = fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    let checkout = hash::blake3_text(&repo.to_string_lossy());
    let dir = location(None, env)?
        .join("v1")
        .join("cache")
        .join(safe(owner))
        .join(safe(name))
        .join(format!("co-{}", &checkout[..16]));
    if create {
        let failed =
            |e: std::io::Error| StoreError::new("cache-dir", format!("{}: {e}", dir.display()));
        fs::create_dir_all(&dir).map_err(failed)?;
        record_checkout(&checkout_marker_path(&dir), &repo).map_err(failed)?;
    }
    // The process that uses it holds it until it ends, as a task holds
    // a tool's cache: no `store gc` or upkeep removes it meanwhile.
    if dir.is_dir() {
        hold_for_process(&dir);
    }
    Ok(dir)
}

/// Holds the cache `dir` in use until this process ends, once.
fn hold_for_process(dir: &Path) {
    static HELD: std::sync::Mutex<Vec<(PathBuf, crate::pool::InUse)>> =
        std::sync::Mutex::new(Vec::new());
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if held.iter().any(|(at, _)| at == dir) {
        return;
    }
    if let Some(lock) = cache_in_use(dir) {
        held.push((dir.to_path_buf(), lock));
    }
}

/// A name no other writer of this process or of another has: the
/// process and a count of its own, so that two threads resolving tools
/// at once never stage through one file.
pub(crate) fn writer() -> String {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let write = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}.{write}", std::process::id())
}

/// Writes `checkout`'s path to `marker`, then the git directory of its
/// repository where it has one, unless the marker holds them already.
pub fn record_checkout(marker: &Path, checkout: &Path) -> std::io::Result<()> {
    let mut text = format!("{}\n", checkout.display());
    if let Some(repository) = crate::pool::repository_of(checkout) {
        text.push_str(&format!("repository {}\n", repository.display()));
    }
    if fs::read_to_string(marker).is_ok_and(|held| held == text) {
        return Ok(());
    }
    // A name of this writer's own: tasks of one run record the same
    // checkout at once.
    let mut temporary = marker.as_os_str().to_owned();
    temporary.push(format!(".{}", writer()));
    fs::write(&temporary, &text)?;
    fs::rename(&temporary, marker)
}

/// The checkout a marker records, when that checkout is gone: its path
/// no longer exists, no longer holds a map (`map/`), or is a checkout of
/// another repository than the one the marker records, so it is no
/// longer the checkout the cache was made for. `None` while it is
/// there, and for a marker that cannot be read.
pub fn gone_checkout(marker: &Path) -> Option<String> {
    let text = fs::read_to_string(marker).ok()?;
    let mut lines = text.lines();
    let path = lines.next().unwrap_or_default();
    if path.is_empty() {
        return None;
    }
    if !Path::new(path).join("map").is_dir() {
        return Some(path.to_owned());
    }
    let recorded = lines.find_map(|line| line.strip_prefix("repository "))?;
    let now = crate::pool::repository_of(Path::new(path));
    (now.as_deref() != Some(Path::new(recorded))).then(|| path.to_owned())
}

pub(crate) fn cache_lock_path(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    dir.with_file_name(name)
}

/// Where a GNU system keeps its `libc.so.6`: the multiarch directories
/// of Debian and Ubuntu first, then those of Fedora, Arch and the rest.
const LIBC_DIRS: [&str; 8] = [
    "/lib/x86_64-linux-gnu",
    "/usr/lib/x86_64-linux-gnu",
    "/lib/aarch64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
    "/usr/lib64",
    "/lib64",
    "/usr/lib",
    "/lib",
];

/// The version in a GNU C library's banner, `… release version 2.39.`.
fn glibc_banner(bytes: &[u8]) -> Option<String> {
    const MARK: &[u8] = b"release version ";
    let at = bytes
        .windows(MARK.len())
        .position(|window| window == MARK)?
        + MARK.len();
    let rest = bytes.get(at..)?;
    let end = rest
        .iter()
        .position(|byte| !(byte.is_ascii_digit() || *byte == b'.'))
        .unwrap_or(rest.len());
    let version = std::str::from_utf8(&rest[..end])
        .ok()?
        .trim_end_matches('.');
    (!version.is_empty()).then(|| version.to_owned())
}

/// The `ProductVersion` of a SystemVersion.plist, `15.1`.
fn product_version(plist: &str) -> Option<String> {
    let after = plist.split("<key>ProductVersion</key>").nth(1)?;
    let value = after.split("<string>").nth(1)?.split("</string>").next()?;
    Some(value.trim().to_owned()).filter(|value| !value.is_empty())
}
