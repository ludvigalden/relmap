//! Store maintenance: listing entries, collecting old ones, verifying.

use std::collections::BTreeSet;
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
    /// Report without removing.
    pub dry_run: bool,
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
    /// Bytes freed.
    pub bytes: u64,
}

/// One tool cache in the store.
struct Cache {
    dir: PathBuf,
    /// Its place under `cache/`: TOOL/NAME/SCOPE.
    name: String,
    bytes: u64,
    last_used: SystemTime,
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
    /// when a task last used it (its lock file's time, else its own).
    fn caches(&self) -> Vec<Cache> {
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
                    let (_, bytes) = sys::tree_size(&dir);
                    let last_used = fs::metadata(crate::store::cache_lock_path(&dir))
                        .or_else(|_| fs::metadata(&dir))
                        .and_then(|meta| meta.modified())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    out.push(Cache {
                        dir,
                        name: format!("{tool}/{name}/{scope}"),
                        bytes,
                        last_used,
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

    /// Re-hashes the executables of every entry; answers each entry with
    /// whether it is intact.
    pub fn verify(&self) -> Vec<(Entry, bool)> {
        self.entries()
            .into_iter()
            .map(|entry| {
                let marker = entry.prefix.with_extension("ok");
                let intact = Meta::read(&marker).is_some_and(|meta| meta.intact(&entry.prefix));
                (entry, intact)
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
        // Tool caches: by age, then, while what is left still weighs
        // more than the bound, the least recently used.
        let caches = self.caches();
        let mut left_bytes: u64 = entries
            .iter()
            .filter(|entry| !doomed.contains(&entry.key))
            .map(|entry| entry.bytes)
            .sum::<u64>()
            + caches.iter().map(|cache| cache.bytes).sum::<u64>();
        let mut doomed_caches: Vec<&Cache> = Vec::new();
        let mut by_age: Vec<&Cache> = caches.iter().collect();
        by_age.sort_by_key(|cache| cache.last_used);
        for cache in by_age {
            let over = options.max_bytes.is_some_and(|limit| left_bytes > limit);
            if old(cache.last_used) || over {
                left_bytes = left_bytes.saturating_sub(cache.bytes);
                doomed_caches.push(cache);
            }
        }
        for cache in doomed_caches {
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
                self.event("gc-cache", &cache.name, "");
            }
            report.bytes += cache.bytes;
            report.caches.push((cache.name.clone(), cache.bytes));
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
            if !options.dry_run {
                fs::remove_file(entry.prefix.with_extension("ok")).map_err(io)?;
                sys::remove_tree(&entry.prefix).map_err(io)?;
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
        Ok(report)
    }
}
