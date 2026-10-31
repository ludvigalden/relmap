//! Period locks on the read path: a period whose lock is valid and
//! matches its sources is served from the lock under each document's
//! own path; any other period is walked. No read writes a lock.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use lock_model::{Compat, Period, Reason};

use crate::walk;

/// What became of one lock a reading met.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockUse {
    /// The lock was valid and matched its sources; its documents were
    /// read from it.
    Served { lock: PathBuf, documents: usize },
    /// The lock could not be used; its period was read from the
    /// sources instead.
    Passed { lock: PathBuf, reason: Passed },
}

impl LockUse {
    /// The lock's path.
    pub fn lock(&self) -> &Path {
        match self {
            LockUse::Served { lock, .. } | LockUse::Passed { lock, .. } => lock,
        }
    }
}

/// Why a lock was passed over for its sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Passed {
    /// The archive itself is unusable, or no longer matches the
    /// sources, for the named reason.
    Invalid(Reason),
    /// The file cannot be read at all.
    Unreadable,
    /// A locked document is not UTF-8 text, so the reader is given the
    /// file instead and reports it as it would.
    NotText,
}

impl Passed {
    /// The reason as a trace spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Passed::Invalid(reason) => reason.as_str(),
            Passed::Unreadable => "unreadable",
            Passed::NotText => "not-text",
        }
    }
}

/// The documents of a dated family, and what the locks under it did.
#[derive(Default)]
pub(crate) struct Listed {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) held: BTreeMap<PathBuf, String>,
    pub(crate) uses: Vec<LockUse>,
}

/// List every `.kdl` document of the dated family `family` at `dir`
/// under the changelog `changelog`: a year whose lock serves it is
/// taken whole from the lock, else each month likewise, else walked.
pub(crate) fn family(
    changelog: &Path,
    dir: &Path,
    family: &str,
    identity: Compat,
    listed: &mut Listed,
) -> io::Result<()> {
    for (path, name, is_dir) in children(dir)? {
        if !is_dir {
            if is_kdl(&path) {
                listed.paths.push(path);
            }
            continue;
        }
        let Some(year) = Period::year(family, &name) else {
            listed.paths.extend(walk::documents(&path)?);
            continue;
        };
        if serve(changelog, &year, identity, listed)? {
            continue;
        }
        for (path, month, is_dir) in children(&path)? {
            if !is_dir {
                if is_kdl(&path) {
                    listed.paths.push(path);
                }
                continue;
            }
            let served = match Period::month(family, &name, &month) {
                Some(month) => serve(changelog, &month, identity, listed)?,
                None => false,
            };
            if !served {
                listed.paths.extend(walk::documents(&path)?);
            }
        }
    }
    Ok(())
}

/// Serve `period` from its lock when the lock is valid and its
/// fingerprint matches the sources re-hashed now; whether it was.
fn serve(
    changelog: &Path,
    period: &Period,
    identity: Compat,
    listed: &mut Listed,
) -> io::Result<bool> {
    let lock = period.lock(changelog);
    let mut pass = |reason: Passed| {
        listed.uses.push(LockUse::Passed {
            lock: lock.clone(),
            reason,
        });
        Ok(false)
    };
    let loaded = match lock_model::load(&lock, period, identity) {
        Ok(Ok(loaded)) => loaded,
        Ok(Err(invalid)) => return pass(Passed::Invalid(invalid.reason())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return pass(Passed::Unreadable),
    };
    // Every read re-hashes the locked sources, so a stale lock never
    // changes a result.
    if !loaded.matches(&lock_model::sources(period, changelog)?) {
        return pass(Passed::Invalid(Reason::Fingerprint));
    }
    let mut texts = Vec::with_capacity(loaded.documents().len());
    for document in loaded.documents() {
        let Ok(text) = String::from_utf8(document.bytes.clone()) else {
            return pass(Passed::NotText);
        };
        let path = document
            .path
            .split('/')
            .fold(changelog.join(period.family()), |path, part| {
                path.join(part)
            });
        texts.push((path, text));
    }
    let documents = texts.len();
    for (path, text) in texts {
        listed.paths.push(path.clone());
        listed.held.insert(path, text);
    }
    listed.uses.push(LockUse::Served { lock, documents });
    Ok(true)
}

/// Each entry of `dir` with its name and whether it is a directory, in
/// byte order of the names.
fn children(dir: &Path) -> io::Result<Vec<(PathBuf, String, bool)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() || kind.is_file() {
            found.push((entry.path(), name, kind.is_dir()));
        }
    }
    found.sort_by(|a, b| a.1.as_bytes().cmp(b.1.as_bytes()));
    Ok(found)
}

fn is_kdl(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "kdl")
}
