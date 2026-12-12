//! A Cargo manifest version file governs the version of the
//! workspace's own packages, which every `Cargo.lock` holding one by
//! path repeats: the workspace's, and another workspace's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The packages whose version the manifest's `query` sets: the package
/// of a `package.version` query, and for `workspace.package.version`
/// the workspace's packages that inherit it (`version.workspace =
/// true`), the root package among them. Any other query governs none.
pub(super) fn governed(manifest: &Path, query: &str) -> Vec<String> {
    let Some(table) = read(manifest) else {
        return Vec::new();
    };
    match keys(query).as_slice() {
        ["package", "version"] => name(&table).into_iter().collect(),
        ["workspace", "package", "version"] => {
            let dir = manifest.parent().unwrap_or_else(|| Path::new(""));
            let mut names: Vec<String> = Vec::new();
            if inherits(&table) {
                names.extend(name(&table));
            }
            let strings = |key: &str| -> Vec<String> {
                table
                    .get("workspace")
                    .and_then(|workspace| workspace.get(key))
                    .and_then(toml::Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let excluded: Vec<PathBuf> = strings("exclude")
                .iter()
                .map(|path| dir.join(path.trim_end_matches('/')))
                .collect();
            for pattern in strings("members") {
                for member in expand(dir, &pattern) {
                    if excluded.iter().any(|path| member.starts_with(path)) {
                        continue;
                    }
                    let Some(member) = read(&member.join("Cargo.toml")) else {
                        continue;
                    };
                    if inherits(&member) {
                        names.extend(name(&member));
                    }
                }
            }
            names.sort();
            names.dedup();
            names
        }
        _ => Vec::new(),
    }
}

/// The keys of a `toml=` query, `workspace.package.version` and
/// `/workspace/package/version` alike.
pub(super) fn keys(query: &str) -> Vec<&str> {
    query.trim_start_matches('/').split(['.', '/']).collect()
}

fn read(manifest: &Path) -> Option<toml::Table> {
    std::fs::read_to_string(manifest).ok()?.parse().ok()
}

fn name(table: &toml::Table) -> Option<String> {
    table
        .get("package")?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

/// Whether the manifest's package takes the workspace's version.
fn inherits(table: &toml::Table) -> bool {
    table
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(|version| version.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

/// The directories a `members` pattern names below `dir`; `*` and `?`
/// match within one path segment.
fn expand(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found = vec![dir.to_path_buf()];
    for segment in pattern.trim_end_matches('/').split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if !segment.contains(['*', '?']) {
            found = found.into_iter().map(|path| path.join(segment)).collect();
            continue;
        }
        let mut next: Vec<PathBuf> = Vec::new();
        for path in &found {
            let Ok(entries) = std::fs::read_dir(path) else {
                continue;
            };
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                if entry.path().is_dir() && wildcard(segment, &file_name.to_string_lossy()) {
                    next.push(entry.path());
                }
            }
        }
        next.sort();
        found = next;
    }
    found.into_iter().filter(|path| path.is_dir()).collect()
}

/// Whether `name` matches `pattern`, whose `*` matches any run of
/// characters and `?` any one.
fn wildcard(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((at, matched)) = star {
            p = at + 1;
            n = matched + 1;
            star = Some((at, matched + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// One lock entry that says another version than its manifest.
pub(super) struct Stale {
    pub(super) package: String,
    pub(super) locked: String,
    pub(super) version: String,
}

/// The lockfile `text` with every entry of `versions` (package name to
/// the version its manifest gives it) that has no `source`, a package
/// held by path, at that version, and each dependency that names one of
/// them by its old version renamed alike; and the entries it changed.
/// Every other byte stays as it was.
pub(super) fn synced(
    text: &str,
    versions: &BTreeMap<String, String>,
) -> Result<(String, Vec<Stale>), String> {
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| format!("is not TOML: {error}"))?;
    let mut stale: Vec<Stale> = Vec::new();
    let Some(packages) = document
        .get_mut("package")
        .and_then(toml_edit::Item::as_array_of_tables_mut)
    else {
        return Ok((text.to_owned(), stale));
    };
    for package in packages.iter_mut() {
        if package.contains_key("source") {
            continue;
        }
        let Some(name) = package.get("name").and_then(toml_edit::Item::as_str) else {
            continue;
        };
        let Some(version) = versions.get(name) else {
            continue;
        };
        let name = name.to_owned();
        let Some(locked) = package
            .get_mut("version")
            .and_then(toml_edit::Item::as_value_mut)
        else {
            continue;
        };
        let Some(old) = locked.as_str().map(str::to_owned) else {
            continue;
        };
        if old == *version {
            continue;
        }
        super::edit::set_string(locked, version);
        stale.push(Stale {
            package: name,
            locked: old,
            version: version.clone(),
        });
    }
    if stale.is_empty() {
        return Ok((text.to_owned(), stale));
    }
    // Where two versions of one name are locked, a dependency names the
    // version too (`NAME VERSION`, and its source when it has one).
    for package in packages.iter_mut() {
        let Some(dependencies) = package
            .get_mut("dependencies")
            .and_then(toml_edit::Item::as_array_mut)
        else {
            continue;
        };
        for dependency in dependencies.iter_mut() {
            let Some(spelled) = dependency.as_str() else {
                continue;
            };
            let words: Vec<&str> = spelled.split(' ').collect();
            let [name, old] = words.as_slice() else {
                continue;
            };
            if let Some(entry) = stale
                .iter()
                .find(|entry| entry.package == *name && entry.locked == *old)
            {
                let renamed = format!("{name} {}", entry.version);
                super::edit::set_string(dependency, &renamed);
            }
        }
    }
    Ok((document.to_string(), stale))
}
