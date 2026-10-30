//! Why a version's bump is what it is: the earlier release the
//! derivation's own comparison reads it against.

use changelog_model::{Index, Release, Version};

/// What a version moved its line from, as the bump is read against it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Basis {
    /// No release record of the line is older.
    First,
    /// Older records exist, but none of them is stable.
    NoStable,
    /// The newest older stable record, by version.
    Stable(String),
}

impl Basis {
    /// The basis in one word: `first`, `no-stable` or `stable`.
    pub fn word(&self) -> &'static str {
        match self {
            Basis::First => "first",
            Basis::NoStable => "no-stable",
            Basis::Stable(_) => "stable",
        }
    }

    /// The older stable version the bump is read against, if any.
    pub fn from(&self) -> Option<&str> {
        match self {
            Basis::Stable(version) => Some(version),
            _ => None,
        }
    }

    /// The bump's source in words, for a version of `line`.
    pub fn describe(&self, line: &str) -> String {
        match self {
            Basis::First => format!("first release of line {line}"),
            Basis::NoStable => {
                format!("line {line} has released only prereleases before it")
            }
            Basis::Stable(version) => {
                format!("compared with {version}, the newest older stable release of line {line}")
            }
        }
    }
}

/// What `version` of `line` moved the line from, by the changelog's
/// release index; `None` when the line has no such release record.
pub fn bump_basis(index: &Index, line: &str, version: &str) -> Option<Basis> {
    let (ordered, _) = changelog_model::releases(index);
    let newest_first = ordered.line(line);
    let at = newest_first
        .iter()
        .position(|release| release.version() == version)?;
    Some(basis_against(version, &newest_first[at + 1..]))
}

/// The basis the older records of a line give `version`: no older
/// record, no older stable record, or the newest older stable one.
pub(crate) fn basis_against(version: &str, older: &[Release]) -> Basis {
    if Version::parse(version).is_none() {
        return Basis::First;
    }
    match older.iter().find(|earlier| {
        earlier
            .parsed()
            .is_some_and(|parsed| !parsed.is_prerelease())
    }) {
        Some(stable) => Basis::Stable(stable.version().to_owned()),
        None if older.is_empty() => Basis::First,
        None => Basis::NoStable,
    }
}
