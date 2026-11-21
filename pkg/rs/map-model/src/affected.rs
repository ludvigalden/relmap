//! What a change means for every unit: seeded from the paths it
//! touches, carried over the dependency graph, and judged per unit as
//! release-required, rebuild-only, or stale, then lifted to its line.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::EdgeKind;

use crate::classify::{Classification, FileClass, status};
use crate::graph::{Graph, INPUT_PREFIX, Impact, Origin, Stopped};
use crate::{Model, glob};

/// How far a version moves, from least to most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bump {
    None,
    Patch,
    Minor,
    Major,
}

impl Bump {
    pub fn as_str(self) -> &'static str {
        match self {
            Bump::None => "none",
            Bump::Patch => "patch",
            Bump::Minor => "minor",
            Bump::Major => "major",
        }
    }

    /// The bump spelled `text`.
    pub fn parse(text: &str) -> Option<Self> {
        [Bump::None, Bump::Patch, Bump::Minor, Bump::Major]
            .into_iter()
            .find(|bump| bump.as_str() == text)
    }
}

/// One touched path and the units it seeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub path: String,
    pub units: Vec<String>,
}

/// What to judge: the touched paths, the change's impact, the bump its
/// category gives at a seed, the bump a breaking change gives in each
/// line (a 0.x line may take less), and the lines that release only on
/// ephemeral channels.
#[derive(Clone, Debug)]
pub struct Request {
    pub seeds: Vec<Seed>,
    pub impact: Impact,
    pub category_bump: Bump,
    pub breaking_bump: BTreeMap<String, Bump>,
    pub ephemeral_lines: BTreeSet<String>,
}

/// The verdict at one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    ReleaseRequired,
    RebuildOnly,
    /// A generated input whose producer was rebuilt.
    Stale,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::ReleaseRequired => "release-required",
            Outcome::RebuildOnly => "rebuild-only",
            Outcome::Stale => "stale",
        }
    }
}

/// One reached unit's verdict and how the walk got there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitOutcome {
    pub unit: String,
    pub outcome: Outcome,
    /// `None` for a stale input, which carries no impact of its own.
    pub impact: Option<Impact>,
    pub line: Option<String>,
    pub bump: Option<Bump>,
    pub releasable: bool,
    /// Built for delivery, or only verified because a generator of it
    /// was rebuilt.
    pub built: bool,
    pub seeded: bool,
    pub internal_tool: bool,
    /// The touched path the walk started from.
    pub touch: String,
    /// The units and edge labels from the seed to this unit.
    pub path: Vec<String>,
}

/// What a line must do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOutcome {
    ReleaseRequired,
    /// The change touches a member, so its next release must include
    /// or defer it, but nothing in the line needs a release now.
    IncludeOrDefer,
}

impl LineOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            LineOutcome::ReleaseRequired => "release-required",
            LineOutcome::IncludeOrDefer => "include-or-defer",
        }
    }
}

/// One line's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineVerdict {
    pub line: String,
    pub outcome: LineOutcome,
    pub bump: Option<Bump>,
}

/// Every verdict of one change.
#[derive(Clone, Debug, Default)]
pub struct Affected {
    /// Units of a touched line first, then other components, then
    /// inputs; each group by path length, then by unit.
    pub units: Vec<UnitOutcome>,
    pub stopped: Vec<Stopped>,
    pub unaffected: Vec<String>,
    pub lines: Vec<LineVerdict>,
    /// Every releasable of a line that must release, lifted with it.
    pub release: Vec<String>,
    /// The delivered artifacts of `release`, each after what it builds
    /// from; ties by name.
    pub publish_order: Vec<String>,
    pub rebuild_only: Vec<String>,
    /// Every artifact of a component built for delivery.
    pub artifacts_stale: Vec<String>,
}

/// The unit coverage reports a path under when it seeds no component
/// or input: the repository itself, which a change may touch and which
/// reaches no unit.
pub const REPOSITORY_UNIT: &str = "@repo";

/// Whether a change may name `touch`: the repository itself, a file a
/// workspace claims as its marker or manifest, or anything that seeds
/// a unit. Only the last reaches a unit; the others release nothing by
/// themselves.
pub fn claims(model: &Model, classified: &Classification, graph: &Graph, touch: &str) -> bool {
    touch == REPOSITORY_UNIT
        || classified
            .file(touch)
            .is_some_and(|placed| !placed.workspaces.is_empty())
            && matches!(status(model, touch), FileClass::Placed)
        || !seed(model, classified, graph, touch).is_empty()
}

/// The units a change to `path` seeds: a component or input named as
/// it is, else the components and inputs of each file the path or path
/// pattern (`*` within a segment, `**` across segments) names.
pub fn seed(model: &Model, classified: &Classification, graph: &Graph, path: &str) -> Vec<String> {
    if graph.units().any(|unit| unit == path) {
        return vec![path.to_owned()];
    }
    let mut units = BTreeSet::new();
    let files: Vec<&str> = if path.contains('*') {
        classified
            .files()
            .map(|(file, _)| file)
            .filter(|file| glob::file(path, ".", file))
            .collect()
    } else {
        vec![path]
    };
    for file in files {
        if !matches!(status(model, file), FileClass::Placed) {
            continue;
        }
        if let Some(placed) = classified.file(file) {
            units.extend(placed.components.iter().cloned());
            units.extend(
                placed
                    .inputs
                    .iter()
                    .map(|input| format!("{INPUT_PREFIX}{input}")),
            );
        }
    }
    units.into_iter().collect()
}

/// Judge `request` against the dependency graph of a model.
pub fn affected(model: &Model, graph: &Graph, request: &Request) -> Affected {
    let mut seeds: Vec<(String, Impact)> = Vec::new();
    let mut touch_of: BTreeMap<&str, &str> = BTreeMap::new();
    if request.impact > Impact::None {
        for seed in &request.seeds {
            for unit in &seed.units {
                touch_of.entry(unit).or_insert(&seed.path);
                seeds.push((unit.clone(), request.impact));
            }
        }
    }
    let reach = graph.reach(&seeds);
    let delivered = |component: &str| {
        model
            .artifacts()
            .any(|a| a.component.as_deref() == Some(component) && !a.deliveries.is_empty())
    };
    let has_artifact = |component: &str| {
        model
            .artifacts()
            .any(|a| a.component.as_deref() == Some(component))
    };
    // A line releases on public reach whether or not anything in it is
    // delivered, unless its releases are all ephemeral: those keep no
    // durable version, so only a delivered member makes them release.
    let releasing_lines: BTreeSet<&str> = graph
        .units()
        .filter(|unit| delivered(unit))
        .filter_map(|unit| graph.line(unit))
        .collect();
    let versioned = |unit: &str| {
        delivered(unit)
            || graph.line(unit).is_some_and(|line| {
                releasing_lines.contains(line) || !request.ephemeral_lines.contains(line)
            })
    };
    let seeded: BTreeSet<&str> = seeds.iter().map(|(unit, _)| unit.as_str()).collect();

    let mut units = Vec::new();
    for (unit, reached) in &reach.reached {
        let touch = reached
            .path
            .first()
            .and_then(|first| touch_of.get(first.as_str()))
            .map_or_else(String::new, |touch| (*touch).to_owned());
        let line = graph.line(unit).map(str::to_owned);
        if let Some(name) = unit.strip_prefix(INPUT_PREFIX) {
            if model.input(name).is_some_and(|i| i.produced_by.is_some()) {
                units.push(UnitOutcome {
                    unit: unit.clone(),
                    outcome: Outcome::Stale,
                    impact: None,
                    line: None,
                    bump: None,
                    releasable: false,
                    built: false,
                    seeded: false,
                    internal_tool: false,
                    touch,
                    path: reached.path.clone(),
                });
            }
            continue;
        }
        let releases = versioned(unit)
            && reached.impact > Impact::None
            && (reached.releasing >= Impact::Public || reached.forced);
        let bump = releases.then(|| {
            let breaking = request
                .breaking_bump
                .get(line.as_deref().unwrap_or_default())
                .copied()
                .unwrap_or(Bump::Major);
            let mut bump = Bump::Patch;
            if seeded.contains(unit.as_str()) {
                // A category that bumps the major is a breaking change,
                // so a 0.x line takes it as zero-major says.
                let breaks =
                    request.impact == Impact::Breaking || request.category_bump == Bump::Major;
                bump = bump.max(if breaks {
                    breaking
                } else {
                    request.category_bump
                });
            }
            if reached.contract_breaking {
                bump = bump.max(breaking);
            }
            bump
        });
        units.push(UnitOutcome {
            unit: unit.clone(),
            outcome: if releases {
                Outcome::ReleaseRequired
            } else {
                Outcome::RebuildOnly
            },
            impact: Some(reached.impact),
            line,
            bump,
            releasable: delivered(unit),
            built: reached.built,
            seeded: seeded.contains(unit.as_str()),
            internal_tool: !versioned(unit) && has_artifact(unit),
            touch,
            path: reached.path.clone(),
        });
    }

    let touched_lines: BTreeSet<&str> = seeded.iter().filter_map(|u| graph.line(u)).collect();
    let rank = |outcome: &UnitOutcome| {
        if outcome.unit.starts_with(INPUT_PREFIX) {
            2
        } else if outcome
            .line
            .as_deref()
            .is_some_and(|line| touched_lines.contains(line))
        {
            0
        } else {
            1
        }
    };
    units.sort_by(|a, b| (rank(a), a.path.len(), &a.unit).cmp(&(rank(b), b.path.len(), &b.unit)));

    let mut lines: BTreeMap<String, LineVerdict> = BTreeMap::new();
    for outcome in &units {
        if let (Some(line), Some(bump)) = (&outcome.line, outcome.bump) {
            let verdict = lines.entry(line.clone()).or_insert_with(|| LineVerdict {
                line: line.clone(),
                outcome: LineOutcome::ReleaseRequired,
                bump: Some(bump),
            });
            verdict.bump = verdict.bump.max(Some(bump));
        }
    }
    for line in &touched_lines {
        lines
            .entry((*line).to_owned())
            .or_insert_with(|| LineVerdict {
                line: (*line).to_owned(),
                outcome: LineOutcome::IncludeOrDefer,
                bump: None,
            });
    }

    let reached_units: BTreeSet<&str> = reach.reached.keys().map(String::as_str).collect();
    let releasing: BTreeSet<&str> = lines
        .values()
        .filter(|v| v.outcome == LineOutcome::ReleaseRequired)
        .map(|v| v.line.as_str())
        .collect();
    let mut release: BTreeSet<String> = graph
        .units()
        .filter(|unit| delivered(unit))
        .filter(|unit| graph.line(unit).is_some_and(|l| releasing.contains(l)))
        .map(str::to_owned)
        .collect();
    // A line with nothing delivered still releases its reached members.
    release.extend(
        units
            .iter()
            .filter(|u| {
                u.outcome == Outcome::ReleaseRequired
                    && (u.releasable
                        || u.line
                            .as_deref()
                            .is_some_and(|line| !releasing_lines.contains(line)))
            })
            .map(|u| u.unit.clone()),
    );
    let mut built: BTreeSet<String> = units
        .iter()
        .filter(|u| u.outcome != Outcome::Stale && u.built)
        .map(|u| u.unit.clone())
        .collect();
    built.extend(release.iter().cloned());
    let artifacts_stale: BTreeSet<String> = model
        .artifacts()
        .filter(|a| a.component.as_ref().is_some_and(|c| built.contains(c)))
        .map(|a| a.name.as_str().to_owned())
        .collect();

    Affected {
        stopped: reach.stopped.iter().cloned().collect(),
        unaffected: graph
            .units()
            .filter(|unit| !unit.starts_with(INPUT_PREFIX) && !reached_units.contains(unit))
            .map(str::to_owned)
            .collect(),
        publish_order: publish_order(model, graph, &release),
        rebuild_only: units
            .iter()
            .filter(|u| u.outcome == Outcome::RebuildOnly)
            .map(|u| u.unit.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        release: release.into_iter().collect(),
        artifacts_stale: artifacts_stale.into_iter().collect(),
        lines: lines.into_values().collect(),
        units,
    }
}

/// The delivered artifacts of `components`, each placed after every
/// artifact it is made from and every artifact of a component its own
/// component builds on or is delivered after; ready ties by name.
fn publish_order(model: &Model, graph: &Graph, components: &BTreeSet<String>) -> Vec<String> {
    let artifacts: BTreeMap<&str, &str> = model
        .artifacts()
        .filter(|a| !a.deliveries.is_empty())
        .filter_map(|a| {
            let component = a.component.as_deref()?;
            components
                .contains(component)
                .then_some((a.name.as_str(), component))
        })
        .collect();
    let mut after: BTreeMap<&str, BTreeSet<&str>> = artifacts
        .keys()
        .map(|name| (*name, BTreeSet::new()))
        .collect();
    for artifact in model.artifacts() {
        let name = artifact.name.as_str();
        if let (Some(needs), Some(from)) = (after.get_mut(name), &artifact.from)
            && let Some((source, _)) = artifacts.get_key_value(from.written())
        {
            needs.insert(*source);
        }
    }
    for edge in graph.edges() {
        // An edge an artifact's `from=` implies is ordered by `from=`
        // itself, between those two artifacts only.
        if edge
            .origins
            .iter()
            .all(|origin| matches!(origin, Origin::Artifact(_)))
        {
            continue;
        }
        let orders = match edge.kind {
            EdgeKind::Runtime => edge.ordering.is_some(),
            EdgeKind::Tooling | EdgeKind::None => false,
            _ => true,
        };
        if !orders {
            continue;
        }
        let first: Vec<&str> = artifacts
            .iter()
            .filter(|(_, c)| **c == edge.dependency)
            .map(|(n, _)| *n)
            .collect();
        for (name, component) in &artifacts {
            if *component == edge.consumer
                && let Some(needs) = after.get_mut(name)
            {
                needs.extend(first.iter().copied());
            }
        }
    }
    let mut order = Vec::new();
    while !after.is_empty() {
        let Some(next) = after
            .iter()
            .find(|(_, needs)| needs.is_empty())
            .map(|(name, _)| *name)
        else {
            // A cycle: the rest in name order, as the cycle check reports it.
            order.extend(after.keys().map(|name| (*name).to_owned()));
            break;
        };
        after.remove(next);
        for needs in after.values_mut() {
            needs.remove(next);
        }
        order.push(next.to_owned());
    }
    order
}

/// The release lines a commit changing `paths` reaches: each path
/// seeded and walked as one public change, the lines whose verdict
/// names them, and the line of each version file a path is. In a
/// commit that writes a release record, version files are what the
/// release itself stamps, so they reach nothing.
pub fn lines_reached(
    model: &Model,
    classified: &Classification,
    graph: &Graph,
    paths: &[String],
    stamps_release: bool,
    ephemeral_lines: &BTreeSet<String>,
) -> Vec<String> {
    let version_line = |path: &str| {
        model.lines().find(|line| {
            line.version_files
                .iter()
                .any(|file| glob::matches(&file.path, path))
        })
    };
    let mut lines: BTreeSet<String> = BTreeSet::new();
    let mut seeds = Vec::new();
    for path in paths {
        if let Some(line) = version_line(path) {
            if stamps_release {
                continue;
            }
            lines.insert(line.name.as_str().to_owned());
        }
        let units = seed(model, classified, graph, path);
        if !units.is_empty() {
            seeds.push(Seed {
                path: path.clone(),
                units,
            });
        }
    }
    if !seeds.is_empty() {
        let request = Request {
            seeds,
            impact: Impact::Public,
            category_bump: Bump::Patch,
            breaking_bump: BTreeMap::new(),
            ephemeral_lines: ephemeral_lines.clone(),
        };
        lines.extend(
            affected(model, graph, &request)
                .lines
                .into_iter()
                .map(|verdict| verdict.line),
        );
    }
    lines.into_iter().collect()
}
