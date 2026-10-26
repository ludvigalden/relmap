//! `relmap vet map|changelog`. A family is always read whole, so identity
//! and reference checks span every document even when one is named.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kdlith_diagnostic::{DiagnosticRecord, ExitStatus};
use kdlith_engine::{
    CheckScope, Definition, Extensions, LAYERED, Layered, ReadOptions, SourceTree, TypedReader,
};

use crate::Exit;
use crate::paths;

/// The schema definitions and the built-in profile library this binary
/// was built beside.
const LIBRARY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../pkg/kdl");

/// The sources manifest a repository may keep at its root, naming where
/// `$relmap/` and any other named source resolve.
const SOURCES_MANIFEST: &str = "sources.kdl";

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
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("relmap: cannot open root {}: {error}", root.display());
            return Exit::Usage;
        }
    };
    let dir = root.join(family.dir());
    let entries = match paths::documents(&dir) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("relmap: cannot read {}/: {error}", family.dir());
            return Exit::Findings;
        }
    };
    if entries.is_empty() {
        eprintln!("relmap: {}/ holds no .kdl documents", family.dir());
        return Exit::Findings;
    }
    for file in named {
        if !names_member(file, &entries) {
            eprintln!(
                "relmap: {} is not a document under {}/",
                file.display(),
                family.dir()
            );
            return Exit::Usage;
        }
    }

    let mut records = Vec::new();
    let mut exit = Exit::Clean;
    if family == Family::Changelog {
        let found = release_path_findings(&root, &dir, &entries);
        if !found.is_empty() {
            exit = Exit::Findings;
        }
        records.extend(found);
    }
    let options = read_options(&root);
    let entries: Vec<&Path> = entries.iter().map(PathBuf::as_path).collect();
    let read = match family {
        Family::Map => read(
            map_proc::load_with(
                &[&schema("map")],
                &extensions(),
                CheckScope::Complete,
                options.clone(),
            ),
            map_proc::reader,
            options,
            &entries,
        ),
        Family::Changelog => read(
            changelog_proc::load_with(
                &[&schema("changelog")],
                &extensions(),
                CheckScope::Complete,
                options.clone(),
            ),
            changelog_proc::reader,
            options,
            &entries,
        ),
    };
    for line in records {
        eprintln!("{line}");
    }
    let (diagnostics, failed) = match read {
        Ok(read) => read,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    for record in &diagnostics {
        eprintln!("{}", relative_to(&root, record.clone()).render());
    }
    let status = ExitStatus::from_diagnostics(
        diagnostics.iter().map(|r| (r.code.as_str(), r.severity)),
        false,
    );
    let exit = match status {
        ExitStatus::Usage => Exit::Usage,
        ExitStatus::Success if !failed => exit,
        _ => Exit::Findings,
    };
    let verdict = if exit == Exit::Clean { "ok" } else { "failed" };
    println!(
        "{verdict}: vet {} documents={}",
        family.dir(),
        entries.len()
    );
    exit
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
        if let Some(shown) = path
            .as_deref()
            .and_then(|p| Path::new(p).strip_prefix(root).ok())
        {
            *path = Some(paths::shown(Path::new(""), shown));
        }
    };
    strip(&mut record.source_path);
    for label in &mut record.labels {
        strip(&mut label.source_path);
    }
    record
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

/// The schema entry of the family `name` in the built-in library.
fn schema(name: &str) -> PathBuf {
    Path::new(LIBRARY)
        .join("schemas")
        .join(name)
        .join("root.kdl")
}

/// The extensions a schema loads under: the standard set and the
/// shipped contribution resolver the changelog configuration names.
fn extensions() -> Extensions {
    Extensions::standard().with_resolver(LAYERED)
}

/// Reader options rooted at `root`. A repository's own sources manifest
/// decides where `$relmap/` resolves; without one, it is the built-in
/// library.
fn read_options(root: &Path) -> ReadOptions {
    let options = ReadOptions::new().with_root(root);
    let manifest = root.join(SOURCES_MANIFEST);
    if manifest.is_file() {
        options.with_sources_manifest(manifest)
    } else {
        options.with_source("relmap", SourceTree::dir(LIBRARY))
    }
}

/// Read `entries` through the reader `make` builds over the loaded
/// schema, linked under complete scope; every diagnostic in reading
/// order, and whether the reading failed.
fn read<T: 'static>(
    loaded: Result<Definition, Vec<DiagnosticRecord>>,
    make: for<'d> fn(&'d Definition) -> Result<TypedReader<'d, T>, Vec<DiagnosticRecord>>,
    options: ReadOptions,
    entries: &[&Path],
) -> Result<(Vec<DiagnosticRecord>, bool), String> {
    let definition = match loaded {
        Ok(definition) => definition,
        Err(records) => return Ok((records, true)),
    };
    let reader = match make(&definition) {
        Ok(reader) => reader,
        Err(records) => return Ok((records, true)),
    };
    let reading = reader
        .with_options(options)
        .with_contribution_resolver(Arc::new(Layered))
        .link(CheckScope::Complete)
        .collect(entries)
        .map_err(|error| error.to_string())?;
    Ok((reading.diagnostics().to_vec(), reading.failed()))
}
