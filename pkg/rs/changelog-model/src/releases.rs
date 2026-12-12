//! The release index: each line's release records ordered newest
//! first, with the path and date checks the schema leaves to relmap.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use changelog_kdl::ItemKind;

use crate::config::Settled;
use crate::facts::ChangeFacts;
use crate::index::{Family, Identity, Index};
use crate::problem::Problem;
use crate::range;
use crate::version::Version;

/// One release record, as its document declares it and its path dates
/// it.
#[derive(Clone, Debug)]
pub struct Release {
    line: String,
    version: String,
    parsed: Option<Version>,
    channel: String,
    date: String,
    sealed: Option<String>,
    yanked: Option<String>,
    includes: Vec<String>,
    deferred: Vec<String>,
    base: Option<String>,
    promotes: Option<String>,
    built: Option<String>,
    path: PathBuf,
}

impl Release {
    pub fn line(&self) -> &str {
        &self.line
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// The `YYYY/MM/DD` date directory the record is filed under.
    pub fn date(&self) -> &str {
        &self.date
    }

    /// The commit the release was sealed at, once it is published.
    pub fn sealed(&self) -> Option<&str> {
        self.sealed.as_deref()
    }

    /// Why the release was yanked, once it must not be deployed any
    /// more.
    pub fn yanked(&self) -> Option<&str> {
        self.yanked.as_deref()
    }

    /// The version as SemVer precedence reads it, when it is one a
    /// line releases.
    pub fn parsed(&self) -> Option<&Version> {
        self.parsed.as_ref()
    }

    /// The changes the record includes, by slug.
    pub fn includes(&self) -> &[String] {
        &self.includes
    }

    /// The changes the record defers, by slug.
    pub fn deferred(&self) -> &[String] {
        &self.deferred
    }

    /// The version of the line's record this one is built on.
    pub fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// The version of the line's prerelease this one promotes.
    pub fn promotes(&self) -> Option<&str> {
        self.promotes.as_deref()
    }

    /// The built digest the record was written with, when its line
    /// declares a fingerprint.
    pub fn built(&self) -> Option<&str> {
        self.built.as_deref()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Newest first: by date directory, then by version within a day.
    fn newest_first(&self, other: &Self) -> Ordering {
        other
            .date
            .cmp(&self.date)
            .then_with(|| other.parsed.cmp(&self.parsed))
            .then_with(|| other.version.cmp(&self.version))
            .then_with(|| self.path.cmp(&other.path))
    }
}

/// One carry record: changes a line carries without a version, since
/// its built digest equals that of the release `version`.
#[derive(Clone, Debug)]
pub struct Carry {
    line: String,
    version: String,
    date: String,
    includes: Vec<String>,
    built: String,
    path: PathBuf,
}

impl Carry {
    pub fn line(&self) -> &str {
        &self.line
    }

    /// The release whose build the line still ships.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The `YYYY/MM/DD` date directory the record is filed under.
    pub fn date(&self) -> &str {
        &self.date
    }

    /// The changes the line carries without a version, by slug.
    pub fn includes(&self) -> &[String] {
        &self.includes
    }

    /// The built digest the line had when the record was written.
    pub fn built(&self) -> &str {
        &self.built
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Every line's release records, newest first, and its carry records.
#[derive(Clone, Debug, Default)]
pub struct Releases {
    lines: BTreeMap<String, Vec<Release>>,
    carries: BTreeMap<String, Vec<Carry>>,
}

impl Releases {
    /// Each line, by name, with its records newest first.
    pub fn lines(&self) -> impl Iterator<Item = (&str, &[Release])> {
        self.lines
            .iter()
            .map(|(line, records)| (line.as_str(), records.as_slice()))
    }

    /// The records of `line`, newest first.
    pub fn line(&self, line: &str) -> &[Release] {
        self.lines.get(line).map_or(&[], Vec::as_slice)
    }

    /// The carry records of `line`, in path order.
    pub fn carries(&self, line: &str) -> &[Carry] {
        self.carries.get(line).map_or(&[], Vec::as_slice)
    }

    /// Every change a sealed release carries: the ones it includes, and
    /// those of each release of its line it builds on or promotes, which
    /// it carries by reference. Such a change's record is never edited.
    pub fn sealed_changes(&self) -> BTreeSet<String> {
        let mut carried = BTreeSet::new();
        for records in self.lines.values() {
            let mut pending: Vec<&Release> = records
                .iter()
                .filter(|release| release.sealed().is_some())
                .collect();
            let mut seen = BTreeSet::new();
            while let Some(release) = pending.pop() {
                if !seen.insert(release.version()) {
                    continue;
                }
                carried.extend(release.includes().iter().cloned());
                for version in release.base().into_iter().chain(release.promotes()) {
                    pending.extend(records.iter().filter(|held| held.version() == version));
                }
            }
        }
        carried
    }

    /// The newest record of `line` on any channel that is not
    /// ephemeral, or `None` when the line has released nothing.
    pub fn latest_any<'a>(&'a self, line: &str, config: &Settled) -> Option<&'a Release> {
        self.line(line)
            .iter()
            .find(|release| !config.ephemeral(release.channel()))
    }
}

/// The release index of `index`, and every problem its release records
/// have, in path order: a record in a directory named by a bare
/// version, a record whose line or version disagrees with its path, a
/// record dated before a change it includes, a compat range relmap
/// does not accept, and a record not greater than one dated earlier in
/// its line and channel.
pub fn releases(index: &Index) -> (Releases, Vec<Problem>) {
    releases_with(index, &ChangeFacts::of(index))
}

/// [`releases`], the change records' dates taken from `changes`, so the
/// change documents need not be in `index`.
pub fn releases_with(index: &Index, changes: &ChangeFacts) -> (Releases, Vec<Problem>) {
    let mut problems = Vec::new();
    let under = index.dir().join("releases");
    let mut lines: BTreeMap<String, Vec<Release>> = BTreeMap::new();
    let mut carries: BTreeMap<String, Vec<Carry>> = BTreeMap::new();
    for entry in index.family(Family::Releases) {
        if entry
            .path()
            .strip_prefix(&under)
            .is_ok_and(bare_version_release)
        {
            problems.push(Problem::new(
                entry.path().to_path_buf(),
                &diagnostics::BARE_VERSION_RELEASE,
                diagnostics::BARE_VERSION_RELEASE.shape().to_owned(),
            ));
        }
        let Some(date) = entry.date() else { continue };
        for value in entry.values() {
            if let ItemKind::Carry(record) = value {
                let carry = Carry {
                    line: record.line.as_str().to_owned(),
                    version: record.version.as_str().to_owned(),
                    date: date.to_owned(),
                    includes: record
                        .includes
                        .iter()
                        .map(|change| change.written().to_owned())
                        .collect(),
                    built: record.built.digest.as_str().to_owned(),
                    path: entry.path().to_path_buf(),
                };
                for slug in &carry.includes {
                    if let Some(changed) = changes.date(slug)
                        && changed > date
                    {
                        problems.push(Problem::new(carry.path.clone(), &diagnostics::RELEASE_PREDATES_CHANGE, format!(
                            "carry {} {} is dated {date}, before change {slug} it includes (dated {changed})",
                            carry.line, carry.version
                        )));
                    }
                }
                carries.entry(carry.line.clone()).or_default().push(carry);
                continue;
            }
            let ItemKind::Release(record) = value else {
                continue;
            };
            let release = Release {
                line: record.line.as_str().to_owned(),
                version: record.version.as_str().to_owned(),
                parsed: Version::parse(record.version.as_str()),
                channel: record.channel.as_str().to_owned(),
                date: date.to_owned(),
                sealed: record.sealed.as_ref().map(|seal| {
                    seal.at
                        .as_ref()
                        .map(|at| at.as_str().to_owned())
                        .unwrap_or_default()
                }),
                yanked: record
                    .yanked
                    .as_ref()
                    .map(|yank| yank.reason.as_str().to_owned()),
                includes: record
                    .includes
                    .iter()
                    .map(|change| change.written().to_owned())
                    .collect(),
                deferred: record
                    .deferrals
                    .iter()
                    .flat_map(|deferral| &deferral.changes)
                    .map(|change| change.written().to_owned())
                    .collect(),
                base: record.base.as_ref().map(|v| v.as_str().to_owned()),
                promotes: record.promotes.as_ref().map(|v| v.as_str().to_owned()),
                built: record
                    .built
                    .as_ref()
                    .map(|built| built.digest.as_str().to_owned()),
                path: entry.path().to_path_buf(),
            };
            if let Some(Identity::Release { line, version }) = entry.identity()
                && (line != &release.line || version != &release.version)
            {
                problems.push(Problem::new(
                    release.path.clone(),
                    &diagnostics::RELEASE_PATH_MISMATCH,
                    format!(
                        "release record declares {} {}, but its path names {line} {version}",
                        release.line, release.version
                    ),
                ));
            }
            if release.yanked.is_some() && release.sealed.is_none() {
                problems.push(Problem::new(
                    release.path.clone(),
                    &diagnostics::YANKED_UNSEALED,
                    format!(
                        "release {} {} is yanked but not sealed; only a sealed release can be yanked",
                        release.line, release.version
                    ),
                ));
            }
            for compat in &record.compat {
                if let Some(reason) = range::malformed(compat.range.as_str()) {
                    problems.push(Problem::new(
                        release.path.clone(),
                        &diagnostics::MALFORMED_COMPAT_RANGE,
                        format!(
                            "release {} {} declares compat range \"{}\" for line {}, which is malformed: {reason}",
                            release.line,
                            release.version,
                            compat.range.as_str(),
                            compat.line.as_str()
                        ),
                    ));
                }
            }
            for slug in &release.includes {
                // A slug filed under two dates has no single date; the
                // schema rejects the duplicate, so this check leaves it.
                if let Some(changed) = changes.date(slug)
                    && changed > date
                {
                    problems.push(Problem::new(release.path.clone(), &diagnostics::RELEASE_PREDATES_CHANGE, format!(
                            "release {} {} is dated {date}, before change {slug} it includes (dated {changed})",
                            release.line, release.version
                        )));
                }
            }
            lines.entry(release.line.clone()).or_default().push(release);
        }
    }
    for records in lines.values_mut() {
        records.sort_by(Release::newest_first);
        problems.extend(out_of_order(records));
        problems.extend(below_stable(records));
    }
    for records in carries.values_mut() {
        records.sort_by(|a, b| a.path.cmp(&b.path));
        for carry in records.iter() {
            let held = lines
                .get(&carry.line)
                .is_some_and(|released| released.iter().any(|r| r.version == carry.version));
            if !held {
                problems.push(Problem::new(
                    carry.path.clone(),
                    &diagnostics::CARRY_UNKNOWN_RELEASE,
                    format!(
                        "carry {} {} names release {}, which line {} has no record of",
                        carry.line, carry.version, carry.version, carry.line
                    ),
                ));
            }
        }
    }
    problems.sort();
    (Releases { lines, carries }, problems)
}

/// Each record of one line, newest first, that is lower than the
/// greatest record dated earlier in its channel. An equal version is a
/// duplicate release, which the schema already rejects.
fn out_of_order(records: &[Release]) -> Vec<Problem> {
    let mut problems = Vec::new();
    for release in records {
        let Some(version) = &release.parsed else {
            continue;
        };
        let greatest = records
            .iter()
            .filter(|earlier| earlier.channel == release.channel && earlier.date < release.date)
            .filter_map(|earlier| earlier.parsed.as_ref().map(|parsed| (parsed, earlier)))
            .max_by(|(a, x), (b, y)| a.cmp(b).then_with(|| y.newest_first(x)));
        if let Some((earlier_version, earlier)) = greatest
            && version < earlier_version
        {
            problems.push(Problem::new(release.path.clone(), &diagnostics::RELEASE_OUT_OF_ORDER, format!(
                    "release {} {} on channel {} is dated {}, but is not greater than {} (dated {})",
                    release.line,
                    release.version,
                    release.channel,
                    release.date,
                    earlier.version,
                    earlier.date
                )));
        }
    }
    problems
}

/// Each prerelease record of one line, newest first, that is not
/// greater than the greatest stable record of the line dated earlier.
fn below_stable(records: &[Release]) -> Vec<Problem> {
    let mut problems = Vec::new();
    for release in records {
        let Some(version) = &release.parsed else {
            continue;
        };
        if !version.is_prerelease() {
            continue;
        }
        let greatest = records
            .iter()
            .filter(|stable| {
                !stable
                    .parsed
                    .as_ref()
                    .is_some_and(|parsed| parsed.is_prerelease())
            })
            .filter(|stable| stable.date < release.date)
            .filter_map(|stable| stable.parsed.as_ref().map(|parsed| (parsed, stable)))
            .max_by(|(a, x), (b, y)| a.cmp(b).then_with(|| y.newest_first(x)));
        if let Some((stable_version, stable)) = greatest
            && version < stable_version
        {
            problems.push(Problem::new(release.path.clone(), &diagnostics::PRERELEASE_BELOW_STABLE, format!(
                    "release {} {} on channel {} is dated {}, but is not greater than the line's stable {}",
                    release.line,
                    release.version,
                    release.channel,
                    release.date,
                    stable.version
                )));
        }
    }
    problems
}

/// Whether `relative` (under `changelog/releases/`) is a release record
/// in a directory named by a bare version, such as
/// `2026/10/02/tern/0.3.0/release.kdl`; a line name never begins with a
/// digit.
fn bare_version_release(relative: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    let [.., parent, file] = parts.as_slice() else {
        return false;
    };
    *file == "release.kdl"
        && parts.len() >= 5
        && parent
            .to_str()
            .and_then(|name| name.bytes().next())
            .is_some_and(|first| first.is_ascii_digit())
}
