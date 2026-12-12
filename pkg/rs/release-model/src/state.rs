//! What a line has released per channel: records in precedence order,
//! the current release, and whether a change is released. A record
//! carries its includes and what its `base` or `promotes` carries.

use std::collections::BTreeSet;
use std::path::Path;

use changelog_kdl::ItemKind;
use changelog_model::{Fact, Family, Index, Release, Releases, Settled, Target, Walk};

/// The release records of every line, read as release state. A change
/// is released on a channel when a record of its line there carries it
/// undeferred; with no channel named, when a record on a channel that
/// is not ephemeral does, or one the branch in view cut.
#[derive(Clone, Copy)]
pub struct ReleaseState<'r, 'c> {
    records: &'r Releases,
    config: &'c Settled,
    owned: Option<&'c BTreeSet<(String, String)>>,
}

impl<'r, 'c> ReleaseState<'r, 'c> {
    /// Release state with no branch: no ephemeral record counts unless
    /// its channel is asked for.
    pub fn new(records: &'r Releases, config: &'c Settled) -> Self {
        Self {
            records,
            config,
            owned: None,
        }
    }

    /// Release state on a branch that owns the ephemeral records
    /// `owned` names by (line, version), as [`owned_by`] finds them: on
    /// an ephemeral channel only those count, and they count as
    /// released with no channel named.
    pub fn on_branch(
        records: &'r Releases,
        config: &'c Settled,
        owned: &'c BTreeSet<(String, String)>,
    ) -> Self {
        Self {
            records,
            config,
            owned: Some(owned),
        }
    }

    /// The records of `line` on `channel`, highest precedence first.
    pub fn on_channel(&self, line: &str, channel: &str) -> Vec<&'r Release> {
        self.on_channels(line, |name| name == channel)
    }

    /// The records of `line` on every channel `accept` takes, highest
    /// precedence first. On a changelog `vet changelog` passes, date
    /// order and precedence agree within a channel, so a record dated
    /// later never ranks below one dated earlier there.
    pub fn on_channels(&self, line: &str, accept: impl Fn(&str) -> bool) -> Vec<&'r Release> {
        let mut found: Vec<&Release> = self
            .records
            .line(line)
            .iter()
            .filter(|release| accept(release.channel()))
            .collect();
        // A stable sort over newest-first records: equal precedence
        // keeps the newer record first, and a version that does not
        // parse ranks last.
        found.sort_by(|a, b| b.parsed().cmp(&a.parsed()));
        found
    }

    /// The records of `line` on the channels `accept` takes whose
    /// version precedes `version`, highest precedence first.
    pub fn below(
        &self,
        line: &str,
        version: &str,
        accept: impl Fn(&str) -> bool,
    ) -> Vec<&'r Release> {
        let own = changelog_model::Version::parse(version);
        self.on_channels(line, accept)
            .into_iter()
            .filter(|release| release.parsed().cloned() < own)
            .collect()
    }

    /// The current release of `line` on `channel`: its record of the
    /// highest precedence there, sealed or not. On a branch, an
    /// ephemeral channel's current release is one the branch cut.
    pub fn current(&self, line: &str, channel: &str) -> Option<&'r Release> {
        self.in_view(line, channel).into_iter().next()
    }

    /// The records of `line` on `channel` that are in view, highest
    /// precedence first: on a branch, an ephemeral channel's records
    /// are the ones the branch cut.
    pub fn in_view(&self, line: &str, channel: &str) -> Vec<&'r Release> {
        self.on_channel(line, channel)
            .into_iter()
            .filter(|release| self.admitted(release))
            .collect()
    }

    /// The current release of `line` over all its channels: of the
    /// current releases of the channels that count with no channel
    /// named, the newest dated. A maintenance release of an older
    /// version dated after a newer one is the line's current release.
    pub fn current_of_line(&self, line: &str) -> Option<&'r Release> {
        let records = self.records.line(line);
        let mut channels: Vec<&str> = records.iter().map(Release::channel).collect();
        channels.sort_unstable();
        channels.dedup();
        channels
            .into_iter()
            .filter_map(|channel| {
                self.on_channel(line, channel)
                    .into_iter()
                    .find(|release| self.counts(release))
            })
            .min_by_key(|current| {
                records
                    .iter()
                    .position(|release| std::ptr::eq(release, *current))
            })
    }

    /// Whether `release` counts as released with no channel named: its
    /// channel is not ephemeral, or the branch owns it.
    pub fn counts(&self, release: &Release) -> bool {
        !self.config.ephemeral(release.channel()) || self.owns(release)
    }

    /// Whether `change` is released: on `channel` when one is named,
    /// else on a channel that counts with no channel named; by a record
    /// of `line` when one is named, else of any line.
    pub fn released(
        &self,
        line: Option<&str>,
        channel: Option<&str>,
        change: &str,
    ) -> Result<bool, String> {
        Ok(self.released_changes(line, channel)?.contains(change))
    }

    /// Every change [`Self::released`] holds released for `line` and
    /// `channel`, by slug.
    pub fn released_changes(
        &self,
        line: Option<&str>,
        channel: Option<&str>,
    ) -> Result<BTreeSet<String>, String> {
        let mut found = BTreeSet::new();
        for (name, records) in self.records.lines() {
            if line.is_some_and(|line| line != name) {
                continue;
            }
            for release in records {
                let scoped = match channel {
                    Some(channel) => release.channel() == channel && self.admitted(release),
                    None => self.counts(release),
                };
                if scoped {
                    found.extend(self.carried(release)?);
                }
            }
            // A change the line carries without a version is released
            // where the release whose build it keeps is.
            for carry in self.records.carries(name) {
                let Some(release) = records
                    .iter()
                    .find(|release| release.version() == carry.version())
                else {
                    continue;
                };
                let scoped = match channel {
                    Some(channel) => release.channel() == channel && self.admitted(release),
                    None => self.counts(release),
                };
                if scoped {
                    found.extend(carry.includes().iter().cloned());
                }
            }
        }
        Ok(found)
    }

    /// Every change `line` carries without a version, by slug: those
    /// its carry records name, on whatever channel.
    pub fn unversioned(&self, line: &str) -> BTreeSet<String> {
        self.records
            .carries(line)
            .iter()
            .flat_map(|carry| carry.includes().iter().cloned())
            .collect()
    }

    /// Every change `release` carries, by slug: its own includes and
    /// what the record it is built on (`base`) and the prerelease it
    /// `promotes` carry, less what it defers.
    pub fn carried(&self, release: &Release) -> Result<BTreeSet<String>, String> {
        carried(
            self.records.line(release.line()),
            release,
            &mut BTreeSet::new(),
        )
    }

    /// Whether a record on an asked channel is in view: always with no
    /// branch, and on a branch when its channel is not ephemeral or the
    /// branch cut it.
    fn admitted(&self, release: &Release) -> bool {
        self.owned.is_none() || self.counts(release)
    }

    fn owns(&self, release: &Release) -> bool {
        self.owned.is_some_and(|owned| {
            owned.contains(&(release.line().to_owned(), release.version().to_owned()))
        })
    }
}

/// The current release of `line` on `channel`, found without an index
/// by the descending walk over `releases` (the `changelog/releases`
/// directory), which stops at the newest dated record there and reads
/// only the days it passes. Within a channel the newest dated record is
/// the one of highest precedence on any changelog `vet changelog`
/// passes, so this is [`ReleaseState::current`] read lazily.
pub fn walk_current<F>(
    releases: &Path,
    line: &str,
    channel: &str,
    config: &Settled,
    read: F,
) -> Result<Walk, String>
where
    F: FnMut(&Path) -> Result<Vec<Fact>, String>,
{
    let ephemeral = |name: &str| config.ephemeral(name);
    changelog_model::walk(releases, line, Target::Channel(channel), &ephemeral, read)
}

/// The ephemeral records of `index` cut on `branch`, by (line,
/// version): the record's channel is ephemeral and its branch pattern
/// matches the name, and the record's own `branch` equals it. Nothing
/// runs git.
pub fn owned_by(index: &Index, config: &Settled, branch: &str) -> BTreeSet<(String, String)> {
    index
        .family(Family::Releases)
        .flat_map(|entry| entry.values())
        .filter_map(|value| match value {
            ItemKind::Release(record) => Some(record),
            _ => None,
        })
        .filter(|record| {
            let channel = record.channel.as_str();
            config.ephemeral(channel)
                && config
                    .channel(channel)
                    .is_some_and(|declared| map_model::matches(&declared.branch, branch))
                && record.branch.as_deref() == Some(branch)
        })
        .map(|record| {
            (
                record.line.as_str().to_owned(),
                record.version.as_str().to_owned(),
            )
        })
        .collect()
}

fn carried(
    records: &[Release],
    release: &Release,
    seen: &mut BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let line = release.line();
    if !seen.insert(release.version().to_owned()) {
        return Err(format!(
            "release {line} {} reaches itself through base or promotes",
            release.version()
        ));
    }
    let mut slugs: BTreeSet<String> = release.includes().iter().cloned().collect();
    for (field, earlier) in [("base", release.base()), ("promotes", release.promotes())] {
        let Some(version) = earlier else { continue };
        let Some(earlier) = records.iter().find(|record| record.version() == version) else {
            return Err(format!(
                "release {line} {} names {field} {version}, which line {line} has no record of",
                release.version()
            ));
        };
        slugs.extend(carried(records, earlier, seen)?);
    }
    for deferred in release.deferred() {
        slugs.remove(deferred);
    }
    // `seen` is the path walked to here: a record two routes reach (a
    // base and a promoted prerelease that share one) is no circle.
    seen.remove(release.version());
    Ok(slugs)
}
