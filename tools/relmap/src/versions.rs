//! `relmap versions`: the version authority. Each version file a line
//! declares is checked against the line's latest release, and
//! `--write` writes that version into each that disagrees.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use map_kdl::types::{VersionFile, VersionSpelling};
use serde_json::Value;

use crate::Exit;
use crate::paths;
use crate::session::Session;
use crate::vet::Mapped;

mod cargo;
mod edit;
mod plist;

/// What `relmap versions` is asked.
pub(crate) struct Args {
    /// Write the changelog's version into each file that disagrees.
    pub(crate) write: bool,
    /// Show what `--write` would write were each named line's latest
    /// release the version given, and write nothing.
    pub(crate) plan: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Check,
    Write,
    Plan,
}

/// One manifest's verdict against the changelog.
struct Verdict {
    line: String,
    changelog: Option<String>,
    spell: VersionSpelling,
    manifest: PathBuf,
    version: Result<String, String>,
}

/// The packages Cargo manifests among the version files govern, each
/// with the version its manifest gives it once the run is done.
#[derive(Default)]
struct Governed {
    versions: BTreeMap<String, String>,
    manifests: Vec<PathBuf>,
}

impl Governed {
    fn note(&mut self, manifest: &Path, file: &VersionFile, version: &str) {
        let Some(query) = file.toml.as_deref() else {
            return;
        };
        if manifest.file_name().is_none_or(|name| name != "Cargo.toml") {
            return;
        }
        for package in cargo::governed(manifest, query) {
            self.versions
                .entry(package)
                .or_insert_with(|| version.to_owned());
        }
        self.manifests.push(manifest.to_path_buf());
    }
}

/// Run `relmap versions`: one line of output per line that declares
/// version files, and one per version file, with a drift diagnostic
/// for every manifest that disagrees, or with `--write` the file
/// written. The changelog's version is the one every output states.
pub(crate) fn run(session: &Session<'_>, args: &Args) -> Exit {
    let mapped = match session.mapped() {
        Ok(mapped) => mapped,
        Err(failure) => return failure.into(),
    };
    if let Some((unknown, _)) = args.plan.iter().find(|(line, _)| {
        !mapped
            .model
            .lines()
            .any(|known| known.name.as_str() == line)
    }) {
        eprintln!("relmap: no line {unknown} is declared by the map");
        return Exit::Usage;
    }
    // A map that declares no version file has nothing to check, and
    // needs no changelog.
    if mapped
        .model
        .lines()
        .all(|line| line.version_files.is_empty())
    {
        return Exit::Clean;
    }
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let mode = match (args.write, args.plan.is_empty()) {
        (true, _) => Mode::Write,
        (false, false) => Mode::Plan,
        (false, true) => Mode::Check,
    };
    let root = session
        .asked()
        .unwrap_or_else(|| std::path::Path::new(""))
        .canonicalize()
        .ok();
    let mut exit = Exit::Clean;
    let mut written = 0usize;
    let mut governed = Governed::default();
    for line in mapped.model.lines() {
        if line.version_files.is_empty() {
            continue;
        }
        let name = line.name.as_str();
        let planned = args
            .plan
            .iter()
            .find(|(line, _)| line == name)
            .map(|(_, version)| version.clone());
        let latest = planned.or_else(|| {
            declared
                .records
                .latest_any(name, &declared.config)
                .map(|release| release.version().to_owned())
        });
        outln!("line {name} {}", latest.as_deref().unwrap_or("no release"));
        for file in &line.version_files {
            for manifest in manifests(mapped, &root, file) {
                let version = read_version(&manifest, file);
                let verdict = Verdict {
                    line: name.to_owned(),
                    changelog: latest.clone(),
                    spell: file.spell,
                    manifest,
                    version,
                };
                let (verdict_exit, wrote) = settle(&root, &verdict, file, mode, &mut governed);
                exit = worse(exit, verdict_exit);
                written += usize::from(wrote);
            }
        }
    }
    let (lock_exit, locks_written) = locks(mapped, &root, &governed, mode);
    exit = worse(exit, lock_exit);
    written += locks_written;
    match mode {
        Mode::Write => outln!("versions written={written}"),
        Mode::Plan => outln!("versions planned={written}"),
        Mode::Check => {}
    }
    exit
}

/// The patterns of the files beside the changelog and the map whose
/// change can move this check's verdict: each declared version file,
/// and where a version file is read at a TOML key, which a Cargo
/// manifest's is, every `Cargo.lock`, which repeats the versions it
/// governs, and for a workspace version every `Cargo.toml`, whose
/// members say whether they inherit it. Empty where the map declares
/// no version file.
pub(crate) fn inputs(model: &map_model::Model) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for file in model.lines().flat_map(|line| &line.version_files) {
        out.push(
            file.path
                .strip_prefix("./")
                .unwrap_or(&file.path)
                .to_owned(),
        );
        if let Some(query) = file.toml.as_deref() {
            out.push("**/Cargo.lock".to_owned());
            if cargo::keys(query) == ["workspace", "package", "version"] {
                out.push("**/Cargo.toml".to_owned());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The graver of two exits.
fn worse(one: Exit, other: Exit) -> Exit {
    if one == Exit::Clean { other } else { one }
}

/// One manifest's verdict: reported, and in write mode written; the
/// exit, and whether a file was (or would be) written.
fn settle(
    root: &Option<PathBuf>,
    verdict: &Verdict,
    file: &VersionFile,
    mode: Mode,
    governed: &mut Governed,
) -> (Exit, bool) {
    let shown = shown(root, &verdict.manifest);
    let Some(changelog) = verdict.changelog.clone() else {
        outln!(
            "manifest {shown} unchecked: the changelog holds no release of line {}",
            verdict.line
        );
        return (Exit::Clean, false);
    };
    let expected = spelled(&changelog, verdict.spell);
    match &verdict.version {
        Ok(version) if version == expected => {
            outln!("manifest {shown} {version} agrees");
            governed.note(&verdict.manifest, file, version);
            (Exit::Clean, false)
        }
        Ok(version) if mode == Mode::Plan => match plan_write(&verdict.manifest, file, expected) {
            Ok(()) => {
                outln!("would write {shown} {version} -> {expected}");
                governed.note(&verdict.manifest, file, expected);
                (Exit::Clean, true)
            }
            Err(reason) => {
                unwritable(&shown, &verdict.line, &reason);
                (Exit::Findings, false)
            }
        },
        Ok(version) if mode == Mode::Write => {
            match write_version(&verdict.manifest, file, expected) {
                Ok(()) => {
                    outln!("wrote {shown} {version} -> {expected}");
                    governed.note(&verdict.manifest, file, expected);
                    (Exit::Clean, true)
                }
                Err(reason) => {
                    unwritable(&shown, &verdict.line, &reason);
                    governed.note(&verdict.manifest, file, version);
                    (Exit::Findings, false)
                }
            }
        }
        Ok(version) => {
            let code = &diagnostics::VERSION_DRIFT;
            let spelling = if expected == changelog {
                String::new()
            } else {
                format!(", whose core version is {expected}")
            };
            eprintln!(
                "{}",
                diagnostics::render(
                    code.level(),
                    code,
                    &format!(
                        "version file {shown} of line {} says {version}, but the changelog's latest release of that line is {changelog}{spelling}",
                        verdict.line
                    ),
                    &shown,
                    None,
                )
            );
            governed.note(&verdict.manifest, file, version);
            (Exit::Findings, false)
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
            (Exit::Findings, false)
        }
    }
}

fn shown(root: &Option<PathBuf>, path: &Path) -> String {
    root.as_deref()
        .map(|root| paths::shown(root, path))
        .unwrap_or_else(|| path.display().to_string())
}

/// Report a version file relmap cannot write.
fn unwritable(shown: &str, line: &str, reason: &str) {
    let code = &diagnostics::UNWRITABLE_VERSION_FILE;
    eprintln!(
        "{}",
        diagnostics::render(
            code.level(),
            code,
            &format!("version file {shown} of line {line} cannot be written: {reason}"),
            shown,
            None,
        )
    );
}

/// Whether `version` could be written into the manifest: the edit is
/// made, and not written.
fn plan_write(manifest: &Path, file: &VersionFile, version: &str) -> Result<(), String> {
    let bytes =
        std::fs::read(manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    edit::with_version(manifest, &bytes, file, version).map(|_| ())
}

/// Write `version` into the manifest at the key `file` names.
fn write_version(manifest: &Path, file: &VersionFile, version: &str) -> Result<(), String> {
    let bytes =
        std::fs::read(manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let written = edit::with_version(manifest, &bytes, file, version)?;
    paths::write_replacing(manifest, &written)
        .map_err(|error| format!("{}: {error}", manifest.display()))
}

/// Hold every `Cargo.lock` of the repository to the versions the
/// manifests give their packages: a stale entry is drift, or written
/// with `--write`. The exit, and how many lockfiles were written.
fn locks(
    mapped: &Mapped,
    root: &Option<PathBuf>,
    governed: &Governed,
    mode: Mode,
) -> (Exit, usize) {
    if governed.versions.is_empty() {
        return (Exit::Clean, 0);
    }
    let base = root.clone().unwrap_or_default();
    let mut lockfiles: Vec<PathBuf> = mapped
        .classified
        .files()
        .map(|(path, _)| path)
        .filter(|path| *path == "Cargo.lock" || path.ends_with("/Cargo.lock"))
        .map(|path| base.join(path))
        .collect();
    lockfiles.extend(
        governed
            .manifests
            .iter()
            .filter_map(|manifest| manifest.parent())
            .map(|dir| dir.join("Cargo.lock"))
            .filter(|lock| lock.is_file()),
    );
    lockfiles.sort();
    lockfiles.dedup();
    let mut exit = Exit::Clean;
    let mut written = 0usize;
    for lock in lockfiles {
        let shown = shown(root, &lock);
        let synced = std::fs::read_to_string(&lock)
            .map_err(|error| error.to_string())
            .and_then(|text| cargo::synced(&text, &governed.versions));
        let (text, stale) = match synced {
            Ok(synced) => synced,
            Err(reason) => {
                let code = &diagnostics::UNREADABLE_VERSION_FILE;
                eprintln!(
                    "{}",
                    diagnostics::render(
                        code.level(),
                        code,
                        &format!("lockfile {shown} cannot be read for its versions: {reason}"),
                        &shown,
                        None,
                    )
                );
                exit = Exit::Findings;
                continue;
            }
        };
        if stale.is_empty() {
            continue;
        }
        match mode {
            Mode::Check => {
                let code = &diagnostics::LOCK_VERSION_DRIFT;
                for entry in &stale {
                    eprintln!(
                        "{}",
                        diagnostics::render(
                            code.level(),
                            code,
                            &format!(
                                "lockfile {shown} locks package {} at {}, but its manifest gives it {}",
                                entry.package, entry.locked, entry.version
                            ),
                            &shown,
                            None,
                        )
                    );
                }
                exit = Exit::Findings;
            }
            Mode::Plan => {
                for entry in &stale {
                    outln!(
                        "would write {shown} {} {} -> {}",
                        entry.package,
                        entry.locked,
                        entry.version
                    );
                }
                written += 1;
            }
            Mode::Write => {
                if let Err(error) = paths::write_replacing(&lock, text.as_bytes()) {
                    let code = &diagnostics::UNWRITABLE_VERSION_FILE;
                    eprintln!(
                        "{}",
                        diagnostics::render(
                            code.level(),
                            code,
                            &format!("lockfile {shown} cannot be written: {error}"),
                            &shown,
                            None,
                        )
                    );
                    exit = Exit::Findings;
                    continue;
                }
                for entry in &stale {
                    outln!(
                        "wrote {shown} {} {} -> {}",
                        entry.package,
                        entry.locked,
                        entry.version
                    );
                }
                written += 1;
            }
        }
    }
    (exit, written)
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

/// The version `file`'s manifest holds, at the key its `toml=`,
/// `json=`, `yaml=`, `plist=` or `assign=` argument names.
fn read_version(manifest: &Path, file: &VersionFile) -> Result<String, String> {
    let bytes =
        std::fs::read(manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
    if let Some(path) = file.plist.as_deref() {
        return plist::string_at(&bytes, path)
            .map_err(|reason| format!("{} {reason}", manifest.display()));
    }
    let text =
        String::from_utf8(bytes).map_err(|error| format!("{}: {error}", manifest.display()))?;
    if let Some(key) = file.assign.as_deref() {
        return assigned(&text, key)
            .ok_or_else(|| format!("{} assigns nothing to {key}", manifest.display()));
    }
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
    if file.yaml.is_some() {
        // YAML is read as YAML (its first document), not as JSON: a
        // scalar a YAML file leaves unquoted (`MARKETING_VERSION: 1.4`)
        // is read as the text it spells.
        let value = file_model::yaml::read(&text)
            .map_err(|error| format!("{} is not YAML: {error}", manifest.display()))?;
        return value
            .pointer(&pointer)
            .filter(|value| {
                !matches!(
                    value,
                    file_model::Value::Null
                        | file_model::Value::Array(_)
                        | file_model::Value::Object(_)
                )
            })
            .and_then(file_model::Value::scalar_text)
            .ok_or_else(|| format!("{} holds nothing at {pointer}", manifest.display()));
    }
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

/// The value the first line of `text` assigning `key` gives it: a line
/// `KEY = VALUE`, spaces around `=` optional, that is not a `//` or `#`
/// comment. The value is trimmed and loses one pair of surrounding
/// quotes.
fn assigned(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim_start();
        if line.starts_with("//") || line.starts_with('#') {
            return None;
        }
        let value = line
            .strip_prefix(key)?
            .trim_start_matches([' ', '\t'])
            .strip_prefix('=')?
            .trim();
        let unquoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
        Some(unquoted.unwrap_or(value).to_owned())
    })
}

/// The release version as `spell` writes it: whole, or its core
/// `MAJOR.MINOR.PATCH` without prerelease and build metadata.
fn spelled(version: &str, spell: VersionSpelling) -> &str {
    match spell {
        VersionSpelling::Full => version,
        VersionSpelling::Core => version
            .split_once(['-', '+'])
            .map_or(version, |(core, _)| core),
    }
}
