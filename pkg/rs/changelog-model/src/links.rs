//! The checks the changelog schema leaves to relmap because they cross
//! into the map or the configuration: the names a changelog document
//! uses must resolve, and its texts must fit the configured limits.

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::ItemKind;
use unicode_segmentation::UnicodeSegmentation;

use crate::config::Settled;
use crate::index::{Entry, Family, Identity, Index};
use crate::problem::Problem;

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

/// The history a released change is judged against once the map no
/// longer claims what it names: a touch, or a note's unit.
pub trait History {
    /// Whether `name` stood at one of `commits`, as change `change`
    /// writes them, or at its first parent: the map's `input NAME` for
    /// `input:NAME`, else a file, directory, or pattern match there.
    fn held(&self, change: &str, commits: &[&str], name: &str) -> bool;
}

/// Every name a changelog document uses that does not resolve, in path
/// order. Configuration names are checked against `settled`; map names
/// against `map`, which is `None` for a repository without a map.
///
/// A touch the map does not claim, or a note's unit it does not hold,
/// fails, unless the change is released (a sealed release carries it)
/// and `history` says one of its commits, or that commit's parent,
/// held it: the record describes those commits, and is never edited.
///
/// A pending change is judged against the map alone, as its release.
pub fn links(
    index: &Index,
    settled: &Settled,
    map: Option<&dyn MapNames>,
    history: Option<&dyn History>,
) -> Vec<Problem> {
    let channels = settled.channel_names();
    let categories = settled.category_names();
    let released = released(index);
    let mut problems = Vec::new();
    for entry in index.family(Family::Changes) {
        for value in entry.values() {
            let ItemKind::Change(change) = value else {
                continue;
            };
            let slug = change.slug.as_str();
            if let Some(category) = &change.category
                && !categories.contains(&category.as_str())
            {
                problems.push(problem(
                    entry,
                    &diagnostics::UNKNOWN_CATEGORY,
                    format!(
                        "change {slug} names category {category}, which changelog/config.kdl does not declare (declared: {})",
                        categories.join(" ")
                    ),
                ));
            }
            let Some(map) = map else { continue };
            let sealed = released.contains(slug);
            let commits: Vec<&str> = change.commits.iter().map(|hash| hash.as_str()).collect();
            for touch in unique(change.touches.iter().map(String::as_str)) {
                if map.claims(touch) {
                    continue;
                }
                if !sealed {
                    problems.push(problem(
                        entry,
                        &diagnostics::UNCLAIMED_TOUCH,
                        format!(
                            "change {slug} touches {touch}, which no component, part, or input of the map claims"
                        ),
                    ));
                } else if !history.is_some_and(|history| history.held(slug, &commits, touch)) {
                    problems.push(problem(
                        entry,
                        &diagnostics::UNCLAIMED_TOUCH,
                        format!(
                            "change {slug} touches {touch}, which no component, part, or input of the map claims, and which no commit the change names held"
                        ),
                    ));
                }
            }
            for unit in unique(change.notes.iter().map(|note| note.unit.as_str())) {
                if map.holds_unit(unit) {
                    continue;
                }
                if !sealed {
                    problems.push(problem(
                        entry,
                        &diagnostics::UNKNOWN_NOTE_UNIT,
                        format!(
                            "change {slug} has a note for unit \"{unit}\", which the map does not hold"
                        ),
                    ));
                } else if !history.is_some_and(|history| history.held(slug, &commits, unit)) {
                    problems.push(problem(
                        entry,
                        &diagnostics::UNKNOWN_NOTE_UNIT,
                        format!(
                            "change {slug} has a note for unit \"{unit}\", which the map does not hold, and which no commit the change names held"
                        ),
                    ));
                }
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
            && !map.line_holds(line, unit)
        {
            problems.push(problem(
                entry,
                &diagnostics::NOTES_OUTSIDE_LINE,
                format!(
                    "release {line} {version} has notes for \"{unit}\", which is not a component of line {line}"
                ),
            ));
        }
        for value in entry.values() {
            let ItemKind::Release(release) = value else {
                continue;
            };
            let line = release.line.as_str();
            let version = release.version.as_str();
            let channel = release.channel.as_str();
            if !channels.contains(&channel) {
                problems.push(problem(
                    entry,
                    &diagnostics::UNKNOWN_RELEASE_CHANNEL,
                    format!(
                        "release {line} {version} is on channel {channel}, which changelog/config.kdl does not declare (declared: {})",
                        channels.join(" ")
                    ),
                ));
            }
            let Some(map) = map else { continue };
            match map.line_channels(line) {
                None => problems.push(problem(
                    entry,
                    &diagnostics::UNKNOWN_RELEASE_LINE,
                    format!(
                        "release {line} {version} names line {line}, which the map does not declare"
                    ),
                )),
                // A channel the configuration lacks is reported once,
                // as such, and not again against the line.
                Some(listed) if channels.contains(&channel) && !listed.contains(&channel) => {
                    problems.push(problem(
                        entry,
                        &diagnostics::CHANNEL_NOT_ON_LINE,
                        format!(
                            "release {line} {version} is on channel {channel}, which line {line} does not list (listed: {})",
                            listed.join(" ")
                        ),
                    ));
                }
                Some(_) => {}
            }
            for compat in unique(release.compat.iter().map(|compat| compat.line.as_str())) {
                if map.line_channels(compat).is_none() {
                    problems.push(problem(
                        entry,
                        &diagnostics::UNKNOWN_COMPAT_LINE,
                        format!(
                            "release {line} {version} declares compat with line {compat}, which the map does not declare"
                        ),
                    ));
                }
            }
            if let Some(with) = map.required_compat(line)
                && !release
                    .compat
                    .iter()
                    .any(|compat| compat.line.as_str() == with)
            {
                problems.push(problem(
                    entry,
                    &diagnostics::MISSING_REQUIRED_COMPAT,
                    format!(
                        "release {line} {version} declares no compat range for line {with}, which line {line} requires"
                    ),
                ));
            }
        }
    }
    problems.sort();
    problems
}

/// Every change summary, release summary, and release paragraph longer
/// than the limit the configuration settles on, counted in extended
/// grapheme clusters, in path order. A limit the configuration does not
/// set is not checked.
pub fn limits(index: &Index, settled: &Settled) -> Vec<Problem> {
    let Some(limits) = &settled.config().limits else {
        return Vec::new();
    };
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
                ItemKind::Change(change) => check(
                    entry,
                    "summary",
                    &format!("change {}", change.slug.as_str()),
                    change.summary.as_str(),
                    change_summary,
                ),
                ItemKind::Release(release) => {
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
