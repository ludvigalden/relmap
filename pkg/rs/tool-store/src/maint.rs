//! Store maintenance: listing entries, collecting old ones, verifying.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::recipe::Meta;
use crate::store::Store;
use crate::{FetchRecord, StoreError, sys};

/// An installed entry.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The tool's full name.
    pub tool: String,
    /// The pin the entry was built for.
    pub version: Option<String>,
    /// The version the installed tool reports.
    pub resolved: Option<String>,
    /// The platform id.
    pub platform: String,
    /// The entry key.
    pub key: String,
    /// The entry's directory.
    pub prefix: PathBuf,
    /// Size of the entry.
    pub bytes: u64,
    /// Number of files in the entry.
    pub files: u64,
    /// How long the install took.
    pub seconds: f64,
    /// When it was installed, in seconds since the Unix epoch.
    pub installed_at: u64,
    /// When it was last used (to the day) or installed.
    pub last_used: SystemTime,
    /// Whether the key covers repository input files.
    pub input_keyed: bool,
    /// The downloads it was built from.
    pub fetches: Vec<FetchRecord>,
}

/// What to collect.
#[derive(Clone, Debug, Default)]
pub struct GcOptions {
    /// Remove entries (and cached downloads) not used for this long.
    pub older_than: Option<Duration>,
    /// Per tool, keep this many of the newest input-keyed entries.
    pub keep_input_keyed: Option<usize>,
    /// Then, while the entries left weigh more than this, remove the
    /// least recently used.
    pub max_bytes: Option<u64>,
    /// Entry keys never removed: those a local lock records.
    pub keep: BTreeSet<String>,
    /// The directory work copies are kept in (`$XDG_CACHE_HOME/relmap/
    /// work`): those of a checkout that is gone are removed.
    pub work_copies: Option<PathBuf>,
    /// Report without removing.
    pub dry_run: bool,
    /// Leave the caches every checkout shares (`scope=user`) alone, out
    /// of the age, the bound and the total: their tools keep them by
    /// rules of their own (`go`'s build cache trims itself, `pnpm store
    /// prune`, a consumer's own world store). Automatic upkeep does.
    pub spare_shared: bool,
    /// Cache directories never removed for their age or the bound: the
    /// ones the process that collects has just used.
    pub keep_caches: Vec<PathBuf>,
}

/// What a collection did.
#[derive(Clone, Debug, Default)]
pub struct GcReport {
    /// The entries removed (or, dry, that would be).
    pub removed: Vec<Entry>,
    /// Entries left alone because an installer holds their lock.
    pub busy: Vec<Entry>,
    /// Cached downloads removed.
    pub downloads: usize,
    /// Leftovers of dead installers removed: staging directories and
    /// prefixes without a marker.
    pub leftovers: usize,
    /// Tool caches (`cache … scope=checkout|user`) removed, by their
    /// directory under the store's `cache/`, with their size.
    pub caches: Vec<(String, u64)>,
    /// Tool caches left alone because a task uses them.
    pub busy_caches: Vec<String>,
    /// The checkout each removed checkout-scoped cache recorded, where
    /// it was removed because that checkout is gone, by cache; for a
    /// repository's cache, the repository's git directory.
    pub gone: BTreeMap<String, String>,
    /// Why each removed cache went: `checkout-gone`, `repository-gone`,
    /// `pool` (a slot past its pool's size), `age` or `size`.
    pub reasons: BTreeMap<String, &'static str>,
    /// Work copies removed because their checkout is gone: each one's
    /// directory, the checkout, and its size.
    pub work: Vec<(String, String, u64)>,
    /// Work copies of a gone checkout left alone because a run holds
    /// them.
    pub busy_work: Vec<String>,
    /// Answer files of `relmap tools exec` removed because their
    /// checkout is gone: each one's name under the store's `exec/`, and
    /// the checkout.
    pub answers: Vec<(String, String)>,
    /// Bytes freed.
    pub bytes: u64,
    /// What the entries and the caches the collection weighs came to
    /// before it removed anything.
    pub total: u64,
    /// What the store still weighs where it stays over the bound
    /// (`max_bytes`): what it would have to give up is held by a task,
    /// by a running process or by the local lock, and stays.
    pub over_limit: Option<u64>,
}

/// One tool cache in the store.
struct Cache {
    dir: PathBuf,
    /// Its place under `cache/`: TOOL/NAME/SCOPE.
    name: String,
    bytes: u64,
    last_used: SystemTime,
    /// A checkout-scoped cache whose recorded checkout is gone: that
    /// checkout's path; a repository's cache whose repository is gone:
    /// its git directory.
    gone: Option<String>,
    /// A slot of a repository's pool: the pool's lock and the slot's
    /// prefix.
    pool: Option<(PathBuf, String)>,
}

/// How long automatic upkeep waits after one pass before another.
const MAINTAIN_EVERY: Duration = Duration::from_secs(300);

/// The variable that bounds the store's size for automatic upkeep: a
/// size (`20GB`, `500MB`), or `off`.
pub const MAX_SIZE_VAR: &str = "RELMAP_STORE_MAX_SIZE";

/// The bound automatic upkeep holds the store to when [`MAX_SIZE_VAR`]
/// is unset: 20 GB.
pub const DEFAULT_MAX_SIZE: u64 = 20_000_000_000;

/// The age automatic upkeep removes what was not used for, as `store
/// gc` does by default.
const MAINTAIN_AGE: Duration = Duration::from_secs(30 * 86_400);

/// A size as `store gc --max-size` takes it: a number and B, KB, MB or
/// GB; a bare number is bytes.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let Some(at) = text.find(|c: char| c.is_ascii_alphabetic()) else {
        return text.parse().ok();
    };
    let (number, unit) = text.split_at(at);
    let factor = match unit {
        "B" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    let value: f64 = number.trim().parse().ok()?;
    Some((value * factor).round() as u64)
}

/// A cache directory's size: its `.size` record (`bytes=N`), measured
/// again (and recorded, when no task holds it) if the cache was used
/// since, so a pass walks only the caches used since the last.
fn measured(dir: &Path, last_used: SystemTime) -> u64 {
    let side = crate::pool::beside(dir, ".size");
    if let Ok(meta) = fs::metadata(&side)
        && meta.modified().is_ok_and(|at| at > last_used)
        && let Some(bytes) = fs::read_to_string(&side)
            .ok()
            .and_then(|text| text.trim().strip_prefix("bytes=")?.parse().ok())
    {
        return bytes;
    }
    let (_, bytes) = sys::tree_size(dir);
    let free = fs::OpenOptions::new()
        .write(true)
        .open(crate::store::cache_lock_path(dir))
        .ok()
        .is_none_or(|lock| sys::lock_exclusive(&lock, false).unwrap_or(false));
    if free {
        // `bytes=`: a record of an earlier relmap, which counted each
        // link of a file, reads as none and is measured again.
        let _ = fs::write(&side, format!("bytes={bytes}\n"));
    }
    bytes
}

impl Store {
    /// Every installed entry, sorted by tool, version, platform and key.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for marker in self.markers() {
            let Some(meta) = Meta::read(&marker) else {
                continue;
            };
            let last_used = fs::metadata(&marker)
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(Entry {
                prefix: marker.with_extension(""),
                tool: meta.tool,
                version: meta.version,
                resolved: meta.resolved,
                platform: meta.platform,
                key: meta.key,
                bytes: meta.bytes,
                files: meta.files,
                seconds: meta.seconds,
                installed_at: meta.installed_at,
                last_used,
                input_keyed: meta.inputs,
                fetches: meta.fetches,
            });
        }
        out.sort_by(|a, b| {
            (&a.tool, &a.version, &a.platform, &a.key).cmp(&(
                &b.tool,
                &b.version,
                &b.platform,
                &b.key,
            ))
        });
        out
    }

    /// Every path three levels under `entries/`, with its file name.
    fn entry_files(&self) -> Vec<(PathBuf, String)> {
        let mut level = vec![self.root.join("entries")];
        for _ in 0..3 {
            level = level
                .iter()
                .filter_map(|dir| fs::read_dir(dir).ok())
                .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
                .collect();
        }
        level
            .iter()
            .filter_map(|dir| fs::read_dir(dir).ok())
            .flat_map(|entries| entries.flatten())
            .map(|entry| {
                (
                    entry.path(),
                    entry.file_name().to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// Every tool cache under `cache/TOOL/NAME/`, with its size and
    /// when a task last used it (its lock file's time, else its own);
    /// with `spare_shared`, those every checkout shares left out.
    fn caches(&self, spare_shared: bool) -> Vec<Cache> {
        let mut out = Vec::new();
        let base = self.root.join("cache");
        let dirs = |dir: &Path| -> Vec<(PathBuf, String)> {
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| {
                    (
                        entry.path(),
                        entry.file_name().to_string_lossy().into_owned(),
                    )
                })
                .collect()
        };
        for (tool_dir, tool) in dirs(&base) {
            for (name_dir, name) in dirs(&tool_dir) {
                for (dir, scope) in dirs(&name_dir) {
                    let last_used = fs::metadata(crate::store::cache_lock_path(&dir))
                        .or_else(|_| fs::metadata(&dir))
                        .and_then(|meta| meta.modified())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    let shared = scope == "shared";
                    if shared && spare_shared {
                        continue;
                    }
                    let bytes = measured(&dir, last_used);
                    let pool = crate::pool::slot_of(&dir)
                        .map(|(prefix, _)| (crate::pool::pool_path(&name_dir, &prefix), prefix));
                    let gone = if pool.is_some() {
                        crate::pool::read_owner(&dir)
                            .map(|(repository, _)| repository)
                            .filter(|repository| crate::pool::repository_gone(repository))
                            .map(|repository| repository.display().to_string())
                    } else if scope.starts_with("co-") {
                        crate::store::gone_checkout(&crate::store::checkout_marker_path(&dir))
                    } else {
                        None
                    };
                    out.push(Cache {
                        dir,
                        name: format!("{tool}/{name}/{scope}"),
                        bytes,
                        last_used,
                        gone,
                        pool,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn markers(&self) -> Vec<PathBuf> {
        self.entry_files()
            .into_iter()
            .filter(|(_, name)| name.ends_with(".ok"))
            .map(|(path, _)| path)
            .collect()
    }

    /// Re-hashes every entry: the whole copy where its mark lists every
    /// file (an entry keyed by what it holds), else its executables.
    /// Answers each entry with whether it is intact, and the number of
    /// files rehashed where the whole copy was.
    pub fn verify(&self) -> Vec<(Entry, bool, Option<u64>)> {
        self.entries()
            .into_iter()
            .map(|entry| {
                let marker = entry.prefix.with_extension("ok");
                let Some(meta) = Meta::read(&marker) else {
                    return (entry, false, None);
                };
                if meta.tree.is_empty() {
                    let intact = meta.intact(&entry.prefix);
                    return (entry, intact, None);
                }
                let files = meta.tree.len() as u64;
                let intact = meta.check(&entry.prefix, true).is_some()
                    && (meta.served || meta.intact(&entry.prefix));
                (entry, intact, Some(files))
            })
            .collect()
    }

    /// Collects entries by age and by the bound on input-keyed entries,
    /// then downloads no remaining entry was built from (by the same
    /// age), then what dead installers left. An entry whose lock is held
    /// is never touched.
    pub fn gc(&self, options: &GcOptions) -> Result<GcReport, StoreError> {
        let io = |e: std::io::Error| StoreError::new("store-gc", e.to_string());
        let mut report = GcReport::default();
        let now = SystemTime::now();
        let old = |at: SystemTime| {
            options
                .older_than
                .is_some_and(|limit| now.duration_since(at).is_ok_and(|age| age >= limit))
        };
        let entries = self.entries();
        let mut doomed: BTreeSet<String> = entries
            .iter()
            .filter(|entry| old(entry.last_used))
            .map(|entry| entry.key.clone())
            .collect();
        if let Some(keep) = options.keep_input_keyed {
            let tools: BTreeSet<&str> = entries.iter().map(|entry| entry.tool.as_str()).collect();
            for tool in tools {
                let mut keyed: Vec<&Entry> = entries
                    .iter()
                    .filter(|entry| entry.tool == tool && entry.input_keyed)
                    .collect();
                keyed.sort_by_key(|entry| std::cmp::Reverse((entry.last_used, entry.installed_at)));
                doomed.extend(keyed.iter().skip(keep).map(|entry| entry.key.clone()));
            }
        }
        // An entry the local lock records stays, whatever its age.
        doomed.retain(|key| !options.keep.contains(key));
        if let Some(limit) = options.max_bytes {
            let mut left: Vec<&Entry> = entries
                .iter()
                .filter(|entry| !doomed.contains(&entry.key))
                .collect();
            let mut total: u64 = left.iter().map(|entry| entry.bytes).sum();
            left.sort_by_key(|entry| (entry.last_used, entry.installed_at));
            for entry in left {
                if total <= limit {
                    break;
                }
                if options.keep.contains(&entry.key) {
                    continue;
                }
                total = total.saturating_sub(entry.bytes);
                doomed.insert(entry.key.clone());
            }
        }
        // Tool caches: those of a checkout or repository that is gone,
        // the slots past their pool's size and those not used for the
        // age, then, while what is left still weighs more than the
        // bound, the least recently used.
        let caches = self.caches(options.spare_shared);
        let kept = |cache: &Cache| options.keep_caches.contains(&cache.dir);
        let size = crate::pool::pool_size(&self.opts.env);
        let mut reasons: BTreeMap<&Path, &'static str> = BTreeMap::new();
        let mut pools: BTreeMap<&Path, Vec<&Cache>> = BTreeMap::new();
        for cache in &caches {
            if let Some((pool, _)) = &cache.pool {
                pools.entry(pool.as_path()).or_default().push(cache);
            }
            let reason = if cache.gone.is_some() {
                Some(if cache.pool.is_some() {
                    "repository-gone"
                } else {
                    "checkout-gone"
                })
            } else if old(cache.last_used) && !kept(cache) {
                Some("age")
            } else {
                None
            };
            if let Some(reason) = reason {
                reasons.insert(&cache.dir, reason);
            }
        }
        for slots in pools.values_mut() {
            slots.sort_by_key(|cache| std::cmp::Reverse(cache.last_used));
            for cache in slots.iter().skip(size) {
                if !kept(cache) {
                    reasons.entry(&cache.dir).or_insert("pool");
                }
            }
        }
        let mut left_bytes: u64 = entries
            .iter()
            .filter(|entry| !doomed.contains(&entry.key))
            .map(|entry| entry.bytes)
            .sum::<u64>()
            + caches.iter().map(|cache| cache.bytes).sum::<u64>();
        report.total = entries.iter().map(|entry| entry.bytes).sum::<u64>()
            + caches.iter().map(|cache| cache.bytes).sum::<u64>();
        let mut by_age: Vec<&Cache> = caches.iter().collect();
        // Size goes by what has been idle: a cache used within the grace
        // is taken only when nothing idle is left to remove.
        let recent = |cache: &Cache| {
            now.duration_since(cache.last_used)
                .is_ok_and(|idle| idle < crate::pool::SLOT_IDLE)
        };
        by_age.sort_by_key(|cache| {
            let reasoned = reasons.contains_key(cache.dir.as_path());
            (!reasoned, !reasoned && recent(cache), cache.last_used)
        });
        for cache in by_age {
            let reason = match reasons.get(cache.dir.as_path()) {
                Some(reason) => *reason,
                None if options.max_bytes.is_some_and(|limit| left_bytes > limit)
                    && !kept(cache) =>
                {
                    "size"
                }
                None => continue,
            };
            // A pool's slot is looked at under the pool's lock, so no
            // build is lent it while it goes.
            let pool = match &cache.pool {
                Some((path, _)) => {
                    let pool = fs::OpenOptions::new()
                        .create(true)
                        .truncate(false)
                        .write(true)
                        .open(path)
                        .map_err(io)?;
                    sys::lock_exclusive(&pool, true).map_err(io)?;
                    Some(pool)
                }
                None => None,
            };
            let lock_path = crate::store::cache_lock_path(&cache.dir);
            let lock = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock_path)
                .map_err(io)?;
            if !sys::lock_exclusive(&lock, false).map_err(io)? {
                report.busy_caches.push(cache.name.clone());
                continue;
            }
            if !options.dry_run {
                sys::remove_tree(&cache.dir).map_err(io)?;
                let _ = fs::remove_file(&lock_path);
                for suffix in [".checkout", ".owner", ".size"] {
                    let _ = fs::remove_file(crate::pool::beside(&cache.dir, suffix));
                }
                // A cache used within the grace goes by size only where
                // nothing idle was left: the line says how long ago.
                let used = match (reason, now.duration_since(cache.last_used)) {
                    ("size", Ok(idle)) if idle < crate::pool::SLOT_IDLE => {
                        format!(" used-ago={}s", idle.as_secs())
                    }
                    _ => String::new(),
                };
                self.event(
                    "gc-cache",
                    &cache.name,
                    &format!("bytes={} reason={reason}{used}", cache.bytes),
                );
            }
            drop(pool);
            left_bytes = left_bytes.saturating_sub(cache.bytes);
            report.bytes += cache.bytes;
            report.caches.push((cache.name.clone(), cache.bytes));
            report.reasons.insert(cache.name.clone(), reason);
            if let Some(gone) = &cache.gone {
                report.gone.insert(cache.name.clone(), gone.clone());
            }
        }
        // The pool of a repository that is gone leaves no files behind
        // once its every slot went: no build can be lent from it again.
        if !options.dry_run {
            for (pool, _) in caches.iter().filter_map(|cache| cache.pool.as_ref()) {
                let Some(base) = pool.parent() else { continue };
                let prefix = pool.file_stem().unwrap_or_default().to_string_lossy();
                let record = crate::pool::record_path(base, &prefix);
                let gone = crate::pool::read_pool(&record)
                    .is_some_and(|(repository, _)| crate::pool::repository_gone(&repository));
                let any = fs::read_dir(base)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|entry| {
                        crate::pool::slot_of(&entry.path()).is_some_and(|(of, _)| of == prefix)
                    });
                if gone && !any {
                    let _ = fs::remove_file(crate::pool::record_path(base, &prefix));
                    let _ = fs::remove_file(pool);
                }
            }
        }
        collect_answers(&self.root.join("exec"), options.dry_run, &mut report);
        if let Some(work) = &options.work_copies {
            collect_work_copies(work, options.dry_run, &mut report).map_err(io)?;
        }
        let mut kept_digests = BTreeSet::new();
        for entry in entries {
            if !doomed.contains(&entry.key) {
                kept_digests.extend(entry.fetches.iter().map(|fetch| fetch.digest.clone()));
                continue;
            }
            let lock = self.lock_file(&entry.key).map_err(io)?;
            if !sys::lock_exclusive(&lock, false).map_err(io)? {
                kept_digests.extend(entry.fetches.iter().map(|fetch| fetch.digest.clone()));
                report.busy.push(entry);
                continue;
            }
            // A served entry's hold file is held shared by each program
            // that uses a path of it: such an entry stays.
            let hold_path = entry.prefix.with_extension("hold");
            let held = match fs::OpenOptions::new().write(true).open(&hold_path) {
                Ok(hold) => {
                    if sys::lock_exclusive(&hold, false).map_err(io)? {
                        Some(hold)
                    } else {
                        kept_digests.extend(entry.fetches.iter().map(|fetch| fetch.digest.clone()));
                        report.busy.push(entry);
                        continue;
                    }
                }
                Err(_) => None,
            };
            if !options.dry_run {
                fs::remove_file(entry.prefix.with_extension("ok")).map_err(io)?;
                sys::remove_tree(&entry.prefix).map_err(io)?;
                if held.is_some() {
                    let _ = fs::remove_file(&hold_path);
                }
                self.event("gc", &entry.tool, &entry.key);
            }
            report.bytes += entry.bytes;
            report.removed.push(entry);
        }
        if options.older_than.is_some()
            && let Ok(downloads) = fs::read_dir(self.root.join("downloads"))
        {
            for file in downloads.flatten() {
                let name = file.file_name().to_string_lossy().replacen('-', ":", 1);
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if kept_digests.contains(&name) || !meta.modified().is_ok_and(old) {
                    continue;
                }
                if !options.dry_run {
                    fs::remove_file(file.path()).map_err(io)?;
                }
                report.downloads += 1;
                report.bytes += meta.len();
            }
        }
        // Leftovers: staging directories and unmarked prefixes whose
        // entry lock is free belong to installers that died.
        let mut leftovers = Vec::new();
        if let Ok(staged) = fs::read_dir(self.root.join("tmp")) {
            for dir in staged.flatten() {
                let name = dir.file_name().to_string_lossy().into_owned();
                let key = name.split('.').next().unwrap_or(&name).to_owned();
                leftovers.push((dir.path(), key));
            }
        }
        for (path, name) in self.entry_files() {
            if !name.contains('.') && !path.with_extension("ok").exists() {
                leftovers.push((path, name));
            }
        }
        for (path, key) in leftovers {
            let lock = self.lock_file(&key).map_err(io)?;
            if !sys::lock_exclusive(&lock, false).map_err(io)? {
                continue;
            }
            if !options.dry_run {
                sys::remove_tree(&path).map_err(io)?;
            }
            report.leftovers += 1;
        }
        // A cache or an entry in use is never taken to keep the bound:
        // the store then stays over it, and the event log says so.
        if let Some(limit) = options.max_bytes {
            let left = left_bytes + report.busy.iter().map(|entry| entry.bytes).sum::<u64>();
            if left > limit {
                report.over_limit = Some(left);
                if !options.dry_run {
                    self.event(
                        "over-limit",
                        "store",
                        &format!(
                            "left={left} max-size={limit} busy-caches={} busy-entries={}",
                            report.busy_caches.len(),
                            report.busy.len()
                        ),
                    );
                }
            }
        }
        Ok(report)
    }
}

impl Store {
    /// The bound automatic upkeep holds the store to: [`MAX_SIZE_VAR`]
    /// when set (`off` for none), else [`DEFAULT_MAX_SIZE`].
    pub fn max_size(&self) -> Option<u64> {
        match self.opts.env.get(MAX_SIZE_VAR).map(|value| value.trim()) {
            Some("off") => None,
            Some(value) if !value.is_empty() => parse_size(value).or(Some(DEFAULT_MAX_SIZE)),
            _ => Some(DEFAULT_MAX_SIZE),
        }
    }

    /// Automatic upkeep, after a run or before a tool that uses the
    /// store's caches: what `store gc` collects by default (the caches,
    /// work copies and answer files of checkouts and repositories that
    /// are gone, slots past their pool's size, what was not used for 30
    /// days, all but the newest three entries per tool built from a
    /// repository's files), then the least recently used until the
    /// store weighs at most [`Self::max_size`]. Never `held` (the caches
    /// the caller has just used), an entry the local lock records, or
    /// anything a task holds; never the caches every checkout shares,
    /// which their tools keep. At most once per five minutes per store,
    /// and by one process at a time: `None` when it did not run. Each
    /// removal goes to the store's event log.
    pub fn maintain(&self, held: &[PathBuf]) -> Option<GcReport> {
        let stamp = self.root.join("maintained");
        let now = SystemTime::now();
        if fs::metadata(&stamp)
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age < MAINTAIN_EVERY))
        {
            return None;
        }
        fs::create_dir_all(&self.root).ok()?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("maintain.lock"))
            .ok()?;
        if !sys::lock_exclusive(&lock, false).unwrap_or(false) {
            return None;
        }
        fs::write(&stamp, "").ok()?;
        let keep = self
            .lock
            .lock()
            .map(|state| {
                state
                    .file
                    .entries()
                    .filter_map(|entry| entry.provenance.strip_prefix("store:").map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let report = self
            .gc(&GcOptions {
                older_than: Some(MAINTAIN_AGE),
                keep_input_keyed: Some(3),
                max_bytes: self.max_size(),
                keep,
                work_copies: work_copies_dir(&self.opts.env),
                dry_run: false,
                spare_shared: true,
                keep_caches: held.to_vec(),
            })
            .ok()?;
        trim_log(&self.root.join("log").join("events.log"));
        if report.bytes > 0 || !report.busy_caches.is_empty() {
            self.event(
                "maintain",
                "store",
                &format!(
                    "freed={} total-before={} entries={} caches={} busy-caches={} work-copies={} exec={} max-size={}",
                    report.bytes,
                    report.total,
                    report.removed.len(),
                    report.caches.len(),
                    report.busy_caches.len(),
                    report.work.len(),
                    report.answers.len(),
                    self.max_size().map_or("off".to_owned(), |bytes| bytes.to_string())
                ),
            );
        }
        Some(report)
    }
}

/// The size past which upkeep trims the store's event log.
const LOG_KEPT: u64 = 1_000_000;

/// Keeps the event log at `path` to its last half of [`LOG_KEPT`] once
/// it weighs more, from a line's start.
fn trim_log(path: &Path) {
    if fs::metadata(path).is_ok_and(|meta| meta.len() <= LOG_KEPT) {
        return;
    }
    let Ok(text) = fs::read(path) else {
        return;
    };
    let from = text.len().saturating_sub((LOG_KEPT / 2) as usize);
    let start = text[from..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(text.len(), |at| from + at + 1);
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}", crate::store::writer()));
    if fs::write(&temporary, &text[start..]).is_ok() {
        let _ = fs::rename(&temporary, path);
    }
}

/// Where work copies are kept: `$XDG_CACHE_HOME/relmap/work`, else
/// `~/.cache/relmap/work`, as the runs that make them put them.
pub fn work_copies_dir(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let set = |name: &str| env.get(name).filter(|value| !value.is_empty());
    let base = set("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("relmap").join("work"))
}

/// Removes the `relmap tools exec` answer files (`co-KEY-LOOKUP.json`, each
/// naming its checkout as `root`) under `dir` whose checkout is gone. An
/// unreadable file stays: the next `tools exec` rewrites it.
fn collect_answers(dir: &Path, dry_run: bool, report: &mut GcReport) {
    let Ok(files) = fs::read_dir(dir) else {
        return;
    };
    let mut found: Vec<(String, PathBuf)> = files
        .flatten()
        .map(|file| (file.file_name().to_string_lossy().into_owned(), file.path()))
        .filter(|(name, _)| name.starts_with("co-") && name.ends_with(".json"))
        .collect();
    found.sort();
    for (name, path) in found {
        let Some(root) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|answers| answers.get("root")?.as_str().map(str::to_owned))
        else {
            continue;
        };
        if Path::new(&root).join("map").is_dir() {
            continue;
        }
        let bytes = fs::metadata(&path).map_or(0, |meta| meta.len());
        if !dry_run && fs::remove_file(&path).is_err() {
            continue;
        }
        report.bytes += bytes;
        report.answers.push((name, root));
    }
}

/// The marker a checkout's work copies directory holds: the checkout's
/// path.
pub const WORK_CHECKOUT_MARKER: &str = "checkout";

/// Removes the work copies under `work` (one directory per checkout,
/// one below it per group) whose recorded checkout is gone, skipping
/// each one a run holds the lock of.
fn collect_work_copies(work: &Path, dry_run: bool, report: &mut GcReport) -> std::io::Result<()> {
    let Ok(checkouts) = fs::read_dir(work) else {
        return Ok(());
    };
    for checkout in checkouts.flatten() {
        let dir = checkout.path();
        if !checkout.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let marker = dir.join(WORK_CHECKOUT_MARKER);
        let Some(gone) = crate::store::gone_checkout(&marker) else {
            continue;
        };
        let mut left = false;
        for group in fs::read_dir(&dir)?.flatten() {
            let path = group.path();
            if !group.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let lock = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path.join("lock"))?;
            if !sys::lock_exclusive(&lock, false)? {
                report.busy_work.push(path.display().to_string());
                left = true;
                continue;
            }
            let (_, bytes) = sys::tree_size(&path);
            if !dry_run {
                sys::remove_tree(&path)?;
            }
            report.bytes += bytes;
            report
                .work
                .push((path.display().to_string(), gone.clone(), bytes));
        }
        if !left && !dry_run {
            let _ = fs::remove_file(&marker);
            let _ = fs::remove_dir(&dir);
        }
    }
    Ok(())
}
