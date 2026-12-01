//! `relmap export`: changelog data for pipelines and embedding tools,
//! a changelog for readers, and the map's graph and desired state, one
//! file per selected target. It never spawns git, and one commit
//! always exports the same bytes.

mod delivery;
mod graph;
mod index;
mod markdown;
mod metadata;
mod ndjson;
mod plan;
mod refs;
mod select;
mod state;

pub(crate) use delivery::records as delivery_records;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{Index, Releases, Settled};
use serde_json::Value;

use crate::session::Session;
use crate::{Exit, vet};

use plan::{Changes, Plan, Target};
use state::Source;

/// What to export, as the command line gives it.
pub(crate) struct Args {
    pub(crate) out: PathBuf,
    pub(crate) targets: Vec<String>,
    pub(crate) include_pending: bool,
    /// The components the ndjson records are reduced to; with no
    /// `--state`, one of them also names the build whose state is
    /// computed.
    pub(crate) components: Vec<String>,
    pub(crate) direct_only: bool,
    pub(crate) state: Option<PathBuf>,
    /// The branch the export is built on, as the pipeline names it; its
    /// own ephemeral records count as its releases.
    pub(crate) branch: Option<String>,
    /// Also write each kept release to a markdown file of its own.
    pub(crate) tree: bool,
}

pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let trace = session.indexing().trace;
    let mut options = Vec::new();
    if args.include_pending {
        options.push(plan::INCLUDE_PENDING);
    }
    if args.direct_only {
        options.push(plan::DIRECT_ONLY);
    }
    if args.tree {
        options.push(plan::TREE);
    }
    let plan = match plan::plan(&args.targets, &options) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("relmap: {error}");
            return Exit::Usage;
        }
    };
    if args.direct_only && args.components.is_empty() {
        eprintln!("relmap: --direct-only needs a --component to reduce the records to");
        return Exit::Usage;
    }
    let source = match (&args.state, args.components.as_slice()) {
        (Some(file), _) => Source::File(file.clone()),
        (None, []) => Source::None,
        (None, [component]) => Source::Component(component.clone()),
        (None, _) => {
            eprintln!(
                "relmap: the state is computed for one component's build; name one --component, or give the state with --state"
            );
            return Exit::Usage;
        }
    };
    if trace {
        trace_plan(&plan, &args, &source);
    }
    let root = match session.root() {
        Ok(root) => root.clone(),
        Err(failure) => return failure.into(),
    };
    let mut written = match documents(session, &plan, &root) {
        Ok(written) => written,
        Err(exit) => return exit,
    };
    if plan.targets.iter().any(|target| !target.document()) {
        match changelog_files(session, &args, &plan, &source, trace) {
            Ok(files) => written.extend(files),
            Err(exit) => return exit,
        }
    }
    write(&args.out, written, trace)
}

/// The graph and delivery documents the plan selects, by file. A
/// document that cannot be written has said why, and then no target is
/// written.
fn documents(
    session: &Session<'_>,
    plan: &Plan,
    root: &Path,
) -> Result<Vec<(String, String)>, Exit> {
    let mut files = Vec::new();
    for target in plan.targets.iter().filter(|target| target.document()) {
        let tree = tree::block(root);
        let document = match target {
            Target::Graph => graph::document(session.mapped()?, tree),
            _ => delivery::document(session, tree).ok_or(Exit::Findings)?,
        };
        let bytes = diagnostics::json::pretty(&document).map_err(|error| {
            Exit::from(vet::unencodable(
                &format!("the {} target", target.name()),
                &error,
            ))
        })?;
        files.push((target.file().to_owned(), bytes));
    }
    Ok(files)
}

/// The changelog targets' files, by path under the output directory.
fn changelog_files(
    session: &Session<'_>,
    args: &Args,
    plan: &Plan,
    source: &Source,
    trace: bool,
) -> Result<Vec<(String, String)>, Exit> {
    let state = state::state(session, source)?;
    let filter = ndjson::Filter {
        components: args.components.iter().cloned().collect(),
        direct_only: args.direct_only,
    };
    let read = read(session, plan.changes)?;
    let branch = select::branch(&read.changelog().index, read.config, args.branch.as_deref());
    if trace {
        trace_branch(&branch);
    }
    let model = model(session, &read, plan, args.include_pending, filter, branch)?;
    let window = if plan.targets.contains(&Target::Metadata) {
        match metadata::window_size(read.config) {
            Ok(size) => size,
            Err(message) => {
                eprintln!("relmap: {message}");
                return Err(Exit::Findings);
            }
        }
    } else {
        0
    };
    if trace && !plan.targets.contains(&Target::Ndjson) {
        eprintln!("trace: export ndjson skipped");
    }
    let files = match render(plan, &model, &state, window, trace) {
        Ok(files) => files,
        Err((target, error)) => {
            return Err(vet::unencodable(&format!("the {} target", target.name()), &error).into());
        }
    };
    let mut written: Vec<(String, String)> = files
        .into_iter()
        .map(|(target, bytes)| (target.file().to_owned(), bytes))
        .collect();
    if args.tree {
        written.extend(markdown::tree(&model));
    }
    Ok(written)
}

/// Write each file under `out`.
fn write(out: &Path, written: Vec<(String, String)>, trace: bool) -> Exit {
    if let Err(error) = std::fs::create_dir_all(out) {
        eprintln!(
            "relmap: cannot create the output directory {}: {error}",
            out.display()
        );
        return Exit::Findings;
    }
    let mut exit = Exit::Clean;
    for (file, bytes) in written {
        let path = out.join(&file);
        let made = match path.parent() {
            Some(parent) => std::fs::create_dir_all(parent),
            None => Ok(()),
        };
        match made.and_then(|()| publish(&path, bytes.as_bytes())) {
            Ok(()) => {
                if trace {
                    eprintln!("trace: export wrote {file} bytes={}", bytes.len());
                }
            }
            Err(error) => {
                eprintln!("relmap: cannot write {}: {error}", path.display());
                exit = Exit::Findings;
            }
        }
    }
    exit
}

/// The committed markdown changelog of the repository at `root`, kept
/// at `path` from the root: the bytes the default selection renders,
/// with no branch and no filter, so the file reads the same on every
/// branch. Nothing spawns git.
pub(crate) fn committed(session: &Session<'_>, path: &str) -> Result<String, Exit> {
    if !inside(path) {
        eprintln!(
            "{}",
            diagnostics::render(
                diagnostics::Level::Error,
                &diagnostics::MARKDOWN_PATH_OUTSIDE_ROOT,
                &format!(
                    "markdown changelog path {path} is not a relative path inside the repository"
                ),
                "changelog/config.kdl",
                None
            )
        );
        return Err(Exit::Findings);
    }
    let plan = plan::plan(&[Target::Markdown.name().to_owned()], &[]).map_err(|error| {
        eprintln!("relmap: {error}");
        Exit::Findings
    })?;
    let read = read(session, plan.changes)?;
    let filter = ndjson::Filter {
        components: BTreeSet::new(),
        direct_only: false,
    };
    // The render is a step of another verb, so its own trace stays off.
    let model = model_traced(
        session,
        &read,
        &plan,
        false,
        filter,
        select::Branch::none(),
        false,
    )?;
    Ok(markdown::render(&model, false))
}

/// The notes of each release `wanted` names, by line and version, as
/// `relmap deploy` hands them to a deploy form: what the markdown
/// renders of the release in full, from the default selection as the
/// branch reads it, unfiltered, as data and as text. A release the
/// changelog does not hold is left out. Nothing spawns git.
pub(crate) fn release_notes(
    session: &Session<'_>,
    branch: &str,
    wanted: &BTreeSet<(String, String)>,
) -> Result<BTreeMap<(String, String), Value>, Exit> {
    let mut found = BTreeMap::new();
    if wanted.is_empty() {
        return Ok(found);
    }
    let plan = plan::plan(&[Target::Markdown.name().to_owned()], &[]).map_err(|error| {
        eprintln!("relmap: {error}");
        Exit::Findings
    })?;
    let read = read(session, plan.changes)?;
    let filter = ndjson::Filter {
        components: BTreeSet::new(),
        direct_only: false,
    };
    let branch = select::branch(&read.changelog().index, read.config, Some(branch));
    let model = model_traced(session, &read, &plan, false, filter, branch, false)?;
    let documents = ndjson::documents(model.index);
    for (line, version) in wanted {
        let kept = select::kept_of(
            &model.selection,
            model.releases,
            model.config,
            &model.branch,
            line,
            version,
        )
        .map_err(|message| {
            eprintln!("relmap: {message}");
            Exit::Findings
        })?;
        if let Some(kept) = kept {
            found.insert(
                (line.clone(), version.clone()),
                markdown::notes(&model, &documents, &kept),
            );
        }
    }
    Ok(found)
}

/// Whether `path` names a file under the root: relative, with no `..`.
fn inside(path: &str) -> bool {
    let path = Path::new(path);
    path.file_name().is_some()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// The changelog as an export reads it, with the rewrite index and the
/// settled configuration: every family vetted when change records are
/// written; otherwise every family but the change records, of which
/// only the commit refs are scanned.
struct Read<'s> {
    root: &'s PathBuf,
    config: &'s Settled,
    changelog: Held<'s>,
    scanned: Option<refs::Scanned>,
}

/// The session's whole changelog, or one read without change records,
/// which the session does not keep.
enum Held<'s> {
    Session(&'s vet::Changelog),
    Own(Box<vet::Changelog>),
}

impl Read<'_> {
    fn changelog(&self) -> &vet::Changelog {
        match &self.changelog {
            Held::Session(changelog) => changelog,
            Held::Own(changelog) => changelog,
        }
    }
}

/// The changelog as `changes` asks for it: the session's whole one when
/// change bodies are written, or when the session holds it already;
/// else one read without them.
fn read<'s>(session: &'s Session<'_>, changes: Changes) -> Result<Read<'s>, Exit> {
    let root = session.root()?;
    let config = session.settled()?;
    let changes = if session.holds_changelog() {
        Changes::Bodies
    } else {
        changes
    };
    let (changelog, scanned) = match changes {
        Changes::Bodies => (Held::Session(session.changelog()?), None),
        Changes::Refs => {
            let scanned = refs::scan(root).map_err(|message| {
                eprintln!("relmap: {message}");
                Exit::Findings
            })?;
            let mut facts = changelog_model::ChangeFacts::default();
            for (slug, refs) in &scanned.refs {
                if let Some(date) = scanned.dates.get(slug) {
                    facts.insert(slug, date, refs);
                }
            }
            let owned = vet::without_changes(session, &facts)?;
            undeclared_changes(&owned.releases, &scanned)?;
            if session.indexing().trace {
                eprintln!(
                    "trace: export changes refs-only documents={}",
                    scanned.documents
                );
            }
            (Held::Own(Box::new(owned)), Some(scanned))
        }
    };
    Ok(Read {
        root,
        config,
        changelog,
        scanned,
    })
}

/// The documents were read one by one, so nothing has checked that the
/// changes each release record names are declared; a release naming
/// one no change record declares fails the export.
fn undeclared_changes(releases: &Releases, scanned: &refs::Scanned) -> Result<(), Exit> {
    let mut missing = false;
    for (line, records) in releases.lines() {
        for release in records {
            for slug in release.includes().iter().chain(release.deferred()) {
                if !scanned.refs.contains_key(slug) {
                    eprintln!(
                        "relmap: release {line} {} names change {slug}, which no change record declares",
                        release.version()
                    );
                    missing = true;
                }
            }
        }
    }
    if missing { Err(Exit::Findings) } else { Ok(()) }
}

/// The selection every target reads, built as far as the plan needs
/// it: the default record set and each change's commits always; the
/// components each change reaches only for ndjson; pending changes
/// only when asked for.
pub(crate) struct Model<'r> {
    root: &'r Path,
    index: &'r Index,
    config: &'r Settled,
    releases: &'r Releases,
    selection: select::Selection<'r>,
    commits: BTreeMap<String, Vec<select::Resolved>>,
    dates: BTreeMap<String, String>,
    pending: BTreeSet<String>,
    include_pending: bool,
    pinned: select::Pinned,
    walked: BTreeMap<String, Vec<select::Reached>>,
    filter: ndjson::Filter,
    branch: select::Branch,
}

fn model<'r>(
    session: &Session<'_>,
    read: &'r Read<'_>,
    plan: &Plan,
    include_pending: bool,
    filter: ndjson::Filter,
    branch: select::Branch,
) -> Result<Model<'r>, Exit> {
    let trace = session.indexing().trace;
    model_traced(session, read, plan, include_pending, filter, branch, trace)
}

fn model_traced<'r>(
    session: &Session<'_>,
    read: &'r Read<'_>,
    plan: &Plan,
    include_pending: bool,
    filter: ndjson::Filter,
    branch: select::Branch,
    trace: bool,
) -> Result<Model<'r>, Exit> {
    let root = read.root;
    let changelog = read.changelog();
    let (index, releases, rewrites) = (&changelog.index, &changelog.releases, &changelog.rewrites);
    let selection = select::select(releases, read.config, &branch).map_err(|message| {
        eprintln!("relmap: {message}");
        Exit::Findings
    })?;
    let (commits, dates) = match &read.scanned {
        Some(scanned) => (
            select::commits(&scanned.refs, rewrites),
            scanned.dates.clone(),
        ),
        None => (
            select::commits(&select::written_refs(index), rewrites),
            select::change_dates(index),
        ),
    };
    let pending = if include_pending {
        select::pending(index, releases, read.config, &branch).map_err(|message| {
            eprintln!("relmap: {message}");
            Exit::Findings
        })?
    } else {
        Default::default()
    };
    // The markdown reads the pinned reach only to filter by component.
    let reach = plan.targets.contains(&Target::Ndjson)
        || (plan.targets.contains(&Target::Markdown) && !filter.components.is_empty());
    let needs_map = !filter.components.is_empty() || !pending.is_empty();
    let mapped = if reach && needs_map {
        Some(session.mapped()?)
    } else {
        None
    };
    if let Some(mapped) = mapped {
        let known: BTreeSet<&str> = mapped
            .classified
            .components()
            .map(|(path, _)| path)
            .collect();
        if let Some(unknown) = filter
            .components
            .iter()
            .find(|c| !known.contains(c.as_str()))
        {
            eprintln!("relmap: {unknown} is not a component of the map");
            return Err(Exit::Usage);
        }
    }
    let (pinned, walked) = if reach {
        let pinned = select::pinned(root).map_err(|message| {
            eprintln!("relmap: {message}");
            Exit::Findings
        })?;
        let walked = match mapped {
            Some(mapped) if !pending.is_empty() => {
                let declared = session.declared()?;
                select::walked(mapped, declared, &pending).map_err(|message| {
                    eprintln!("relmap: {message}");
                    Exit::Findings
                })?
            }
            _ => Default::default(),
        };
        (pinned, walked)
    } else {
        Default::default()
    };
    let model = Model {
        root,
        index,
        config: read.config,
        releases,
        selection,
        commits,
        dates,
        pending,
        include_pending,
        pinned,
        walked,
        filter,
        branch,
    };
    if trace {
        trace_model(&model, plan.targets.contains(&Target::Ndjson));
    }
    Ok(model)
}

fn trace_model(model: &Model<'_>, reach: bool) {
    let (selection, commits, pending) = (&model.selection, &model.commits, &model.pending);
    for (line, chosen) in &selection.lines {
        eprintln!(
            "trace: export current {line} {}",
            chosen.current.map_or("none", |release| release.version())
        );
        for kept in &chosen.kept {
            let changes: Vec<&str> = kept.changes.iter().map(String::as_str).collect();
            eprintln!(
                "trace: export keeps {line} {} stable={} current={} changes={}",
                kept.release.version(),
                kept.stable,
                kept.current,
                changes.join(",")
            );
            if reach {
                let key = (line.clone(), kept.release.version().to_owned());
                for slug in &kept.changes {
                    let found = model
                        .pinned
                        .reach
                        .get(&key)
                        .and_then(|changes| changes.get(slug));
                    for reached in found.into_iter().flatten() {
                        eprintln!(
                            "trace: export reach {line} {} {slug} {} via {}",
                            kept.release.version(),
                            reached.component,
                            reached.via.join(" ")
                        );
                    }
                }
            }
        }
    }
    for (slug, refs) in commits {
        for resolved in refs {
            let via = match &resolved.via {
                changelog_model::Via::Replace(records) => format!("replace {}", records.join(",")),
                changelog_model::Via::Fallback { record, .. } => format!("fallback {record}"),
                _ => "as-written".to_owned(),
            };
            eprintln!(
                "trace: export commit {slug} {} -> {} ({via})",
                resolved.raw, resolved.commit
            );
        }
        eprintln!(
            "trace: export commits {slug} {}",
            select::distinct(refs).join(",")
        );
    }
    if !pending.is_empty() {
        let names: Vec<&str> = pending.iter().map(String::as_str).collect();
        eprintln!("trace: export pending {}", names.join(","));
    }
    if reach {
        for (slug, reached) in &model.walked {
            for one in reached {
                eprintln!(
                    "trace: export reach pending {slug} {} via {}",
                    one.component,
                    one.via.join(" ")
                );
            }
        }
    }
}

fn trace_branch(branch: &select::Branch) {
    let Some(name) = &branch.name else { return };
    let owned: Vec<String> = branch
        .owned
        .iter()
        .map(|(line, version)| format!("{line}@{version}"))
        .collect();
    eprintln!("trace: export branch {name} owns={}", owned.join(","));
}

fn trace_plan(plan: &Plan, args: &Args, source: &Source) {
    let targets: Vec<&str> = plan.targets.iter().map(|target| target.name()).collect();
    eprintln!(
        "trace: export plan targets={} changes={} pending={} state={}",
        targets.join(","),
        plan.changes.word(),
        if args.include_pending { "yes" } else { "no" },
        source.word()
    );
}

/// Each planned target's file contents. The index is computed from
/// the very ndjson bytes written beside it, so its ranges and hash
/// describe that file.
fn render(
    plan: &Plan,
    model: &Model<'_>,
    state: &Value,
    window: usize,
    trace: bool,
) -> Result<Vec<(Target, String)>, (Target, diagnostics::json::EncodeError)> {
    let ndjson = if plan.targets.contains(&Target::Ndjson) {
        Some(ndjson::render(model, state).map_err(|error| (Target::Ndjson, error))?)
    } else {
        None
    };
    let mut files = Vec::new();
    for target in &plan.targets {
        let bytes = match (target, &ndjson) {
            (Target::Ndjson, Some(bytes)) => Ok(bytes.clone()),
            (Target::Ndjson, None) => ndjson::render(model, state),
            (Target::Index, Some(bytes)) => index::render(bytes),
            (Target::Index, None) => {
                ndjson::render(model, state).and_then(|bytes| index::render(&bytes))
            }
            (Target::Metadata, _) => metadata::render(model, state, window),
            (Target::Markdown, _) => Ok(markdown::render(model, trace)),
            (Target::Graph | Target::Delivery, _) => continue,
        }
        .map_err(|error| (*target, error))?;
        files.push((*target, bytes));
    }
    Ok(files)
}

/// Write `bytes` to `path` through a temporary sibling and a rename,
/// so a reader never sees half a file.
fn publish(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::paths::write_replacing(path, bytes)
}
