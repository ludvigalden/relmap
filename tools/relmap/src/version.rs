//! A line's released versions, from its release records alone: no
//! version file, no tag, and no git is read.

use std::cmp::Ordering;

use changelog_proc::types::{Config, Release};

/// A version's release core and, for a prerelease, its tag and number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    core: (u64, u64, u64),
    pre: Option<(String, u64)>,
}

impl Version {
    /// `MAJOR.MINOR.PATCH`, optionally `-<tag>.<number>`; anything else
    /// (build metadata, a prerelease without a trailing number) is not a
    /// version a line releases.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
        let core = (parts.next()??, parts.next()??, parts.next()??);
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            Some(pre) => {
                let (tag, number) = pre.rsplit_once('.')?;
                Some((tag.to_owned(), number.parse().ok()?))
            }
            None => None,
        };
        Some(Self { core, pre })
    }

    /// The major version, for the zero-major rule.
    pub(crate) fn major(&self) -> u64 {
        self.core.0
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    /// SemVer precedence for the forms [`Version::parse`] accepts: a
    /// prerelease sorts before its release.
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

/// The latest version line `line` has released, on any channel that
/// is not ephemeral.
pub(crate) fn latest(releases: &[Release], config: &Config, line: &str) -> Option<Version> {
    releases
        .iter()
        .filter(|release| release.line.as_str() == line)
        .filter(|release| !ephemeral(config, release.channel.as_str()))
        .filter_map(|release| Version::parse(release.version.as_str()))
        .max()
}

fn ephemeral(config: &Config, channel: &str) -> bool {
    config
        .channels
        .get(channel)
        .is_some_and(|declared| declared.ephemeral == Some(true))
}
