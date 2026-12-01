//! `relmap versions`: the version authority. Each version file a line
//! declares is checked against the changelog's latest release of the
//! line; a disagreeing manifest is drift, and the changelog's version
//! is what every output states.

use std::path::{Path, PathBuf};

use map_kdl::types::{VersionFile, VersionSpelling};
use serde_json::Value;

use crate::Exit;
use crate::paths;
use crate::session::Session;
use crate::vet::Mapped;

mod plist;

/// One manifest's verdict against the changelog.
struct Verdict {
    line: String,
    changelog: Option<String>,
    spell: VersionSpelling,
    manifest: PathBuf,
    version: Result<String, String>,
}

/// Run `relmap versions`: one line of output per line that declares
/// version files, and one per version file, with a drift diagnostic
/// for every manifest that disagrees. The changelog's version is the
/// one every output states.
pub(crate) fn run(session: &Session<'_>) -> Exit {
    let mapped = match session.mapped() {
        Ok(mapped) => mapped,
        Err(failure) => return failure.into(),
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let root = session
        .asked()
        .unwrap_or_else(|| std::path::Path::new(""))
        .canonicalize()
        .ok();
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
        outln!(
            "manifest {shown} unchecked: the changelog holds no release of line {}",
            verdict.line
        );
        return exit;
    };
    let expected = spelled(&changelog, verdict.spell);
    match &verdict.version {
        Ok(version) if version == expected => {
            outln!("manifest {shown} {version} agrees");
            exit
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
