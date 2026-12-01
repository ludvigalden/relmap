//! What an export selects, as every target reads it: the default
//! record set, pending changes, each commit ref resolved by the
//! rewrite records alone, and each change's reach. Nothing runs git.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use changelog_kdl::ItemKind;
use changelog_model::{Family, Identity, Index, Release, Releases, Rewrites, Settled, Via};
use map_model::Outcome;
use release_model::{Pins, ReleaseState};

use crate::affected;
use crate::vet::{Declared, Mapped};

/// One release the default selection keeps, with the changes it
/// carries.
pub(crate) struct Kept<'r> {
    pub(crate) release: &'r Release,
    /// Whether the record is its line's current release.
    pub(crate) current: bool,
    /// Whether the version is a stable one, not a prerelease.
    pub(crate) stable: bool,
    /// The changes attached to this release, by slug: its own and, for
    /// one built on or promoting earlier records, theirs, each change
    /// attached to the oldest kept release that carries it.
    pub(crate) changes: BTreeSet<String>,
    /// Every change the record carries, wherever it is attached.
    pub(crate) carries: BTreeSet<String>,
}

/// The default record set of one line, newest first.
pub(crate) struct Line<'r> {
    pub(crate) current: Option<&'r Release>,
    pub(crate) kept: Vec<Kept<'r>>,
}

/// The default record set of every line, by line name.
pub(crate) struct Selection<'r> {
    pub(crate) lines: BTreeMap<String, Line<'r>>,
}

/// The branch an export is built on, as the pipeline names it: the
/// ephemeral records it owns count as releases of it. Never detected.
pub(crate) struct Branch {
    pub(crate) name: Option<String>,
    /// The (line, version) of every ephemeral record cut on the branch:
    /// its channel's branch pattern matches the name and its own branch
    /// property equals it.
    pub(crate) owned: BTreeSet<(String, String)>,
}

impl Branch {
    /// No branch given: no ephemeral record is ever a release.
    pub(crate) fn none() -> Self {
        Branch {
            name: None,
            owned: BTreeSet::new(),
        }
    }

    /// The release state of `releases` as this branch reads it.
    pub(crate) fn state<'r, 'c>(
        &'c self,
        releases: &'r Releases,
        config: &'c Settled,
    ) -> ReleaseState<'r, 'c> {
        ReleaseState::on_branch(releases, config, &self.owned)
    }
}

/// The branch `name` names: the ephemeral records of `index` cut on
/// it. Nothing runs git; with no name, the branch owns nothing.
pub(crate) fn branch(index: &Index, config: &Settled, name: Option<&str>) -> Branch {
    let Some(name) = name else {
        return Branch::none();
    };
    Branch {
        name: Some(name.to_owned()),
        owned: release_model::owned_by(index, config, name),
    }
}

/// The default selection: every stable release; each line's current
/// release over the channels that count on `branch`, whether sealed or
/// not; and nothing else. A non-stable current
/// release carries every change of the records it is built on or
/// promotes, and of every other record of a channel that is not
/// ephemeral dated after the line's last stable release.
pub(crate) fn select<'r>(
    releases: &'r Releases,
    config: &Settled,
    branch: &Branch,
) -> Result<Selection<'r>, String> {
    let state = branch.state(releases, config);
    let mut lines = BTreeMap::new();
    for (name, records) in releases.lines() {
        let current = state.current_of_line(name);
        let mut kept: Vec<Kept<'r>> = records
            .iter()
            .filter_map(|release| {
                let is_current = current.is_some_and(|c| std::ptr::eq(c, release));
                if config.ephemeral(release.channel()) && !is_current {
                    return None;
                }
                let stable = stable(release);
                (stable || is_current).then(|| Kept {
                    release,
                    current: is_current,
                    stable,
                    changes: BTreeSet::new(),
                    carries: BTreeSet::new(),
                })
            })
            .collect();
        let mut attached: BTreeSet<String> = BTreeSet::new();
        for entry in kept.iter_mut().rev() {
            let mut carried = state.carried(entry.release)?;
            if entry.current && !entry.stable {
                carried.extend(since_stable(&state, records, entry.release, config)?);
            }
            entry.changes = carried.difference(&attached).cloned().collect();
            attached.extend(entry.changes.iter().cloned());
            entry.carries = carried;
        }
        lines.insert(name.to_owned(), Line { current, kept });
    }
    Ok(Selection { lines })
}

/// The release `version` of `line` as the selection shows it: the
/// selection's own entry when it keeps the release, else one carrying
/// what the release carries less what every kept release older than it
/// carries. `None` when the line has no such release.
pub(crate) fn kept_of<'r>(
    selection: &Selection<'r>,
    releases: &'r Releases,
    config: &Settled,
    branch: &Branch,
    line: &str,
    version: &str,
) -> Result<Option<Kept<'r>>, String> {
    let records = releases.line(line);
    let Some(at) = records
        .iter()
        .position(|release| release.version() == version)
    else {
        return Ok(None);
    };
    let release = &records[at];
    let kept = selection.lines.get(line).map(|line| line.kept.as_slice());
    let own = kept
        .into_iter()
        .flatten()
        .find(|entry| std::ptr::eq(entry.release, release));
    if let Some(own) = own {
        return Ok(Some(Kept {
            release: own.release,
            current: own.current,
            stable: own.stable,
            changes: own.changes.clone(),
            carries: own.carries.clone(),
        }));
    }
    let state = branch.state(releases, config);
    let carries = state.carried(release)?;
    // Records are newest first: a kept release after this one is older.
    let older: BTreeSet<&String> = kept
        .into_iter()
        .flatten()
        .filter(|entry| {
            records
                .iter()
                .position(|record| std::ptr::eq(record, entry.release))
                .is_some_and(|position| position > at)
        })
        .flat_map(|entry| &entry.carries)
        .collect();
    let changes = carries
        .iter()
        .filter(|slug| !older.contains(slug))
        .cloned()
        .collect();
    Ok(Some(Kept {
        release,
        current: false,
        stable: stable(release),
        changes,
        carries,
    }))
}

/// What the records of a channel that is not ephemeral, newer than the
/// line's last stable release and older than `current`, carry, less
/// what `current` defers. `records` are newest first.
fn since_stable(
    state: &ReleaseState<'_, '_>,
    records: &[Release],
    current: &Release,
    config: &Settled,
) -> Result<BTreeSet<String>, String> {
    let mut slugs = BTreeSet::new();
    for release in records
        .iter()
        .skip_while(|release| !std::ptr::eq(*release, current))
        .skip(1)
        .take_while(|release| !stable(release))
        .filter(|release| !config.ephemeral(release.channel()))
    {
        slugs.extend(state.carried(release)?);
    }
    for deferred in current.deferred() {
        slugs.remove(deferred);
    }
    Ok(slugs)
}

/// Whether a record's version is a stable one: it parses, and has no
/// prerelease part.
pub(crate) fn stable(release: &Release) -> bool {
    release
        .parsed()
        .is_some_and(|version| !version.is_prerelease())
}

/// The declared changes not released as `branch` reads release
/// state: on a channel that is not ephemeral, or by an ephemeral record
/// the branch cut. A change a record defers stays pending. By slug.
pub(crate) fn pending(
    index: &Index,
    releases: &Releases,
    config: &Settled,
    branch: &Branch,
) -> Result<BTreeSet<String>, String> {
    let released = branch
        .state(releases, config)
        .released_changes(None, None)?;
    Ok(change_dates(index)
        .into_keys()
        .filter(|slug| !released.contains(slug))
        .collect())
}

/// Each declared change's date directory, `YYYY/MM/DD`, by slug: read
/// from where the documents are filed, never from their contents.
pub(crate) fn change_dates(index: &Index) -> BTreeMap<String, String> {
    index
        .family(Family::Changes)
        .filter_map(|entry| match (entry.identity(), entry.date()) {
            (Some(Identity::Slug(slug)), Some(date)) => Some((slug.clone(), date.to_owned())),
            _ => None,
        })
        .collect()
}

/// One commit ref as written and the commit it stands for.
pub(crate) struct Resolved {
    pub(crate) raw: String,
    pub(crate) commit: String,
    pub(crate) via: Via,
}

/// Each change's commit refs as written, by slug, in declared order:
/// all the commit resolution reads of a change.
pub(crate) fn written_refs(index: &Index) -> BTreeMap<String, Vec<String>> {
    index
        .family(Family::Changes)
        .flat_map(|entry| entry.values())
        .filter_map(|value| match value {
            ItemKind::Change(change) => Some((
                change.slug.as_str().to_owned(),
                change
                    .commits
                    .iter()
                    .map(|hash| hash.as_str().to_owned())
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

/// Every change's commit refs, by slug, each resolved through the
/// rewrite records alone, in declared order.
pub(crate) fn commits(
    written: &BTreeMap<String, Vec<String>>,
    rewrites: &Rewrites,
) -> BTreeMap<String, Vec<Resolved>> {
    written
        .iter()
        .map(|(slug, refs)| {
            let resolved = refs
                .iter()
                .map(|raw| {
                    let (commit, via) = rewrites.declared(Some(slug), raw);
                    Resolved {
                        raw: raw.clone(),
                        commit,
                        via,
                    }
                })
                .collect();
            (slug.clone(), resolved)
        })
        .collect()
}

/// The distinct commits of `refs`, in declared order.
pub(crate) fn distinct(refs: &[Resolved]) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    refs.iter()
        .map(|resolved| resolved.commit.as_str())
        .filter(|commit| seen.insert(*commit))
        .collect()
}

/// One component a change reaches, with the explanation path.
pub(crate) struct Reached {
    pub(crate) component: String,
    pub(crate) via: Vec<String>,
}

/// What the committed version files pin, keyed by (line, version):
/// the components each released change reaches, by change slug, and
/// the members the release has a version file for, all by map path.
#[derive(Default)]
pub(crate) struct Pinned {
    pub(crate) reach: BTreeMap<(String, String), BTreeMap<String, Vec<Reached>>>,
    pub(crate) members: BTreeMap<(String, String), BTreeSet<String>>,
}

/// The reach and members the version files under `root` pin.
pub(crate) fn pinned(root: &Path) -> Result<Pinned, String> {
    let pins = Pins::read(root)?;
    let mut found = Pinned::default();
    for (_, version, pin) in pins.iter() {
        let key = (pin.line.clone(), version.to_owned());
        found
            .members
            .entry(key.clone())
            .or_default()
            .insert(pin.path.clone());
        let release = found.reach.entry(key).or_default();
        for (slug, via) in &pin.changes {
            release.entry(slug.clone()).or_default().push(Reached {
                component: pin.path.clone(),
                via: via.clone(),
            });
        }
    }
    for changes in found.reach.values_mut() {
        for reached in changes.values_mut() {
            reached.sort_by(|a, b| a.component.cmp(&b.component));
        }
    }
    Ok(found)
}

/// The commits connected to a release that carries `carried`: how many
/// distinct ones the changes resolve to, and the last ref of the change
/// with the greatest (date, slug). `None` when nothing is carried.
pub(crate) fn connected<'c>(
    carried: &BTreeSet<String>,
    commits: &'c BTreeMap<String, Vec<Resolved>>,
    dates: &BTreeMap<String, String>,
) -> Option<(&'c str, usize)> {
    let mut all = BTreeSet::new();
    let mut latest: Option<((&str, &str), &str)> = None;
    for slug in carried {
        let Some(refs) = commits.get(slug) else {
            continue;
        };
        all.extend(refs.iter().map(|resolved| resolved.commit.as_str()));
        let Some(last) = refs.last() else { continue };
        let rank = (dates.get(slug).map_or("", String::as_str), slug.as_str());
        if latest.is_none_or(|(best, _)| rank > best) {
            latest = Some((rank, last.commit.as_str()));
        }
    }
    latest.map(|(_, commit)| (commit, all.len()))
}

/// Which components each of the `pending` changes reaches, by slug, as
/// the map walks it today; no version file pins an unreleased change.
pub(crate) fn walked(
    mapped: &Mapped,
    declared: &Declared,
    pending: &BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<Reached>>, String> {
    let components: BTreeSet<&str> = mapped
        .classified
        .components()
        .map(|(path, _)| path)
        .collect();
    let mut found = BTreeMap::new();
    for slug in pending {
        let Some(change) = declared.changes.get(slug) else {
            continue;
        };
        let walk = affected::walk(mapped, declared, slug, change)?;
        let mut reached: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for unit in &walk.units {
            if unit.outcome != Outcome::Stale && components.contains(unit.unit.as_str()) {
                reached
                    .entry(unit.unit.clone())
                    .or_insert_with(|| unit.path.clone());
            }
        }
        found.insert(
            slug.clone(),
            reached
                .into_iter()
                .map(|(component, via)| Reached { component, via })
                .collect(),
        );
    }
    Ok(found)
}
