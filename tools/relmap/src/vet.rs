//! `relmap vet map|changelog`. A family is always read whole, so identity
//! and reference checks span every document even when one is named; a
//! map reading is also built into the map model and classified against
//! the repository's files.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kdlith_diagnostic::{DiagnosticRecord, ExitStatus};
use kdlith_engine::{
    CheckScope, Definition, Extensions, LAYERED, Layered, ReadOptions, Reading, Source, TypedItem,
    TypedReader,
};
use map_model::{Catalog, Classification, Finding, Graph, Identities, Level, Model, Tree};

use crate::Exit;
use crate::library;
use crate::paths;

/// The sources manifest a repository may keep at its root, naming where
/// `$relmap/` and any other named source resolve.
const SOURCES_MANIFEST: &str = "sources.kdl";

/// The changelog configuration line channels are declared in.
const CHANGELOG_CONFIG: &str = "changelog/config.kdl";

/// The changelog directory holding rewrite records.
const REWRITES: &str = "rewrites";

/// The changelog schema profile that reads the configuration.
const CONFIG_PROFILE: &str = "config";

/// The release directory named by a bare version instead of
/// `<line>-<version>`.
const BARE_VERSION_RELEASE: &str = "RELMAP-PATH001";

/// A declaration family: the directory its documents live under and the
/// schema they are read against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    Map,
    Changelog,
}

impl Family {
    fn dir(self) -> &'static str {
        match self {
            Family::Map => "map",
            Family::Changelog => "changelog",
        }
    }
}

/// Vet the whole `family` of the repository at `root` (the current
/// directory when `None`); each of `named` must be a document of the
/// family and is read as part of it.
pub(crate) fn run(family: Family, root: Option<PathBuf>, named: &[PathBuf]) -> Exit {
    let set = match DocumentSet::open(family, root, named) {
        Ok(set) => set,
        Err(exit) => return exit,
    };
    let (exit, counts) = match family {
        Family::Map => match set.classified() {
            Ok(map) => (
                Exit::Clean,
                format!(
                    " files={} components={} parts={} edges={}",
                    map.classified.files().count(),
                    map.classified.components().count(),
                    map.classified.parts().count(),
                    map.graph.edges().count()
                ),
            ),
            Err(exit) => (exit, String::new()),
        },
        Family::Changelog => (set.changelog(), String::new()),
    };
    let verdict = if exit == Exit::Clean { "ok" } else { "failed" };
    println!(
        "{verdict}: vet {} documents={}{counts}",
        family.dir(),
        set.entries.len()
    );
    exit
}

/// The map model of the repository at `root` classified against its
/// files, its identifiers resolved, and its dependency graph built,
/// with every diagnostic of its reading, building, classifying,
/// identifying, connecting, and linking written to stderr; the exit to
/// end with when an error is among them.
pub(crate) fn classified(root: Option<PathBuf>) -> Result<Mapped, Exit> {
    DocumentSet::open(Family::Map, root, &[])?.classified()
}

/// The declared changes and releases of the repository at `root`, with
/// its settled changelog configuration. The whole changelog is read
/// except rewrite records: nothing here resolves a commit reference.
pub(crate) fn declared(root: Option<PathBuf>) -> Result<Declared, Exit> {
    DocumentSet::open(Family::Changelog, root, &[])?.declared()
}

/// What a repository's changelog declares, read without rewrites.
pub(crate) struct Declared {
    pub(crate) changes: BTreeMap<String, changelog_proc::types::Change>,
    pub(crate) releases: Vec<changelog_proc::types::Release>,
    pub(crate) config: changelog_proc::types::Config,
}

/// Everything relmap derives from a repository's map.
pub(crate) struct Mapped {
    pub(crate) model: Model,
    pub(crate) classified: Classification,
    pub(crate) identities: Identities,
    pub(crate) graph: Graph,
}

/// Every document of one family under a repository root.
struct DocumentSet {
    root: PathBuf,
    dir: PathBuf,
    entries: Vec<PathBuf>,
    /// Each diagnostic already written: a second reading of the same
    /// sources repeats their notes, which are shown once.
    shown: RefCell<BTreeSet<String>>,
}

impl DocumentSet {
    /// The documents of `family` under `root`, each of `named` checked
    /// to be one of them.
    fn open(family: Family, root: Option<PathBuf>, named: &[PathBuf]) -> Result<Self, Exit> {
        let root = root.unwrap_or_else(|| PathBuf::from("."));
        let root = root.canonicalize().map_err(|error| {
            eprintln!("relmap: cannot open root {}: {error}", root.display());
            Exit::Usage
        })?;
        let dir = root.join(family.dir());
        let entries = paths::documents(&dir).map_err(|error| {
            eprintln!("relmap: cannot read {}/: {error}", family.dir());
            Exit::Findings
        })?;
        if entries.is_empty() {
            eprintln!("relmap: {}/ holds no .kdl documents", family.dir());
            return Err(Exit::Findings);
        }
        if let Some(file) = named.iter().find(|file| !names_member(file, &entries)) {
            eprintln!(
                "relmap: {} is not a document under {}/",
                file.display(),
                family.dir()
            );
            return Err(Exit::Usage);
        }
        Ok(Self {
            root,
            dir,
            entries,
            shown: RefCell::new(BTreeSet::new()),
        })
    }

    /// Read the changelog family and report every finding.
    fn changelog(&self) -> Exit {
        let found = release_path_findings(&self.root, &self.dir, &self.entries);
        for line in &found {
            eprintln!("{line}");
        }
        let declared = &changelog_proc::DECLARATIONS;
        let read = read(
            changelog_proc::load_sources_with(
                &[library::schema_entry(
                    "changelog",
                    declared.name,
                    declared.version,
                )],
                &extensions(),
                CheckScope::Complete,
                schema_options(),
            ),
            changelog_proc::reader,
            read_options(&self.root),
            Entries::Paths(&self.paths()),
        );
        match self.report(read) {
            Ok(_) if found.is_empty() => Exit::Clean,
            Ok(_) => Exit::Findings,
            Err(exit) => exit,
        }
    }

    /// Read every change, release, and configuration document, leaving
    /// rewrite records unread, and report every finding.
    fn declared(&self) -> Result<Declared, Exit> {
        let rewrites = self.dir.join(REWRITES);
        let paths: Vec<&Path> = self
            .entries
            .iter()
            .filter(|entry| !entry.starts_with(&rewrites))
            .map(PathBuf::as_path)
            .collect();
        let found = release_path_findings(&self.root, &self.dir, &self.entries);
        for line in &found {
            eprintln!("{line}");
        }
        if !found.is_empty() {
            return Err(Exit::Findings);
        }
        let declared = &changelog_proc::DECLARATIONS;
        let reading = self.report(read(
            changelog_proc::load_sources_with(
                &[library::schema_entry(
                    "changelog",
                    declared.name,
                    declared.version,
                )],
                &extensions(),
                CheckScope::Complete,
                schema_options(),
            ),
            changelog_proc::reader,
            read_options(&self.root),
            Entries::Paths(&paths),
        ))?;
        let mut changes = BTreeMap::new();
        let mut releases = Vec::new();
        let mut config = None;
        for item in reading.items() {
            match item {
                TypedItem::Record { value, .. } | TypedItem::Declaration { value, .. } => {
                    match value {
                        changelog_proc::ItemKind::Change(change) => {
                            changes.insert(change.slug.as_str().to_owned(), change.clone());
                        }
                        changelog_proc::ItemKind::Release(release) => {
                            releases.push(release.clone());
                        }
                        _ => {}
                    }
                }
                TypedItem::Resolution(_) => {
                    config = item.contribution::<changelog_proc::types::Config>();
                }
                _ => {}
            }
        }
        match config {
            Some(Ok(config)) => Ok(Declared {
                changes,
                releases,
                config,
            }),
            Some(Err(mismatch)) => {
                eprintln!("relmap: {CHANGELOG_CONFIG} does not settle: {mismatch:?}");
                Err(Exit::Findings)
            }
            None => {
                eprintln!("relmap: {CHANGELOG_CONFIG} settles no configuration");
                Err(Exit::Findings)
            }
        }
    }

    /// Read the map family, build its model, classify the repository's
    /// files against it, resolve every identifier, build the dependency
    /// graph, link every unit and channel the map names, and report
    /// every finding.
    fn classified(&self) -> Result<Mapped, Exit> {
        let definition = self.report_loaded(map_schema())?;
        let map = self.report(read_with(
            &definition,
            map_proc::reader,
            read_options(&self.root),
            Entries::Paths(&self.paths()),
        ))?;
        let model = map_model::build(&map).map_err(|findings| {
            self.render_all(&findings);
            Exit::Findings
        })?;
        let library = self.report(read_with(
            &definition,
            map_proc::reader,
            read_options(&self.root).with_profile(LIBRARY_PROFILE),
            Entries::Sources(&[library::profiles_entry()]),
        ))?;
        let catalog = Catalog::new(&library, &map);
        let tree = Tree::walk(&self.root, &model).map_err(|error| {
            eprintln!("relmap: cannot walk the repository: {error}");
            Exit::Findings
        })?;
        let channels = self.channels()?;
        let classified = map_model::classify(&model, &catalog, &tree);
        let identities = map_model::identify(&model, &catalog, &tree, &classified);
        let graph = map_model::connect(&model, &catalog, &tree, &classified, &identities);
        let mut findings = classified.findings().to_vec();
        findings.extend_from_slice(identities.findings());
        findings.extend_from_slice(graph.findings());
        findings.extend(map_model::link(&model, &classified, &tree));
        findings.extend(map_model::channels(&model, &channels));
        findings.sort();
        self.render_all(&findings);
        if findings
            .iter()
            .any(|finding| finding.level() == Level::Error)
        {
            return Err(Exit::Findings);
        }
        Ok(Mapped {
            model,
            classified,
            identities,
            graph,
        })
    }

    /// The channel names the repository's changelog configuration
    /// settles on, its layers merged; the built-in core layer alone
    /// when the repository has no configuration.
    fn channels(&self) -> Result<BTreeSet<String>, Exit> {
        let path = self.root.join(CHANGELOG_CONFIG);
        let declared = &changelog_proc::DECLARATIONS;
        let loaded = changelog_proc::load_sources_with(
            &[library::schema_entry(
                "changelog",
                declared.name,
                declared.version,
            )],
            &extensions(),
            CheckScope::Complete,
            schema_options(),
        );
        let config = [library::core_changelog_entry(CHANGELOG_CONFIG)];
        let paths = [path.as_path()];
        let (entries, options) = if path.is_file() {
            (Entries::Paths(&paths), read_options(&self.root))
        } else {
            (
                Entries::Sources(&config),
                read_options(&self.root).with_profile(CONFIG_PROFILE),
            )
        };
        let reading = self.report(read(loaded, changelog_proc::reader, options, entries))?;
        let settled = reading.items().iter().rev().find_map(|item| match item {
            TypedItem::Resolution(_) => item.contribution::<changelog_proc::types::Config>(),
            _ => None,
        });
        match settled {
            Some(Ok(config)) => Ok(config.channels.into_keys().collect()),
            Some(Err(mismatch)) => {
                eprintln!("relmap: {CHANGELOG_CONFIG} does not settle: {mismatch:?}");
                Err(Exit::Findings)
            }
            None => {
                eprintln!("relmap: {CHANGELOG_CONFIG} settles no configuration");
                Err(Exit::Findings)
            }
        }
    }

    fn render_all(&self, findings: &[Finding]) {
        for finding in findings {
            eprintln!("{}", render(&self.root, finding));
        }
    }

    /// Write the diagnostics of a schema load that failed to stderr.
    fn report_loaded(
        &self,
        loaded: Result<Definition, Vec<DiagnosticRecord>>,
    ) -> Result<Definition, Exit> {
        loaded.map_err(|records| {
            for record in records {
                eprintln!("{}", relative_to(&self.root, record).render());
            }
            Exit::Findings
        })
    }

    /// Write the diagnostics of `read` to stderr; the reading when it
    /// succeeded without an error, otherwise the exit it warrants.
    fn report<T>(&self, read: Result<Read<T>, String>) -> Result<Reading<T>, Exit> {
        let read = read.map_err(|message| {
            eprintln!("relmap: {message}");
            Exit::Findings
        })?;
        for record in &read.diagnostics {
            let rendered = relative_to(&self.root, record.clone()).render();
            if self.shown.borrow_mut().insert(rendered.clone()) {
                eprintln!("{rendered}");
            }
        }
        let status = ExitStatus::from_diagnostics(
            read.diagnostics
                .iter()
                .map(|r| (r.code.as_str(), r.severity)),
            false,
        );
        match (status, read.reading) {
            (ExitStatus::Usage, _) => Err(Exit::Usage),
            (ExitStatus::Success, Some(reading)) => Ok(reading),
            _ => Err(Exit::Findings),
        }
    }

    fn paths(&self) -> Vec<&Path> {
        self.entries.iter().map(PathBuf::as_path).collect()
    }
}

/// A reading's diagnostics, and the reading itself unless loading the
/// schema, building the reader, or the reading failed.
struct Read<T> {
    diagnostics: Vec<DiagnosticRecord>,
    reading: Option<Reading<T>>,
}

/// Whether `file` names one of `entries`, compared as canonical paths.
fn names_member(file: &Path, entries: &[PathBuf]) -> bool {
    file.canonicalize()
        .is_ok_and(|file| entries.contains(&file))
}

/// `record` with every path under `root` shown relative to it, so the
/// output does not depend on where the repository is checked out.
fn relative_to(root: &Path, mut record: DiagnosticRecord) -> DiagnosticRecord {
    let strip = |path: &mut Option<String>| {
        if let Some(shown) = path.as_deref().map(|p| shown(root, p)) {
            *path = Some(shown);
        }
    };
    strip(&mut record.source_path);
    for label in &mut record.labels {
        strip(&mut label.source_path);
    }
    record
}

/// `path` relative to `root` when it lies under it, else as given.
fn shown(root: &Path, path: &str) -> String {
    match Path::new(path).strip_prefix(root) {
        Ok(relative) => paths::shown(Path::new(""), relative),
        Err(_) => path.to_owned(),
    }
}

/// A model finding in the shape kdlith renders its diagnostics in.
fn render(root: &Path, finding: &Finding) -> String {
    let at = |site: &map_model::Site| match site.position() {
        Some((line, col)) => format!("{}:{line}:{col}", shown(root, site.path())),
        None => shown(root, site.path()),
    };
    let level = match finding.level() {
        Level::Error => "error",
        _ => "warning",
    };
    let mut line = format!(
        "{level}[{}]: {}\n  --> {}",
        finding.code(),
        finding.message(),
        at(finding.site())
    );
    if let Some(earlier) = finding.earlier() {
        line.push_str(&format!("\n  note: first declared here ({})", at(earlier)));
    }
    line
}

/// The relmap path diagnostics for the changelog family: a release
/// record in a directory named by a bare version is rejected even though
/// the schema binds it.
fn release_path_findings(root: &Path, dir: &Path, entries: &[PathBuf]) -> Vec<String> {
    let releases = dir.join("releases");
    entries
        .iter()
        .filter(|entry| {
            entry
                .strip_prefix(&releases)
                .is_ok_and(paths::bare_version_release)
        })
        .map(|entry| {
            format!(
                "error[{BARE_VERSION_RELEASE}]: a release directory is named by a bare version; name it <line>-<version>\n  --> {}",
                paths::shown(root, entry)
            )
        })
        .collect()
}

/// The map schema profile that reads profile documents on their own.
const LIBRARY_PROFILE: &str = "library";

/// The map schema, loaded from the embedded library.
fn map_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
    let declared = &map_proc::DECLARATIONS;
    map_proc::load_sources_with(
        &[library::schema_entry(
            "map",
            declared.name,
            declared.version,
        )],
        &extensions(),
        CheckScope::Complete,
        schema_options(),
    )
}

/// The options a schema loads under: the embedded library alone, so the
/// schema is always the one the generated readers were built for.
fn schema_options() -> ReadOptions {
    ReadOptions::new().with_source(library::SOURCE, library::tree())
}

/// The extensions a schema loads under: the standard set and the
/// shipped contribution resolver the changelog configuration names.
fn extensions() -> Extensions {
    Extensions::standard().with_resolver(LAYERED)
}

/// Reader options rooted at `root`. A repository's own sources manifest
/// decides where `$relmap/` resolves; without one, it is the library
/// embedded in this binary.
fn read_options(root: &Path) -> ReadOptions {
    let options = ReadOptions::new().with_root(root);
    let manifest = root.join(SOURCES_MANIFEST);
    if manifest.is_file() {
        options.with_sources_manifest(manifest)
    } else {
        options.with_source(library::SOURCE, library::tree())
    }
}

/// The documents a reading starts from: files under the root, or
/// documents held in memory.
#[derive(Clone, Copy)]
enum Entries<'a> {
    Paths(&'a [&'a Path]),
    Sources(&'a [Source]),
}

/// Read `entries` through the reader `make` builds over the loaded
/// schema, linked under complete scope.
fn read<T: 'static>(
    loaded: Result<Definition, Vec<DiagnosticRecord>>,
    make: for<'d> fn(&'d Definition) -> Result<TypedReader<'d, T>, Vec<DiagnosticRecord>>,
    options: ReadOptions,
    entries: Entries<'_>,
) -> Result<Read<T>, String> {
    match loaded {
        Ok(definition) => read_with(&definition, make, options, entries),
        Err(records) => Ok(Read {
            diagnostics: records,
            reading: None,
        }),
    }
}

/// [`read`] over a schema already loaded.
fn read_with<T: 'static>(
    definition: &Definition,
    make: for<'d> fn(&'d Definition) -> Result<TypedReader<'d, T>, Vec<DiagnosticRecord>>,
    options: ReadOptions,
    entries: Entries<'_>,
) -> Result<Read<T>, String> {
    let failed = |diagnostics| Read {
        diagnostics,
        reading: None,
    };
    let reader = match make(definition) {
        Ok(reader) => reader,
        Err(records) => return Ok(failed(records)),
    };
    let reader = reader
        .with_options(options)
        .with_contribution_resolver(Arc::new(Layered))
        .link(CheckScope::Complete);
    let reading = match entries {
        Entries::Paths(paths) => reader.collect(paths),
        Entries::Sources(sources) => reader.collect_sources(sources),
    }
    .map_err(|error| error.to_string())?;
    let diagnostics = reading.diagnostics().to_vec();
    if reading.failed() {
        return Ok(failed(diagnostics));
    }
    Ok(Read {
        diagnostics,
        reading: Some(reading),
    })
}
