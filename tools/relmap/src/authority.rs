//! `relmap versions`: the version authority. Each version file a line
//! declares is checked against the changelog's latest release of the
//! line; a disagreeing manifest is drift, and the changelog's version
//! is what every output states.

use std::path::{Path, PathBuf};

use map_proc::types::VersionFile;
use serde_json::Value;

use crate::paths;
use crate::vet::{self, Mapped};
use crate::{Exit, Indexing};

/// What to ask, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) indexing: &'a Indexing,
}

/// One manifest's verdict against the changelog.
struct Verdict {
    line: String,
    changelog: Option<String>,
    manifest: PathBuf,
    version: Result<String, String>,
}

/// Run `relmap versions`: one line of output per line that declares
/// version files, and one per version file, with a drift diagnostic
/// for every manifest that disagrees. The changelog's version is the
/// one every output states.
pub(crate) fn run(args: Args) -> Exit {
    let mapped = match vet::classified(args.root.clone()) {
        Ok(mapped) => mapped,
        Err(exit) => return exit,
    };
    let declared = match vet::declared(args.root.clone(), args.indexing) {
        Ok(declared) => declared,
        Err(exit) => return exit,
    };
    let root = args.root.clone().unwrap_or_default().canonicalize().ok();
    let mut exit = Exit::Clean;
    for line in mapped.model.lines() {
        if line.version_files.is_empty() {
            continue;
        }
        let name = line.name.as_str();
        let latest = declared
            .records
            .latest_any(name, &declared.config)
            .map(|release| release.version().to_owned());
        println!("line {name} {}", latest.as_deref().unwrap_or("no release"));
        for file in &line.version_files {
            for manifest in manifests(&mapped, &root, file) {
                let version = read_version(&manifest, file);
                let verdict = Verdict {
                    line: name.to_owned(),
                    changelog: latest.clone(),
                    manifest,
                    version,
                };
                exit = report(&root, &verdict, exit);
            }
        }
    }
    exit
}

/// Write one manifest's verdict, and its drift diagnostic when the
/// manifest disagrees with the changelog.
fn report(root: &Option<PathBuf>, verdict: &Verdict, exit: Exit) -> Exit {
    let shown = root
        .as_deref()
        .map(|root| paths::shown(root, &verdict.manifest))
        .unwrap_or_else(|| verdict.manifest.display().to_string());
    let Some(changelog) = verdict.changelog.clone() else {
        println!(
            "manifest {shown} unchecked: the changelog holds no release of line {}",
            verdict.line
        );
        return exit;
    };
    match &verdict.version {
        Ok(version) if version == &changelog => {
            println!("manifest {shown} {version} agrees");
            exit
        }
        Ok(version) => {
            let code = &diagnostics::VERSION_DRIFT;
            eprintln!(
                "{}",
                diagnostics::render(
                    code.level(),
                    code,
                    &format!(
                        "version file {shown} of line {} says {version}, but the changelog's latest release of that line is {changelog}",
                        verdict.line
                    ),
                    &shown,
                    None,
                )
            );
            Exit::Findings
        }
        Err(reason) => {
            let code = &diagnostics::UNREADABLE_VERSION_FILE;
            eprintln!(
                "{}",
                diagnostics::render(
                    code.level(),
                    code,
                    &format!(
                        "version file {shown} of line {} cannot be read for its version: {reason}",
                        verdict.line
                    ),
                    &shown,
                    None,
                )
            );
            Exit::Findings
        }
    }
}

/// Every file of the repository tree `file` names, with its `*` globs
/// expanded.
fn manifests(mapped: &Mapped, root: &Option<PathBuf>, file: &VersionFile) -> Vec<PathBuf> {
    let base = root.clone().unwrap_or_default();
    let literal = base.join(&file.path);
    if literal.is_file() {
        return vec![literal];
    }
    // A glob names each classified file it matches, so a deleted
    // version file is heard, not silently skipped.
    mapped
        .classified
        .files()
        .filter(|(path, _)| map_model::matches(&file.path, path))
        .map(|(path, _)| base.join(path))
        .collect()
}

/// The version `file`'s manifest holds, at the pointer its `toml=`,
/// `json=`, or `yaml=` argument names.
fn read_version(manifest: &Path, file: &VersionFile) -> Result<String, String> {
    let text = std::fs::read_to_string(manifest)
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let query = file
        .toml
        .as_deref()
        .or(file.json.as_deref())
        .or(file.yaml.as_deref());
    let Some(query) = query else {
        return Err(format!("{} names no version pointer", manifest.display()));
    };
    // A TOML query names dotted keys; a JSON or YAML query is a
    // pointer. Both become the pointer the value is read at.
    let pointer = format!("/{}", query.trim_start_matches('/').replace('.', "/"));
    let value = if file.toml.is_some() {
        let table: toml::Table = text.parse().map_err(|error: toml::de::Error| {
            format!("{} is not TOML: {error}", manifest.display())
        })?;
        serde_json::to_value(table).map_err(|error| error.to_string())?
    } else {
        serde_json::from_str(&text)
            .map_err(|error| format!("{} is not JSON: {error}", manifest.display()))?
    };
    value
        .pointer(&pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{} holds nothing at {pointer}", manifest.display()))
}
