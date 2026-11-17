//! `relmap map [--check]`: the per-version files and the configured
//! markdown changelog, regenerated from the map, the changelog and the
//! commit graph. A run writes only changed files and deletes orphans;
//! `--check` writes nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_kdl::ItemKind;
use changelog_model::{Family, Index};
use diagnostics::{Code, Level};
use release_model::{Inputs, LEGACY_PINS_DIR, PINS_DIR, Pins};

use crate::vet;
use crate::{Exit, Indexing, export};

/// What to do, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) check: bool,
    pub(crate) indexing: &'a Indexing,
}

/// How one version file stands against what the changelog derives.
enum Drift {
    Stale,
    Missing,
    Orphaned,
    /// Current, but at the place version files had before they moved
    /// beside the changelog (the path it is at).
    Moved(String),
}

pub(crate) fn run(args: Args) -> Exit {
    let plan = match plan(args.root.clone(), args.indexing) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    let markdown = match plan.markdown(args.indexing) {
        Ok(markdown) => markdown,
        Err(exit) => return exit,
    };
    if args.check {
        return check(&plan.wanted, &plan.drift, markdown.as_ref());
    }
    if let Err(exit) = write(&plan.root, &plan.wanted, &plan.drift, &plan.legacy) {
        return exit;
    }
    let Some(markdown) = markdown else {
        return Exit::Clean;
    };
    match markdown.apply() {
        Ok(touched) => {
            let verb = if touched.is_empty() {
                "unchanged"
            } else {
                "written"
            };
            println!("map: markdown {} {verb}", markdown.path);
            Exit::Clean
        }
        Err(exit) => exit,
    }
}

/// The committed markdown changelog against what the changelog renders.
pub(crate) struct Markdown {
    root: PathBuf,
    path: String,
    bytes: String,
    drift: Option<Drift>,
}

impl Markdown {
    /// Write the file when its bytes differ, through a temporary sibling
    /// and a rename; the paths touched, from the root.
    pub(crate) fn apply(&self) -> Result<Vec<String>, Exit> {
        if self.drift.is_none() {
            return Ok(Vec::new());
        }
        match replace(&self.root.join(&self.path), self.bytes.as_bytes()) {
            Ok(()) => {
                println!("wrote {}", self.path);
                Ok(vec![self.path.clone()])
            }
            Err(error) => {
                eprintln!("relmap: cannot update {}: {error}", self.path);
                Err(Exit::Findings)
            }
        }
    }
}

/// The markdown changelog kept at `path` rendered and compared with
/// the written file.
fn markdown(root: &Path, path: &str, indexing: &Indexing) -> Result<Markdown, Exit> {
    let bytes = export::committed(root, path, indexing)?;
    let path = path.to_owned();
    let drift = match std::fs::read(root.join(&path)) {
        Ok(written) if written == bytes.as_bytes() => None,
        Ok(_) => Some(Drift::Stale),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Drift::Missing),
        Err(error) => {
            report(
                &diagnostics::UNREADABLE_RELEASE_FILE,
                &format!("cannot read {path}: {error}"),
                &path,
            );
            return Err(Exit::Findings);
        }
    };
    Ok(Markdown {
        root: root.to_path_buf(),
        path,
        bytes,
        drift,
    })
}

/// What a regeneration would do: every file the changelog derives,
/// with its bytes, and how each written file differs from it.
pub(crate) struct Plan {
    root: PathBuf,
    wanted: BTreeMap<String, String>,
    drift: BTreeMap<String, Drift>,
    /// Each version file still at the old place: its new path, its
    /// path now.
    legacy: BTreeMap<String, String>,
    /// Where the configuration keeps the markdown changelog, if it does.
    markdown: Option<String>,
}

impl Plan {
    /// Whether every written file already matches.
    pub(crate) fn current(&self) -> bool {
        self.drift.is_empty()
    }

    /// Write the stale and missing files and delete the orphans, one
    /// line each and a summary; the paths touched, from the root.
    pub(crate) fn apply(&self) -> Result<Vec<String>, Exit> {
        write(&self.root, &self.wanted, &self.drift, &self.legacy)
    }

    /// The configured markdown changelog rendered in memory and compared
    /// with the written file; `None`, reading nothing more, when the
    /// configuration keeps no such file.
    pub(crate) fn markdown(&self, indexing: &Indexing) -> Result<Option<Markdown>, Exit> {
        let Some(path) = &self.markdown else {
            return Ok(None);
        };
        markdown(&self.root, path, indexing).map(Some)
    }
}

/// Derive every per-version file of the repository at `root` and
/// compare it with what is written; every finding is reported, and a
/// sealed release's orphan refuses the plan.
pub(crate) fn plan(root: Option<PathBuf>, indexing: &Indexing) -> Result<Plan, Exit> {
    let (root, index, rewrites) = vet::rewritten(root, indexing)?;
    let settled = vet::settled(Some(root.clone()))?;
    let mapped = vet::classified(Some(root.clone()))?;
    let (resolution, ancestry) = match release_model::read_ancestry(&root, &index, &rewrites) {
        Ok(read) => read,
        Err(error) => {
            eprintln!("relmap: {error}");
            return Err(Exit::Findings);
        }
    };
    let pins = match Pins::read(&root) {
        Ok(pins) => pins,
        Err(message) => {
            report(&diagnostics::UNREADABLE_RELEASE_FILE, &message, PINS_DIR);
            return Err(Exit::Findings);
        }
    };
    let derived = release_model::derive(&Inputs {
        root: &root,
        model: &mapped.model,
        classified: &mapped.classified,
        identities: &mapped.identities,
        graph: &mapped.graph,
        index: &index,
        config: &settled,
        resolution: &resolution,
        ancestry: &ancestry,
        pins: &pins,
    });
    if !derived.problems.is_empty() {
        for problem in &derived.problems {
            report(
                &diagnostics::UNDERIVABLE_RELEASE,
                &format!(
                    "release {} derives no version files: {}",
                    problem.release, problem.message
                ),
                &problem.release,
            );
        }
        return Err(Exit::Findings);
    }
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for record in &derived.records {
        wanted.insert(record.file(), vet::rendered(record)?);
    }
    let present = match present(&root) {
        Ok(present) => present,
        Err(message) => {
            report(&diagnostics::UNREADABLE_RELEASE_FILE, &message, PINS_DIR);
            return Err(Exit::Findings);
        }
    };
    let mut drift: BTreeMap<String, Drift> = BTreeMap::new();
    for (file, text) in &wanted {
        match present.get(file) {
            Some(held) if held.bytes == text.as_bytes() => {
                if let Some(old) = &held.legacy {
                    drift.insert(file.clone(), Drift::Moved(old.clone()));
                }
            }
            Some(_) => {
                drift.insert(file.clone(), Drift::Stale);
            }
            None => {
                drift.insert(file.clone(), Drift::Missing);
            }
        }
    }
    let sealed = sealed_records(&index, &root);
    let mut refused = false;
    for (file, held) in present
        .iter()
        .filter(|(file, _)| !wanted.contains_key(*file))
    {
        let file = held.legacy.as_ref().unwrap_or(file);
        let release = release_of(&root, file);
        if let Some(release) = release.as_ref().filter(|release| sealed.contains(*release)) {
            report(
                &diagnostics::SEALED_RELEASE_FILE_ORPHANED,
                &format!(
                    "version file {file} names sealed release {release}, which no longer derives it; a sealed release's version files are never deleted"
                ),
                file,
            );
            refused = true;
        }
        drift.insert(file.clone(), Drift::Orphaned);
    }
    if refused {
        return Err(Exit::Findings);
    }
    let legacy = present
        .iter()
        .filter_map(|(file, held)| Some((file.clone(), held.legacy.clone()?)))
        .collect();
    Ok(Plan {
        root,
        wanted,
        drift,
        legacy,
        markdown: settled.markdown_path().map(str::to_owned),
    })
}

/// Report every difference; any one fails the run.
fn check(
    wanted: &BTreeMap<String, String>,
    drift: &BTreeMap<String, Drift>,
    markdown: Option<&Markdown>,
) -> Exit {
    for (file, kind) in drift {
        let (code, message) = match kind {
            Drift::Stale => (
                &diagnostics::STALE_RELEASE_FILE,
                format!("version file {file} differs from what the changelog derives"),
            ),
            Drift::Missing => (
                &diagnostics::MISSING_RELEASE_FILE,
                format!("version file {file} is derived but not written"),
            ),
            Drift::Orphaned => (
                &diagnostics::ORPHANED_RELEASE_FILE,
                format!("version file {file} is written but no release derives it"),
            ),
            Drift::Moved(old) => (
                &diagnostics::STALE_RELEASE_FILE,
                format!(
                    "version file {old} lies where version files were kept before {PINS_DIR}/; it belongs at {file}"
                ),
            ),
        };
        report(code, &format!("{message}; run relmap map"), file);
    }
    let mut differ = drift.len();
    let mut kept = String::new();
    if let Some(markdown) = markdown {
        let path = &markdown.path;
        match markdown.drift {
            Some(Drift::Missing) => report(
                &diagnostics::MISSING_MARKDOWN_CHANGELOG,
                &format!("markdown changelog {path} is configured but not written; run relmap map"),
                path,
            ),
            Some(_) => report(
                &diagnostics::STALE_MARKDOWN_CHANGELOG,
                &format!(
                    "markdown changelog {path} differs from what the changelog renders; run relmap map"
                ),
                path,
            ),
            None => {}
        }
        differ += usize::from(markdown.drift.is_some());
        kept = format!(" markdown={path}");
    }
    let verdict = if differ == 0 { "ok" } else { "failed" };
    println!(
        "{verdict}: map --check records={} differ={differ}{kept}",
        wanted.len(),
    );
    if differ == 0 {
        Exit::Clean
    } else {
        Exit::Findings
    }
}

/// Write each stale or missing file through a temporary sibling and a
/// rename, and delete each orphan; the paths touched.
fn write(
    root: &Path,
    wanted: &BTreeMap<String, String>,
    drift: &BTreeMap<String, Drift>,
    legacy: &BTreeMap<String, String>,
) -> Result<Vec<String>, Exit> {
    let mut written = 0usize;
    let mut deleted = 0usize;
    let mut moved = 0usize;
    let mut touched = Vec::new();
    for (file, kind) in drift {
        let path = root.join(file);
        // A file at the old place is written at the new one and taken
        // from the old.
        let old = legacy.get(file);
        let done = match kind {
            Drift::Stale | Drift::Missing => {
                written += 1;
                replace(&path, wanted[file].as_bytes())
                    .and_then(|()| old.map_or(Ok(()), |old| remove(&root.join(old))))
                    .map(|()| "wrote".to_owned())
            }
            Drift::Moved(old) => {
                moved += 1;
                replace(&path, wanted[file].as_bytes())
                    .and_then(|()| remove(&root.join(old)))
                    .map(|()| format!("moved {old} to"))
            }
            Drift::Orphaned => {
                deleted += 1;
                let at = old.map_or(path, |old| root.join(old));
                remove(&at).map(|()| "deleted".to_owned())
            }
        };
        let shown = match (kind, old) {
            (Drift::Orphaned, Some(old)) => old.clone(),
            _ => file.clone(),
        };
        match done {
            Ok(verb) => println!("{verb} {shown}"),
            Err(error) => {
                eprintln!("relmap: cannot update {shown}: {error}");
                return Err(Exit::Findings);
            }
        }
        touched.push(shown.clone());
        if let Some(old) = old
            && *old != shown
        {
            touched.push(old.clone());
        }
    }
    // What is left at the old place is a copy of a file the new place
    // holds; the old place goes once it holds nothing.
    if let Ok(copies) = files_under(root, LEGACY_PINS_DIR) {
        for old in copies.keys() {
            let file = format!("{PINS_DIR}{}", &old[LEGACY_PINS_DIR.len()..]);
            if root.join(&file).is_file() && remove(&root.join(old)).is_ok() {
                println!("deleted {old}");
                touched.push(old.clone());
            }
        }
    }
    let mut dir = root.join(LEGACY_PINS_DIR);
    while dir != root && std::fs::remove_dir(&dir).is_ok() {
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => break,
        }
    }
    let moves = if moved > 0 {
        format!(" moved={moved}")
    } else {
        String::new()
    };
    println!(
        "map: records={} written={written} deleted={deleted}{moves} unchanged={}",
        wanted.len(),
        wanted.len() - written - moved
    );
    Ok(touched)
}

fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".relmap-tmp");
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// Delete `path`, and its component directory once it is empty.
fn remove(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)?;
    if let Some(parent) = path.parent()
        && std::fs::read_dir(parent)?.next().is_none()
    {
        std::fs::remove_dir(parent)?;
    }
    Ok(())
}

/// One written version file.
struct Held {
    bytes: Vec<u8>,
    /// Where it lies when that is the old place.
    legacy: Option<String>,
}

/// Every version file under the root, by the path from the root it
/// belongs at; one still at the old place says where it is. A file at
/// both places is the new one; the old copy is an orphan of the old
/// place, removed with it.
fn present(root: &Path) -> Result<BTreeMap<String, Held>, String> {
    let mut found: BTreeMap<String, Held> = files_under(root, PINS_DIR)?
        .into_iter()
        .map(|(file, bytes)| {
            (
                file,
                Held {
                    bytes,
                    legacy: None,
                },
            )
        })
        .collect();
    for (old, bytes) in files_under(root, LEGACY_PINS_DIR)? {
        let file = format!("{PINS_DIR}{}", &old[LEGACY_PINS_DIR.len()..]);
        if found.contains_key(&file) {
            continue;
        }
        found.insert(
            file,
            Held {
                bytes,
                legacy: Some(old),
            },
        );
    }
    Ok(found)
}

/// Every version file under `at`, by its path from the root.
fn files_under(root: &Path, at: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut found = BTreeMap::new();
    let dir = root.join(at);
    let components = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(format!("cannot read {at}: {error}")),
    };
    for component in components {
        let component = component.map_err(|error| format!("cannot read {at}: {error}"))?;
        if !component.path().is_dir() {
            continue;
        }
        let key = component.file_name().to_string_lossy().into_owned();
        let files = std::fs::read_dir(component.path())
            .map_err(|error| format!("cannot read {at}/{key}: {error}"))?;
        for file in files {
            let file = file.map_err(|error| format!("cannot read {at}/{key}: {error}"))?;
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") {
                continue;
            }
            let shown = format!("{at}/{key}/{name}");
            let bytes = std::fs::read(file.path())
                .map_err(|error| format!("cannot read {shown}: {error}"))?;
            found.insert(shown, bytes);
        }
    }
    Ok(found)
}

/// The path from the root of every sealed release record.
fn sealed_records(index: &Index, root: &Path) -> BTreeSet<String> {
    let mut sealed = BTreeSet::new();
    for entry in index.entries() {
        if entry.family() != Family::Releases {
            continue;
        }
        for value in entry.values() {
            if let ItemKind::Release(record) = value
                && record.sealed.is_some()
            {
                sealed.insert(crate::paths::shown(root, entry.path()));
            }
        }
    }
    sealed
}

/// The release record a written version file names.
fn release_of(root: &Path, file: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join(file)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value["release"].as_str().map(str::to_owned)
}

fn report(code: &Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}
