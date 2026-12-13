//! The index of a changelog's dated families, each document read on
//! its own by one worker of a pool of the caller's size.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Barrier;

use changelog_kdl::types::Hash;
use changelog_kdl::{DiagnosticRecord, ItemKind, ReadError, ReadOptions, Source, TypedItem};
use changelog_kdl::{FromValue, Value};
use kdlith_engine::Definition;
use lock_model::Compat;

use crate::introduced::Introduced;
use crate::locks::{self, Listed, LockUse};
use crate::walk;

/// The changelog directory holding rewrite records.
const REWRITES: &str = "rewrites";

/// The changelog configuration document, relative to the changelog.
const CONFIG: &str = "config.kdl";

/// Where a document sits in the changelog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Family {
    Changes,
    Releases,
    Rewrites,
    Config,
    /// Any other document under the changelog; the schema decides
    /// whether it may be there.
    Other,
}

impl Family {
    /// Every family, in the order an index reports them.
    pub const ALL: [Family; 5] = [
        Family::Changes,
        Family::Releases,
        Family::Rewrites,
        Family::Config,
        Family::Other,
    ];

    /// The family's name, as an index reports it.
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Changes => "changes",
            Family::Releases => "releases",
            Family::Rewrites => "rewrites",
            Family::Config => "config",
            Family::Other => "other",
        }
    }
}

/// Which families an operation reads. Rewrite records are read only by
/// operations that resolve commits; every other document is always
/// read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Families {
    /// Every document, rewrite records first.
    All,
    /// Every document except rewrite records, which are not read.
    WithoutRewrites,
    /// Every document except change records, which are not read: for
    /// an operation that needs no more of a change than its commit refs
    /// and scans those itself.
    WithoutChanges,
}

/// What a document's place names: a change or rewrite by slug, a
/// release record or a component's notes in a release by line and
/// version.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Identity {
    Slug(String),
    Release {
        line: String,
        version: String,
    },
    Notes {
        line: String,
        version: String,
        unit: String,
    },
}

/// One indexed document.
#[derive(Clone, Debug)]
pub struct Entry {
    family: Family,
    date: Option<String>,
    identity: Option<Identity>,
    path: PathBuf,
    values: Vec<ItemKind>,
    diagnostics: Vec<DiagnosticRecord>,
    failed: bool,
    worker: usize,
}

impl Entry {
    pub fn family(&self) -> Family {
        self.family
    }

    /// The `YYYY/MM/DD` date directory the document is filed under.
    pub fn date(&self) -> Option<&str> {
        self.date.as_deref()
    }

    /// What the document's place names; `None` where the path names
    /// nothing a dated family recognises.
    pub fn identity(&self) -> Option<&Identity> {
        self.identity.as_ref()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The records and declarations the document holds, read on its own.
    pub fn values(&self) -> &[ItemKind] {
        &self.values
    }

    /// The diagnostics of reading the document on its own.
    pub fn diagnostics(&self) -> &[DiagnosticRecord] {
        &self.diagnostics
    }

    /// Whether reading the document on its own failed.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The worker that read the document.
    pub fn worker(&self) -> usize {
        self.worker
    }
}

/// One phase of an indexing run: the documents it read, as positions in
/// the index, and how many workers met before reading any of them.
#[derive(Clone, Debug)]
pub struct Phase {
    name: &'static str,
    entries: Vec<usize>,
    workers: usize,
}

impl Phase {
    /// `rewrites` or `documents`.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The positions in [`Index::entries`] of the documents the phase
    /// read, in path order.
    pub fn entries(&self) -> &[usize] {
        &self.entries
    }

    /// How many workers were running at once: each waits until all have
    /// started before it reads a document.
    pub fn workers(&self) -> usize {
        self.workers
    }
}

/// The changelog's documents, in path order, and the phases that read
/// them.
#[derive(Clone, Debug)]
pub struct Index {
    dir: PathBuf,
    entries: Vec<Entry>,
    phases: Vec<Phase>,
    jobs: usize,
    locks: Vec<LockUse>,
    held: BTreeMap<PathBuf, String>,
    derived: BTreeSet<PathBuf>,
}

impl Index {
    /// The changelog directory the index was read from.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Every document, in byte order of their paths.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The phases, in the order they ran.
    pub fn phases(&self) -> &[Phase] {
        &self.phases
    }

    /// The pool size the run was given.
    pub fn jobs(&self) -> usize {
        self.jobs
    }

    /// Every document of `family`, in path order.
    pub fn family(&self, family: Family) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(move |entry| entry.family == family)
    }

    /// What each period lock the index met did, in path order of the
    /// locks.
    pub fn locks(&self) -> &[LockUse] {
        &self.locks
    }

    /// The text a lock served for the document at `path`; `None` for a
    /// document read from its file.
    pub fn held(&self, path: &Path) -> Option<&str> {
        self.held.get(path).map(String::as_str)
    }

    /// Whether the change record at `path` names no commit and was given
    /// the commits of the pull request that introduced it.
    pub fn derived(&self, path: &Path) -> bool {
        self.derived.contains(path)
    }

    /// Whether any document was served from a lock.
    pub fn served(&self) -> bool {
        !self.held.is_empty()
    }

    /// Every document's path, in path order.
    pub fn paths(&self) -> Vec<&Path> {
        self.entries
            .iter()
            .map(|entry| entry.path.as_path())
            .collect()
    }
}

/// Why indexing stopped.
#[derive(Debug)]
#[non_exhaustive]
pub enum IndexError {
    /// The changelog directory cannot be walked.
    Walk(io::Error),
    /// The reader does not conform to the schema.
    Reader(Vec<DiagnosticRecord>),
    /// A document cannot be read at all.
    Read { path: PathBuf, error: ReadError },
    /// The worker pool cannot be started.
    Pool(String),
}

/// Index the changelog at `dir` with `jobs` workers: every document of
/// `families`, each read on its own under `options`. Rewrite records
/// are read first, in a phase that ends before any other read begins.
/// Every document is read from its file; no lock is consulted.
pub fn index(
    dir: &Path,
    families: Families,
    definition: &Definition,
    options: &ReadOptions,
    jobs: usize,
) -> Result<Index, IndexError> {
    index_over(dir, families, definition, options, jobs, None)
}

/// [`index`], each dated period whose lock `identity` accepts and
/// whose sources still match it read from the lock under each
/// document's own path. Indexing never writes a lock.
pub fn index_locked(
    dir: &Path,
    families: Families,
    definition: &Definition,
    options: &ReadOptions,
    jobs: usize,
    identity: Compat,
) -> Result<Index, IndexError> {
    index_over(dir, families, definition, options, jobs, Some(identity))
}

fn index_over(
    dir: &Path,
    families: Families,
    definition: &Definition,
    options: &ReadOptions,
    jobs: usize,
    identity: Option<Compat>,
) -> Result<Index, IndexError> {
    let jobs = jobs.max(1);
    changelog_kdl::reader(definition).map_err(IndexError::Reader)?;
    let mut listed = Listed::default();
    for entry in std::fs::read_dir(dir).map_err(IndexError::Walk)? {
        let entry = entry.map_err(IndexError::Walk)?;
        let path = entry.path();
        let kind = entry.file_type().map_err(IndexError::Walk)?;
        if kind.is_dir() {
            let name = entry.file_name();
            let dated = ["changes", "releases", REWRITES]
                .into_iter()
                .find(|family| name == *family);
            match (dated, identity) {
                (Some(REWRITES), _) if families == Families::WithoutRewrites => {}
                (Some("changes"), _) if families == Families::WithoutChanges => {}
                (Some(family), Some(identity)) => {
                    locks::family(dir, &path, family, identity, &mut listed)
                        .map_err(IndexError::Walk)?;
                }
                _ => listed
                    .paths
                    .extend(walk::documents(&path).map_err(IndexError::Walk)?),
            }
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "kdl") {
            listed.paths.push(path);
        }
    }
    let Listed {
        mut paths,
        held,
        uses,
    } = listed;
    paths.sort();
    let mut entries: Vec<Entry> = paths.into_iter().map(|path| place(dir, path)).collect();
    let (first, rest): (Vec<usize>, Vec<usize>) =
        (0..entries.len()).partition(|&at| entries[at].family == Family::Rewrites);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(jobs)
        .thread_name(|worker| format!("relmap-index-{worker}"))
        .build()
        .map_err(|error| IndexError::Pool(error.to_string()))?;
    let mut phases = Vec::new();
    for (name, positions) in [("rewrites", first), ("documents", rest)] {
        if positions.is_empty() {
            continue;
        }
        let workers = read_phase(&pool, definition, options, &held, &mut entries, &positions)?;
        phases.push(Phase {
            name,
            entries: positions,
            workers,
        });
    }
    let derived = if families == Families::WithoutChanges {
        BTreeSet::new()
    } else {
        derive_commits(dir, &mut entries)
    };
    derive_seals(dir, &mut entries);
    Ok(Index {
        dir: dir.to_path_buf(),
        entries,
        phases,
        jobs,
        locks: uses,
        held,
        derived,
    })
}

/// Give each change record that names no commit the commits of the pull
/// request that introduced it ([`crate::introduced`]); the paths of
/// those records. Git is asked only where such a record exists.
fn derive_commits(dir: &Path, entries: &mut [Entry]) -> BTreeSet<PathBuf> {
    let mut derived = BTreeSet::new();
    let mut introduced = None;
    let hashless: Vec<&Path> = entries
        .iter()
        .filter(|entry| entry.family == Family::Changes && !entry.failed)
        .filter(|entry| {
            entry
                .values
                .iter()
                .any(|value| matches!(value, ItemKind::Change(change) if change.commits.is_empty()))
        })
        .map(|entry| entry.path.as_path())
        .collect();
    if !hashless.is_empty() {
        introduced
            .get_or_insert_with(|| Introduced::new(dir))
            .prepare(&hashless);
    }
    for entry in entries.iter_mut() {
        if entry.family != Family::Changes || entry.failed {
            continue;
        }
        for value in &mut entry.values {
            let ItemKind::Change(change) = value else {
                continue;
            };
            if !change.commits.is_empty() {
                continue;
            }
            let introduced = introduced.get_or_insert_with(|| Introduced::new(dir));
            change.commits = introduced
                .commits(&entry.path)
                .into_iter()
                .filter_map(|hash| Hash::from_value(&Value::String(hash)).ok())
                .collect();
            derived.insert(entry.path.clone());
        }
    }
    derived
}

/// Give each bare `sealed` of a release record the commit it stands for
/// ([`Introduced::seal`]), so every reader of a seal sees a commit. Git
/// is asked only where such a record exists.
fn derive_seals(dir: &Path, entries: &mut [Entry]) {
    let mut introduced = None;
    for entry in entries.iter_mut() {
        if entry.family != Family::Releases || entry.failed {
            continue;
        }
        for value in &mut entry.values {
            let ItemKind::Release(release) = value else {
                continue;
            };
            let Some(seal) = release.sealed.as_mut() else {
                continue;
            };
            if seal.at.is_some() {
                continue;
            }
            let introduced = introduced.get_or_insert_with(|| Introduced::new(dir));
            seal.at = introduced
                .seal(&entry.path)
                .and_then(|hash| Hash::from_value(&Value::String(hash)).ok());
        }
    }
}

/// Read the documents at `positions` on every worker of `pool`; how
/// many workers met before any read. Worker `w` of `n` reads every
/// `n`th document from the `w`th; a `held` one from its lock text.
fn read_phase(
    pool: &rayon::ThreadPool,
    definition: &Definition,
    options: &ReadOptions,
    held: &BTreeMap<PathBuf, String>,
    entries: &mut [Entry],
    positions: &[usize],
) -> Result<usize, IndexError> {
    let paths: Vec<PathBuf> = positions
        .iter()
        .map(|&at| entries[at].path.clone())
        .collect();
    let met = Barrier::new(pool.current_num_threads());
    let dealt = pool.broadcast(|context| {
        met.wait();
        let worker = context.index();
        let workers = context.num_threads();
        let reader = changelog_kdl::reader(definition)
            .map_err(IndexError::Reader)?
            .with_options(options.clone());
        let mut read = Vec::new();
        for (at, path) in paths.iter().enumerate().skip(worker).step_by(workers) {
            let mut items = Vec::new();
            let mut sink = |item| items.push(item);
            let failed = match held.get(path) {
                Some(text) => reader.read_sources_local(
                    &[Source::new(path.display().to_string(), text.as_str())],
                    &mut sink,
                ),
                None => reader.read_local(&[path.as_path()], &mut sink),
            }
            .map_err(|error| IndexError::Read {
                path: path.clone(),
                error,
            })?;
            read.push((at, worker, failed, items));
        }
        Ok::<_, IndexError>(read)
    });
    let workers = dealt.len();
    for read in dealt {
        for (at, worker, failed, items) in read? {
            let entry = &mut entries[positions[at]];
            entry.worker = worker;
            entry.failed = failed;
            for item in items {
                match item {
                    TypedItem::Record { value, .. } | TypedItem::Declaration { value, .. } => {
                        entry.values.push(value);
                    }
                    TypedItem::Diagnostic(record) => entry.diagnostics.push(*record),
                    _ => {}
                }
            }
        }
    }
    Ok(workers)
}

/// The entry for the document at `path`, placed by its path alone.
fn place(dir: &Path, path: PathBuf) -> Entry {
    let parts: Vec<String> = path
        .strip_prefix(dir)
        .unwrap_or(&path)
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let family = match parts.first().map(String::as_str) {
        Some("changes") if parts.len() > 1 => Family::Changes,
        Some("releases") if parts.len() > 1 => Family::Releases,
        Some(REWRITES) if parts.len() > 1 => Family::Rewrites,
        Some(CONFIG) if parts.len() == 1 => Family::Config,
        _ => Family::Other,
    };
    let dated = matches!(
        family,
        Family::Changes | Family::Releases | Family::Rewrites
    ) && parts.len() > 4
        && is_digits(&parts[1], 4)
        && is_digits(&parts[2], 2)
        && is_digits(&parts[3], 2);
    let date = dated.then(|| parts[1..4].join("/"));
    let identity = if dated {
        identify(family, &parts[4..])
    } else {
        None
    };
    Entry {
        family,
        date,
        identity,
        path,
        values: Vec::new(),
        diagnostics: Vec::new(),
        failed: false,
        worker: 0,
    }
}

/// What the path under a date directory names in `family`.
fn identify(family: Family, under: &[String]) -> Option<Identity> {
    let stem = |file: &str| file.strip_suffix(".kdl").map(str::to_owned);
    match (family, under) {
        (Family::Changes | Family::Rewrites, [file]) => stem(file).map(Identity::Slug),
        (Family::Releases, [file]) => {
            let (line, version) = line_version(&stem(file)?)?;
            Some(Identity::Release { line, version })
        }
        (Family::Releases, [dir, file]) if file == "release.kdl" => {
            let (line, version) = line_version(dir)?;
            Some(Identity::Release { line, version })
        }
        (Family::Releases, [dir, unit @ ..]) if !unit.is_empty() => {
            let (line, version) = line_version(dir)?;
            let mut unit = unit.join("/");
            unit.truncate(unit.strip_suffix(".kdl")?.len());
            Some(Identity::Notes {
                line,
                version,
                unit,
            })
        }
        _ => None,
    }
}

/// `<line>-<version>` split where the version begins: at the first `-`
/// followed by a digit, so a line name may hold `-` itself.
pub(crate) fn line_version(name: &str) -> Option<(String, String)> {
    let bytes = name.as_bytes();
    let at = (1..bytes.len()).find(|&at| bytes[at - 1] == b'-' && bytes[at].is_ascii_digit())?;
    Some((name[..at - 1].to_owned(), name[at..].to_owned()))
}

fn is_digits(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|byte| byte.is_ascii_digit())
}
