//! The derivation itself: release records walked oldest first per line,
//! each releasable member of the line judged against the changes the
//! record carries, cumulatively through `base` and `promotes`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use changelog_kdl::ItemKind;
use changelog_kdl::types::{Change, Release};
use changelog_model::{Family, Index, Owner, Resolution, Settled, Version};
use map_model::{Classification, Graph, Identities, Impact, Model, Reach, Seed};
use serde_json::Value;

use crate::DIVERGENT_HEADS;
use crate::ancestry::Ancestry;
use crate::basis::Basis;
use crate::pin::{Evidence, Pins, Stamp};
use crate::seal::Breach;

/// Why a version file exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// Propagation reached the component.
    Affected,
    /// An unaffected member of a lockstep line, rebuilt because the
    /// version is part of its artifacts.
    Line,
    /// A stable release that only promotes a prerelease.
    Promoted,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Affected => "affected",
            Reason::Line => "line",
            Reason::Promoted => "promoted",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Reason::Affected, Reason::Line, Reason::Promoted]
            .into_iter()
            .find(|reason| reason.as_str() == text)
    }
}

/// One change as a record carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeEntry {
    pub id: String,
    /// The commits the change's refs resolve to, sorted and distinct.
    pub commits: Vec<String>,
    /// The seeded unit, then each edge kind and the unit it reaches.
    pub via: Vec<String>,
}

/// One (component, version) record, every field but its identity.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Record {
    pub component: String,
    pub path: String,
    pub id: Option<String>,
    pub line: String,
    pub version: String,
    pub channel: String,
    /// The release record's path from the repository root.
    pub release: String,
    pub promotes: Option<String>,
    pub bump: String,
    pub reason: Reason,
    pub changes: Vec<ChangeEntry>,
    pub heads: Vec<String>,
    pub rebuilt_at: Option<String>,
    pub rebuilt_at_reason: Option<&'static str>,
    pub artifacts: Vec<String>,
    /// What was released: the release record without its seal and
    /// deferrals, each change's content without its commit refs, the
    /// artifacts and the bump. Commits never enter it.
    pub identity: String,
    /// Whether `changes`, `artifacts`, `bump` and `reason` were carried
    /// from the committed file of a sealed release.
    pub pinned: bool,
    /// The schema and evidence the file is written with: a sealed
    /// release's committed file keeps its own, never rewritten.
    pub stamp: Stamp,
    /// The component key the file names: `component`, but a pin's own
    /// where the map renamed the key since.
    pub written: String,
}

/// A release whose records cannot be derived, or whose sealed version
/// file no longer stands for them, and why.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub release: String,
    pub message: String,
    pub kind: ProblemKind,
}

/// What kind of problem a [`Problem`] is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProblemKind {
    /// The records cannot be derived.
    Underivable,
    /// A sealed release's file no longer stands for its records: the
    /// file, and the breach. It is reported, never rewritten.
    Sealed { file: String, breach: Breach },
}

/// Every record that could be derived, and every problem found.
#[derive(Clone, Debug, Default)]
pub struct Derived {
    /// By component key, then by version precedence.
    pub records: Vec<Record>,
    pub problems: Vec<Problem>,
}

/// What the derivation reads: the map, the changelog index with its
/// settled configuration, its refs resolved with the commit graph read
/// beside them, and the committed version files.
pub struct Inputs<'a> {
    pub root: &'a Path,
    pub model: &'a Model,
    pub classified: &'a Classification,
    pub identities: &'a Identities,
    pub graph: &'a Graph,
    pub index: &'a Index,
    pub config: &'a Settled,
    pub resolution: &'a Resolution,
    pub ancestry: &'a Ancestry,
    pub pins: &'a Pins,
    /// The library layer a new file records as evidence.
    pub library: &'a Value,
}

/// The declarations the derivation looks up by name.
struct Lookup<'a> {
    changes: BTreeMap<&'a str, &'a Change>,
    releases: BTreeMap<(&'a str, &'a str), (&'a Release, &'a Path)>,
    commits: BTreeMap<String, Result<BTreeSet<String>, String>>,
    reaches: BTreeMap<String, Reach>,
}

/// Derive the record of every releasable component of every release.
pub fn derive(inputs: &Inputs) -> Derived {
    let mut lookup = Lookup {
        changes: BTreeMap::new(),
        releases: BTreeMap::new(),
        commits: resolved_commits(inputs.resolution),
        reaches: BTreeMap::new(),
    };
    for entry in inputs.index.entries() {
        for value in entry.values() {
            match (entry.family(), value) {
                (Family::Changes, ItemKind::Change(change)) => {
                    lookup.changes.insert(change.slug.as_str(), change);
                }
                (Family::Releases, ItemKind::Release(record)) => {
                    lookup.releases.insert(
                        (record.line.as_str(), record.version.as_str()),
                        (record, entry.path()),
                    );
                }
                _ => {}
            }
        }
    }
    let (ordered, _) = changelog_model::releases(inputs.index);
    let mut derived = Derived::default();
    // The rebuilt_at of each derived record, for a lockstep member that
    // carries its previous version's.
    let mut rebuilt: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    for (line, newest_first) in ordered.lines() {
        let releasables = releasables(inputs, line);
        if releasables.is_empty() {
            continue;
        }
        for (at, indexed) in newest_first.iter().enumerate().rev() {
            let Some(&(release, path)) = lookup.releases.get(&(line, indexed.version())) else {
                continue;
            };
            let older = &newest_first[at + 1..];
            let shown = shown(inputs.root, path);
            let bump = bump(release, older);
            let own: BTreeSet<String> = deferred_out(release, own_includes(release));
            let carried = match cumulative(&lookup, release, &mut BTreeSet::new()) {
                Ok(slugs) => deferred_out(release, slugs),
                Err(message) => {
                    derived.problems.push(Problem {
                        release: shown.clone(),
                        message,
                        kind: ProblemKind::Underivable,
                    });
                    continue;
                }
            };
            // A sealed release's committed files are its pins, and which
            // of its members have one is pinned too: a member the map
            // gained after the seal gets no record of that version.
            let sealed_set = release.sealed.is_some()
                && releasables.iter().any(|component| {
                    inputs
                        .pins
                        .get(&component_key(inputs, component), release.version.as_str())
                        .is_some()
                });
            for component in &releasables {
                let key = component_key(inputs, component);
                let previous = || {
                    older
                        .iter()
                        .filter(|earlier| !inputs.config.ephemeral(earlier.channel()))
                        .find_map(|earlier| {
                            rebuilt.get(&(key.clone(), earlier.version().to_owned()))
                        })
                        .cloned()
                };
                let pin = release
                    .sealed
                    .as_ref()
                    .and_then(|_| inputs.pins.get(&key, release.version.as_str()));
                if sealed_set && pin.is_none() {
                    continue;
                }
                let (entries, reason, bump, artifacts, pinned) = match pin {
                    Some(pin) => {
                        let Some(reason) = Reason::parse(&pin.reason) else {
                            derived.problems.push(Problem {
                                release: shown.clone(),
                                message: format!(
                                    "the version file of {key} {} names reason {}",
                                    release.version.as_str(),
                                    pin.reason
                                ),
                                kind: ProblemKind::Underivable,
                            });
                            continue;
                        };
                        (
                            pin.changes.clone(),
                            reason,
                            pin.bump.clone(),
                            pin.artifacts.clone(),
                            true,
                        )
                    }
                    None => {
                        let reaching: Vec<(String, Vec<String>)> = carried
                            .iter()
                            .filter_map(|slug| {
                                let via = reach_of(inputs, &mut lookup, slug, component)?;
                                Some((slug.clone(), via))
                            })
                            .collect();
                        let own_reaches = reaching.iter().any(|(slug, _)| own.contains(slug));
                        let reason = if reaching.is_empty() {
                            Reason::Line
                        } else if release.promotes.is_some() && !own_reaches {
                            Reason::Promoted
                        } else {
                            Reason::Affected
                        };
                        (
                            reaching,
                            reason,
                            bump.clone(),
                            artifacts_of(inputs, component),
                            false,
                        )
                    }
                };
                let mut changes = Vec::new();
                let mut every: BTreeSet<String> = BTreeSet::new();
                let mut failed = None;
                for (slug, via) in entries {
                    match lookup.commits.get(&slug) {
                        Some(Ok(commits)) => {
                            every.extend(commits.iter().cloned());
                            changes.push(ChangeEntry {
                                id: slug,
                                commits: commits.iter().cloned().collect(),
                                via,
                            });
                        }
                        Some(Err(why)) => failed = Some(why.clone()),
                        None if lookup.changes.contains_key(slug.as_str()) => {
                            failed = Some(format!("change {slug} names no commit"));
                        }
                        None => failed = Some(format!("change {slug} is not declared")),
                    }
                }
                if let Some(message) = failed {
                    derived.problems.push(Problem {
                        release: shown.clone(),
                        message,
                        kind: ProblemKind::Underivable,
                    });
                    continue;
                }
                changes.sort_by(|a, b| a.id.cmp(&b.id));
                let (heads, rebuilt_at, rebuilt_at_reason) = if reason == Reason::Line {
                    (Vec::new(), previous().flatten(), None)
                } else {
                    let heads = inputs.ancestry.heads(&every);
                    match heads.as_slice() {
                        [only] => (heads.clone(), Some(only.clone()), None),
                        _ => (heads, None, Some(DIVERGENT_HEADS)),
                    }
                };
                rebuilt.insert(
                    (key.clone(), release.version.as_str().to_owned()),
                    rebuilt_at.clone(),
                );
                let carried_changes: Vec<(&str, Option<&Change>)> = changes
                    .iter()
                    .map(|change| {
                        (
                            change.id.as_str(),
                            lookup.changes.get(change.id.as_str()).copied(),
                        )
                    })
                    .collect();
                // A pin's identity was taken over the key it was written
                // with, which it keeps.
                let written = pin.map_or_else(|| key.clone(), |pin| pin.component.clone());
                let identity = crate::identity::identity(
                    &written,
                    release,
                    &carried_changes,
                    &artifacts,
                    &bump,
                );
                // A sealed release's file keeps the identity and evidence
                // it froze; records that no longer match are reported.
                let (identity, stamp) = match pin {
                    Some(pin) => {
                        if let Some(breach) = crate::seal::breach(
                            inputs.index,
                            pin,
                            line,
                            release.version.as_str(),
                            &identity,
                        ) {
                            derived.problems.push(Problem {
                                release: shown.clone(),
                                message: String::new(),
                                kind: ProblemKind::Sealed {
                                    file: pin.file.clone(),
                                    breach,
                                },
                            });
                        }
                        (pin.identity.clone(), pin.stamp.clone())
                    }
                    None => {
                        let limits = crate::seal::limits_of(inputs.config);
                        let notes = crate::seal::notes_digest(
                            inputs.index,
                            line,
                            release.version.as_str(),
                            component,
                        );
                        let digest = crate::seal::evidence_digest(
                            &identity,
                            &limits,
                            inputs.library,
                            notes.as_deref(),
                        );
                        let evidence = Evidence {
                            limits,
                            library: inputs.library.clone(),
                            notes,
                            digest,
                        };
                        (
                            identity,
                            Stamp::V2 {
                                evidence,
                                intact: true,
                            },
                        )
                    }
                };
                let id = inputs
                    .identities
                    .unit(component)
                    .and_then(|unit| unit.id())
                    .map(|(id, _)| id.to_owned());
                derived.records.push(Record {
                    component: key.clone(),
                    path: component.clone(),
                    id,
                    line: line.to_owned(),
                    version: release.version.as_str().to_owned(),
                    channel: release.channel.as_str().to_owned(),
                    release: shown.clone(),
                    promotes: release.promotes.as_ref().map(|v| v.as_str().to_owned()),
                    bump,
                    reason,
                    changes,
                    heads,
                    rebuilt_at,
                    rebuilt_at_reason,
                    artifacts,
                    identity,
                    pinned,
                    stamp,
                    written,
                });
            }
        }
    }
    derived.records.sort_by(|a, b| {
        a.component
            .cmp(&b.component)
            .then_with(|| Version::parse(&a.version).cmp(&Version::parse(&b.version)))
            .then_with(|| a.version.cmp(&b.version))
    });
    derived.problems.sort();
    derived.problems.dedup();
    derived
}

/// The releasable members of `line`, by path: each component of the
/// line with an artifact delivered to a target.
fn releasables(inputs: &Inputs, line: &str) -> Vec<String> {
    inputs
        .graph
        .members(line)
        .filter(|unit| {
            inputs.model.artifacts().any(|artifact| {
                artifact.component.as_deref() == Some(*unit) && !artifact.deliveries.is_empty()
            })
        })
        .map(str::to_owned)
        .collect()
}

/// The delivered artifacts of `component`, by name.
fn artifacts_of(inputs: &Inputs, component: &str) -> Vec<String> {
    let mut names: Vec<String> = inputs
        .model
        .artifacts()
        .filter(|a| a.component.as_deref() == Some(component) && !a.deliveries.is_empty())
        .map(|a| a.name.as_str().to_owned())
        .collect();
    names.sort();
    names
}

/// The component's map key: the declared `key`, else its path with
/// every `/` as `-`.
fn component_key(inputs: &Inputs, component: &str) -> String {
    inputs
        .identities
        .unit(component)
        .and_then(|unit| unit.key.clone())
        .unwrap_or_else(|| component.replace('/', "-"))
}

/// The path of `path` from the repository root.
fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// The slugs a record includes itself.
fn own_includes(release: &Release) -> BTreeSet<String> {
    release
        .includes
        .iter()
        .map(|change| change.written().to_owned())
        .collect()
}

/// `slugs` without any change the record defers.
fn deferred_out(release: &Release, mut slugs: BTreeSet<String>) -> BTreeSet<String> {
    for deferral in &release.deferrals {
        for change in &deferral.changes {
            slugs.remove(change.written());
        }
    }
    slugs
}

/// Every slug a record carries: its own includes, and everything its
/// `base` and the prerelease it `promotes` carry, less what each of
/// those defers.
fn cumulative(
    lookup: &Lookup,
    release: &Release,
    seen: &mut BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let line = release.line.as_str();
    if !seen.insert(release.version.as_str().to_owned()) {
        return Err(format!(
            "release {line} {} reaches itself through base or promotes",
            release.version.as_str()
        ));
    }
    let mut slugs = own_includes(release);
    for (field, earlier) in [("base", &release.base), ("promotes", &release.promotes)] {
        let Some(version) = earlier else { continue };
        let Some(&(earlier, _)) = lookup.releases.get(&(line, version.as_str())) else {
            return Err(format!(
                "release {line} {} names {field} {}, which line {line} has no record of",
                release.version.as_str(),
                version.as_str()
            ));
        };
        slugs.extend(deferred_out(earlier, cumulative(lookup, earlier, seen)?));
    }
    // `seen` is the path walked to here: a record two routes reach (a
    // base and a promoted prerelease that share one) is no circle.
    seen.remove(release.version.as_str());
    Ok(slugs)
}

/// The commits each change's refs resolve to; a change with a ref
/// that does not resolve carries why instead.
fn resolved_commits(resolution: &Resolution) -> BTreeMap<String, Result<BTreeSet<String>, String>> {
    let mut found: BTreeMap<String, Result<BTreeSet<String>, String>> = BTreeMap::new();
    for reference in resolution.refs() {
        let Owner::Change(slug) = reference.owner() else {
            continue;
        };
        let held = found
            .entry(slug.clone())
            .or_insert_with(|| Ok(BTreeSet::new()));
        let Ok(commits) = held else { continue };
        match reference.outcome() {
            Ok((commit, _)) => {
                commits.insert(commit.to_owned());
            }
            Err(why) => {
                *held = Err(format!(
                    "change {slug} names commit {}, which is {}",
                    reference.raw(),
                    match why.reason() {
                        "no such commit" => "not in the repository",
                        other => other,
                    }
                ));
            }
        }
    }
    found
}

/// The explanation path by which `slug` reaches `component`, when it
/// does: the change seeded at every unit its touches name and walked
/// over the dependency graph at its impact.
fn reach_of(
    inputs: &Inputs,
    lookup: &mut Lookup,
    slug: &str,
    component: &str,
) -> Option<Vec<String>> {
    if !lookup.reaches.contains_key(slug) {
        let reach = match lookup.changes.get(slug) {
            Some(change) => walk(inputs, change),
            None => Reach::default(),
        };
        lookup.reaches.insert(slug.to_owned(), reach);
    }
    lookup
        .reaches
        .get(slug)
        .and_then(|reach| reach.reached.get(component))
        .map(|reached| reached.via.clone())
}

/// The walk of one change: its touches seeded at its impact, or at the
/// configuration's default impact when it declares none. A change of no
/// impact reaches only what it touches.
fn walk(inputs: &Inputs, change: &Change) -> Reach {
    let impact = change
        .impact
        .map(|impact| impact.member())
        .or_else(|| {
            inputs
                .config
                .defaults()
                .and_then(|defaults| defaults.impact)
                .map(|impact| impact.member())
        })
        .and_then(Impact::parse)
        .unwrap_or(Impact::Public);
    let seeds: Vec<Seed> = change
        .touches
        .iter()
        .map(|path| Seed {
            path: path.clone(),
            units: map_model::seed(inputs.model, inputs.classified, inputs.graph, path),
        })
        .collect();
    let units: Vec<(String, Impact)> = seeds
        .iter()
        .flat_map(|seed| seed.units.iter().map(|unit| (unit.clone(), impact)))
        .collect();
    if impact == Impact::None {
        let mut reach = Reach::default();
        for (unit, _) in units {
            let seeded = inputs.graph.reach(&[(unit.clone(), Impact::None)]);
            if let Some(reached) = seeded.reached.get(&unit) {
                reach.reached.entry(unit).or_insert_with(|| reached.clone());
            }
        }
        return reach;
    }
    inputs.graph.reach(&units)
}

/// How far a record moved its line: `initial` when no stable record of
/// the line is older, else the first release-core part that differs
/// from the newest older stable.
fn bump(release: &Release, older: &[changelog_model::Release]) -> String {
    let Basis::Stable(stable) = crate::basis::basis_against(release.version.as_str(), older) else {
        return "initial".to_owned();
    };
    let (Some(version), Some(was)) = (
        Version::parse(release.version.as_str()),
        Version::parse(&stable),
    ) else {
        return "initial".to_owned();
    };
    let [major, minor, patch] = version.core();
    let [was_major, was_minor, was_patch] = was.core();
    if major != was_major {
        "major"
    } else if minor != was_minor {
        "minor"
    } else if patch != was_patch {
        "patch"
    } else {
        "none"
    }
    .to_owned()
}

/// The version files whose version a later one of the same component
/// and channel supersedes. Nothing reads such a file unless it was
/// committed, so a missing one is derived on demand, not an error.
pub fn superseded(records: &[Record]) -> std::collections::BTreeSet<String> {
    records
        .iter()
        .filter(|record| {
            records.iter().any(|later| {
                later.component == record.component
                    && later.channel == record.channel
                    && Version::parse(&later.version) > Version::parse(&record.version)
            })
        })
        .map(Record::file)
        .collect()
}
