//! `relmap vet map|changelog`. A family is always read whole, so
//! identity and reference checks span every document even when one is
//! named; the changelog is indexed in parallel, then read whole and
//! linked to the map.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use changelog_model::{
    ChangeFacts, ConfigProblem, Families, Index, IndexError, MapNames, Problem, ReadingError,
    Releases, Rewrites, Settled,
};
use kdlith_diagnostic::{DiagnosticRecord, ExitStatus};
use kdlith_engine::{
    CheckScope, Definition, Extensions, LAYERED, Layered, ReadOptions, Reading, Source, TypedReader,
};
use map_model::{Catalog, Classification, Finding, Graph, Identities, Level, Model, Tree};
use run_model::Declarations;

use crate::library;
use crate::paths;
use crate::{Exit, Indexing};

/// The sources manifest a repository may keep at its root, naming where
/// `$relmap/` and any other named source resolve.
const SOURCES_MANIFEST: &str = "sources.kdl";

/// The directory of uncommitted local map documents, beside `map/`:
/// they are read after the committed ones, for every verb.
const MAP_LOCAL: &str = "map.local";

/// The local record of resolved tools: kept under `map.local/`, and no
/// map document.
const TOOLS_LOCK: &str = "tools.lock.kdl";

/// The changelog configuration line channels are declared in.
const CHANGELOG_CONFIG: &str = "changelog/config.kdl";

/// The changelog schema profile that reads the configuration.
const CONFIG_PROFILE: &str = "config";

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
pub(crate) fn run(
    family: Family,
    root: Option<PathBuf>,
    named: &[PathBuf],
    indexing: &Indexing,
) -> Exit {
    let set = match DocumentSet::open(family, root, named) {
        Ok(set) => set,
        Err(exit) => return exit,
    };
    let (exit, counts) = match family {
        Family::Map => match set.classified(Strictness::Vet) {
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
        Family::Changelog => (set.changelog(indexing), String::new()),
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
    DocumentSet::open(Family::Map, root, &[])?.classified(Strictness::Use)
}

/// How much of what the map leaves unsaid a reading reports.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Strictness {
    /// `vet map`: a file no class claims is reported at the severity
    /// the map's policy gives it.
    Vet,
    /// Every other verb: such a file is not its concern.
    Use,
}

/// The declared changes and releases of the repository at `root`, with
/// its settled changelog configuration. The whole changelog is read
/// except rewrite records: nothing here resolves a commit reference.
pub(crate) fn declared(root: Option<PathBuf>, indexing: &Indexing) -> Result<Declared, Exit> {
    DocumentSet::open(Family::Changelog, root, &[])?.declared(indexing)
}

/// The changelog index of the repository at `root`, the `families`
/// asked for read, rewrite records first, with the root it was read
/// under.
pub(crate) fn indexed(
    root: Option<PathBuf>,
    families: Families,
    indexing: &Indexing,
) -> Result<(PathBuf, Index), Exit> {
    let set = DocumentSet::open(Family::Changelog, root, &[])?;
    let definition = set.report_loaded(changelog_schema())?;
    let index = set.index(&definition, families, indexing)?;
    Ok((set.root, index))
}

/// The release index of `root`, records newest first, with its
/// problems rendered. Rewrites are read before the set; any error
/// finding fails the run.
fn release_set(
    root: Option<PathBuf>,
    families: Families,
    indexing: &Indexing,
) -> Result<(PathBuf, Index, Releases), Exit> {
    let set = DocumentSet::open(Family::Changelog, root, &[])?;
    let definition = set.report_loaded(changelog_schema())?;
    let index = set.index(&definition, families, indexing)?;
    let (releases, found) = release_problems(&set.root, &index);
    set.whole(&definition, &index)?;
    if found
        .iter()
        .any(|problem| problem.code().level() == Level::Error)
    {
        return Err(Exit::Findings);
    }
    Ok((set.root, index, releases))
}

/// The release index of the repository at `root`, each line's records
/// newest first. The changelog is vetted as `vet changelog` vets it,
/// rewrite records left unread, and every finding is written to
/// stderr; the exit to end with when there is one. The names the
/// changelog uses and its text limits are left to `vet changelog`.
pub(crate) fn releases(
    root: Option<PathBuf>,
    indexing: &Indexing,
) -> Result<(PathBuf, Releases), Exit> {
    release_set(root, Families::WithoutRewrites, indexing)
        .map(|(root, _, releases)| (root, releases))
}

/// The changelog index of the repository at `root` with every family
/// read, rewrite records first, and its rewrite index. The changelog is
/// vetted as `vet changelog` vets it, apart from the names it uses and
/// its text limits, and every finding is written to stderr; the exit to
/// end with when there is one.
pub(crate) fn rewritten(
    root: Option<PathBuf>,
    indexing: &Indexing,
) -> Result<(PathBuf, Index, Rewrites), Exit> {
    let (root, index, _) = release_set(root, Families::All, indexing)?;
    let (rewrites, problems) = rewrite_problems(&root, &index);
    if problems
        .iter()
        .any(|problem| problem.code().level() == Level::Error)
    {
        return Err(Exit::Findings);
    }
    Ok((root, index, rewrites))
}

/// The changelog index of the repository at `root` with every family
/// read but the change records, rewrite records first, and its rewrite
/// index; the change records are left to the caller. Each document is
/// read on its own, so the references between documents are not
/// checked; every finding of a document, of the release records, and of
/// the rewrite records is written to stderr, and the exit to end with
/// when one is an error.
pub(crate) fn without_changes(
    root: Option<PathBuf>,
    changes: &ChangeFacts,
    indexing: &Indexing,
) -> Result<(PathBuf, Index, Releases, Rewrites), Exit> {
    let set = DocumentSet::open(Family::Changelog, root, &[])?;
    let definition = set.report_loaded(changelog_schema())?;
    let index = set.index(&definition, Families::WithoutChanges, indexing)?;
    let mut failed = false;
    for entry in index.entries() {
        for record in entry.diagnostics() {
            let rendered = relative_to(&set.root, record.clone()).render();
            if set.shown.borrow_mut().insert(rendered.clone()) {
                eprintln!("{rendered}");
            }
        }
        failed |= entry.failed();
    }
    let (releases, mut found) = changelog_model::releases_with(&index, changes);
    let (rewrites, problems) = changelog_model::rewrites_with(&index, changes);
    found.extend(problems);
    found.sort();
    render_problems(&set.root, &found);
    if failed
        || found
            .iter()
            .any(|problem| problem.code().level() == Level::Error)
    {
        return Err(Exit::Findings);
    }
    Ok((set.root, index, releases, rewrites))
}

/// The changelog configuration of the repository at `root`, its layers
/// merged over the built-in core layer; only the configuration is read.
pub(crate) fn settled(root: Option<PathBuf>) -> Result<Settled, Exit> {
    let root = paths::open_root(root.as_deref())?;
    let set = DocumentSet {
        dir: root.join(Family::Changelog.dir()),
        root,
        entries: Vec::new(),
        draft: None,
        local: Vec::new(),
        shown: RefCell::new(BTreeSet::new()),
        quiet: false,
    };
    set.settled()
}

pub(crate) use changelog_model::Declared;

/// The run declarations of the map at `root`, read without walking the
/// tree; `None` when they cannot be read.
pub(crate) fn declarations(root: &Path) -> Option<Declarations> {
    let mut set = DocumentSet::open(Family::Map, Some(root.to_path_buf()), &[]).ok()?;
    set.quiet = true;
    let (map, _, _) = set.read_map().ok()?;
    Some(Declarations::read(&map))
}

/// Everything relmap derives from a repository's map.
pub(crate) struct Mapped {
    pub(crate) model: Model,
    /// The library's and the map's classes and kinds.
    pub(crate) catalog: Catalog,
    pub(crate) classified: Classification,
    pub(crate) identities: Identities,
    pub(crate) graph: Graph,
    /// The files, units and workspaces of the map's areas, as run
    /// planning reads them.
    pub(crate) index: map_model::Index,
    /// The run declarations of the map and of the libraries it
    /// imports.
    pub(crate) declared: Declarations,
    /// Each local document read after the committed map, by its path
    /// from the root, in byte order; empty when there is none.
    pub(crate) local: Vec<String>,
    /// The test layer: suites, providers and what needs no test. A view
    /// beside the graph, which nothing above reads.
    pub(crate) tests: test_model::Tests,
    /// The test layer's findings: reported by `vet map`, and what a run
    /// verb refuses to start over.
    pub(crate) test_findings: Vec<Finding>,
}

/// The whole repository walked as one area and classified against the
/// map, beside the walk of the areas the map declares: what `map
/// suggest` drafts areas from and checks them against.
pub(crate) struct Surveyed {
    pub(crate) model: Model,
    pub(crate) catalog: Catalog,
    pub(crate) whole: Tree,
    pub(crate) areas: Tree,
    pub(crate) classified: Classification,
    /// The run declarations of the map and of the libraries it imports.
    pub(crate) declared: Declarations,
}

/// The survey of the repository at `root`; see [`Surveyed`].
pub(crate) fn surveyed(root: Option<PathBuf>) -> Result<Surveyed, Exit> {
    DocumentSet::open(Family::Map, root, &[])?.surveyed()
}

/// Whether the repository at `root` has a map to read: a `map/`
/// directory holding a document.
pub(crate) fn has_map(root: Option<&Path>) -> bool {
    let root = root.unwrap_or_else(|| Path::new("."));
    // A document that holds nothing (`map suggest > map/repo.kdl` makes
    // the file before the draft is written into it) is no map yet.
    changelog_model::documents(&root.join(Family::Map.dir())).is_ok_and(|documents| {
        documents.iter().any(|document| {
            std::fs::read(document).map_or(true, |bytes| {
                bytes.iter().any(|byte| !byte.is_ascii_whitespace())
            })
        })
    })
}

/// The survey of the repository at `root` under a map that imports
/// every built-in profile and reads everything, for a repository with
/// no map yet.
pub(crate) fn surveyed_draft(root: Option<PathBuf>) -> Result<Surveyed, Exit> {
    let root = paths::open_root(root.as_deref())?;
    let set = DocumentSet {
        dir: root.join(Family::Map.dir()),
        draft: Some(library::draft_map_entry("map/draft.kdl")),
        root,
        entries: Vec::new(),
        local: Vec::new(),
        shown: RefCell::new(BTreeSet::new()),
        quiet: false,
    };
    set.surveyed()
}

/// The run declarations of `document`, a map held in memory read over
/// the repository at `root`, and of the libraries it imports.
pub(crate) fn declared_draft(
    root: Option<PathBuf>,
    document: Source,
) -> Result<Declarations, Exit> {
    let (map, _, _) = DocumentSet::draft(root, document)?.read_map()?;
    Ok(Declarations::read(&map))
}

/// Write `document` to stdout as the one JSON document of a verb, with
/// the `map_local` member saying which local documents the map was
/// read with (`mapped` is `None` for a verb that read no map).
pub(crate) fn print_json(document: serde_json::Value, mapped: Option<&Mapped>) -> Result<(), Exit> {
    let mut document = document;
    if let serde_json::Value::Object(members) = &mut document {
        members.insert("map_local".to_owned(), map_local(mapped));
    }
    print_document(&document)
}

/// Write `document` to stdout in the canonical encoding. A document the
/// encoding cannot carry prints nothing and fails the verb.
pub(crate) fn print_document(document: &serde_json::Value) -> Result<(), Exit> {
    match diagnostics::json::pretty(document) {
        Ok(text) => {
            print!("{text}");
            Ok(())
        }
        Err(error) => {
            eprintln!("relmap: cannot encode the JSON document: {error}");
            Err(Exit::Findings)
        }
    }
}

/// `record`'s version file contents; a record the encoding cannot
/// carry is named and fails the verb.
pub(crate) fn rendered(record: &release_model::Record) -> Result<String, Exit> {
    record.render().map_err(|error| {
        eprintln!(
            "relmap: cannot encode version file {}: {error}",
            record.file()
        );
        Exit::Findings
    })
}

/// The `map_local` member of a JSON document: `null` when the verb read
/// no map or no local document applied, else the local documents'
/// paths.
fn map_local(mapped: Option<&Mapped>) -> serde_json::Value {
    match mapped {
        Some(mapped) if !mapped.local.is_empty() => serde_json::json!(mapped.local),
        _ => serde_json::Value::Null,
    }
}

impl Mapped {
    /// Write the test layer's findings to stderr; whether an error is
    /// among them. A run verb does not start over a suite or a provider
    /// it cannot read as declared.
    pub(crate) fn refuses_tests(&self, root: &Path) -> bool {
        for finding in &self.test_findings {
            eprintln!("{}", render(root, finding));
        }
        self.test_findings
            .iter()
            .any(|finding| finding.level() == Level::Error)
    }
}

/// The map's names as the changelog's link checks ask for them.
impl MapNames for Mapped {
    fn line_channels(&self, line: &str) -> Option<Vec<&str>> {
        self.model
            .lines()
            .find(|declared| declared.name.as_str() == line)
            .map(|declared| declared.channels.iter().map(|c| c.as_str()).collect())
    }

    fn line_holds(&self, line: &str, unit: &str) -> bool {
        self.graph.line(unit) == Some(line)
    }

    fn holds_unit(&self, path: &str) -> bool {
        self.classified.components().any(|(at, _)| at == path)
            || self.classified.parts().any(|(at, _)| at == path)
    }

    fn claims(&self, touch: &str) -> bool {
        self.holds_unit(touch)
            || map_model::claims(&self.model, &self.classified, &self.graph, touch)
    }

    fn required_compat(&self, line: &str) -> Option<&str> {
        self.model
            .lines()
            .find(|declared| declared.name.as_str() == line)
            .and_then(|declared| declared.compat.as_ref())
            .filter(|compat| compat.required)
            .map(|compat| compat.with.written())
    }
}

/// Every document of one family under a repository root.
struct DocumentSet {
    root: PathBuf,
    dir: PathBuf,
    entries: Vec<PathBuf>,
    /// A map held in memory, read in place of the entries.
    draft: Option<Source>,
    /// The entries read from `map.local/`, by path from the root.
    local: Vec<String>,
    /// Each diagnostic already written: a second reading of the same
    /// sources repeats their notes, which are shown once.
    shown: RefCell<BTreeSet<String>>,
    /// Write no diagnostic: the caller only wants a declaration of a map
    /// another step has vetted and reported.
    quiet: bool,
}

impl DocumentSet {
    /// The documents of `family` under `root`, each of `named` checked
    /// to be one of them.
    fn open(family: Family, root: Option<PathBuf>, named: &[PathBuf]) -> Result<Self, Exit> {
        let root = paths::open_root(root.as_deref())?;
        let dir = root.join(family.dir());
        let mut entries = changelog_model::documents(&dir).map_err(|error| {
            eprintln!("relmap: cannot read {}/: {error}", family.dir());
            Exit::Findings
        })?;
        let mut local = Vec::new();
        let local_dir = root.join(MAP_LOCAL);
        if family == Family::Map && local_dir.is_dir() {
            let documents = changelog_model::documents(&local_dir).map_err(|error| {
                eprintln!("relmap: cannot read {MAP_LOCAL}/: {error}");
                Exit::Findings
            })?;
            for document in documents {
                if document.strip_prefix(&local_dir).ok() == Some(Path::new(TOOLS_LOCK)) {
                    continue;
                }
                local.push(paths::shown(&root, &document));
                entries.push(document);
            }
        }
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
            draft: None,
            local,
            shown: RefCell::new(BTreeSet::new()),
            quiet: false,
        })
    }

    /// The map family as `document` alone, a map held in memory, over
    /// the repository at `root`; no document under `map/` or
    /// `map.local/` is read.
    fn draft(root: Option<PathBuf>, document: Source) -> Result<Self, Exit> {
        let root = paths::open_root(root.as_deref())?;
        Ok(Self {
            dir: root.join(Family::Map.dir()),
            root,
            entries: Vec::new(),
            draft: Some(document),
            local: Vec::new(),
            shown: RefCell::new(BTreeSet::new()),
            quiet: false,
        })
    }

    /// Index the changelog family, read it whole over the indexed
    /// documents, resolve the names it uses against the map and the
    /// configuration, check its texts against the configured limits,
    /// and report every finding.
    fn changelog(&self, indexing: &Indexing) -> Exit {
        let definition = match self.report_loaded(changelog_schema()) {
            Ok(definition) => definition,
            Err(exit) => return exit,
        };
        let index = match self.index(&definition, Families::All, indexing) {
            Ok(index) => index,
            Err(exit) => return exit,
        };
        let mut found = release_problems(&self.root, &index).1;
        found.extend(rewrite_problems(&self.root, &index).1);
        if let Err(exit) = self.whole(&definition, &index) {
            return exit;
        }
        let settled = match self.settled() {
            Ok(settled) => settled,
            Err(exit) => return exit,
        };
        let mapped = match self.mapped() {
            Ok(mapped) => mapped,
            Err(exit) => return exit,
        };
        let names = mapped.as_ref().map(|mapped| mapped as &dyn MapNames);
        let mut crossing = changelog_model::links(&index, &settled, names);
        crossing.extend(changelog_model::limits(&index, &settled));
        let lines: Option<Vec<String>> = mapped.as_ref().map(|mapped| {
            mapped
                .model
                .lines()
                .map(|line| line.name.as_str().to_owned())
                .collect()
        });
        crossing.extend(
            changelog_model::Exemptions::new(
                &settled,
                &self.root.join(CHANGELOG_CONFIG),
                lines.as_deref(),
            )
            .1,
        );
        crossing.sort();
        render_problems(&self.root, &crossing);
        let failed = |problems: &[Problem]| {
            problems
                .iter()
                .any(|problem| problem.code().level() == Level::Error)
        };
        if failed(&found) || failed(&crossing) {
            Exit::Findings
        } else {
            Exit::Clean
        }
    }

    /// The repository's map, classified, when it has a `map/` directory;
    /// its findings are reported as `vet map` reports them.
    fn mapped(&self) -> Result<Option<Mapped>, Exit> {
        if !self.root.join(Family::Map.dir()).is_dir() {
            return Ok(None);
        }
        let map = DocumentSet::open(Family::Map, Some(self.root.clone()), &[])?;
        map.shown.replace(self.shown.borrow().clone());
        map.classified(Strictness::Use).map(Some)
    }

    /// Index every change, release, and configuration document, leaving
    /// rewrite records unread, read them whole, and report every
    /// finding.
    fn declared(&self, indexing: &Indexing) -> Result<Declared, Exit> {
        let definition = self.report_loaded(changelog_schema())?;
        let index = self.index(&definition, Families::WithoutRewrites, indexing)?;
        let (records, found) = release_problems(&self.root, &index);
        if found
            .iter()
            .any(|problem| problem.code().level() == Level::Error)
        {
            return Err(Exit::Findings);
        }
        let reading = self.whole(&definition, &index)?;
        // A changelog without its own configuration reads under the
        // core layer alone, which no document of the set contributes.
        let config = if self.root.join(CHANGELOG_CONFIG).is_file() {
            None
        } else {
            Some(self.settled()?)
        };
        let mut declared = changelog_model::declared(&reading, config).map_err(|problem| {
            config_problem(&problem);
            Exit::Findings
        })?;
        declared.records = records;
        Ok(declared)
    }

    /// Index the changelog's `families` with the run's worker count,
    /// writing the trace when it is asked for.
    fn index(
        &self,
        definition: &Definition,
        families: Families,
        indexing: &Indexing,
    ) -> Result<Index, Exit> {
        let index = changelog_model::index_locked(
            &self.dir,
            families,
            definition,
            &read_options(&self.root),
            indexing.jobs,
            lock_model::compat(env!("CARGO_PKG_VERSION")),
        )
        .map_err(|error| {
            match error {
                IndexError::Walk(error) => eprintln!("relmap: cannot read changelog/: {error}"),
                IndexError::Reader(records) => {
                    for record in records {
                        eprintln!("{}", relative_to(&self.root, record).render());
                    }
                }
                IndexError::Read { path, error } => {
                    eprintln!(
                        "relmap: cannot read {}: {error}",
                        paths::shown(&self.root, &path)
                    );
                }
                IndexError::Pool(error) => {
                    eprintln!("relmap: cannot start the index workers: {error}");
                }
                _ => eprintln!("relmap: cannot index changelog/"),
            }
            Exit::Findings
        })?;
        if indexing.trace {
            trace(&self.root, &index);
        }
        Ok(index)
    }

    /// Read the indexed documents as one linked changelog set, each a
    /// lock served from its text, and report every finding.
    fn whole(
        &self,
        definition: &Definition,
        index: &Index,
    ) -> Result<Reading<changelog_kdl::ItemKind>, Exit> {
        let read = match changelog_model::read_index(definition, read_options(&self.root), index) {
            Ok(reading) => Ok(Read {
                diagnostics: reading.diagnostics().to_vec(),
                reading: (!reading.failed()).then_some(reading),
            }),
            Err(ReadingError::Reader(records)) => Ok(Read {
                diagnostics: records,
                reading: None,
            }),
            Err(ReadingError::Read(error)) => Err(error.to_string()),
            Err(_) => Err("the changelog cannot be read".to_owned()),
        };
        self.report(read)
    }

    /// Read the map family and build its model and the catalog its
    /// classification draws on, reporting every finding.
    fn read_map(&self) -> Result<(Reading<map_kdl::Item>, Model, Catalog), Exit> {
        if !self.local.is_empty() && !self.quiet {
            eprintln!(
                "relmap: note: {MAP_LOCAL}/ applies: {}",
                self.local.join(" ")
            );
        }
        let definition = self.report_loaded(map_schema())?;
        let paths = self.paths();
        let entries = match &self.draft {
            Some(draft) => Entries::Sources(std::slice::from_ref(draft)),
            None => Entries::Paths(&paths),
        };
        let map = self.report(read_with(
            &definition,
            map_kdl::reader,
            read_options(&self.root),
            entries,
        ))?;
        let model = map_model::build(&map).map_err(|findings| {
            self.render_all(&findings);
            Exit::Findings
        })?;
        let library = self.report(read_with(
            &definition,
            map_kdl::reader,
            read_options(&self.root).with_profile(LIBRARY_PROFILE),
            Entries::Sources(&[library::profiles_entry()]),
        ))?;
        let catalog = Catalog::new(&library, &map);
        Ok((map, model, catalog))
    }

    /// Read the map family, build its model, classify the files of the
    /// repository's areas against it, resolve every identifier, build
    /// the dependency graph, link every unit and channel the map names,
    /// and report every finding.
    fn classified(&self, strictness: Strictness) -> Result<Mapped, Exit> {
        let (map, model, catalog) = self.read_map()?;
        let declared = Declarations::read(&map);
        let tree = Tree::walk(&self.root, &model, &catalog.anchor_names()).map_err(|error| {
            eprintln!("relmap: cannot walk the repository: {error}");
            Exit::Findings
        })?;
        let areas = map_model::areas(&model, &tree);
        if areas.iter().any(|finding| finding.level() == Level::Error) {
            self.render_all(&areas);
            return Err(Exit::Findings);
        }
        let channels = self.channels()?;
        let classified = map_model::classify(&model, &catalog, &tree);
        let identities = map_model::identify(&model, &catalog, &tree, &classified);
        let graph = map_model::connect(&model, &catalog, &tree, &classified, &identities);
        let index =
            map_model::Index::new(&model, &catalog, &tree, &classified, &identities, &graph);
        let mut findings = areas;
        findings.extend(
            classified
                .findings()
                .iter()
                .filter(|finding| {
                    strictness == Strictness::Vet
                        || finding.code() != &diagnostics::UNCLASSIFIED_PATH
                })
                .cloned(),
        );
        findings.extend_from_slice(identities.findings());
        findings.extend_from_slice(graph.findings());
        findings.extend(map_model::link(&model, &classified, &tree));
        findings.extend(map_model::channels(&model, &channels));
        let (tests, shapes) = test_model::read(&declared);
        let mut test_findings =
            test_model::vet(&declared, &catalog, &index, &self.root, &tests, &shapes);
        test_findings.sort();
        if strictness == Strictness::Vet {
            findings.extend(test_findings.iter().cloned());
            // The cases relmap enumerates itself are vetted with the
            // map; a layer that does not read is reported above.
            if !test_findings
                .iter()
                .any(|finding| finding.level() == Level::Error)
            {
                let decls = run_model::convert::decls(&declared);
                findings.extend(crate::test_layer::vet_findings(
                    &declared,
                    &crate::test_layer::Statics {
                        root: &self.root,
                        model: &model,
                        catalog: &catalog,
                        index: &index,
                        tests: &tests,
                        decls: &decls,
                    },
                ));
            }
            findings.extend(run_model::vet(&declared, &catalog, &index, &self.root));
            findings.extend(crate::run::input_findings(
                &declared, &model, &index, &self.root,
            ));
            findings.extend(run_model::commits::vet(&declared));
            findings.extend(run_model::policy::vet(&declared));
            findings.extend(run_model::committed::vet(&declared, &catalog, &index));
            findings.extend(crate::files::vet_findings(
                &declared, &model, &catalog, &index, &self.root,
            ));
        }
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
            catalog,
            classified,
            identities,
            graph,
            index,
            declared,
            local: self.local.clone(),
            tests,
            test_findings,
        })
    }

    /// Read the map family and walk the whole repository as one area,
    /// with the exclusions the area walk applies, classified against
    /// the map; beside it, the walk of the areas the map declares.
    fn surveyed(&self) -> Result<Surveyed, Exit> {
        let (map, model, catalog) = self.read_map()?;
        let declared = Declarations::read(&map);
        let walked = |tree: std::io::Result<Tree>| {
            tree.map_err(|error| {
                eprintln!("relmap: cannot walk the repository: {error}");
                Exit::Findings
            })
        };
        let whole = walked(Tree::whole(&self.root, &model))?;
        let areas = walked(Tree::walk(&self.root, &model, &catalog.anchor_names()))?;
        let classified = map_model::classify(&model, &catalog, &whole);
        Ok(Surveyed {
            model,
            catalog,
            whole,
            areas,
            classified,
            declared,
        })
    }

    /// The channel names the repository's changelog configuration
    /// settles on.
    fn channels(&self) -> Result<BTreeSet<String>, Exit> {
        let settled = self.settled()?;
        Ok(settled
            .channel_names()
            .into_iter()
            .map(str::to_owned)
            .collect())
    }

    /// The changelog configuration of the repository, its layers
    /// merged; the built-in core layer alone when the repository has no
    /// configuration. Only the configuration is read.
    fn settled(&self) -> Result<Settled, Exit> {
        let path = self.root.join(CHANGELOG_CONFIG);
        let loaded = changelog_schema();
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
        let reading = self.report(read(loaded, changelog_kdl::reader, options, entries))?;
        changelog_model::settle(&reading).map_err(|problem| {
            config_problem(&problem);
            Exit::Findings
        })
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
            let record = relative_to(&self.root, record.clone());
            let rendered = record.render();
            if self.shown.borrow_mut().insert(rendered.clone()) && !self.quiet {
                eprintln!("{rendered}");
                if let Some(replacement) = retired_work_root(&record) {
                    eprintln!("{replacement}");
                }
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

/// What to write in place of a `work "ROOT"` node, said under the
/// reader's own error for it: the schema no longer binds the argument,
/// and its message does not say what took the work root's place.
fn retired_work_root(record: &DiagnosticRecord) -> Option<String> {
    if record.code != "KDLITH-BND005"
        || record.message.as_deref() != Some("argument 0 of work is not bound")
    {
        return None;
    }
    let path = record.source_path.as_deref().unwrap_or("map");
    let at = match (record.line, record.col) {
        (Some(line), Some(col)) => format!("{path}:{line}:{col}"),
        _ => path.to_owned(),
    };
    Some(diagnostics::render(
        Level::Error,
        &diagnostics::WORK_DECLARATION,
        "work takes no argument: a work root (work \"ROOT\" { tests … }) is no longer declared. Name the directory of work tests where they are run, relmap test --work /ABS/DIR, or declare a resolver for work references: work { resolve tool=NS.TOOL { run … \"{ref}\" } }",
        &at,
        None,
    ))
}

/// `path` relative to `root` when it lies under it, else as given.
fn shown(root: &Path, path: &str) -> String {
    match Path::new(path).strip_prefix(root) {
        Ok(relative) => paths::shown(Path::new(""), relative),
        Err(_) => path.to_owned(),
    }
}

/// The release records one changelog document declares, read on its
/// own, with its diagnostics written relative to `root`; a document
/// that fails its schema is an error.
pub(crate) fn one_file(
    root: &Path,
    path: &Path,
) -> Result<Vec<changelog_kdl::types::Release>, String> {
    let definition = changelog_schema().map_err(|records| {
        for record in records {
            eprintln!("{}", relative_to(root, record).render());
        }
        "the changelog schema does not load".to_owned()
    })?;
    let reader = changelog_kdl::reader(&definition)
        .map_err(|_| "the changelog reader does not build".to_owned())?
        .with_options(read_options(root));
    let mut items = Vec::new();
    let failed = reader
        .read_local(std::slice::from_ref(&path), &mut |item| items.push(item))
        .map_err(|error| error.to_string())?;
    for item in &items {
        if let changelog_kdl::TypedItem::Diagnostic(record) = item {
            eprintln!("{}", relative_to(root, (**record).clone()).render());
        }
    }
    if failed {
        return Err(format!(
            "{} does not read as a changelog document",
            paths::shown(root, path)
        ));
    }
    let mut releases = Vec::new();
    for item in items {
        if let changelog_kdl::TypedItem::Record { value, .. }
        | changelog_kdl::TypedItem::Declaration { value, .. } = item
            && let changelog_kdl::ItemKind::Release(release) = value
        {
            releases.push(release);
        }
    }
    Ok(releases)
}

/// The local tool lock at `path`, whose text is `text`, read by its
/// schema: every tool it records, or why it does not read.
pub(crate) fn tool_lock(path: &Path, text: &str) -> Result<tool_store::LockFile, String> {
    let declared = &tools_kdl::DECLARATIONS;
    let said = |records: Vec<DiagnosticRecord>| {
        records
            .first()
            .map_or_else(|| "it does not read".to_owned(), |record| record.render())
    };
    let definition = tools_kdl::load_sources_with(
        &[library::schema_entry(
            "tools",
            declared.name,
            declared.version,
        )],
        &extensions(),
        CheckScope::Complete,
        schema_options(),
    )
    .map_err(said)?;
    let reader = tools_kdl::reader(&definition)
        .map_err(said)?
        .link(CheckScope::Complete);
    let source = Source::new(path.display().to_string(), text.to_owned());
    let reading = reader
        .collect_sources(std::slice::from_ref(&source))
        .map_err(|error| error.to_string())?;
    if reading.failed() {
        return Err(said(reading.diagnostics().to_vec()));
    }
    let mut entries = Vec::new();
    for item in reading.items() {
        let (tools_kdl::TypedItem::Record { value, .. }
        | tools_kdl::TypedItem::Declaration { value, .. }) = item
        else {
            continue;
        };
        let tools_kdl::Item::Lock(lock) = value;
        for tool in &lock.tools {
            let mut fetches = Vec::new();
            for fetch in &tool.fetches {
                let url = fetch.url.as_str().to_owned();
                fetches.push(tool_store::FetchRecord {
                    from: fetch.from.clone().unwrap_or_else(|| url.clone()),
                    url,
                    digest: fetch.digest.as_str().to_owned(),
                    origin: tool_store::Origin::from_name(fetch.origin.member())
                        .ok_or_else(|| "a fetch names no origin".to_owned())?,
                    bytes: u64::try_from(fetch.bytes)
                        .map_err(|_| "a fetch states a negative size".to_owned())?,
                });
            }
            entries.push(tool_store::LockEntry {
                tool: tool.tool.as_str().to_owned(),
                platform: tool.platform.as_str().to_owned(),
                version: tool.version.clone(),
                pin: tool.pin.clone(),
                provenance: tool.provenance.as_str().to_owned(),
                recipe: tool.recipe.clone(),
                fetches,
                listed: tool.listed.clone(),
                raw: tool.raw.clone(),
                size: tool.size.and_then(|size| u64::try_from(size).ok()),
                resolved: tool
                    .resolved
                    .iter()
                    .map(|value| (value.name.as_str().to_owned(), value.value.clone()))
                    .collect(),
            });
        }
    }
    Ok(tool_store::LockFile::from_entries(entries))
}

/// A model finding through the relmap code registry.
fn render(root: &Path, finding: &Finding) -> String {
    let at = |site: &map_model::Site| match site.position() {
        Some((line, col)) => format!("{}:{line}:{col}", shown(root, site.path())),
        None => shown(root, site.path()),
    };
    diagnostics::render(
        finding.level(),
        finding.code(),
        finding.message(),
        &at(finding.site()),
        finding.earlier().map(at).as_deref(),
    )
}

/// The index trace: each phase in run order with its worker count and
/// each document by the worker that read it, then a summary. It goes to
/// stderr, so standard output stays the command's own.
fn trace(root: &Path, index: &Index) {
    for used in index.locks() {
        let lock = paths::shown(root, used.lock());
        match used {
            changelog_model::LockUse::Served { documents, .. } => {
                eprintln!("trace: lock {lock} served documents={documents}");
            }
            changelog_model::LockUse::Passed { reason, .. } => {
                eprintln!("trace: lock {lock} passed reason={}", reason.as_str());
            }
            _ => {}
        }
    }
    let phases = index.phases().len();
    for (number, phase) in index.phases().iter().enumerate() {
        eprintln!(
            "trace: index phase {} of {phases}: {} workers={} documents={}",
            number + 1,
            phase.name(),
            phase.workers(),
            phase.entries().len()
        );
        for &at in phase.entries() {
            let entry = &index.entries()[at];
            eprintln!(
                "trace: index worker={} family={} path={}",
                entry.worker(),
                entry.family().as_str(),
                paths::shown(root, entry.path())
            );
        }
    }
    let workers = index.phases().iter().map(|phase| phase.workers()).min();
    eprintln!(
        "trace: index done jobs={} workers={} documents={}",
        index.jobs(),
        workers.unwrap_or(0),
        index.entries().len()
    );
}

/// Write why the configuration does not settle to stderr.
fn config_problem(problem: &ConfigProblem) {
    match problem {
        ConfigProblem::Unsettled(mismatch) => {
            eprintln!("relmap: {CHANGELOG_CONFIG} does not settle: {mismatch:?}");
        }
        _ => eprintln!("relmap: {CHANGELOG_CONFIG} settles no configuration"),
    }
}

/// The release index of `index`, and its problems, each written to
/// stderr through the relmap code registry: paths the schema binds but
/// relmap rejects, and records that break their path or the line's
/// dates and order.
fn release_problems(root: &Path, index: &Index) -> (Releases, Vec<Problem>) {
    let (releases, problems) = changelog_model::releases(index);
    render_problems(root, &problems);
    (releases, problems)
}

/// The rewrite index and its conflicts, each conflict written to stderr
/// through the relmap code registry.
fn rewrite_problems(root: &Path, index: &Index) -> (Rewrites, Vec<Problem>) {
    let (rewrites, problems) = changelog_model::rewrites(index);
    render_problems(root, &problems);
    (rewrites, problems)
}

/// Write each engine problem to stderr, sited at its document.
pub(crate) fn render_problems(root: &Path, problems: &[Problem]) {
    for problem in problems {
        let code = problem.code();
        eprintln!(
            "{}",
            diagnostics::render(
                code.level(),
                code,
                problem.message(),
                &paths::shown(root, problem.path()),
                None,
            )
        );
    }
}

/// The changelog schema, loaded from the embedded library.
fn changelog_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
    let declared = &changelog_kdl::DECLARATIONS;
    changelog_kdl::load_sources_with(
        &[library::schema_entry(
            "changelog",
            declared.name,
            declared.version,
        )],
        &extensions(),
        CheckScope::Complete,
        schema_options(),
    )
}

/// The map schema profile that reads profile documents on their own.
const LIBRARY_PROFILE: &str = "library";

/// The map schema, loaded from the embedded library.
fn map_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
    let declared = &map_kdl::DECLARATIONS;
    map_kdl::load_sources_with(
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
