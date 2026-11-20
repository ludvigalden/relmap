//! The version a build presents: the base its line released on the
//! targeted channel, and at most one build-metadata marker saying why
//! the build cannot be trusted to be that release.

use std::fmt;

use changelog_model::{Releases, Settled};

use crate::ReleaseState;

/// The core channel a line targets when it releases on several.
pub const DEFAULT_CHANNEL: &str = "stable";

/// Why a build differs from the release its base names. Never more
/// than one: a forced build is dirty whatever else holds.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Marker {
    None,
    /// The build holds what no release declares; the hash, when one is
    /// known, fingerprints the unreleased declared changes.
    Unknown {
        short_hash: Option<String>,
    },
    Dirty,
}

/// What each check found for one build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Legs {
    /// The short hash of the declared changes reaching the build that
    /// no release of its line includes, when there are any.
    pub unreleased: Option<String>,
    /// Whether a commit since the line's last release is referenced by
    /// no declared change, or the commits could not be looked for.
    pub undeclared: bool,
    /// Whether the build was forced and no newer change has cleared it.
    pub forced: bool,
}

/// The one marker the legs make: dirty wins, then unknown, carrying
/// the hash only when unreleased changes supplied one.
pub fn marker(legs: &Legs) -> Marker {
    if legs.forced {
        Marker::Dirty
    } else if legs.unreleased.is_some() || legs.undeclared {
        Marker::Unknown {
            short_hash: legs.unreleased.clone(),
        }
    } else {
        Marker::None
    }
}

/// A presented version: the base, with its marker as SemVer build
/// metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presented {
    pub base: String,
    pub marker: Marker,
}

impl fmt::Display for Presented {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base)?;
        match &self.marker {
            Marker::None => Ok(()),
            Marker::Unknown { short_hash: None } => f.write_str("+unknown"),
            Marker::Unknown {
                short_hash: Some(hash),
            } => write!(f, "+unknown.{hash}"),
            Marker::Dirty => f.write_str("+dirty"),
        }
    }
}

/// Where a base was taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    /// The line's current release on the targeted channel, sealed or
    /// not.
    Channel,
    /// The channel has no record; the line's current release over its
    /// channels that are not ephemeral.
    Line,
    /// The line has no such record; its declared initial version.
    Initial,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Channel => "channel",
            Source::Line => "line",
            Source::Initial => "initial",
        }
    }
}

/// A base version and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub version: String,
    pub source: Source,
}

/// The base of `line` on `channel`: its current release there, else
/// the line's current release, else `initial`. A coverage floor never
/// moves it.
pub fn base(
    records: &Releases,
    config: &Settled,
    line: &str,
    channel: &str,
    initial: &str,
) -> Base {
    let state = ReleaseState::new(records, config);
    if let Some(release) = state.current(line, channel) {
        return Base {
            version: release.version().to_owned(),
            source: Source::Channel,
        };
    }
    match state.current_of_line(line) {
        Some(release) => Base {
            version: release.version().to_owned(),
            source: Source::Line,
        },
        None => Base {
            version: initial.to_owned(),
            source: Source::Initial,
        },
    }
}

/// Why no channel can be targeted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChannelError {
    /// The asked channel is not one the line releases on.
    Undeclared(String),
    /// Nothing was asked and the line's channels leave a choice.
    Ambiguous,
}

/// The channel a build of a line releasing on `declared` targets: the
/// one asked for; else the line's only channel; else the core stable
/// channel when the line releases on it.
pub fn channel(declared: &[&str], asked: Option<&str>) -> Result<String, ChannelError> {
    if let Some(asked) = asked {
        return if declared.contains(&asked) {
            Ok(asked.to_owned())
        } else {
            Err(ChannelError::Undeclared(asked.to_owned()))
        };
    }
    match declared {
        [only] => Ok((*only).to_owned()),
        _ if declared.contains(&DEFAULT_CHANNEL) => Ok(DEFAULT_CHANNEL.to_owned()),
        _ => Err(ChannelError::Ambiguous),
    }
}
