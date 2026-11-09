//! What CD must do for each line and channel a branch publishes on:
//! [`plan`] finds each latest version and its tag, the caller reads the
//! remote's tags, and [`decide`] judges each in [`line_order`].

use std::collections::{BTreeMap, BTreeSet};

use changelog_model::{Family, Index, Settled, Version};
use changelog_proc::ItemKind;
use changelog_proc::types::Release;
use map_model::{EdgeKind, Graph, Model};
use map_proc::types::{Delivery, Line, Order};

use crate::Record;

/// The reason of a `none` decision on a channel no release is on.
pub const NO_RELEASE: &str = "no release on this channel";

/// The reason of a `none` decision whose tag is already published with
/// the version's identity.
pub const TAG_MATCHES: &str = "tag exists and identity matches";

/// The reason of a `none` decision on a line whose changes need a
/// release no release record includes yet: there is nothing new to
/// publish until one is written.
pub const UNRELEASED_CHANGES: &str = "unreleased changes need a release record";

/// The `error` of a decision blocked by uncovered commits.
pub const UNCOVERED_COMMITS: &str = "uncovered-commits";

/// The `error` of a decision whose published tag carries another
/// identity.
pub const PUBLISHED_VERSION_CHANGED: &str = "published-version-changed";

/// How an input that must be delivered before its consumers' code is
/// named in a release's delivery order.
pub const INPUT_PREFIX: &str = "input:";

/// What `plan` reads.
pub struct Inputs<'a> {
    pub branch: &'a str,
    pub model: &'a Model,
    pub graph: &'a Graph,
    pub config: &'a Settled,
    pub index: &'a Index,
    /// Every derived per-version record.
    pub records: &'a [Record],
    /// The uncovered commits in coverage scope at HEAD, each with the
    /// lines it reaches.
    pub uncovered: &'a [(String, Vec<String>)],
    /// Each line's changes that need its release and that no release
    /// of the line includes, by line.
    pub unreleased: &'a BTreeMap<String, Vec<String>>,
}

/// One (line, channel) the branch may publish on, before the remote
/// was asked.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Candidate {
    pub line: String,
    pub channel: String,
    pub state: State,
    /// How many of the line's changes need a release no release record
    /// includes.
    pub pending: usize,
}

/// Where a candidate stands before its tag is looked up.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum State {
    /// The line holds uncovered commits, which block every channel.
    Blocked { commits: Vec<String> },
    /// No release of the line is on the channel.
    NoRelease,
    /// The channel's latest version, and the tag it is published as.
    Latest(Box<Latest>),
    /// A line that delivers nothing: only its latest version on the
    /// channel and that version's tag, which is never looked up.
    Undelivered {
        version: Option<String>,
        tag: Option<String>,
    },
}

/// A channel's latest version as the per-version records describe it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Latest {
    pub version: String,
    pub tag: String,
    /// The release record, from the repository root.
    pub release: String,
    /// The identity the tag annotation carries: the line's first
    /// releasable member's.
    pub identity: String,
    pub rebuilt_at: Option<String>,
    /// The members in delivery order, each with its record and what it
    /// publishes on the channel.
    pub components: Vec<Component>,
    /// Every published artifact in delivery order, after every input
    /// a member consumes that is delivered before code.
    pub order: Vec<String>,
    /// The changes the release defers, in declaration order.
    pub deferred: Vec<String>,
}

/// One member a release publishes.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Component {
    pub component: String,
    /// The version file, from the repository root.
    pub record: String,
    pub identity: String,
    /// Each artifact it delivers on the channel.
    pub publish: Vec<Publish>,
}

/// One artifact a release publishes.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Publish {
    pub artifact: String,
    /// Every place it is delivered on the channel.
    pub to: Vec<String>,
    /// The deploy environments its targets bind to the channel, by
    /// target then environment name.
    pub environments: Vec<Environment>,
    /// The previous version whose artifact is the same build, when the
    /// artifact does not embed its version.
    pub reuse_from: Option<Reuse>,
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

/// The previous version an artifact may be reused from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Reuse {
    pub version: String,
    pub tag: String,
    /// The previous version's file, from the repository root.
    pub record: String,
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

/// A tag as the remote has it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Tag {
    /// The remote has no such tag.
    Absent,
    /// The tag exists; its annotation carries this identity.
    Published { identity: String },
}

/// One decision.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Decision {
    pub line: String,
    pub channel: String,
    pub outcome: Outcome,
}

/// What CD must do. Exhaustive on purpose: every renderer must say
/// what a new outcome means before it compiles.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// Build and publish this version at HEAD.
    Release(Box<Latest>),
    /// Nothing; `version` and `tag` when the channel has a release, and
    /// the count of changes waiting for a release record.
    None {
        version: Option<String>,
        tag: Option<String>,
        reason: &'static str,
        pending: usize,
    },
    /// The line's uncovered commits block the channel.
    Uncovered { commits: Vec<String> },
    /// The published tag carries another identity than the version.
    Changed {
        version: String,
        tag: String,
        identity: String,
        published: String,
    },
}

impl Outcome {
    /// The decision word: `release`, `none`, or `error`.
    pub fn word(&self) -> &'static str {
        match self {
            Outcome::Release(_) => "release",
            Outcome::None { .. } => "none",
            Outcome::Uncovered { .. } | Outcome::Changed { .. } => "error",
        }
    }
}

/// A plan that cannot be made: a release the records do not describe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanProblem {
    pub line: String,
    pub version: String,
    pub message: String,
}

/// The channels the branch may publish on, by name: each declared
/// channel whose `branch` pattern matches it.
pub fn channels(config: &Settled, branch: &str) -> Vec<String> {
    let mut found: Vec<String> = config
        .channel_names()
        .into_iter()
        .filter(|name| {
            config
                .channel(name)
                .is_some_and(|channel| map_model::matches(&channel.branch, branch))
        })
        .map(str::to_owned)
        .collect();
    found.sort();
    found
}

/// Every candidate of the branch: for each line with a releasable
/// member, or with changes waiting for a release record, and each of
/// its channels the branch may publish on, the coverage gate first,
/// then the channel's latest version and its tag.
pub fn plan(inputs: &Inputs) -> Result<Vec<Candidate>, Vec<PlanProblem>> {
    let allowed = channels(inputs.config, inputs.branch);
    let records = typed_releases(inputs.index);
    let (ordered, _) = changelog_model::releases(inputs.index);
    let mut candidates = Vec::new();
    let mut problems = Vec::new();
    for line in inputs.model.lines() {
        let name = line.name.as_str();
        let members = members_in_order(inputs, line);
        let pending = inputs.unreleased.get(name).map_or(0, Vec::len);
        if members.is_empty() && pending == 0 {
            continue;
        }
        let blocking: BTreeSet<String> = inputs
            .uncovered
            .iter()
            .filter(|(_, lines)| lines.iter().any(|reached| reached == name))
            .map(|(commit, _)| commit.clone())
            .collect();
        for channel in line
            .channels
            .iter()
            .map(|channel| channel.as_str())
            .filter(|channel| allowed.iter().any(|allowed| allowed == channel))
        {
            let state = if !blocking.is_empty() {
                State::Blocked {
                    commits: blocking.iter().cloned().collect(),
                }
            } else {
                // An ephemeral channel's releases belong to the branch
                // that cut them.
                let latest = ordered.line(name).iter().find(|release| {
                    release.channel() == channel
                        && (!inputs.config.ephemeral(channel)
                            || records
                                .get(&(name.to_owned(), release.version().to_owned()))
                                .and_then(|record| record.branch.as_deref())
                                == Some(inputs.branch))
                });
                match latest {
                    None => State::NoRelease,
                    Some(release) if members.is_empty() => State::Undelivered {
                        version: Some(release.version().to_owned()),
                        tag: Some(tag_of(line, release.version())),
                    },
                    Some(release) => {
                        match latest_of(inputs, line, &members, &records, release.version()) {
                            Ok(latest) => State::Latest(Box::new(latest)),
                            Err(message) => {
                                problems.push(PlanProblem {
                                    line: name.to_owned(),
                                    version: release.version().to_owned(),
                                    message,
                                });
                                continue;
                            }
                        }
                    }
                }
            };
            candidates.push(Candidate {
                line: name.to_owned(),
                channel: channel.to_owned(),
                state,
                pending,
            });
        }
    }
    if problems.is_empty() {
        Ok(candidates)
    } else {
        Err(problems)
    }
}

/// The tags `plan`'s candidates are published as, sorted and distinct.
pub fn tags(candidates: &[Candidate]) -> Vec<String> {
    let found: BTreeSet<String> = candidates
        .iter()
        .filter_map(|candidate| match &candidate.state {
            State::Latest(latest) => Some(latest.tag.clone()),
            _ => None,
        })
        .collect();
    found.into_iter().collect()
}

/// Judge every candidate against the remote's tags, in delivery order:
/// lines as `order` gives them, each line's channels as the line
/// declares them. A tag `remote` does not name is absent.
pub fn decide(
    candidates: Vec<Candidate>,
    remote: &BTreeMap<String, Tag>,
    order: &[String],
) -> Vec<Decision> {
    let mut decisions: Vec<Decision> = candidates
        .into_iter()
        .map(|candidate| {
            let pending = candidate.pending;
            // Waiting changes outrank why nothing else is published.
            let reason = |otherwise| {
                if pending > 0 {
                    UNRELEASED_CHANGES
                } else {
                    otherwise
                }
            };
            let outcome = match candidate.state {
                State::Blocked { commits } => Outcome::Uncovered { commits },
                State::NoRelease => Outcome::None {
                    version: None,
                    tag: None,
                    reason: reason(NO_RELEASE),
                    pending,
                },
                State::Undelivered { version, tag } => Outcome::None {
                    version,
                    tag,
                    reason: UNRELEASED_CHANGES,
                    pending,
                },
                State::Latest(latest) => match remote.get(&latest.tag) {
                    None | Some(Tag::Absent) => Outcome::Release(latest),
                    Some(Tag::Published { identity }) if *identity == latest.identity => {
                        Outcome::None {
                            version: Some(latest.version),
                            tag: Some(latest.tag),
                            reason: reason(TAG_MATCHES),
                            pending,
                        }
                    }
                    Some(Tag::Published { identity }) => Outcome::Changed {
                        version: latest.version,
                        tag: latest.tag,
                        identity: latest.identity,
                        published: identity.clone(),
                    },
                },
            };
            Decision {
                line: candidate.line,
                channel: candidate.channel,
                outcome,
            }
        })
        .collect();
    // The plan holds each line's channels in declaration order; the
    // stable sort keeps it.
    let rank = |line: &str| order.iter().position(|named| named == line);
    decisions.sort_by_key(|decision| rank(&decision.line));
    decisions
}

/// Every line in delivery order: a line goes after each line it
/// reaches over a `runtime` edge between their members, the callee
/// first unless the edge orders the caller first. Ties go by name, the
/// smallest ready line first. A cycle is an error naming it.
pub fn line_order(model: &Model, graph: &Graph) -> Result<Vec<String>, Cycle> {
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
        let (later, earlier) = if edge.ordering.as_deref() == Some("caller-first") {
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
            None => return Err(cycle_in(&after, &left)),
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

/// Every typed release record, by line and version.
fn typed_releases(index: &Index) -> BTreeMap<(String, String), &Release> {
    let mut found = BTreeMap::new();
    for entry in index.entries() {
        if entry.family() != Family::Releases {
            continue;
        }
        for value in entry.values() {
            if let ItemKind::Release(record) = value {
                found.insert(
                    (
                        record.line.as_str().to_owned(),
                        record.version.as_str().to_owned(),
                    ),
                    record,
                );
            }
        }
    }
    found
}

/// The line's releasable members in the order its `components` names
/// them, each pattern's matches by path.
fn members_in_order(inputs: &Inputs, line: &Line) -> Vec<String> {
    let name = line.name.as_str();
    let held: BTreeSet<&str> = inputs.graph.members(name).collect();
    let mut found: Vec<String> = Vec::new();
    for pattern in &line.components {
        for member in &held {
            if map_model::matches(pattern, member)
                && !found.iter().any(|seen| seen == member)
                && delivered(inputs.model, member)
            {
                found.push((*member).to_owned());
            }
        }
    }
    for member in held {
        if !found.iter().any(|seen| seen == member) && delivered(inputs.model, member) {
            found.push(member.to_owned());
        }
    }
    found
}

/// Whether `component` has an artifact delivered anywhere.
fn delivered(model: &Model, component: &str) -> bool {
    model.artifacts().any(|artifact| {
        artifact.component.as_deref() == Some(component) && !artifact.deliveries.is_empty()
    })
}

/// The latest version `version` of `line`, from its records.
fn latest_of(
    inputs: &Inputs,
    line: &Line,
    members: &[String],
    releases: &BTreeMap<(String, String), &Release>,
    version: &str,
) -> Result<Latest, String> {
    let name = line.name.as_str();
    let release = releases
        .get(&(name.to_owned(), version.to_owned()))
        .ok_or_else(|| format!("release {name} {version} is not declared"))?;
    let records: Vec<&Record> = members
        .iter()
        .filter_map(|member| {
            inputs
                .records
                .iter()
                .find(|record| &record.path == member && record.version == version)
        })
        .collect();
    let Some(first) = records.first() else {
        return Err(format!(
            "release {name} {version} derives no version file for any releasable member"
        ));
    };
    let channel = release.channel.as_str();
    let publish_of = |record: &Record| -> Vec<Publish> {
        let previous = previous_of(inputs, record);
        inputs
            .model
            .artifacts()
            .filter(|artifact| artifact.component.as_deref() == Some(record.path.as_str()))
            .filter_map(|artifact| {
                let delivered: Vec<&Delivery> = artifact
                    .deliveries
                    .iter()
                    .filter(|delivery| {
                        delivery
                            .channel
                            .as_ref()
                            .is_none_or(|only| only.as_str() == channel)
                    })
                    .collect();
                if delivered.is_empty() {
                    return None;
                }
                let name = artifact.name.as_str();
                // A null rebuilt_at (divergent heads) never matches.
                let reuse_from = previous
                    .filter(|earlier| {
                        !artifact.version_embedded
                            && record.rebuilt_at.is_some()
                            && earlier.rebuilt_at == record.rebuilt_at
                            && earlier.artifacts.iter().any(|built| built == name)
                    })
                    .map(|earlier| Reuse {
                        version: earlier.version.clone(),
                        tag: tag_of(line, &earlier.version),
                        record: earlier.file(),
                    });
                Some(Publish {
                    artifact: name.to_owned(),
                    to: delivered
                        .iter()
                        .map(|delivery| destination(inputs.model, delivery, channel))
                        .collect(),
                    environments: environments(inputs.model, &delivered, channel),
                    reuse_from,
                })
            })
            .collect()
    };
    let mut components: Vec<Component> = records
        .iter()
        .map(|record| Component {
            component: record.component.clone(),
            record: record.file(),
            identity: record.identity.clone(),
            publish: publish_of(record),
        })
        .collect();
    let order = delivery_order(inputs, &records, &components);
    let position = |artifact: &str| order.iter().position(|named| named == artifact);
    for component in &mut components {
        component
            .publish
            .sort_by_key(|publish| position(&publish.artifact));
    }
    components.sort_by_key(|component| {
        component
            .publish
            .first()
            .and_then(|publish| position(&publish.artifact))
    });
    let order = before_code(inputs.model, &records)
        .into_iter()
        .chain(order)
        .collect();
    let deferred = release
        .deferrals
        .iter()
        .flat_map(|deferral| deferral.changes.iter())
        .map(|change| change.written().to_owned())
        .collect();
    Ok(Latest {
        version: version.to_owned(),
        tag: tag_of(line, version),
        release: first.release.clone(),
        identity: first.identity.clone(),
        rebuilt_at: first.rebuilt_at.clone(),
        components,
        order,
        deferred,
    })
}

/// The tag a version of `line` is published as: the line's `tag`
/// template, else `<line>-v{version}`.
fn tag_of(line: &Line, version: &str) -> String {
    let name = line.name.as_str();
    let template = line.tag.as_ref().map_or_else(
        || format!("{name}-v{{version}}"),
        |tag| tag.as_str().to_owned(),
    );
    template
        .replace("{version}", version)
        .replace("{line}", name)
}

/// Where one delivery goes on `channel`: the target, the formula it
/// writes, and the registry tag the target gives the channel.
fn destination(model: &Model, delivery: &Delivery, channel: &str) -> String {
    let target = delivery.target.written();
    let mut to = target.to_owned();
    if let Some(formula) = &delivery.formula {
        to.push_str(&format!(" formula {}", formula.as_str()));
    }
    if let Some(tag) = model
        .target(target)
        .and_then(|declared| declared.dist_tags.get(channel))
    {
        to.push_str(&format!(" dist-tag {}", tag.tag.as_str()));
    }
    to
}

/// Every input a member of the release consumes that is delivered
/// before code, such as its migrations, by name and prefixed.
fn before_code(model: &Model, records: &[&Record]) -> Vec<String> {
    let found: BTreeSet<String> = model
        .inputs()
        .filter(|input| matches!(input.before, Some(Order::Code)))
        .filter(|input| {
            input.consumers.iter().any(|consumer| {
                records
                    .iter()
                    .any(|record| map_model::matches(consumer, &record.path))
            })
        })
        .map(|input| format!("{INPUT_PREFIX}{}", input.name.as_str()))
        .collect();
    found.into_iter().collect()
}

/// The newest earlier version of `record`'s component, on a channel
/// that is not ephemeral.
fn previous_of<'r>(inputs: &'r Inputs, record: &Record) -> Option<&'r Record> {
    let precedence = |version: &str| Version::parse(version);
    let own = precedence(&record.version);
    inputs
        .records
        .iter()
        .filter(|earlier| earlier.component == record.component)
        .filter(|earlier| !inputs.config.ephemeral(&earlier.channel))
        .filter(|earlier| precedence(&earlier.version) < own)
        .max_by(|a, b| precedence(&a.version).cmp(&precedence(&b.version)))
}

/// The deploy environments `delivered` targets bind to `channel`.
fn environments(model: &Model, delivered: &[&Delivery], channel: &str) -> Vec<Environment> {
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

/// Every published artifact in delivery order: after the artifact it is
/// made `from`, and after every artifact of a component its own
/// component builds on; ties go by name.
fn delivery_order(inputs: &Inputs, records: &[&Record], components: &[Component]) -> Vec<String> {
    let published: Vec<(String, String)> = components
        .iter()
        .zip(records)
        .flat_map(|(component, record)| {
            component
                .publish
                .iter()
                .map(|publish| (publish.artifact.clone(), record.path.clone()))
        })
        .collect();
    let mut after: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (artifact, component) in &published {
        let builds_on = build_closure(inputs.graph, component);
        let from = inputs
            .model
            .artifacts()
            .find(|declared| declared.name.as_str() == artifact)
            .and_then(|declared| declared.from.as_ref().map(|from| from.written()));
        let needs = after.entry(artifact.as_str()).or_default();
        for (other, other_component) in &published {
            if other == artifact {
                continue;
            }
            if from == Some(other.as_str())
                || (other_component != component && builds_on.contains(other_component.as_str()))
            {
                needs.insert(other.as_str());
            }
        }
    }
    let mut order: Vec<String> = Vec::new();
    let mut left: BTreeSet<&str> = after.keys().copied().collect();
    while let Some(&fallback) = left.iter().next() {
        // A cycle keeps the rest in name order rather than dropping it.
        let next = left
            .iter()
            .copied()
            .find(|artifact| after[artifact].iter().all(|need| !left.contains(need)))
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
                    .any(|origin| !origin.starts_with("artifact:"))
        }) {
            if seen.insert(edge.dependency.as_str()) {
                queue.push(edge.dependency.clone());
            }
        }
    }
    seen
}
