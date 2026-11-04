//! `relmap export`: changelog data for pipelines and embedding tools,
//! one file per selected target. It never spawns git, and one commit
//! always exports the same bytes.

mod encode;
mod index;
mod metadata;
mod ndjson;
mod plan;
mod refs;
mod select;
mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{Index, Releases, Rewrites, Settled};
use serde_json::Value;

use crate::{Exit, Indexing, vet};

use plan::{Changes, Plan, Target};
use state::Source;

/// The shape version every export file carries.
const SCHEMA: u32 = 1;

/// What to export, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) out: PathBuf,
    pub(crate) targets: Vec<String>,
    pub(crate) include_pending: bool,
    /// The components the ndjson records are reduced to; with no
    /// `--state`, one of them also names the build whose state is
    /// computed.
    pub(crate) components: Vec<String>,
    pub(crate) direct_only: bool,
    pub(crate) state: Option<PathBuf>,
    pub(crate) indexing: &'a Indexing,
}

pub(crate) fn run(args: Args<'_>) -> Exit {
    let mut options = Vec::new();
    if args.include_pending {
        options.push(plan::INCLUDE_PENDING);
    }
    if args.direct_only {
        options.push(plan::DIRECT_ONLY);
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
    if args.indexing.trace {
        trace_plan(&plan, &args, &source);
    }
    let root = args.root.unwrap_or_else(|| PathBuf::from("."));
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("relmap: cannot open root {}: {error}", root.display());
            return Exit::Usage;
        }
    };
    let state = match state::state(&source, &root, args.indexing) {
        Ok(state) => state,
        Err(exit) => return exit,
    };
    let filter = ndjson::Filter {
        components: args.components.iter().cloned().collect(),
        direct_only: args.direct_only,
    };
    let read = match read(&root, plan.changes, args.indexing) {
        Ok(read) => read,
        Err(exit) => return exit,
    };
    let model = match model(&read, &plan, args.include_pending, filter, args.indexing) {
        Ok(model) => model,
        Err(exit) => return exit,
    };
    let window = if plan.targets.contains(&Target::Metadata) {
        match metadata::window_size(&read.config) {
            Ok(size) => size,
            Err(message) => {
                eprintln!("relmap: {message}");
                return Exit::Findings;
            }
        }
    } else {
        0
    };
    if args.indexing.trace && !plan.targets.contains(&Target::Ndjson) {
        eprintln!("trace: export ndjson skipped");
    }
    let files = match render(&plan, &model, &state, window) {
        Ok(files) => files,
        Err((target, error)) => {
            eprintln!(
                "relmap: cannot encode the {} target: {error}",
                target.name()
            );
            return Exit::Findings;
        }
    };
    if let Err(error) = std::fs::create_dir_all(&args.out) {
        eprintln!(
            "relmap: cannot create the output directory {}: {error}",
            args.out.display()
        );
        return Exit::Findings;
    }
    let mut exit = Exit::Clean;
    for (target, bytes) in files {
        let path = args.out.join(target.file());
        match publish(&path, bytes.as_bytes()) {
            Ok(()) => {
                if args.indexing.trace {
                    eprintln!(
                        "trace: export wrote {} bytes={}",
                        target.file(),
                        bytes.len()
                    );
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

/// The changelog as an export reads it, with the rewrite index and the
/// settled configuration: every family vetted when change records are
/// written; otherwise every family but the change records, of which
/// only the commit refs are scanned.
struct Read {
    root: PathBuf,
    index: Index,
    rewrites: Rewrites,
    config: Settled,
    releases: Releases,
    scanned: Option<refs::Scanned>,
}

fn read(root: &Path, changes: Changes, indexing: &Indexing) -> Result<Read, Exit> {
    let (root, index, releases, rewrites, scanned) = match changes {
        Changes::Bodies => {
            let (root, index, rewrites) = vet::rewritten(Some(root.to_path_buf()), indexing)?;
            let (releases, _) = changelog_model::releases(&index);
            (root, index, releases, rewrites, None)
        }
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
            let (root, index, releases, rewrites) =
                vet::without_changes(Some(root.to_path_buf()), &facts, indexing)?;
            undeclared_changes(&releases, &scanned)?;
            if indexing.trace {
                eprintln!(
                    "trace: export changes refs-only documents={}",
                    scanned.documents
                );
            }
            (root, index, releases, rewrites, Some(scanned))
        }
    };
    let config = vet::settled(Some(root.clone()))?;
    Ok(Read {
        root,
        index,
        rewrites,
        config,
        releases,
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
    selection: select::Selection<'r>,
    commits: BTreeMap<String, Vec<select::Resolved>>,
    dates: BTreeMap<String, String>,
    pending: BTreeSet<String>,
    include_pending: bool,
    pinned: select::Pinned,
    walked: BTreeMap<String, Vec<select::Reached>>,
    filter: ndjson::Filter,
}

fn model<'r>(
    read: &'r Read,
    plan: &Plan,
    include_pending: bool,
    filter: ndjson::Filter,
    indexing: &Indexing,
) -> Result<Model<'r>, Exit> {
    let root = &read.root;
    let selection = select::select(&read.releases, &read.config).map_err(|message| {
        eprintln!("relmap: {message}");
        Exit::Findings
    })?;
    let (commits, dates) = match &read.scanned {
        Some(scanned) => (
            select::commits(&scanned.refs, &read.rewrites),
            scanned.dates.clone(),
        ),
        None => (
            select::commits(&select::written_refs(&read.index), &read.rewrites),
            select::change_dates(&read.index),
        ),
    };
    let pending = if include_pending {
        select::pending(&read.index, &read.releases, &read.config)
    } else {
        Default::default()
    };
    let needs_map = !filter.components.is_empty() || !pending.is_empty();
    let mapped = if plan.targets.contains(&Target::Ndjson) && needs_map {
        Some(vet::classified(Some(root.clone()))?)
    } else {
        None
    };
    if let Some(mapped) = &mapped {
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
    let (pinned, walked) = if plan.targets.contains(&Target::Ndjson) {
        let pinned = select::pinned(root).map_err(|message| {
            eprintln!("relmap: {message}");
            Exit::Findings
        })?;
        let walked = match &mapped {
            Some(mapped) if !pending.is_empty() => {
                let declared = vet::declared(Some(root.clone()), indexing)?;
                select::walked(mapped, &declared, &pending).map_err(|message| {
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
        index: &read.index,
        config: &read.config,
        selection,
        commits,
        dates,
        pending,
        include_pending,
        pinned,
        walked,
        filter,
    };
    if indexing.trace {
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

fn trace_plan(plan: &Plan, args: &Args<'_>, source: &Source) {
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
) -> Result<Vec<(Target, String)>, (Target, encode::EncodeError)> {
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
        }
        .map_err(|error| (*target, error))?;
        files.push((*target, bytes));
    }
    Ok(files)
}

/// Write `bytes` to `path` through a temporary sibling and a rename,
/// so a reader never sees half a file.
fn publish(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".relmap-tmp");
    let temporary = PathBuf::from(temporary);
    let written =
        std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}
