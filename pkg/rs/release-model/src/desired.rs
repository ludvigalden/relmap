//! The delivery order and the deploy environments, from the map and
//! the release records alone: one place `decide` and every other
//! reader of desired state take them from.

use std::collections::{BTreeMap, BTreeSet};

use changelog_model::Settled;
use map_kdl::types::{Delivery, Order};
use map_model::{EdgeKind, Graph, Model, Ordering, Origin};

use crate::{Record, ReleaseState};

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
    delivered: &[&Delivery],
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
