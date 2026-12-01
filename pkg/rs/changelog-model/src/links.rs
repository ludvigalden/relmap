//! The checks the changelog schema leaves to relmap because they cross
//! into the map or the configuration: the names a changelog document
//! uses must resolve, and its texts must fit the configured limits.

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::ItemKind;
use unicode_segmentation::UnicodeSegmentation;

use crate::config::Settled;
use crate::index::{Entry, Family, Identity, Index};
use crate::problem::Problem;

/// How a touch names an input of the map: `input:NAME`.
const INPUT_UNIT: &str = "input:";

/// What the map declares that changelog documents name: its lines, the
/// units it holds, and the paths its classification claims.
pub trait MapNames {
    /// The channels `line` lists, in declaration order; `None` when the
    /// map declares no such line.
    fn line_channels(&self, line: &str) -> Option<Vec<&str>>;

    /// Whether `unit` is a component of `line`.
    fn line_holds(&self, line: &str, unit: &str) -> bool;

    /// Whether the map holds a component or part at `path`.
    fn holds_unit(&self, path: &str) -> bool;

    /// Whether a change touching `touch`, a path, pattern, or unit path,
    /// reaches at least one component, part, or input.
    fn claims(&self, touch: &str) -> bool;

    /// The line every release of `line` must declare a compat range for,
    /// when `line` declares `compat with=LINE required=#true`.
    fn required_compat(&self, line: &str) -> Option<&str>;
}

/// What the map and the changelog configuration declare at one
/// revision: the work tree, or a commit a sealed record stands on.
pub trait Declares {
    /// The map's names; `None` where there is no map.
    fn map(&self) -> Option<&dyn MapNames>;

    /// Whether the configuration declares category `name`.
    fn category(&self, name: &str) -> bool;

    /// Whether the configuration declares channel `name`.
    fn channel(&self, name: &str) -> bool;
}

/// Declares one kind of reference per entry, and `ReferenceKind::ALL`
/// from the same list, so no kind can be left out of it.
macro_rules! reference_kinds {
    ($($(#[$doc:meta])* $kind:ident = $name:literal,)*) => {
        /// Each kind of name a changelog record uses that resolves
        /// against the map or the configuration.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ReferenceKind {
            $($(#[$doc])* $kind,)*
        }

        impl ReferenceKind {
            /// Every kind, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$kind),*];

            /// The kind's name, as the fixture cases are named after it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name,)*
                }
            }
        }
    };
}

reference_kinds! {
    /// A change's `category`, in the configuration.
    Category = "category",
    /// A change's `touches` path, directory, pattern, or unit key.
    TouchPath = "touch-path",
    /// A change's `touches "input:NAME"`, an input of the map.
    TouchInput = "touch-input",
    /// A change's `note` unit, a component or part of the map.
    NoteUnit = "note-unit",
    /// A release's line, in the map.
    ReleaseLine = "release-line",
    /// A release's channel, in the configuration.
    ReleaseChannel = "release-channel",
    /// A release's channel, among those its line lists.
    LineChannel = "line-channel",
    /// A release's `compat` line, in the map.
    CompatLine = "compat-line",
    /// A release's `notes` unit, a component of its line.
    NotesUnit = "notes-unit",
    /// The compat range a release's line requires it to declare.
    RequiredCompat = "required-compat",
}

/// How a vet rule that reads a sealed record treats a pinned release:
/// one whose version files froze an identity its records still match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// It reads present state, so a pinned record is not judged by it:
    /// what the files froze stands for the record.
    SkippedForPinned,
    /// It checks the record against what the files froze.
    Integrity,
    /// It reads the sealed record alone, the same for every record.
    RecordOnly,
}

/// Declares the vet rules beside the reference kinds, and
/// `SealedRule::ALL` from the same list and every reference kind.
macro_rules! sealed_rules {
    ($($(#[$doc:meta])* $rule:ident = $name:literal => $disposition:ident,)*) => {
        /// Each vet rule that reads a sealed record.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum SealedRule {
            /// A name of one kind, resolved by [`resolves`].
            Reference(ReferenceKind),
            $($(#[$doc])* $rule,)*
        }

        impl SealedRule {
            /// Every rule: one per reference kind, then the others.
            pub fn all() -> Vec<Self> {
                let mut all: Vec<Self> =
                    ReferenceKind::ALL.iter().map(|kind| Self::Reference(*kind)).collect();
                all.extend([$(Self::$rule),*]);
                all
            }

            /// The rule's name, as the fixture cases are named after it.
            pub fn name(self) -> &'static str {
                match self {
                    Self::Reference(kind) => kind.name(),
                    $(Self::$rule => $name,)*
                }
            }

            pub fn disposition(self) -> Disposition {
                match self {
                    Self::Reference(_) => Disposition::SkippedForPinned,
                    $(Self::$rule => Disposition::$disposition,)*
                }
            }
        }
    };
}

sealed_rules! {
    /// The configured text limits (RELMAP-LEN001).
    Limits = "limits" => SkippedForPinned,
    /// The records hash to the identity the files froze (RELMAP-GEN010).
    Identity = "identity" => Integrity,
    /// The files' evidence digest holds (RELMAP-GEN011).
    Evidence = "evidence" => Integrity,
    /// The record reads under the changelog schema.
    Schema = "schema" => RecordOnly,
    /// Release dates, order and compat ranges (RELMAP-REL001 to REL005).
    ReleaseOrder = "release-order" => RecordOnly,
    /// A dated record's directory is its date.
    Placement = "placement" => RecordOnly,
}

/// The sealed records whose release's version files froze an identity
/// they still match: judged by what was frozen, not by present state.
#[derive(Clone, Debug, Default)]
pub struct Pinned {
    /// The changes the frozen identities cover.
    pub changes: BTreeSet<String>,
    /// Each pinned release, by line and version.
    pub releases: BTreeSet<(String, String)>,
    /// Each pinned release whose files also froze its notes documents.
    pub notes: BTreeSet<(String, String)>,
}

impl Pinned {
    fn release(&self, line: &str, version: &str) -> bool {
        self.releases
            .contains(&(line.to_owned(), version.to_owned()))
    }
}

/// One name a changelog record uses, of one [`ReferenceKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference<'a> {
    Category(&'a str),
    TouchPath(&'a str),
    /// The touch as written, `input:NAME`.
    TouchInput(&'a str),
    NoteUnit(&'a str),
    ReleaseLine(&'a str),
    ReleaseChannel(&'a str),
    LineChannel {
        line: &'a str,
        channel: &'a str,
    },
    CompatLine(&'a str),
    NotesUnit {
        line: &'a str,
        unit: &'a str,
    },
    /// The line requiring a compat range, and the line it is against.
    RequiredCompat {
        line: &'a str,
        with: &'a str,
    },
}

impl<'a> Reference<'a> {
    /// The reference a `touches` entry makes.
    pub fn touch(touch: &'a str) -> Self {
        if touch.starts_with(INPUT_UNIT) {
            Self::TouchInput(touch)
        } else {
            Self::TouchPath(touch)
        }
    }

    pub fn kind(&self) -> ReferenceKind {
        match self {
            Self::Category(_) => ReferenceKind::Category,
            Self::TouchPath(_) => ReferenceKind::TouchPath,
            Self::TouchInput(_) => ReferenceKind::TouchInput,
            Self::NoteUnit(_) => ReferenceKind::NoteUnit,
            Self::ReleaseLine(_) => ReferenceKind::ReleaseLine,
            Self::ReleaseChannel(_) => ReferenceKind::ReleaseChannel,
            Self::LineChannel { .. } => ReferenceKind::LineChannel,
            Self::CompatLine(_) => ReferenceKind::CompatLine,
            Self::NotesUnit { .. } => ReferenceKind::NotesUnit,
            Self::RequiredCompat { .. } => ReferenceKind::RequiredCompat,
        }
    }
}

/// Whether `reference` resolves against what `at` declares. The one
/// resolver: the work tree and every past revision are asked the same.
pub fn resolves(at: &dyn Declares, reference: &Reference<'_>) -> bool {
    let map = at.map();
    let in_map = |held: &dyn Fn(&dyn MapNames) -> bool| map.is_some_and(held);
    match *reference {
        Reference::Category(name) => at.category(name),
        Reference::TouchPath(touch) | Reference::TouchInput(touch) => {
            in_map(&|map| map.claims(touch))
        }
        Reference::NoteUnit(unit) => in_map(&|map| map.holds_unit(unit)),
        Reference::ReleaseLine(line) | Reference::CompatLine(line) => {
            in_map(&|map| map.line_channels(line).is_some())
        }
        Reference::ReleaseChannel(channel) => at.channel(channel),
        Reference::LineChannel { line, channel } => in_map(&|map| {
            map.line_channels(line)
                .is_some_and(|listed| listed.contains(&channel))
        }),
        Reference::NotesUnit { line, unit } => in_map(&|map| map.line_holds(line, unit)),
        // Met where the map declares the line without requiring it.
        Reference::RequiredCompat { line, with } => in_map(&|map| {
            map.line_channels(line).is_some() && map.required_compat(line) != Some(with)
        }),
    }
}

/// What a sealed record stands on: the commits of a released change, or
/// the commit a sealed release is sealed at.
pub enum Anchor<'a> {
    Change {
        slug: &'a str,
        commits: Vec<&'a str>,
    },
    Release {
        at: &'a str,
    },
}

impl Anchor<'_> {
    /// How a finding says the history did not hold the name either.
    fn missed(&self) -> &'static str {
        match self {
            Self::Change { .. } => "no commit the change names held",
            Self::Release { .. } => "the commit the release is sealed at did not hold",
        }
    }
}

/// The history a sealed record is judged against once the work tree no
/// longer declares what it names.
pub trait History {
    /// Whether `held` answers yes for what one revision `anchor` stands
    /// for declared: each commit, followed through the rewrite records,
    /// and its first parent, which holds what the commit deleted.
    fn any(&self, anchor: &Anchor<'_>, held: &mut dyn FnMut(&dyn Declares) -> bool) -> bool;
}

/// The work tree's configuration and map, as [`resolves`] asks them.
struct Head<'a> {
    settled: &'a Settled,
    map: Option<&'a dyn MapNames>,
}

impl Declares for Head<'_> {
    fn map(&self) -> Option<&dyn MapNames> {
        self.map
    }

    fn category(&self, name: &str) -> bool {
        self.settled.category_names().contains(&name)
    }

    fn channel(&self, name: &str) -> bool {
        self.settled.channel_names().contains(&name)
    }
}

/// Every name a changelog document uses that does not resolve, in path
/// order. Configuration names are checked against `settled`; map names
/// against `map`, which is `None` for a repository without a map.
///
/// A pinned record is not judged at all (see [`Pinned`]). Another
/// sealed record's name that does not resolve passes where `history`
/// says it did at what the record stands on (see [`Anchor`]): such a
/// record is never edited. A pending one is judged as its release.
pub fn links(
    index: &Index,
    settled: &Settled,
    map: Option<&dyn MapNames>,
    history: Option<&dyn History>,
    pinned: &Pinned,
) -> Vec<Problem> {
    let head = Head { settled, map };
    let channels = settled.channel_names();
    let categories = settled.category_names();
    let released = released(index);
    let seals = seals(index);
    let mut problems = Vec::new();
    let mut judge = |entry: &Entry,
                     reference: Reference<'_>,
                     (anchor, frozen): (Option<&Anchor<'_>>, bool),
                     code: &'static diagnostics::Code,
                     message: String| {
        let rule = SealedRule::Reference(reference.kind());
        if frozen && rule.disposition() == Disposition::SkippedForPinned {
            return;
        }
        if resolves(&head, &reference) {
            return;
        }
        let message = match anchor {
            None => message,
            Some(anchor) => {
                let held = history.is_some_and(|history| {
                    history.any(anchor, &mut |past| resolves(past, &reference))
                });
                if held {
                    return;
                }
                format!("{message}, and which {}", anchor.missed())
            }
        };
        problems.push(problem(entry, code, message));
    };
    for entry in index.family(Family::Changes) {
        for value in entry.values() {
            let ItemKind::Change(change) = value else {
                continue;
            };
            let slug = change.slug.as_str();
            let anchor = released.contains(slug).then(|| Anchor::Change {
                slug,
                commits: change.commits.iter().map(|hash| hash.as_str()).collect(),
            });
            let anchor = (anchor.as_ref(), pinned.changes.contains(slug));
            if let Some(category) = &change.category {
                judge(
                    entry,
                    Reference::Category(category.as_str()),
                    anchor,
                    &diagnostics::UNKNOWN_CATEGORY,
                    format!(
                        "change {slug} names category {category}, which changelog/config.kdl does not declare (declared: {})",
                        categories.join(" ")
                    ),
                );
            }
            if map.is_none() {
                continue;
            }
            for touch in unique(change.touches.iter().map(String::as_str)) {
                judge(
                    entry,
                    Reference::touch(touch),
                    anchor,
                    &diagnostics::UNCLAIMED_TOUCH,
                    format!(
                        "change {slug} touches {touch}, which no component, part, or input of the map claims"
                    ),
                );
            }
            for unit in unique(change.notes.iter().map(|note| note.unit.as_str())) {
                judge(
                    entry,
                    Reference::NoteUnit(unit),
                    anchor,
                    &diagnostics::UNKNOWN_NOTE_UNIT,
                    format!(
                        "change {slug} has a note for unit \"{unit}\", which the map does not hold"
                    ),
                );
            }
        }
    }
    for entry in index.family(Family::Releases) {
        if let (
            Some(map),
            Some(Identity::Notes {
                line,
                version,
                unit,
            }),
        ) = (map, entry.identity())
            && map.line_channels(line).is_some()
        {
            let anchor = seals
                .get(&(line.as_str(), version.as_str()))
                .map(|at| Anchor::Release { at });
            let frozen = pinned
                .notes
                .contains(&(line.to_owned(), version.to_owned()));
            judge(
                entry,
                Reference::NotesUnit { line, unit },
                (anchor.as_ref(), frozen),
                &diagnostics::NOTES_OUTSIDE_LINE,
                format!(
                    "release {line} {version} has notes for \"{unit}\", which is not a component of line {line}"
                ),
            );
        }
        for value in entry.values() {
            let ItemKind::Release(release) = value else {
                continue;
            };
            let line = release.line.as_str();
            let version = release.version.as_str();
            let channel = release.channel.as_str();
            let anchor = release.sealed.as_ref().map(|seal| Anchor::Release {
                at: seal.at.as_str(),
            });
            let anchor = (anchor.as_ref(), pinned.release(line, version));
            judge(
                entry,
                Reference::ReleaseChannel(channel),
                anchor,
                &diagnostics::UNKNOWN_RELEASE_CHANNEL,
                format!(
                    "release {line} {version} is on channel {channel}, which changelog/config.kdl does not declare (declared: {})",
                    channels.join(" ")
                ),
            );
            let Some(map) = map else { continue };
            match map.line_channels(line) {
                None => judge(
                    entry,
                    Reference::ReleaseLine(line),
                    anchor,
                    &diagnostics::UNKNOWN_RELEASE_LINE,
                    format!(
                        "release {line} {version} names line {line}, which the map does not declare"
                    ),
                ),
                // A channel the configuration lacks is reported once,
                // as such, and not again against the line.
                Some(listed) if channels.contains(&channel) => judge(
                    entry,
                    Reference::LineChannel { line, channel },
                    anchor,
                    &diagnostics::CHANNEL_NOT_ON_LINE,
                    format!(
                        "release {line} {version} is on channel {channel}, which line {line} does not list (listed: {})",
                        listed.join(" ")
                    ),
                ),
                Some(_) => {}
            }
            for compat in unique(release.compat.iter().map(|compat| compat.line.as_str())) {
                judge(
                    entry,
                    Reference::CompatLine(compat),
                    anchor,
                    &diagnostics::UNKNOWN_COMPAT_LINE,
                    format!(
                        "release {line} {version} declares compat with line {compat}, which the map does not declare"
                    ),
                );
            }
            if let Some(with) = map.required_compat(line)
                && !release
                    .compat
                    .iter()
                    .any(|compat| compat.line.as_str() == with)
            {
                judge(
                    entry,
                    Reference::RequiredCompat { line, with },
                    anchor,
                    &diagnostics::MISSING_REQUIRED_COMPAT,
                    format!(
                        "release {line} {version} declares no compat range for line {with}, which line {line} requires"
                    ),
                );
            }
        }
    }
    problems.sort();
    problems
}

/// The commit each sealed release is sealed at, by line and version.
fn seals(index: &Index) -> BTreeMap<(&str, &str), &str> {
    let mut seals = BTreeMap::new();
    for entry in index.family(Family::Releases) {
        for value in entry.values() {
            if let ItemKind::Release(release) = value
                && let Some(seal) = &release.sealed
            {
                seals.insert(
                    (release.line.as_str(), release.version.as_str()),
                    seal.at.as_str(),
                );
            }
        }
    }
    seals
}

pub fn limits(index: &Index, settled: &Settled, pinned: &Pinned) -> Vec<Problem> {
    let Some(limits) = &settled.config().limits else {
        return Vec::new();
    };
    let skipped = SealedRule::Limits.disposition() == Disposition::SkippedForPinned;
    let max = |limit: &Option<changelog_kdl::types::Limit>| limit.as_ref().map(|limit| limit.max);
    let change_summary = max(&limits.change_summary);
    let release_summary = max(&limits.release_summary);
    let release_paragraph = max(&limits.release_paragraph);
    let mut problems = Vec::new();
    let mut check = |entry: &Entry, field: &str, what: &str, text: &str, max: Option<i64>| {
        let Some(max) = max else { return };
        let length = text.graphemes(true).count();
        if i64::try_from(length).map_or(true, |length| length > max) {
            problems.push(problem(
                entry,
                &diagnostics::TEXT_OVER_LIMIT,
                format!("the {field} of {what} is {length} graphemes, over the limit of {max}"),
            ));
        }
    };
    for entry in index.entries() {
        for value in entry.values() {
            match value {
                ItemKind::Change(change)
                    if !(skipped && pinned.changes.contains(change.slug.as_str())) =>
                {
                    check(
                        entry,
                        "summary",
                        &format!("change {}", change.slug.as_str()),
                        change.summary.as_str(),
                        change_summary,
                    );
                }
                ItemKind::Release(release)
                    if !(skipped
                        && pinned.release(release.line.as_str(), release.version.as_str())) =>
                {
                    let what = format!(
                        "release {} {}",
                        release.line.as_str(),
                        release.version.as_str()
                    );
                    check(
                        entry,
                        "summary",
                        &what,
                        release.summary.as_str(),
                        release_summary,
                    );
                    check(
                        entry,
                        "paragraph",
                        &what,
                        release.paragraph.as_str(),
                        release_paragraph,
                    );
                }
                _ => {}
            }
        }
    }
    problems.sort();
    problems
}

fn problem(entry: &Entry, code: &'static diagnostics::Code, message: String) -> Problem {
    Problem::new(entry.path().to_path_buf(), code, message)
}

/// Every change a sealed release carries: the ones it includes, and
/// those of each release of its line it builds on or promotes, which it
/// carries by reference.
fn released(index: &Index) -> BTreeSet<&str> {
    struct Record<'a> {
        sealed: bool,
        includes: Vec<&'a str>,
        carried: Vec<&'a str>,
    }
    let mut records: BTreeMap<(&str, &str), Record<'_>> = BTreeMap::new();
    for entry in index.family(Family::Releases) {
        for value in entry.values() {
            let ItemKind::Release(release) = value else {
                continue;
            };
            records.insert(
                (release.line.as_str(), release.version.as_str()),
                Record {
                    sealed: release.sealed.is_some(),
                    includes: release
                        .includes
                        .iter()
                        .map(|change| change.written())
                        .collect(),
                    carried: release
                        .base
                        .iter()
                        .chain(&release.promotes)
                        .map(|version| version.as_str())
                        .collect(),
                },
            );
        }
    }
    let mut released = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pending: Vec<(&str, &str)> = records
        .iter()
        .filter(|(_, record)| record.sealed)
        .map(|(key, _)| *key)
        .collect();
    while let Some(key) = pending.pop() {
        if !seen.insert(key) {
            continue;
        }
        let Some(record) = records.get(&key) else {
            continue;
        };
        released.extend(record.includes.iter().copied());
        pending.extend(record.carried.iter().map(|version| (key.0, *version)));
    }
    released
}

/// Each name once, in first-written order: a name repeated in one
/// document is one unresolved name, reported once.
fn unique<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = BTreeSet::new();
    names.filter(|name| seen.insert(*name)).collect()
}
