//! `relmap vet map|changelog`. A family is always read whole, so
//! identity and reference checks span every document even when one is
//! named; the changelog is indexed in parallel, then read whole and
//! linked to the map.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use changelog_model::{
    Anchor, ChangeFacts, ConfigProblem, Declares, Families, History, Index, IndexError, MapNames,
    Pinned, Problem, ReadingError, Releases, Rewrites, Settled,
};
use diagnostics::{ExitClass, Failure};
use kdlith_diagnostic::{DiagnosticRecord, ExitStatus};
use kdlith_engine::{
    CheckScope, Definition, Extensions, LAYERED, Layered, ReadOptions, Reading, Source, TypedReader,
};
use map_model::{Catalog, Classification, Finding, Graph, Identities, Level, Model, Tree};
use release_model::ProblemKind;
use release_model::seal::Breach;
use run_model::Declarations;

use crate::library;
use crate::paths;
use crate::session::{Facet, Session, Shown};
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

/// The most imports one reading follows, however many documents it
/// starts from: a stop for a document whose imports multiply without
/// end, far above what any map or changelog imports. See [`admitting`].
const MAX_IMPORTS: usize = 4_096;

/// The code of a limit of the reader's that a reading passed.
const LIMIT_CODE: &str = "KDLITH-SRC003";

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

/// Vet the whole `family` of the session's repository; each of `named`
/// must be a document of the family and is read as part of it.
pub(crate) fn run(session: &Session<'_>, family: Family, named: &[PathBuf]) -> Exit {
    match vetted(session, family, named) {
        Ok(exit) => exit,
        Err(failure) => failure.into(),
    }
}

fn vetted(session: &Session<'_>, family: Family, named: &[PathBuf]) -> Result<Exit, Failure> {
    let set = DocumentSet::open(family, session.root()?.clone(), named, session.shown())?;
    let (exit, counts) = match family {
        Family::Map => {
            session.loaded(Facet::Map);
            match set.classified(Strictness::Vet, &|| session.settled()) {
                Ok(map) => {
                    let counts = format!(
                        " files={} components={} parts={} edges={}",
                        map.classified.files().count(),
                        map.classified.components().count(),
                        map.classified.parts().count(),
                        map.graph.edges().count()
                    );
                    session.seed_mapped(map);
                    (Exit::Clean, counts)
                }
                Err(failure) => (Exit::from(failure), String::new()),
            }
        }
        Family::Changelog => match set.changelog(session) {
            Ok(exit) => (exit, String::new()),
            Err(failure) => (Exit::from(failure), String::new()),
        },
    };
    let verdict = if exit == Exit::Clean { "ok" } else { "failed" };
    outln!(
        "{verdict}: vet {} documents={}{counts}",
        family.dir(),
        set.entries.len()
    );
    Ok(exit)
}

/// Whether the session's `family` passes `vet` as the verb vets it,
/// every finding written to stderr and no verdict line printed.
pub(crate) fn passes(session: &Session<'_>, family: Family) -> bool {
    let Ok(root) = session.root() else {
        return false;
    };
    if family == Family::Map {
        session.loaded(Facet::Map);
    }
    let checked =
        DocumentSet::open(family, root.clone(), &[], session.shown()).and_then(
            |set| match family {
                Family::Map => set
                    .classified(Strictness::Vet, &|| session.settled())
                    .map(|_| Exit::Clean),
                Family::Changelog => set.changelog(session),
            },
        );
    matches!(checked, Ok(Exit::Clean))
}

/// The map model of the repository at `root` classified against its
/// files, for a caller outside the deciding verbs: a session of its own,
/// read once.
pub(crate) fn classified(root: Option<PathBuf>) -> Result<Mapped, Exit> {
    let quiet = Indexing {
        jobs: 1,
        trace: false,
    };
    Session::new(root, &quiet, Families::All)
        .into_mapped()
        .map_err(Exit::from)
}

/// How much of what the map leaves unsaid a reading reports.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strictness {
    /// `vet map`: a file no class claims is reported at the severity
    /// the map's policy gives it.
    Vet,
    /// Every other verb: such a file is not its concern.
    Use,
}

pub(crate) use changelog_model::Declared;

/// The run declarations of the map at `root`, read without walking the
/// tree; `None` when they cannot be read.
pub(crate) fn declarations(root: &Path) -> Option<Declarations> {
    let mut set = DocumentSet::open(
        Family::Map,
        root.canonicalize().ok()?,
        &[],
        Shown::default(),
    )
    .ok()?;
    set.quiet = true;
    let (map, _, _) = set.read_map().ok()?;
    Some(Declarations::read(&map))
}

/// What the map's documents alone say.
pub(crate) struct Documents {
    pub(crate) model: Model,
    pub(crate) catalog: Catalog,
    pub(crate) declared: Declarations,
    /// Each `map.local/` document that applied, by its path from the
    /// root.
    pub(crate) local: Vec<String>,
}

/// The documents of the session's map, read without walking the tree or
/// classifying a file: what a verb needs that asks only what they say,
/// so it costs the same in a tree of any size, and also reads a `map/`
/// copied out of its repository. A map that does not read is reported.
pub(crate) fn documents_of(session: &Session<'_>) -> Result<Documents, Failure> {
    session.loaded(Facet::Map);
    let set = DocumentSet::open(Family::Map, session.root()?.clone(), &[], session.shown())?;
    let (map, model, catalog) = set
        .read_map()
        .map_err(|exit| Failure::reported(exit.class()))?;
    Ok(Documents {
        model,
        catalog,
        declared: Declarations::read(&map),
        local: set.local,
    })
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
    let root = paths::open_root(root.as_deref())?;
    let set = DocumentSet::open(Family::Map, root, &[], Shown::default())?;
    Ok(set.surveyed()?)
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
    let set = DocumentSet::draft(root, library::draft_map_entry("map/draft.kdl"));
    Ok(set.surveyed()?)
}

/// The run declarations of `document`, a map held in memory read over
/// the repository at `root`, and of the libraries it imports.
pub(crate) fn declared_draft(
    root: Option<PathBuf>,
    document: Source,
) -> Result<Declarations, Exit> {
    let root = paths::open_root(root.as_deref())?;
    let (map, _, _) = DocumentSet::draft(root, document).read_map()?;
    Ok(Declarations::read(&map))
}

/// The source a carried library is read from: `$carried/library.kdl`.
pub(crate) const CARRIED_SOURCE: &str = "carried";

/// The run declarations of a carried library, `text`, read on its own
/// under the map schema: a map held in memory imports it from the
/// source `$carried`, beside the embedded library at `$relmap`, over
/// `root` (the directory the request was made in; nothing under it is
/// read). Every finding is written; `Err` when it does not read.
pub(crate) fn carried_library(root: &Path, text: &str) -> Result<Declarations, Exit> {
    library_alone(
        root,
        &format!("${CARRIED_SOURCE}/library.kdl"),
        Some(kdlith_engine::SourceTree::embedded([("library.kdl", text)])),
    )
}

/// The run declarations of relmap's built-in library of the namespace
/// `namespace` (`$relmap/profiles/NAMESPACE/tools.kdl`), read on its
/// own as a carried library is, over `root`. `Err` when relmap has no
/// such library, or it does not read alone.
pub(crate) fn builtin_library(root: &Path, namespace: &str) -> Result<Declarations, Exit> {
    library::file(&format!("profiles/{namespace}/tools.kdl")).ok_or(Exit::Usage)?;
    library_alone(
        root,
        &format!("${}/profiles/{namespace}/tools.kdl", library::SOURCE),
        None,
    )
}

/// A map held in memory that imports `import` alone, read over `root`
/// with the embedded library and, where given, the carried source.
fn library_alone(
    root: &Path,
    import: &str,
    carried: Option<kdlith_engine::SourceTree>,
) -> Result<Declarations, Exit> {
    let set = DocumentSet::draft(
        root.to_path_buf(),
        Source::new(
            "map/carried.kdl",
            format!("repo carried {{\n    import \"{import}\"\n}}\n"),
        ),
    );
    let definition = set.report_loaded(map_schema())?;
    let mut options = ReadOptions::new()
        .with_root(root)
        .with_source(library::SOURCE, library::tree());
    if let Some(carried) = carried {
        options = options.with_source(CARRIED_SOURCE, carried);
    }
    let draft = set.draft.clone().expect("a draft set holds its document");
    let map = set.report(read_with(
        &definition,
        map_kdl::reader,
        options,
        Entries::Sources(std::slice::from_ref(&draft)),
    ))?;
    Ok(Declarations::read(&map))
}

/// The changelog as the deciding verbs read it: the index of the
/// session's families, its release records newest first per line, and
/// its rewrite index when rewrite records are among the families.
pub(crate) struct Changelog {
    pub(crate) index: Index,
    pub(crate) releases: Releases,
    pub(crate) rewrites: Rewrites,
    /// The indexed documents read as one linked set; `None` when the
    /// change records were left unread.
    reading: Option<Reading<changelog_kdl::ItemKind>>,
}

/// The session's map, read and classified; see [`Session::mapped`].
pub(crate) fn map_of(session: &Session<'_>) -> Result<Mapped, Failure> {
    session.loaded(Facet::Map);
    let set = DocumentSet::open(Family::Map, session.root()?.clone(), &[], session.shown())?;
    set.classified(Strictness::Use, &|| session.settled())
}

/// The session's changelog index, vetted as `vet changelog` vets it
/// apart from the names it uses and its text limits; see
/// [`Session::changelog`].
pub(crate) fn changelog_of(session: &Session<'_>) -> Result<Changelog, Failure> {
    session.loaded(Facet::Index);
    let set = DocumentSet::open(
        Family::Changelog,
        session.root()?.clone(),
        &[],
        session.shown(),
    )?;
    let definition = set.report_loaded(changelog_schema())?;
    let index = set.index(&definition, session.families(), session.indexing())?;
    let (releases, found) = release_problems(&set.root, &index);
    // A verb that reads the declarations alone stops at a broken release
    // record before the set is read whole; one that resolves commits
    // reports the whole reading's findings too.
    let whole = session.families() == Families::All;
    if !whole && failed(&found) {
        return Err(Failure::reported(ExitClass::Findings));
    }
    let reading = set.whole(&definition, &index)?;
    if failed(&found) {
        return Err(Failure::reported(ExitClass::Findings));
    }
    let rewrites = if whole {
        let (rewrites, problems) = rewrite_problems(&set.root, &index);
        if failed(&problems) {
            return Err(Failure::reported(ExitClass::Findings));
        }
        rewrites
    } else {
        Rewrites::default()
    };
    Ok(Changelog {
        index,
        releases,
        rewrites,
        reading: Some(reading),
    })
}

/// The changes, releases and configuration the session's changelog
/// declares, read whole from its one index; see [`Session::declared`].
pub(crate) fn declared_of(session: &Session<'_>) -> Result<Declared, Failure> {
    let changelog = session.changelog()?;
    let reading = changelog
        .reading
        .as_ref()
        .expect("the session's changelog is read whole");
    let config = session.settled()?.clone();
    let mut declared = changelog_model::declared(reading, Some(config))
        .map_err(|problem| config_problem(&problem))?;
    declared.records = changelog.releases.clone();
    Ok(declared)
}

/// The changelog index of the repository at `root` with every family
/// read but the change records, rewrite records first, and its rewrite
/// index; the change records are left to the caller. Each document is
/// read on its own, so the references between documents are not
/// checked; every finding of a document, of the release records, and of
/// the rewrite records is written to stderr, and the exit to end with
/// when one is an error.
pub(crate) fn without_changes(
    session: &Session<'_>,
    changes: &ChangeFacts,
) -> Result<Changelog, Failure> {
    session.loaded(Facet::Index);
    let set = DocumentSet::open(
        Family::Changelog,
        session.root()?.clone(),
        &[],
        session.shown(),
    )?;
    let definition = set.report_loaded(changelog_schema())?;
    let index = set.index(&definition, Families::WithoutChanges, session.indexing())?;
    let mut broken = false;
    for entry in index.entries() {
        for record in entry.diagnostics() {
            let rendered = relative_to(&set.root, record.clone()).render();
            if set.shown.borrow_mut().insert(rendered.clone()) {
                eprintln!("{rendered}");
            }
        }
        broken |= entry.failed();
    }
    let (releases, mut found) = changelog_model::releases_with(&index, changes);
    let (rewrites, problems) = changelog_model::rewrites_with(&index, changes);
    found.extend(problems);
    found.sort();
    render_problems(&set.root, &found);
    if broken || failed(&found) {
        return Err(Failure::reported(ExitClass::Findings));
    }
    Ok(Changelog {
        index,
        releases,
        rewrites,
        reading: None,
    })
}

/// The session's changelog index with every family read, rewrite
/// records first, its documents checked against the schema one by one
/// and nothing more.
pub(crate) fn indexed(session: &Session<'_>) -> Result<Index, Failure> {
    session.loaded(Facet::Index);
    let set = DocumentSet::open(
        Family::Changelog,
        session.root()?.clone(),
        &[],
        session.shown(),
    )?;
    let definition = set.report_loaded(changelog_schema())?;
    set.index(&definition, Families::All, session.indexing())
}

/// The session's root, changelog index and rewrite index: what every
/// verb that resolves a commit reference starts from.
pub(crate) fn rewritten<'s>(
    session: &'s Session<'_>,
) -> Result<(&'s PathBuf, &'s Index, &'s Rewrites), Failure> {
    let changelog = session.changelog()?;
    Ok((session.root()?, &changelog.index, &changelog.rewrites))
}

/// Whether an error is among `problems`.
fn failed(problems: &[Problem]) -> bool {
    problems
        .iter()
        .any(|problem| problem.code().level() == Level::Error)
}

/// The changelog configuration of the repository at `root`, its layers
/// merged over the built-in core layer; only the configuration is read.
pub(crate) fn settle(root: &Path, shown: &Shown) -> Result<Settled, Failure> {
    DocumentSet {
        dir: root.join(Family::Changelog.dir()),
        root: root.to_path_buf(),
        entries: Vec::new(),
        draft: None,
        local: Vec::new(),
        shown: Rc::clone(shown),
        quiet: false,
    }
    .settled()
}

/// As [`settle`], saying nothing: `None` where the configuration does
/// not read, which `vet changelog` reports.
pub(crate) fn settle_quietly(root: &Path) -> Option<Settled> {
    DocumentSet {
        dir: root.join(Family::Changelog.dir()),
        root: root.to_path_buf(),
        entries: Vec::new(),
        draft: None,
        local: Vec::new(),
        shown: Shown::default(),
        quiet: true,
    }
    .settled()
    .ok()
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
            out!("{text}");
            Ok(())
        }
        Err(error) => Err(unencodable("the JSON document", &error).into()),
    }
}

/// Write one problem of the version-file derivation to stderr, by its
/// kind: a release that derives nothing, or a sealed release whose
/// file no longer stands for its records.
pub(crate) fn derive_problem(problem: &release_model::Problem) {
    let release = &problem.release;
    let (code, message, at) = match &problem.kind {
        ProblemKind::Underivable => (
            &diagnostics::UNDERIVABLE_RELEASE,
            format!(
                "release {release} derives no version files: {}",
                problem.message
            ),
            release.as_str(),
        ),
        ProblemKind::Sealed { file, breach } => sealed_breach(file, release, breach),
    };
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, &message, at, None)
    );
}

/// What `vet changelog` finds in the names and texts of every record:
/// names with none taken as pinned (a sealed record's name passes where
/// its commits held it, a pending one is judged at the work tree), and
/// texts by the same limits `vet changelog` judges them by, a pinned
/// release's the ones its files froze. What decide holds a release to
/// publish to.
pub(crate) fn unpinned_findings(
    root: &Path,
    index: &Index,
    rewrites: &Rewrites,
    settled: &Settled,
    mapped: &Mapped,
) -> Vec<Problem> {
    let none = Pinned::default();
    let trees = Trees::new(root, rewrites);
    let mut found = changelog_model::links(index, settled, Some(mapped), Some(&trees), &none);
    let (pinned, _) = pinned(root, index);
    found.extend(changelog_model::limits(index, settled, &pinned));
    found
}

/// The sealed releases whose version files froze an identity their
/// records still match, and a finding for each file that no longer
/// stands for its records: the integrity rules of a sealed record.
fn pinned(root: &Path, index: &Index) -> (Pinned, Vec<Problem>) {
    let mut pinned = Pinned::default();
    let mut problems = Vec::new();
    let pins = match release_model::Pins::read(root) {
        Ok(pins) => pins,
        Err(message) => {
            problems.push(Problem::new(
                root.join(release_model::PINS_DIR),
                &diagnostics::UNREADABLE_RELEASE_FILE,
                message,
            ));
            return (pinned, problems);
        }
    };
    for sealed in release_model::seal::sealed(index, &pins) {
        let key = (sealed.line.clone(), sealed.version.clone());
        if sealed.intact() {
            pinned.changes.extend(sealed.covers.iter().cloned());
            if !sealed.limits.is_null() {
                let max = |name: &str| {
                    sealed
                        .limits
                        .get(name)
                        .and_then(|limit| limit.get("max"))
                        .and_then(serde_json::Value::as_i64)
                };
                let frozen = changelog_model::FrozenLimits {
                    change_summary: max("change-summary"),
                    release_summary: max("release-summary"),
                    release_paragraph: max("release-paragraph"),
                };
                for change in &sealed.covers {
                    pinned.change_limits.insert(change.clone(), frozen);
                }
                pinned.limits.insert(key.clone(), frozen);
            }
            if sealed.notes_covered {
                pinned.notes.insert(key.clone());
            }
            pinned.releases.insert(key);
            continue;
        }
        for (file, breach) in &sealed.breaches {
            let (code, message, _) = sealed_breach(file, &sealed.release, breach);
            problems.push(Problem::new(root.join(file), code, message));
        }
    }
    (pinned, problems)
}

/// The code, message and site of a sealed release's file that no
/// longer stands for its records.
fn sealed_breach<'a>(
    file: &'a str,
    release: &str,
    breach: &Breach,
) -> (&'static diagnostics::Code, String, &'a str) {
    match breach {
        Breach::Edited { pinned, now } => (
            &diagnostics::SEALED_RECORD_EDITED,
            format!(
                "version file {file} of sealed release {release} froze {pinned}, and its records now hash to {now}: a sealed release's records are never edited, and the file is not rewritten"
            ),
            file,
        ),
        Breach::EvidenceBroken => (
            &diagnostics::VERSION_FILE_EDITED,
            format!(
                "version file {file} of sealed release {release} fails its evidence digest: its frozen fields were edited, and the file is not rewritten"
            ),
            file,
        ),
    }
}

/// `record`'s version file contents; a record the encoding cannot
/// carry is named and fails the verb.
pub(crate) fn rendered(record: &release_model::Record) -> Result<String, Exit> {
    record
        .render()
        .map_err(|error| unencodable(&format!("version file {}", record.file()), &error).into())
}

/// The failure of encoding `what`, sited at the output.
pub(crate) fn unencodable(what: &str, error: &diagnostics::json::EncodeError) -> Failure {
    Failure::new(
        &diagnostics::UNENCODABLE_DOCUMENT,
        format!("cannot encode {what}: {error}"),
        "the output",
        ExitClass::Findings,
    )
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
        line_channels(&self.model, line)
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
        required_compat(&self.model, line)
    }
}

/// The channels `model`'s line `line` lists; `None` for no such line.
fn line_channels<'m>(model: &'m Model, line: &str) -> Option<Vec<&'m str>> {
    model
        .lines()
        .find(|declared| declared.name.as_str() == line)
        .map(|declared| declared.channels.iter().map(|c| c.as_str()).collect())
}

/// The line `model`'s line `line` requires every release to declare a
/// compat range for.
fn required_compat<'m>(model: &'m Model, line: &str) -> Option<&'m str> {
    model
        .lines()
        .find(|declared| declared.name.as_str() == line)
        .and_then(|declared| declared.compat.as_ref())
        .filter(|compat| compat.required)
        .map(|compat| compat.with.written())
}

/// The revisions sealed records stand on, read only for a name the work
/// tree no longer declares; each commit is followed through the rewrite
/// records, and each revision read once.
struct Trees<'a> {
    root: &'a Path,
    rewrites: &'a Rewrites,
    read: RefCell<BTreeMap<String, Rc<Past>>>,
}

impl<'a> Trees<'a> {
    fn new(root: &'a Path, rewrites: &'a Rewrites) -> Self {
        Self {
            root,
            rewrites,
            read: RefCell::new(BTreeMap::new()),
        }
    }

    fn past(&self, rev: &str) -> Rc<Past> {
        let found = self.read.borrow().get(rev).cloned();
        found.unwrap_or_else(|| {
            let past = Rc::new(Past::new(self.root, rev));
            self.read
                .borrow_mut()
                .insert(rev.to_owned(), Rc::clone(&past));
            past
        })
    }
}

impl History for Trees<'_> {
    fn any(&self, anchor: &Anchor<'_>, held: &mut dyn FnMut(&dyn Declares) -> bool) -> bool {
        let commits: Vec<String> = match anchor {
            Anchor::Change { slug, commits } => commits
                .iter()
                .map(|raw| self.rewrites.declared(Some(slug), raw).0)
                .collect(),
            Anchor::Release { at } => vec![self.rewrites.declared(None, at).0],
        };
        commits.iter().any(|commit| {
            // The parent holds what the commit itself deleted.
            [commit.clone(), format!("{commit}^")]
                .iter()
                .any(|rev| held(&*self.past(rev)))
        })
    }
}

/// What one past revision declared, as `vet changelog` reads the work
/// tree: its files, and its map and configuration read by this relmap.
struct Past {
    root: PathBuf,
    rev: String,
    /// The revision's files; `None` where git cannot list them.
    files: Option<Vec<String>>,
    read: std::cell::OnceCell<(Option<Model>, Option<Settled>)>,
}

impl Past {
    fn new(root: &Path, rev: &str) -> Self {
        Self {
            root: root.to_path_buf(),
            rev: rev.to_owned(),
            files: changelog_model::tree_files(root, rev).ok(),
            read: std::cell::OnceCell::new(),
        }
    }

    /// Whether a file at `name`, a directory of files, or a file the
    /// pattern selects stood in the revision.
    fn stood(&self, name: &str) -> bool {
        let path = name.trim_end_matches('/');
        if path.is_empty() || path == "." || path.starts_with('@') || path.contains(':') {
            return false;
        }
        self.files.iter().flatten().any(|file| {
            if path.contains('*') {
                map_model::selects(path, file)
            } else {
                file == path
                    || file
                        .strip_prefix(path)
                        .is_some_and(|rest| rest.starts_with('/'))
            }
        })
    }

    fn model(&self) -> Option<&Model> {
        self.declared().0.as_ref()
    }

    fn settled(&self) -> Option<&Settled> {
        self.declared().1.as_ref()
    }

    /// The map and configuration the revision held, read as the work
    /// tree's are: its KDL documents written to a scratch root, where
    /// `$relmap/` resolves as its sources manifest says.
    fn declared(&self) -> &(Option<Model>, Option<Settled>) {
        self.read.get_or_init(|| {
            let kdl: Vec<String> = self
                .files
                .iter()
                .flatten()
                .filter(|file| file.ends_with(".kdl"))
                .cloned()
                .collect();
            let Ok(blobs) = changelog_model::tree_blobs(&self.root, &self.rev, &kdl) else {
                return (None, None);
            };
            let name: String = self
                .rev
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let scratch =
                std::env::temp_dir().join(format!("relmap-past-{}-{name}", std::process::id()));
            let written = blobs.iter().try_for_each(|(path, bytes)| {
                let file = scratch.join(path);
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(file, bytes)
            });
            let read = match written.and_then(|()| scratch.canonicalize()) {
                Ok(root) => (past_model(&root), past_settled(&root)),
                Err(_) => (None, None),
            };
            let _ = std::fs::remove_dir_all(&scratch);
            read
        })
    }
}

/// The model of the map at `root`, read without a word; `None` where it
/// does not read.
fn past_model(root: &Path) -> Option<Model> {
    let mut set = DocumentSet::open(Family::Map, root.to_path_buf(), &[], Shown::default()).ok()?;
    set.quiet = true;
    set.read_map().ok().map(|(_, model, _)| model)
}

/// The changelog configuration at `root`, settled without a word.
fn past_settled(root: &Path) -> Option<Settled> {
    DocumentSet {
        dir: root.join(Family::Changelog.dir()),
        root: root.to_path_buf(),
        entries: Vec::new(),
        draft: None,
        local: Vec::new(),
        shown: Shown::default(),
        quiet: true,
    }
    .settled()
    .ok()
}

impl Declares for Past {
    fn map(&self) -> Option<&dyn MapNames> {
        Some(self)
    }

    fn category(&self, name: &str) -> bool {
        self.settled()
            .is_some_and(|settled| settled.category_names().contains(&name))
    }

    fn channel(&self, name: &str) -> bool {
        self.settled()
            .is_some_and(|settled| settled.channel_names().contains(&name))
    }
}

/// A past revision's names: its map's lines and inputs, and, for a
/// path, the files that stood there, whichever map claimed them.
impl MapNames for Past {
    fn line_channels(&self, line: &str) -> Option<Vec<&str>> {
        line_channels(self.model()?, line)
    }

    fn line_holds(&self, line: &str, unit: &str) -> bool {
        self.stood(unit)
            && self
                .model()
                .is_some_and(|model| map_model::line_of(model, unit) == Some(line))
    }

    fn holds_unit(&self, path: &str) -> bool {
        self.stood(path)
    }

    fn claims(&self, touch: &str) -> bool {
        match touch.strip_prefix(map_model::INPUT_PREFIX) {
            Some(input) => self
                .model()
                .is_some_and(|model| model.input(input).is_some()),
            None => touch == map_model::REPOSITORY_UNIT || self.stood(touch),
        }
    }

    fn required_compat(&self, line: &str) -> Option<&str> {
        required_compat(self.model()?, line)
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
    shown: Shown,
    /// Write no diagnostic: the caller only wants a declaration of a map
    /// another step has vetted and reported.
    quiet: bool,
}

impl DocumentSet {
    /// The documents of `family` under the canonical `root`, each of
    /// `named` checked to be one of them.
    fn open(
        family: Family,
        root: PathBuf,
        named: &[PathBuf],
        shown: Shown,
    ) -> Result<Self, Failure> {
        let dir = root.join(family.dir());
        let unreadable = |dir: &str, error: std::io::Error| {
            Failure::new(
                &diagnostics::UNREADABLE_DECLARATIONS,
                format!("cannot read {dir}/: {}", relative_error(&root, &error)),
                format!("{dir}/"),
                ExitClass::Findings,
            )
        };
        let mut entries =
            changelog_model::documents(&dir).map_err(|error| unreadable(family.dir(), error))?;
        let mut local = Vec::new();
        let local_dir = root.join(MAP_LOCAL);
        if family == Family::Map && local_dir.is_dir() {
            let documents = changelog_model::documents(&local_dir)
                .map_err(|error| unreadable(MAP_LOCAL, error))?;
            for document in documents {
                if document.strip_prefix(&local_dir).ok() == Some(Path::new(TOOLS_LOCK)) {
                    continue;
                }
                // The trees `relmap sources place` puts in kdlith's
                // store are schemas, not map documents.
                if document.starts_with(local_dir.join(crate::sources::STORE_DIR)) {
                    continue;
                }
                local.push(paths::shown(&root, &document));
                entries.push(document);
            }
        }
        if entries.is_empty() {
            return Err(Failure::new(
                &diagnostics::EMPTY_FAMILY,
                format!("{}/ holds no .kdl documents", family.dir()),
                format!("{}/", family.dir()),
                ExitClass::Findings,
            ));
        }
        if let Some(file) = named.iter().find(|file| !names_member(file, &entries)) {
            eprintln!(
                "relmap: {} is not a document under {}/",
                file.display(),
                family.dir()
            );
            return Err(Failure::reported(ExitClass::Usage));
        }
        Ok(Self {
            root,
            dir,
            entries,
            draft: None,
            local,
            shown,
            quiet: false,
        })
    }

    /// The map family as `document` alone, a map held in memory, over
    /// the repository at the canonical `root`; no document under `map/`
    /// or `map.local/` is read.
    fn draft(root: PathBuf, document: Source) -> Self {
        Self {
            dir: root.join(Family::Map.dir()),
            root,
            entries: Vec::new(),
            draft: Some(document),
            local: Vec::new(),
            shown: Shown::default(),
            quiet: false,
        }
    }

    /// Index the changelog family, read it whole over the indexed
    /// documents, resolve the names it uses against the map and the
    /// configuration, check its texts against the configured limits,
    /// and report every finding.
    fn changelog(&self, session: &Session<'_>) -> Result<Exit, Failure> {
        session.loaded(Facet::Index);
        let definition = self.report_loaded(changelog_schema())?;
        let index = self.index(&definition, Families::All, session.indexing())?;
        let (releases, mut found) = release_problems(&self.root, &index);
        let (rewrites, rewritten) = rewrite_problems(&self.root, &index);
        found.extend(rewritten);
        // Where each dated record is filed: no git is read, so whether
        // a change's directory is its commits' day is `refs check`'s.
        let placed = changelog_model::placement(&index);
        render_problems(&self.root, &placed);
        found.extend(placed);
        let reading = self.whole(&definition, &index)?;
        let settled = session.settled()?;
        let mapped = if self.root.join(Family::Map.dir()).is_dir() {
            Some(session.mapped()?)
        } else {
            None
        };
        let names = mapped.map(|mapped| mapped as &dyn MapNames);
        let trees = Trees::new(&self.root, &rewrites);
        let (pinned, mut crossing) = pinned(&self.root, &index);
        crossing.extend(changelog_model::links(
            &index,
            settled,
            names,
            Some(&trees),
            &pinned,
        ));
        crossing.extend(changelog_model::limits(&index, settled, &pinned));
        let lines: Option<Vec<String>> = mapped.map(|mapped| {
            mapped
                .model
                .lines()
                .map(|line| line.name.as_str().to_owned())
                .collect()
        });
        crossing.extend(
            changelog_model::Exemptions::new(
                settled,
                &self.root.join(CHANGELOG_CONFIG),
                lines.as_deref(),
            )
            .1,
        );
        crossing.sort();
        render_problems(&self.root, &crossing);
        if failed(&found) || failed(&crossing) {
            return Ok(Exit::Findings);
        }
        // The reading vetted clean is what the session reads: a later
        // verb of the same session takes it instead of indexing again.
        session.seed_changelog(Changelog {
            index,
            releases,
            rewrites,
            reading: Some(reading),
        });
        Ok(Exit::Clean)
    }

    /// Index the changelog's `families` with the run's worker count,
    /// writing the trace when it is asked for.
    fn index(
        &self,
        definition: &Definition,
        families: Families,
        indexing: &Indexing,
    ) -> Result<Index, Failure> {
        let unreadable = |what: String, at: String, error: &dyn std::fmt::Display| {
            Failure::new(
                &diagnostics::UNREADABLE_DECLARATIONS,
                format!("cannot read {what}: {}", relative_error(&self.root, error)),
                at,
                ExitClass::Findings,
            )
        };
        let index = changelog_model::index_locked(
            &self.dir,
            families,
            definition,
            &read_options(&self.root),
            indexing.jobs,
            lock_model::compat(env!("CARGO_PKG_VERSION")),
        )
        .map_err(|error| match error {
            IndexError::Walk(error) => {
                unreadable("changelog/".to_owned(), "changelog/".to_owned(), &error)
            }
            IndexError::Read { path, error } => {
                let shown = paths::shown(&self.root, &path);
                unreadable(shown.clone(), shown, &error)
            }
            IndexError::Reader(records) => {
                for record in records {
                    eprintln!("{}", relative_to(&self.root, record).render());
                }
                Failure::reported(ExitClass::Findings)
            }
            IndexError::Pool(error) => {
                eprintln!("relmap: cannot start the index workers: {error}");
                Failure::reported(ExitClass::Findings)
            }
            _ => {
                eprintln!("relmap: cannot index changelog/");
                Failure::reported(ExitClass::Findings)
            }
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
        let options = admitting(read_options(&self.root), index.entries().len());
        let read = match changelog_model::read_index(definition, options, index) {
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
            let note = format!(
                "relmap: note: {MAP_LOCAL}/ applies: {}",
                self.local.join(" ")
            );
            // Once for a session that reads the map twice.
            if self.shown.borrow_mut().insert(note.clone()) {
                eprintln!("{note}");
            }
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
    fn classified<'s>(
        &self,
        strictness: Strictness,
        settled: &dyn Fn() -> Result<&'s Settled, Failure>,
    ) -> Result<Mapped, Failure> {
        let (map, model, catalog) = self.read_map()?;
        let declared = Declarations::read(&map);
        let tree = Tree::walk(&self.root, &model, &catalog.anchor_names()).map_err(unwalkable)?;
        let areas = map_model::areas(&model, &tree);
        if areas.iter().any(|finding| finding.level() == Level::Error) {
            self.render_all(&areas);
            return Err(Failure::reported(ExitClass::Findings));
        }
        let channels: BTreeSet<String> = settled()?
            .channel_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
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
            findings.extend(map_model::rules(&model, &graph));
            findings.extend(test_findings.iter().cloned());
            // The cases relmap enumerates itself are vetted with the
            // map; a layer that does not read is reported above.
            if !test_findings
                .iter()
                .any(|finding| finding.level() == Level::Error)
            {
                let decls = run_model::convert::decls(&declared, &catalog);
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
            findings.extend(map_model::target::formulas(&model));
            findings.extend(map_model::target::packages(&model));
            findings.extend(map_model::target::contents(&model, |path| {
                self.root.join(path).is_file()
            }));
            let decls = run_model::convert::decls(&declared, &catalog);
            findings.extend(crate::deploy::vet::findings(&model, &decls));
            findings.extend(crate::built::findings(&model, &decls));
            findings.extend(crate::run::input_findings(
                &declared, &model, &index, &catalog, &self.root,
            ));
            findings.extend(run_model::commits::vet(&declared));
            findings.extend(run_model::policy::vet(&declared));
            findings.extend(run_model::committed::vet(&declared, &catalog, &index));
            findings.extend(run_model::scan::vet(&declared));
            findings.extend(run_model::comments::vet(&declared));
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
            return Err(Failure::reported(ExitClass::Findings));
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
    fn surveyed(&self) -> Result<Surveyed, Failure> {
        let (map, model, catalog) = self.read_map()?;
        let declared = Declarations::read(&map);
        let whole = Tree::whole(&self.root, &model).map_err(unwalkable)?;
        let areas = Tree::walk(&self.root, &model, &catalog.anchor_names()).map_err(unwalkable)?;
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

    /// The changelog configuration of the repository, its layers
    /// merged; the built-in core layer alone when the repository has no
    /// configuration. Only the configuration is read.
    fn settled(&self) -> Result<Settled, Failure> {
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
        changelog_model::settle(&reading).map_err(|problem| config_problem(&problem))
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
    if record.code == LIMIT_CODE {
        record.correction = past_limit(record.message.as_deref());
    }
    record
}

/// What to do about a limit of the reader's, in place of its own help:
/// that names an option of kdlith's command line, which relmap has not.
fn past_limit(message: Option<&str>) -> String {
    let of = |limit: &str| message.is_some_and(|message| message.contains(limit));
    if of("invocation count") {
        format!(
            "relmap reads any number of documents, and follows {MAX_IMPORTS} imports in one reading: import each document once, or write repeated=coalesce where an import repeats"
        )
    } else if of("import depth") {
        "relmap has no option that raises this limit: shorten the chain of imports that ends here"
            .to_owned()
    } else {
        "relmap has no option that raises this limit: bring the document within it".to_owned()
    }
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
                accept: tool.accept.clone(),
                library: tool.library.clone(),
                chosen: tool.chosen.clone(),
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

/// Why the configuration does not settle.
fn config_problem(problem: &ConfigProblem) -> Failure {
    let message = match problem {
        ConfigProblem::Unsettled(mismatch) => {
            format!("{CHANGELOG_CONFIG} does not settle: {mismatch:?}")
        }
        _ => format!("{CHANGELOG_CONFIG} settles no configuration"),
    };
    Failure::new(
        &diagnostics::UNSETTLED_CONFIG,
        message,
        CHANGELOG_CONFIG,
        ExitClass::Findings,
    )
}

/// `error` as text with the repository root left out of every path it
/// names, so a diagnostic reads the same wherever the checkout is.
fn relative_error(root: &Path, error: &dyn std::fmt::Display) -> String {
    let text = error.to_string();
    let prefix = format!("{}/", root.display());
    let text = text.replace(&prefix, "");
    text.replace(&root.display().to_string(), ".")
}

/// The failure of walking the repository's areas.
fn unwalkable(error: std::io::Error) -> Failure {
    Failure::new(
        &diagnostics::UNWALKABLE_TREE,
        format!("cannot walk the repository: {error}"),
        "the repository",
        ExitClass::Findings,
    )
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

/// A schema compiled from the embedded library, compiled once a process:
/// its sources and options are built in, so every load compiles the same
/// definition.
type Compiled = std::sync::OnceLock<Result<Definition, Vec<DiagnosticRecord>>>;

/// The changelog schema, loaded from the embedded library.
fn changelog_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
    static COMPILED: Compiled = Compiled::new();
    COMPILED.get_or_init(compile_changelog_schema).clone()
}

fn compile_changelog_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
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
    static COMPILED: Compiled = Compiled::new();
    COMPILED.get_or_init(compile_map_schema).clone()
}

fn compile_map_schema() -> Result<Definition, Vec<DiagnosticRecord>> {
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
/// may declare where `$relmap/` resolves; a manifest that declares no
/// `relmap` source, like no manifest at all, leaves it the library
/// embedded in this binary.
fn read_options(root: &Path) -> ReadOptions {
    let mut options = ReadOptions::new().with_root(root);
    let manifest = root.join(SOURCES_MANIFEST);
    let mut declared = false;
    if manifest.is_file() {
        declared = declares_library(&manifest);
        options = options.with_sources_manifest(manifest);
    }
    if declared {
        options
    } else {
        options.with_source(library::SOURCE, library::tree())
    }
}

/// `options` for a reading of `documents` documents. The reader has one
/// limit for them and their imports, 1,024 by default; here it follows
/// the documents, so only imports are bounded. Every reading that
/// follows imports takes this.
fn admitting(options: ReadOptions, documents: usize) -> ReadOptions {
    options.with_max_invocations(documents.saturating_add(MAX_IMPORTS))
}

/// Whether the sources manifest at `path` declares `source relmap`:
/// the host may not register a name the manifest declares. An unreadable
/// manifest counts as not declaring it; kdlith reports why on load.
fn declares_library(path: &Path) -> bool {
    let fits =
        std::fs::metadata(path).is_ok_and(|meta| meta.len() <= kdlith_engine::MAX_DOCUMENT_BYTES);
    let Some(text) = fits.then(|| std::fs::read_to_string(path).ok()).flatten() else {
        return false;
    };
    let mut parser = kdlith_parse::Parser::new(&text);
    let mut open: Vec<(String, usize)> = Vec::new();
    while let Ok(Some(event)) = parser.next_event() {
        match event.item {
            kdlith_parse::Event::Node { name, .. } => open.push((name.into_owned(), 0)),
            kdlith_parse::Event::Entry(entry) if entry.name.is_none() => {
                let in_sources = matches!(open.as_slice(), [(root, _), (node, _)]
                    if root == "sources" && node == "source");
                if let Some((_, arguments)) = open.last_mut() {
                    let first = *arguments == 0;
                    *arguments += 1;
                    if in_sources
                        && first
                        && matches!(&entry.value, kdlith_parse::Value::String(name) if name == library::SOURCE)
                    {
                        return true;
                    }
                }
            }
            kdlith_parse::Event::End => {
                open.pop();
            }
            _ => {}
        }
    }
    false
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
    let documents = match entries {
        Entries::Paths(paths) => paths.len(),
        Entries::Sources(sources) => sources.len(),
    };
    let reader = reader
        .with_options(admitting(options, documents))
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
