//! The descending release walk: years, months, then days in
//! descending order, stopping at the first record of a line and
//! channel. Each document on the way is read on its own, so a walk
//! reads no more than the days it passes.

use std::path::{Path, PathBuf};

use crate::version::Version;

/// What one release document declares, as a walk needs it.
#[derive(Clone, Debug)]
pub struct Fact {
    pub line: String,
    pub version: String,
    pub channel: String,
    pub sealed_at: Option<String>,
    pub path: PathBuf,
}

impl Fact {
    /// The fact of one typed release record, at `path`.
    pub fn of(record: &changelog_kdl::types::Release, path: &Path) -> Self {
        Self {
            line: record.line.as_str().to_owned(),
            version: record.version.as_str().to_owned(),
            channel: record.channel.as_str().to_owned(),
            sealed_at: record.sealed.as_ref().map(|seal| {
                seal.at
                    .as_ref()
                    .map(|at| at.as_str().to_owned())
                    .unwrap_or_default()
            }),
            path: path.to_path_buf(),
        }
    }
}

/// What a walk looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    /// The first record of the line on this channel.
    Channel(&'a str),
    /// The first sealed, non-ephemeral record of the line: the
    /// coverage boundary.
    Boundary,
}

/// What one walk found: the record it stopped at, every directory it
/// read (relative to the changelog root), and the records it passed
/// over, with why each was passed.
#[derive(Clone, Debug, Default)]
pub struct Walk {
    pub found: Option<Fact>,
    pub read: Vec<String>,
    pub skipped: Vec<String>,
}

/// Walk `releases` (the `changelog/releases` directory) in descending
/// date order, stopping at the first record of `line` the `target`
/// accepts. `read` names each document, once, and returns its release
/// records; `ephemeral` says whether a channel's records are kept for
/// audit only.
pub fn walk<F>(
    releases: &Path,
    line: &str,
    target: Target<'_>,
    ephemeral: &dyn Fn(&str) -> bool,
    read: F,
) -> Result<Walk, String>
where
    F: FnMut(&Path) -> Result<Vec<Fact>, String>,
{
    walk_days(releases, line, Some(target), ephemeral, read).map(|(walk, _)| walk)
}

/// Every release record under `releases`, newest first, as one walk
/// past all of them reads them.
pub fn scan<F>(releases: &Path, read: F) -> Result<Vec<Fact>, String>
where
    F: FnMut(&Path) -> Result<Vec<Fact>, String>,
{
    let (walk, facts) = walk_days(releases, "", None, &|_| false, read)?;
    debug_assert!(walk.found.is_none());
    Ok(facts)
}

/// One pass over the day directories. `target` of `None` accepts every
/// record of every line, and the pass returns all facts it read.
fn walk_days<F>(
    releases: &Path,
    line: &str,
    target: Option<Target<'_>>,
    ephemeral: &dyn Fn(&str) -> bool,
    mut read: F,
) -> Result<(Walk, Vec<Fact>), String>
where
    F: FnMut(&Path) -> Result<Vec<Fact>, String>,
{
    let mut result = Walk {
        read: vec!["releases".to_owned()],
        ..Walk::default()
    };
    // A changelog that has released nothing holds no releases directory
    // at all; that is no releases, never a failure. Only the directory's
    // own absence reads as empty: one that exists but cannot be read,
    // or is no directory, still fails the walk.
    match std::fs::metadata(releases) {
        Ok(data) if !data.is_dir() => {
            return Err(format!("{}: no directory", releases.display()));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((result, Vec::new()));
        }
        Err(error) => return Err(format!("{}: {error}", releases.display())),
        Ok(_) => {}
    }
    let mut all: Vec<Fact> = Vec::new();
    for year in descending(&subdirectories(releases)?) {
        result.read.push(format!("releases/{year}"));
        let months = descending(&subdirectories(&releases.join(&year))?);
        for month in months {
            result.read.push(format!("releases/{year}/{month}"));
            let days = descending(&subdirectories(&releases.join(&year).join(&month))?);
            for day in days {
                let at = format!("releases/{year}/{month}/{day}");
                result.read.push(at.clone());
                for document in day_documents(&releases.join(&year).join(&month).join(&day))? {
                    for fact in read(&document)? {
                        all.push(fact.clone());
                        if let Some(target) = target
                            && accepts(&fact, line, target, ephemeral, &mut result.skipped)
                        {
                            result.found = Some(fact);
                            return Ok((result, all));
                        }
                    }
                }
            }
        }
    }
    Ok((result, all))
}

/// Whether `fact` is the record the walk stops at, and, when it is
/// not, what the walk says it passed.
fn accepts(
    fact: &Fact,
    line: &str,
    target: Target<'_>,
    ephemeral: &dyn Fn(&str) -> bool,
    skipped: &mut Vec<String>,
) -> bool {
    if fact.line != line {
        return false;
    }
    match target {
        Target::Channel(channel) => fact.channel == channel,
        Target::Boundary => {
            if fact.sealed_at.is_none() {
                skipped.push(format!("{} (unsealed)", fact.version));
                return false;
            }
            if ephemeral(&fact.channel) {
                skipped.push(format!("{} (ephemeral)", fact.version));
                return false;
            }
            true
        }
    }
}

/// The names of `dir`'s subdirectories.
fn subdirectories(dir: &Path) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))? {
        let entry = entry.map_err(|error| format!("{}: {error}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if entry.path().is_dir() {
            found.push(name.to_owned());
        }
    }
    Ok(found)
}

/// The same names, sorted descending.
fn descending(names: &[String]) -> Vec<String> {
    let mut sorted = names.to_vec();
    sorted.sort();
    sorted.reverse();
    sorted
}

/// Every release document of one day directory, newest first: by the
/// version its `<line>-<version>` name spells, then by name. A flat
/// `<line>-<version>.kdl` file is a document; so is the `release.kdl`
/// of a `<line>-<version>` directory.
fn day_documents(day: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<(Option<Version>, String, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(day).map_err(|error| format!("{}: {error}", day.display()))? {
        let entry = entry.map_err(|error| format!("{}: {error}", day.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str().map(str::to_owned) else {
            continue;
        };
        let (stem, path) = if entry.path().is_dir() {
            let release = entry.path().join("release.kdl");
            if !release.is_file() {
                continue;
            }
            (name.clone(), release)
        } else if name.ends_with(".kdl") {
            let stem = name.trim_end_matches(".kdl").to_owned();
            (stem, entry.path())
        } else {
            continue;
        };
        let version =
            crate::index::line_version(&stem).and_then(|(_, version)| Version::parse(&version));
        found.push((version, stem, path));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(found.into_iter().map(|(_, _, path)| path).collect())
}
