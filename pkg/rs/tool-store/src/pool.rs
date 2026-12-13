//! Caches of a repository (`cache … scope=repository`): a pool of
//! slots per repository and tool build, each lent to one checkout at a
//! time. The rules are in `tools_and_store.md` of the context module.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::decl::CacheHandover;
use crate::sys;

/// How long a build waits for a slot of its repository to come free
/// before it takes another one beyond the pool's size.
pub(crate) const SLOT_WAIT: Duration = Duration::from_secs(20);

/// How long a slot of a checkout that is still there goes unused before
/// a new checkout is lent it rather than a new slot: the checkouts in
/// use keep theirs, one left alone a while gives up its slot.
pub(crate) const SLOT_IDLE: Duration = Duration::from_secs(15 * 60);

/// The variable that sets how many slots each repository's pool keeps.
pub const SLOTS_VAR: &str = "RELMAP_CACHE_SLOTS";

/// The git directory every worktree of the checkout at `checkout`
/// shares: `.git` of the main worktree, the `commondir` a linked
/// worktree's `.git` file leads to, found at `checkout` or the nearest
/// directory above it that has one (a root nested in a repository
/// belongs to it). `None` outside git.
pub fn repository_of(checkout: &Path) -> Option<PathBuf> {
    let (top, meta) = checkout
        .ancestors()
        .find_map(|dir| Some((dir, fs::metadata(dir.join(".git")).ok()?)))?;
    let dot = top.join(".git");
    let git_dir = if meta.is_dir() {
        dot
    } else {
        let text = fs::read_to_string(&dot).ok()?;
        let target = text
            .lines()
            .find_map(|line| line.strip_prefix("gitdir:"))?
            .trim();
        top.join(target)
    };
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim()),
        Err(_) => git_dir,
    };
    let common = fs::canonicalize(&common).ok()?;
    common.join("HEAD").is_file().then_some(common)
}

/// Whether the repository a pool records is gone: its git directory
/// no longer holds a `HEAD`.
pub(crate) fn repository_gone(repository: &Path) -> bool {
    !repository.join("HEAD").is_file()
}

/// How many slots each repository's pool keeps: [`SLOTS_VAR`] when set
/// to a number of at least one, else half the processors, two to four.
pub fn pool_size(env: &std::collections::BTreeMap<String, String>) -> usize {
    if let Some(slots) = env
        .get(SLOTS_VAR)
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|slots| *slots >= 1)
    {
        return slots;
    }
    let cpus = std::thread::available_parallelism().map_or(2, |count| count.get());
    (cpus / 2).clamp(2, 4)
}

/// The name a pool's slots share: `rp-REPO-BUILD`, REPO and BUILD the
/// leading hex of the BLAKE3 of the repository's git directory and of
/// what identifies the tool's build.
pub(crate) fn pool_prefix(repository: &Path, build: &str) -> String {
    let repo = blake3::hash(repository.to_string_lossy().as_bytes()).to_hex();
    let build = blake3::hash(build.as_bytes()).to_hex();
    format!("rp-{}-{}", &repo[..16], &build[..8])
}

/// The pool a slot directory belongs to, from its name: its prefix and
/// its number. `None` for any other directory.
pub(crate) fn slot_of(dir: &Path) -> Option<(String, usize)> {
    let name = dir.file_name()?.to_str()?;
    let (prefix, number) = name.rsplit_once('-')?;
    let mut parts = prefix.split('-');
    let well_formed = parts.next() == Some("rp")
        && parts.next().is_some_and(|repo| repo.len() == 16)
        && parts.next().is_some_and(|build| build.len() == 8)
        && parts.next().is_none();
    let number = number.parse().ok()?;
    well_formed.then(|| (prefix.to_owned(), number))
}

/// A sibling of `dir` named after it with `suffix`.
pub(crate) fn beside(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    dir.with_file_name(name)
}

/// The file beside a slot that names its repository and checkout.
pub(crate) fn owner_path(dir: &Path) -> PathBuf {
    beside(dir, ".owner")
}

/// The pool's own lock file.
pub(crate) fn pool_path(base: &Path, prefix: &str) -> PathBuf {
    base.join(format!("{prefix}.pool"))
}

/// The file that records a pool's repository and handover.
pub(crate) fn record_path(base: &Path, prefix: &str) -> PathBuf {
    base.join(format!("{prefix}.repository"))
}

/// What a slot's `.owner` file says: the repository, and the checkout
/// that has the slot now (its path, then the key of its work copy, if
/// any).
pub(crate) fn read_owner(dir: &Path) -> Option<(PathBuf, Option<Borrower>)> {
    let text = fs::read_to_string(owner_path(dir)).ok()?;
    let mut lines = text.lines();
    let repository = PathBuf::from(lines.next()?);
    let borrower = lines
        .next()
        .filter(|path| !path.is_empty())
        .map(|path| Borrower {
            path: PathBuf::from(path),
            key: lines
                .next()
                .filter(|key| !key.is_empty())
                .map(str::to_owned),
        });
    Some((repository, borrower))
}

/// Who borrows a slot: a checkout, and the key of its work copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Borrower {
    /// The checkout's canonical path.
    pub path: PathBuf,
    /// The work copy's key (`work`, `work-HASH`), for a task in one.
    pub key: Option<String>,
}

impl Borrower {
    /// Whether the checkout is gone: its path no longer holds a map, or
    /// is a checkout of another repository than `repository`.
    fn gone(&self, repository: &Path) -> bool {
        !self.path.join("map").is_dir() || repository_of(&self.path).as_deref() != Some(repository)
    }

    fn shown(&self) -> String {
        match &self.key {
            Some(key) => format!("{}#{key}", self.path.display()),
            None => self.path.display().to_string(),
        }
    }
}

/// What a pool's record says: the repository and the handover.
pub(crate) fn read_pool(path: &Path) -> Option<(PathBuf, Option<CacheHandover>)> {
    let text = fs::read_to_string(path).ok()?;
    let mut repository = None;
    let mut handover = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("repository ") {
            repository = Some(PathBuf::from(path));
        } else if line == "handover cargo" {
            handover = Some(CacheHandover::Cargo);
        }
    }
    Some((repository?, handover))
}

/// Writes `text` to `path` unless it holds it already, through a file
/// of this writer's own.
fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|held| held == text) {
        return Ok(());
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}", crate::store::writer()));
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

/// A cache's lock held shared while a task or a run uses the cache. The
/// cache counts as used when the lock is taken and again when it is
/// let go, so one a long build ended minutes ago is not taken for one
/// idle since the build began.
pub struct InUse(File);

impl InUse {
    /// Holds `lock`, and stamps the cache as used now.
    pub(crate) fn new(lock: File) -> Self {
        let _ = lock.set_modified(SystemTime::now());
        Self(lock)
    }
}

impl std::ops::Deref for InUse {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let _ = self.0.set_modified(SystemTime::now());
    }
}

/// A slot lent to a checkout: its directory, and the lock that keeps it
/// that checkout's (and `store gc` off it) while held.
pub struct Lent {
    /// The slot's directory.
    pub dir: PathBuf,
    /// Its lock, held shared.
    pub lock: InUse,
    /// What lending it did: `None` when the checkout had it already,
    /// else a line for the log (taken over from another checkout, made,
    /// or made past the pool's size after waiting).
    pub note: Option<String>,
}

/// One slot as the pool sees it.
struct Slot {
    number: usize,
    dir: PathBuf,
    borrower: Option<Borrower>,
    last_used: SystemTime,
}

/// The slots of the pool `prefix` under `base`.
fn slots(base: &Path, prefix: &str) -> Vec<Slot> {
    let mut out: Vec<Slot> = fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let dir = entry.path();
            let (of, number) = slot_of(&dir)?;
            (of == prefix).then(|| {
                let last_used = fs::metadata(crate::store::cache_lock_path(&dir))
                    .or_else(|_| fs::metadata(&dir))
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                Slot {
                    number,
                    borrower: read_owner(&dir).and_then(|(_, borrower)| borrower),
                    dir,
                    last_used,
                }
            })
        })
        .collect();
    out.sort_by_key(|slot| slot.number);
    out
}

fn open_lock(path: &Path) -> io::Result<File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// What a pool lends from and to whom.
pub(crate) struct Request<'a> {
    /// The tool's cache directory: `cache/TOOL/NAME`.
    pub base: &'a Path,
    /// The repository's git directory.
    pub repository: &'a Path,
    /// The pool's name ([`pool_prefix`]).
    pub prefix: &'a str,
    /// Who borrows.
    pub borrower: &'a Borrower,
    /// How many slots the pool keeps.
    pub size: usize,
    /// What is done to a slot another checkout had.
    pub handover: Option<CacheHandover>,
    /// How long to wait for a free slot once the pool is full.
    pub wait: Duration,
    /// The slots this process holds already, for other borrowers: none
    /// of them comes free while it runs, so a pool they fill is not
    /// waited on.
    pub held: &'a [PathBuf],
}

/// Lends `request.borrower` a slot of its pool, held shared: the slot it
/// has already; else the most recently used free slot of a checkout that
/// is gone; else the least recently used free slot another checkout has
/// left unused for [`SLOT_IDLE`]; else a new slot while the pool has
/// room; else the least recently used free slot of another checkout.
/// A slot another checkout had is handed over. The checkouts in use
/// keep theirs, and a new worktree starts from what another built. A pool whose every slot is busy
/// is waited on for `request.wait`, unless this process holds every
/// slot of it; then a slot past its size is made, which `store gc`
/// removes again once it is free.
pub(crate) fn lend(request: &Request<'_>) -> io::Result<Lent> {
    fs::create_dir_all(request.base)?;
    let pool_file = pool_path(request.base, request.prefix);
    let mut record = format!("repository {}\n", request.repository.display());
    if request.handover == Some(CacheHandover::Cargo) {
        record.push_str("handover cargo\n");
    }
    let owner_text = format!(
        "{}\n{}\n{}\n",
        request.repository.display(),
        request.borrower.path.display(),
        request.borrower.key.as_deref().unwrap_or_default()
    );
    let started = Instant::now();
    loop {
        let pool = open_lock(&pool_file)?;
        sys::lock_exclusive(&pool, true)?;
        write_if_changed(&record_path(request.base, request.prefix), &record)?;
        let all = slots(request.base, request.prefix);
        // The checkout's own slot, busy with its other tasks or not:
        // the checkout's tasks share it, as they share a checkout cache.
        if let Some(slot) = all
            .iter()
            .filter(|slot| slot.borrower.as_ref() == Some(request.borrower))
            .max_by_key(|slot| slot.last_used)
        {
            let lock = open_lock(&crate::store::cache_lock_path(&slot.dir))?;
            let mut note = None;
            if request.handover == Some(CacheHandover::Cargo)
                && !scrub_current(&slot.dir)
                && sys::lock_exclusive(&lock, false)?
            {
                let scrubbed = scrub_cargo_output(&slot.dir);
                mark_scrubbed(&slot.dir);
                if scrubbed > 0 {
                    note = Some(format!("scrubbed={scrubbed}"));
                }
            }
            sys::lock_shared(&lock)?;
            return Ok(Lent {
                dir: slot.dir.clone(),
                lock: InUse::new(lock),
                note,
            });
        }
        let gone = |slot: &Slot| {
            slot.borrower
                .as_ref()
                .is_none_or(|borrower| borrower.gone(request.repository))
        };
        let mut orphans: Vec<&Slot> = all.iter().filter(|slot| gone(slot)).collect();
        orphans.sort_by_key(|slot| std::cmp::Reverse(slot.last_used));
        let mut others: Vec<&Slot> = all.iter().filter(|slot| !gone(slot)).collect();
        others.sort_by_key(|slot| slot.last_used);
        let now = SystemTime::now();
        let idle = |slot: &&Slot| {
            now.duration_since(slot.last_used)
                .is_ok_and(|unused| unused >= SLOT_IDLE)
        };
        let (idle, in_use): (Vec<&Slot>, Vec<&Slot>) = others.into_iter().partition(idle);
        let room = all.len() < request.size;
        let candidates =
            orphans
                .into_iter()
                .chain(idle)
                .chain(if room { Vec::new() } else { in_use });
        for slot in candidates {
            let lock = open_lock(&crate::store::cache_lock_path(&slot.dir))?;
            if !sys::lock_exclusive(&lock, false)? {
                continue;
            }
            let reset = match request.handover {
                Some(CacheHandover::Cargo) => {
                    let scrubbed = scrub_cargo_output(&slot.dir);
                    mark_scrubbed(&slot.dir);
                    reset_cargo_units(&slot.dir) + scrubbed
                }
                None => 0,
            };
            write_if_changed(&owner_path(&slot.dir), &owner_text)?;
            sys::lock_shared(&lock)?;
            let from = slot
                .borrower
                .as_ref()
                .map_or_else(|| "none".to_owned(), Borrower::shown);
            return Ok(Lent {
                dir: slot.dir.clone(),
                lock: InUse::new(lock),
                note: Some(format!("taken-over from={from} reset={reset}")),
            });
        }
        let waited = started.elapsed() >= request.wait
            || all.iter().all(|slot| request.held.contains(&slot.dir));
        if room || waited {
            let number = (0..)
                .find(|number| !all.iter().any(|slot| slot.number == *number))
                .unwrap_or(all.len());
            let dir = request.base.join(format!("{}-{number}", request.prefix));
            fs::create_dir_all(&dir)?;
            let lock = open_lock(&crate::store::cache_lock_path(&dir))?;
            sys::lock_exclusive(&lock, true)?;
            write_if_changed(&owner_path(&dir), &owner_text)?;
            sys::lock_shared(&lock)?;
            let note = if room {
                "made".to_owned()
            } else {
                format!("made past the pool's {} after waiting", request.size)
            };
            return Ok(Lent {
                dir,
                lock: InUse::new(lock),
                note: Some(note),
            });
        }
        drop(pool);
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Lends the checkout at `checkout` a slot of the pool `dir` (a slot
/// directory a `tools exec` answer recorded) belongs to: the same slot
/// while the checkout still has it, else the one the pool lends now.
/// `None` when `dir` is no slot, or the pool cannot be read.
pub fn lend_again(dir: &Path, checkout: &Path, size: usize) -> Option<Lent> {
    let (prefix, _) = slot_of(dir)?;
    let base = dir.parent()?;
    let (repository, handover) = read_pool(&record_path(base, &prefix))?;
    let borrower = Borrower {
        path: fs::canonicalize(checkout).unwrap_or_else(|_| checkout.to_path_buf()),
        key: None,
    };
    lend(&Request {
        base,
        repository: &repository,
        prefix: &prefix,
        borrower: &borrower,
        size,
        handover,
        wait: SLOT_WAIT,
        held: &[],
    })
    .ok()
}

/// Whether a source path a cargo dep-info file names is the same file
/// whichever checkout builds: one under the build directory itself, or
/// in cargo's registry or git checkouts.
fn shared_source(path: &str, roots: &[String]) -> bool {
    path.starts_with('/')
        && (roots.iter().any(|root| path.starts_with(root.as_str()))
            || path.contains("/registry/src/")
            || path.contains("/git/checkouts/"))
}

/// Whether the dep-info file at `path` names a checkout's source: a
/// relative path (a workspace member's), or an absolute one that is
/// not [`shared_source`].
fn checkout_bound(path: &Path, roots: &[String]) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Some((_, sources)) = text.lines().next().and_then(|line| line.split_once(": ")) else {
        return false;
    };
    sources
        .split_whitespace()
        .any(|source| !shared_source(source, roots))
}

fn names(dir: &Path) -> Vec<(PathBuf, String)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            (
                entry.path(),
                entry.file_name().to_string_lossy().into_owned(),
            )
        })
        .collect()
}

/// A unit or package directory's name without its trailing `-HASH`,
/// with `-` read as `_`, as crate names are.
fn crate_name(name: &str) -> String {
    name.rsplit_once('-')
        .map_or(name, |(stem, _)| stem)
        .replace('-', "_")
}

/// Undoes, in the cargo build directory `target`, what was built from a
/// checkout's own sources: the fingerprints of every unit of a package
/// whose sources lie in a checkout go, so cargo builds those units again
/// from the sources of the checkout that builds next. cargo judges
/// those units by modification times, which say nothing when another
/// worktree's files are older than the build; what came from registries
/// and git stays, so dependencies are not built again. Both layouts of
/// a profile directory are read: `PROFILE/build/PKG/HASH/{fingerprint,
/// out}` and the older `PROFILE/{.fingerprint,deps,build}`. Answers how
/// many fingerprints went.
pub(crate) fn reset_cargo_units(target: &Path) -> usize {
    let mut roots = vec![format!("{}/", target.display())];
    if let Ok(canonical) = fs::canonicalize(target) {
        roots.push(format!("{}/", canonical.display()));
    }
    let mut profiles = Vec::new();
    for (dir, _) in names(target) {
        if dir.join("build").is_dir() || dir.join(".fingerprint").is_dir() {
            profiles.push(dir.clone());
        }
        // A cross build's profiles lie under its target triple.
        for (inner, _) in names(&dir) {
            if inner.join("build").is_dir() || inner.join(".fingerprint").is_dir() {
                profiles.push(inner);
            }
        }
    }
    let mut removed = 0;
    for profile in profiles {
        let fingerprints = profile.join(".fingerprint");
        if fingerprints.is_dir() {
            let mut bound = std::collections::BTreeSet::new();
            for (path, name) in names(&profile.join("deps")) {
                if let Some(stem) = name.strip_suffix(".d")
                    && checkout_bound(&path, &roots)
                {
                    bound.insert(crate_name(stem));
                }
            }
            for (unit, name) in names(&profile.join("build")) {
                if names(&unit)
                    .iter()
                    .any(|(path, file)| file.ends_with(".d") && checkout_bound(path, &roots))
                {
                    bound.insert(crate_name(&name));
                }
            }
            for (unit, name) in names(&fingerprints) {
                if bound.contains(&crate_name(&name)) && sys::remove_tree(&unit).is_ok() {
                    removed += 1;
                }
            }
            continue;
        }
        for (package, _) in names(&profile.join("build")) {
            let units = names(&package);
            let bound = units.iter().any(|(unit, _)| {
                names(&unit.join("out"))
                    .iter()
                    .any(|(path, file)| file.ends_with(".d") && checkout_bound(path, &roots))
            });
            if !bound {
                continue;
            }
            for (unit, _) in units {
                let fingerprint = unit.join("fingerprint");
                if fingerprint.is_dir() && sys::remove_tree(&fingerprint).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    removed
}

/// The file beside a slot that records the relmap version that last
/// scrubbed its cargo output.
fn scrubbed_path(dir: &Path) -> PathBuf {
    beside(dir, ".scrubbed")
}

/// Whether this relmap has scrubbed the slot at `dir` already.
fn scrub_current(dir: &Path) -> bool {
    fs::read_to_string(scrubbed_path(dir))
        .is_ok_and(|text| text.trim() == env!("CARGO_PKG_VERSION"))
}

fn mark_scrubbed(dir: &Path) {
    let _ = fs::write(
        scrubbed_path(dir),
        format!("{}\n", env!("CARGO_PKG_VERSION")),
    );
}

/// Whether a cached output line is a map diagnostic of relmap's, as a
/// shim wrote to rustc's stderr: `relmap: …` or `error[KDLITH-…]`.
fn is_map_diagnostic(line: &str) -> bool {
    line.starts_with("relmap:")
        || ["error", "warning"].iter().any(|level| {
            line.contains(&format!("{level}[KDLITH-")) || line.contains(&format!("{level}[RELMAP-"))
        })
}

/// Removes, from the cargo build directory `target`, the cached
/// compiler outputs (`fingerprint/output-*`, `.fingerprint/*/output-*`)
/// that hold a map diagnostic of relmap's. Cargo replays such a file
/// for every unit it takes as fresh, so a diagnostic cached while the
/// map could not be read kept failing tasks after the map was fixed.
/// Cargo takes a unit without its output file as having printed
/// nothing. Answers how many files went. Compiled artifacts, dep-info
/// and the units' other files stay.
pub(crate) fn scrub_cargo_output(target: &Path) -> usize {
    let mut removed = 0;
    let mut stack = vec![target.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for (path, name) in names(&dir) {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                // What cannot hold a unit's cached output, and is large.
                if !matches!(
                    name.as_str(),
                    "deps" | "incremental" | "out" | "doc" | "examples"
                ) {
                    stack.push(path);
                }
            } else if name.starts_with("output-")
                && meta.len() <= 16 * 1024 * 1024
                && fs::read(&path).is_ok_and(|bytes| {
                    String::from_utf8_lossy(&bytes)
                        .lines()
                        .any(is_map_diagnostic)
                })
                && fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
    }
    removed
}
