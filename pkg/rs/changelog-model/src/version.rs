//! SemVer 2.0 precedence for recorded release versions, and the next
//! version each channel of a line would take from its release records.

use std::cmp::Ordering;
use std::fmt;

use crate::config::Settled;
use crate::releases::Releases;

/// A parsed `MAJOR.MINOR.PATCH[-PRERELEASE]`, ordered by SemVer 2.0
/// precedence. Recorded versions carry no build metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<Identifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identifier {
    Numeric(u64),
    Alphanumeric(String),
}

impl Version {
    /// The version `text` spells; `None` for anything that is not a
    /// SemVer release version without build metadata.
    pub fn parse(text: &str) -> Option<Self> {
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut numbers = core.split('.').map(numeric);
        let core = [numbers.next()??, numbers.next()??, numbers.next()??];
        if numbers.next().is_some() {
            return None;
        }
        let pre = match pre {
            Some(pre) => identifiers(pre)?,
            None => Vec::new(),
        };
        Some(Self { core, pre })
    }

    /// Whether the version has a prerelease part.
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// The release core, the version without its prerelease part.
    pub fn core(&self) -> [u64; 3] {
        self.core
    }

    /// The major version, for the zero-major rule.
    pub fn major(&self) -> u64 {
        self.core[0]
    }

    /// The version the bump raises this one to, without a prerelease
    /// part.
    pub fn bumped(&self, bump: Bump) -> Self {
        let mut core = self.core;
        match bump {
            Bump::Major => {
                core = [core[0] + 1, 0, 0];
            }
            Bump::Minor => {
                core = [core[0], core[1] + 1, 0];
            }
            Bump::Patch => core[2] += 1,
        }
        Self {
            core,
            pre: Vec::new(),
        }
    }

    /// The release core alone, without a prerelease part.
    fn without_prerelease(&self) -> Self {
        Self {
            core: self.core,
            pre: Vec::new(),
        }
    }

    /// The number this version carries as `<tag>.<number>`, when its
    /// whole prerelease part is exactly that; a tag may itself be of
    /// several identifiers (`rc.hot`).
    pub fn prerelease_number(&self, tag: &str) -> Option<u64> {
        let tag = identifiers(tag)?;
        let (Identifier::Numeric(number), named) = self.pre.split_last()? else {
            return None;
        };
        (named == tag.as_slice()).then_some(*number)
    }

    /// This version's release core opening the prerelease
    /// `<tag>.<number>`; `None` for a tag that is no prerelease part.
    pub fn with_prerelease(&self, tag: &str, number: u64) -> Option<Self> {
        let mut pre = identifiers(tag)?;
        pre.push(Identifier::Numeric(number));
        Some(Self {
            core: self.core,
            pre,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.core[0], self.core[1], self.core[2])?;
        for (at, part) in self.pre.iter().enumerate() {
            f.write_str(if at == 0 { "-" } else { "." })?;
            match part {
                Identifier::Numeric(number) => write!(f, "{number}")?,
                Identifier::Alphanumeric(name) => f.write_str(name)?,
            }
        }
        Ok(())
    }
}

/// The dot-separated identifiers of a prerelease part; `None` where one
/// is empty or holds what an identifier cannot.
fn identifiers(text: &str) -> Option<Vec<Identifier>> {
    text.split('.')
        .map(|part| {
            if part.is_empty() {
                None
            } else if part.bytes().all(|byte| byte.is_ascii_digit()) {
                numeric(part).map(Identifier::Numeric)
            } else if part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                Some(Identifier::Alphanumeric(part.to_owned()))
            } else {
                None
            }
        })
        .collect()
}

/// How a change raises a line's version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bump {
    Major,
    Minor,
    Patch,
}

impl Bump {
    /// The bump `text` spells, when it is one a version can take.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "major" => Some(Self::Major),
            "minor" => Some(Self::Minor),
            "patch" => Some(Self::Patch),
            _ => None,
        }
    }
}

/// The next version `channel` of `line` takes from its release records
/// alone: no version file, tag, rewrite, or git is read.
///
/// The stable channel takes the bumped latest stable, or the line's
/// initial version when it has released none; while a released
/// prerelease core above that is open, the choice it frames is spelled
/// instead. A prerelease channel continues its open core when that core
/// already holds the bump, and otherwise opens the bump as `.1`.
/// Ephemeral channels, and channels the configuration does not declare,
/// have no next version.
pub fn next_on(
    releases: &Releases,
    config: &Settled,
    line: &str,
    channel: &str,
    bump: Bump,
    initial: &str,
) -> Option<String> {
    let declared = config.channel(channel)?;
    if config.ephemeral(channel) {
        return None;
    }
    let records = releases.line(line);
    let latest_stable = records
        .iter()
        .find(|release| release.parsed().is_some_and(|v| !v.is_prerelease()));
    let base = match latest_stable {
        Some(release) => release.parsed()?.bumped(bump),
        None => Version::parse(initial)?,
    };
    match declared.prerelease.as_deref() {
        None => {
            let stable_core = latest_stable
                .and_then(|release| release.parsed())
                .map(|v| v.core());
            let open = records
                .iter()
                .filter(|release| !config.ephemeral(release.channel()))
                .filter_map(|release| release.parsed())
                .find(|version| {
                    version.is_prerelease()
                        && stable_core.is_none_or(|stable| version.core() > stable)
                })
                .map(|version| version.core());
            match (open, latest_stable) {
                // Before a first stable release there is nothing to
                // hotfix: the open core is what stable takes next.
                (Some(core), None) if core >= base.core() => Some(spell_core(core)),
                (Some(core), Some(stable)) if core >= base.core() => Some(format!(
                    "{} (promote) or {} (hotfix from {})",
                    spell_core(core),
                    base,
                    stable.version()
                )),
                _ => Some(base.to_string()),
            }
        }
        Some(tag) => {
            if let Some(version) = records
                .iter()
                .find(|release| release.channel() == channel)
                .and_then(|release| release.parsed())
                && version.core() >= base.core()
                && let Some(number) = version.prerelease_number(tag)
            {
                return version
                    .with_prerelease(tag, number + 1)
                    .map(|next| next.to_string());
            }
            // The bump's core opens the prerelease, whatever prerelease
            // an initial version carries; a tag that is no prerelease
            // part (a template not filled in here) says no version.
            base.without_prerelease()
                .with_prerelease(tag, 1)
                .map(|next| next.to_string())
        }
    }
}

/// `MAJOR.MINOR.PATCH` as a release core spells it.
fn spell_core(core: [u64; 3]) -> String {
    format!("{}.{}.{}", core[0], core[1], core[2])
}

/// A numeric identifier: digits without a leading zero.
fn numeric(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits && (text == "0" || !text.starts_with('0')))
        .then(|| text.parse().ok())
        .flatten()
}

impl Ord for Identifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Identifier::Numeric(a), Identifier::Numeric(b)) => a.cmp(b),
            (Identifier::Numeric(_), Identifier::Alphanumeric(_)) => Ordering::Less,
            (Identifier::Alphanumeric(_), Identifier::Numeric(_)) => Ordering::Greater,
            (Identifier::Alphanumeric(a), Identifier::Alphanumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Identifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    /// A prerelease sorts before its release; prereleases compare
    /// identifier by identifier, and a longer set wins a tie.
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
