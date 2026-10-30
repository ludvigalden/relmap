//! `relmap map [--check]`: the per-version files regenerated from the
//! map, the changelog and the commit graph. A run writes only changed
//! files and deletes orphans; `--check` writes nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{Family, Index};
use changelog_proc::ItemKind;
use diagnostics::{Code, Level};
use release_model::{Inputs, PINS_DIR, Pins};

use crate::vet;
use crate::{Exit, Indexing};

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
}

pub(crate) fn run(args: Args) -> Exit {
    let plan = match plan(args.root.clone(), args.indexing) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    if args.check {
        return check(&plan.wanted, &plan.drift);
    }
    match write(&plan.root, &plan.wanted, &plan.drift) {
        Ok(_) => Exit::Clean,
        Err(exit) => exit,
    }
}

/// What a regeneration would do: every file the changelog derives,
/// with its bytes, and how each written file differs from it.
pub(crate) struct Plan {
    root: PathBuf,
    wanted: BTreeMap<String, String>,
    drift: BTreeMap<String, Drift>,
}

impl Plan {
    /// Whether every written file already matches.
    pub(crate) fn current(&self) -> bool {
        self.drift.is_empty()
    }

    /// Write the stale and missing files and delete the orphans, one
    /// line each and a summary; the paths touched, from the root.
    pub(crate) fn apply(&self) -> Result<Vec<String>, Exit> {
        write(&self.root, &self.wanted, &self.drift)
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
    let wanted: BTreeMap<String, String> = derived
        .records
        .iter()
        .map(|record| (record.file(), record.render()))
        .collect();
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
            Some(bytes) if bytes == text.as_bytes() => {}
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
    for file in present.keys().filter(|file| !wanted.contains_key(*file)) {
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
    Ok(Plan {
        root,
        wanted,
        drift,
    })
}

/// Report every difference; any one fails the run.
fn check(wanted: &BTreeMap<String, String>, drift: &BTreeMap<String, Drift>) -> Exit {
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
        };
        report(code, &format!("{message}; run relmap map"), file);
    }
    let verdict = if drift.is_empty() { "ok" } else { "failed" };
    println!(
        "{verdict}: map --check records={} differ={}",
        wanted.len(),
        drift.len()
    );
    if drift.is_empty() {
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
) -> Result<Vec<String>, Exit> {
    let mut written = 0usize;
    let mut deleted = 0usize;
    let mut touched = Vec::new();
    for (file, kind) in drift {
        let path = root.join(file);
        let done = match kind {
            Drift::Stale | Drift::Missing => {
                written += 1;
                replace(&path, wanted[file].as_bytes()).map(|()| "wrote")
            }
            Drift::Orphaned => {
                deleted += 1;
                remove(&path).map(|()| "deleted")
            }
        };
        match done {
            Ok(verb) => println!("{verb} {file}"),
            Err(error) => {
                eprintln!("relmap: cannot update {file}: {error}");
                return Err(Exit::Findings);
            }
        }
        touched.push(file.clone());
    }
    println!(
        "map: records={} written={written} deleted={deleted} unchanged={}",
        wanted.len(),
        wanted.len() - written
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

/// Every version file under the root, by its path from the root.
fn present(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut found = BTreeMap::new();
    let dir = root.join(PINS_DIR);
    let components = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(format!("cannot read {PINS_DIR}: {error}")),
    };
    for component in components {
        let component = component.map_err(|error| format!("cannot read {PINS_DIR}: {error}"))?;
        if !component.path().is_dir() {
            continue;
        }
        let key = component.file_name().to_string_lossy().into_owned();
        let files = std::fs::read_dir(component.path())
            .map_err(|error| format!("cannot read {PINS_DIR}/{key}: {error}"))?;
        for file in files {
            let file = file.map_err(|error| format!("cannot read {PINS_DIR}/{key}: {error}"))?;
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") {
                continue;
            }
            let shown = format!("{PINS_DIR}/{key}/{name}");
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
