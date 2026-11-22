//! Desired state from the map and the release records: each delivery,
//! its version, its build, one order. `decide` orders and finds its
//! environments through the same functions.

use std::collections::{BTreeMap, BTreeSet};

use changelog_model::{Index, Settled};
use map_kdl::types::{Delivery as Declared, Order};
use map_model::{EdgeKind, Graph, Model, Ordering, Origin};

use crate::{Record, ReleaseState};

/// What the desired state is derived from.
pub struct DesiredInputs<'a> {
    pub model: &'a Model,
    pub graph: &'a Graph,
    pub config: &'a Settled,
    pub index: &'a Index,
    /// Every per-version record.
    pub records: &'a [Record],
}

/// Every delivery that should be live, and the order they go in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Desired {
    /// By identifier.
    pub deliveries: Vec<Delivery>,
    /// Every delivery's identifier, each after the deliveries it
    /// follows.
    pub order: Vec<String>,
}

/// One artifact delivered to one target on one channel, in one of the
/// target's environments when it declares any.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Delivery {
    /// `<artifact>@<target>/<env>`, or `<artifact>@<target>:<channel>`
    /// for a target that declares no environment.
    pub id: String,
    pub artifact: String,
    pub target: String,
    pub environment: Option<Environment>,
    pub component: String,
    pub line: String,
    pub channel: String,
    /// The current release of the line on the channel.
    pub version: String,
    /// The identity of the version whose artifact this is.
    pub build: String,
    /// The deliveries this one directly follows, by identifier.
    pub after: Vec<String>,
    /// The inputs the component consumes that are delivered before its
    /// code, by name.
    pub before_code: Vec<String>,
    /// Every release of the line on the channel is yanked: `version` is
    /// the newest of them, and nothing should be live. Only
    /// [`desired_with_yanked`] holds such a delivery.
    pub all_yanked: bool,
}

/// The desired state of every line on every channel that is not
/// ephemeral: each artifact of each member of the line's current
/// release there, delivered on the channel, to each target environment
/// bound to it. A line order with a cycle is an error naming it.
pub fn desired(inputs: &DesiredInputs) -> Result<Desired, Cycle> {
    desired_of(inputs, false)
}

/// [`desired`], and also each delivery of a line every release of
/// which on the channel is yanked, marked [`Delivery::all_yanked`]: a
/// deploy must say that nothing it may run is left.
pub fn desired_with_yanked(inputs: &DesiredInputs) -> Result<Desired, Cycle> {
    desired_of(inputs, true)
}

fn desired_of(inputs: &DesiredInputs, with_yanked: bool) -> Result<Desired, Cycle> {
    let lines = line_needs(inputs.model, inputs.graph);
    line_order_of(&lines)?;
    let (ordered, _) = changelog_model::releases(inputs.index);
    let state = ReleaseState::new(&ordered, inputs.config);
    let mut found: Vec<(Delivery, BTreeSet<String>)> = Vec::new();
    for line in inputs.model.lines() {
        let name = line.name.as_str();
        for channel in line.channels.iter().map(|channel| channel.as_str()) {
            if inputs.config.ephemeral(channel) {
                continue;
            }
            // A yanked release is never what should be live: the highest
            // release below it that is not yanked is.
            let in_view = state.in_view(name, channel);
            let unyanked = in_view
                .iter()
                .copied()
                .find(|release| release.yanked().is_none());
            let all_yanked = unyanked.is_none();
            let current = match unyanked {
                Some(current) => current,
                None if with_yanked => match in_view.first() {
                    Some(newest) => *newest,
                    None => continue,
                },
                None => continue,
            };
            let version = current.version();
            let records: Vec<&Record> = inputs
                .graph
                .members(name)
                .filter_map(|member| {
                    inputs
                        .records
                        .iter()
                        .find(|record| record.path == member && record.version == version)
                })
                .collect();
            let published: Vec<(String, String)> = records
                .iter()
                .flat_map(|record| {
                    delivered_on(inputs.model, &record.path, channel)
                        .into_iter()
                        .map(|(artifact, _)| (artifact, record.path.clone()))
                })
                .collect();
            let needs = artifact_needs(inputs.model, inputs.graph, &published);
            for record in &records {
                let before = before_code(inputs.model, &[record.path.as_str()]);
                for (artifact, declared) in delivered_on(inputs.model, &record.path, channel) {
                    let build = build_of(inputs, &state, record, &artifact);
                    let wanted = needs.get(&artifact).cloned().unwrap_or_default();
                    for delivery in declared {
                        let target = delivery.target.written();
                        let Some(bound) = inputs.model.target(target) else {
                            continue;
                        };
                        let places: Vec<Option<Environment>> = if bound.envs.is_empty() {
                            vec![None]
                        } else {
                            environments(inputs.model, &[delivery], channel)
                                .into_iter()
                                .map(Some)
                                .collect()
                        };
                        for environment in places {
                            let id = match &environment {
                                Some(environment) => {
                                    format!("{artifact}@{target}/{}", environment.env)
                                }
                                None => format!("{artifact}@{target}:{channel}"),
                            };
                            if found.iter().any(|(held, _)| held.id == id) {
                                continue;
                            }
                            found.push((
                                Delivery {
                                    id,
                                    artifact: artifact.clone(),
                                    target: target.to_owned(),
                                    environment,
                                    component: record.path.clone(),
                                    line: name.to_owned(),
                                    channel: channel.to_owned(),
                                    version: version.to_owned(),
                                    build: build.clone(),
                                    after: Vec::new(),
                                    before_code: before.clone(),
                                    all_yanked,
                                },
                                wanted.clone(),
                            ));
                        }
                    }
                }
            }
        }
    }
    // A delivery follows the deliveries on its channel and in its
    // environment of the artifacts its artifact needs within the
    // release, and of the lines its line goes after.
    let place = |delivery: &Delivery| {
        (
            delivery.channel.clone(),
            delivery.environment.as_ref().map(|env| env.env.clone()),
        )
    };
    let after: Vec<Vec<String>> = found
        .iter()
        .map(|(delivery, wanted)| {
            let line_after = lines.get(&delivery.line);
            let mut after: Vec<String> = found
                .iter()
                .map(|(other, _)| other)
                .filter(|other| {
                    other.id != delivery.id
                        && place(other) == place(delivery)
                        && ((other.line == delivery.line && wanted.contains(&other.artifact))
                            || line_after.is_some_and(|needs| needs.contains_key(&other.line)))
                })
                .map(|other| other.id.clone())
                .collect();
            after.sort();
            after
        })
        .collect();
    let mut deliveries: Vec<Delivery> = found
        .into_iter()
        .zip(after)
        .map(|((delivery, _), after)| Delivery { after, ..delivery })
        .collect();
    deliveries.sort_by(|a, b| a.id.cmp(&b.id));
    let order = delivery_order(&deliveries);
    Ok(Desired { deliveries, order })
}

/// Every delivery's identifier, each after those it follows, ties by
/// identifier. An artifact order with a cycle keeps the rest in
/// identifier order rather than dropping it, as `decide` does.
fn delivery_order(deliveries: &[Delivery]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut left: Vec<&Delivery> = deliveries.iter().collect();
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|delivery| {
                delivery
                    .after
                    .iter()
                    .all(|need| !left.iter().any(|held| held.id == *need))
            })
            .unwrap_or(0);
        order.push(left.remove(at).id.clone());
    }
    order
}

/// Every artifact of `component` delivered on `channel`, by
/// declaration, each with the deliveries the channel takes.
fn delivered_on<'m>(
    model: &'m Model,
    component: &str,
    channel: &str,
) -> Vec<(String, Vec<&'m Declared>)> {
    model
        .artifacts()
        .filter(|artifact| artifact.component.as_deref() == Some(component))
        .filter_map(|artifact| {
            let delivered: Vec<&Declared> = artifact
                .deliveries
                .iter()
                .filter(|delivery| {
                    delivery
                        .channel
                        .as_ref()
                        .is_none_or(|only| only.as_str() == channel)
                })
                .collect();
            (!delivered.is_empty()).then(|| (artifact.name.as_str().to_owned(), delivered))
        })
        .collect()
}

/// The identity of the build `record`'s `artifact` is: an artifact that
/// does not embed its version and is rebuilt at the same commit as the
/// previous version's is that version's build, followed back as far as
/// it holds.
fn build_of(
    inputs: &DesiredInputs,
    state: &ReleaseState<'_, '_>,
    record: &Record,
    artifact: &str,
) -> String {
    let embedded = inputs
        .model
        .artifacts()
        .find(|declared| declared.name.as_str() == artifact)
        .is_none_or(|declared| declared.version_embedded);
    let mut at = record;
    if !embedded {
        while let Some(earlier) =
            previous_of(inputs.config, inputs.records, state, at).filter(|earlier| {
                at.rebuilt_at.is_some()
                    && earlier.rebuilt_at == at.rebuilt_at
                    && earlier.artifacts.iter().any(|built| built == artifact)
            })
        {
            at = earlier;
        }
    }
    at.identity.clone()
}

/// The identity of the build of `artifact` of the component at
/// `component` in `version`, as [`desired`] takes it: `None` when the
/// version has no record of that component.
pub fn artifact_build(
    inputs: &DesiredInputs,
    component: &str,
    version: &str,
    artifact: &str,
) -> Option<String> {
    let (ordered, _) = changelog_model::releases(inputs.index);
    let state = ReleaseState::new(&ordered, inputs.config);
    let record = inputs
        .records
        .iter()
        .find(|record| record.path == component && record.version == version)?;
    Some(build_of(inputs, &state, record, artifact))
}

/// A deploy environment a version goes to: the binding is the map's,
/// the promotion between environments is CD's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Environment {
    pub target: String,
    pub env: String,
    /// The deployment the environment names.
    pub name: String,
}

/// A delivery order that cannot be made: each line after the next,
/// the last after the first, with the edge that orders each pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// Each line and the edge that puts it after the next one.
    pub steps: Vec<(String, String)>,
}

impl Cycle {
    /// The cycle in words: `a after b (edge), b after a (edge)`.
    pub fn describe(&self) -> String {
        let count = self.steps.len();
        self.steps
            .iter()
            .enumerate()
            .map(|(at, (line, edge))| {
                format!("{line} after {} ({edge})", self.steps[(at + 1) % count].0)
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The version file of `record`'s component for the release of its
/// line that precedes it most closely on a channel that is not
/// ephemeral.
pub(crate) fn previous_of<'r>(
    config: &Settled,
    records: &'r [Record],
    state: &ReleaseState<'_, '_>,
    record: &Record,
) -> Option<&'r Record> {
    state
        .below(&record.line, &record.version, |channel| {
            !config.ephemeral(channel)
        })
        .into_iter()
        .find_map(|earlier| {
            records.iter().find(|candidate| {
                candidate.component == record.component && candidate.version == earlier.version()
            })
        })
}

/// The deploy environments `delivered` targets bind to `channel`, by
/// target then environment name.
pub(crate) fn environments(
    model: &Model,
    delivered: &[&Declared],
    channel: &str,
) -> Vec<Environment> {
    let mut found: Vec<Environment> = Vec::new();
    for delivery in delivered {
        let target = delivery.target.written();
        let Some(declared) = model.target(target) else {
            continue;
        };
        for (env, bound) in &declared.envs {
            let environment = Environment {
                target: target.to_owned(),
                env: env.clone(),
                name: bound.name.as_str().to_owned(),
            };
            if bound.channel.as_str() == channel && !found.contains(&environment) {
                found.push(environment);
            }
        }
    }
    found.sort_by(|a, b| (&a.target, &a.env).cmp(&(&b.target, &b.env)));
    found
}

/// Every input a component at one of `paths` consumes that is delivered
/// before code, such as its migrations, by name.
pub(crate) fn before_code(model: &Model, paths: &[&str]) -> Vec<String> {
    let found: BTreeSet<String> = model
        .inputs()
        .filter(|input| matches!(input.before, Some(Order::Code)))
        .filter(|input| {
            input
                .consumers
                .iter()
                .any(|consumer| paths.iter().any(|path| map_model::matches(consumer, path)))
        })
        .map(|input| input.name.as_str().to_owned())
        .collect();
    found.into_iter().collect()
}

/// Every line in delivery order: a line goes after each line it
/// reaches over a `runtime` edge between their members, the callee
/// first unless the edge orders the caller first. Ties go by name, the
/// smallest ready line first. A cycle is an error naming it.
pub fn line_order(model: &Model, graph: &Graph) -> Result<Vec<String>, Cycle> {
    line_order_of(&line_needs(model, graph))
}

/// Each line, with every line it goes after and the edge that orders
/// the pair.
fn line_needs(model: &Model, graph: &Graph) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut after: BTreeMap<String, BTreeMap<String, String>> = model
        .lines()
        .map(|line| (line.name.as_str().to_owned(), BTreeMap::new()))
        .collect();
    for edge in graph.edges().filter(|edge| edge.kind == EdgeKind::Runtime) {
        let (Some(consumer), Some(dependency)) =
            (graph.line(&edge.consumer), graph.line(&edge.dependency))
        else {
            continue;
        };
        if consumer == dependency {
            continue;
        }
        let (later, earlier) = if edge.ordering == Some(Ordering::CallerFirst) {
            (dependency, consumer)
        } else {
            (consumer, dependency)
        };
        let shown = match &edge.ordering {
            Some(ordering) => format!("{} runtime {} {ordering}", edge.consumer, edge.dependency),
            None => format!("{} runtime {}", edge.consumer, edge.dependency),
        };
        after
            .entry(later.to_owned())
            .or_default()
            .entry(earlier.to_owned())
            .or_insert(shown);
    }
    after
}

fn line_order_of(after: &BTreeMap<String, BTreeMap<String, String>>) -> Result<Vec<String>, Cycle> {
    let mut order: Vec<String> = Vec::new();
    let mut left: BTreeSet<String> = after.keys().cloned().collect();
    while !left.is_empty() {
        let ready = left
            .iter()
            .find(|line| after[*line].keys().all(|need| !left.contains(need)))
            .cloned();
        match ready {
            Some(line) => {
                left.remove(&line);
                order.push(line);
            }
            None => return Err(cycle_in(after, &left)),
        }
    }
    Ok(order)
}

/// The cycle among `left`, every line of which waits on another: from
/// the smallest, follow each line's smallest waiting need until a line
/// repeats.
fn cycle_in(after: &BTreeMap<String, BTreeMap<String, String>>, left: &BTreeSet<String>) -> Cycle {
    let mut path: Vec<(String, String)> = Vec::new();
    let mut at = left.iter().next().cloned().unwrap_or_default();
    loop {
        if let Some(start) = path.iter().position(|(line, _)| *line == at) {
            return Cycle {
                steps: path.split_off(start),
            };
        }
        let Some((need, edge)) = after
            .get(&at)
            .and_then(|needs| needs.iter().find(|(need, _)| left.contains(*need)))
        else {
            return Cycle { steps: path };
        };
        path.push((at.clone(), edge.clone()));
        at = need.clone();
    }
}

/// Each published artifact, by (artifact, component), with every other
/// one it goes after: the artifact it is made `from`, and every artifact
/// of a component its own component builds on.
pub(crate) fn artifact_needs(
    model: &Model,
    graph: &Graph,
    published: &[(String, String)],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut after: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (artifact, component) in published {
        let builds_on = build_closure(graph, component);
        let from = model
            .artifacts()
            .find(|declared| declared.name.as_str() == artifact)
            .and_then(|declared| declared.from.as_ref().map(|from| from.written()));
        let needs = after.entry(artifact.clone()).or_default();
        for (other, other_component) in published {
            if other == artifact {
                continue;
            }
            if from == Some(other.as_str())
                || (other_component != component && builds_on.contains(other_component.as_str()))
            {
                needs.insert(other.clone());
            }
        }
    }
    after
}

/// The artifacts of `needs` in delivery order, ties by name.
pub(crate) fn artifact_order(needs: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut left: BTreeSet<&str> = needs.keys().map(String::as_str).collect();
    while let Some(&fallback) = left.iter().next() {
        // A cycle keeps the rest in name order rather than dropping it.
        let next = left
            .iter()
            .copied()
            .find(|artifact| {
                needs[*artifact]
                    .iter()
                    .all(|need| !left.contains(need.as_str()))
            })
            .unwrap_or(fallback);
        left.remove(next);
        order.push(next.to_owned());
    }
    order
}

/// Every component `component` builds on, directly or transitively,
/// over build edges a manifest or declaration states. An edge only an
/// artifact's `from=` states is left out: the artifacts order it.
fn build_closure<'g>(graph: &'g Graph, component: &str) -> BTreeSet<&'g str> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut queue: Vec<String> = vec![component.to_owned()];
    while let Some(at) = queue.pop() {
        for edge in graph.edges().filter(|edge| {
            edge.consumer == at
                && edge.kind == EdgeKind::Build
                && edge
                    .origins
                    .iter()
                    .any(|origin| !matches!(origin, Origin::Artifact(_)))
        }) {
            if seen.insert(edge.dependency.as_str()) {
                queue.push(edge.dependency.clone());
            }
        }
    }
    seen
}
