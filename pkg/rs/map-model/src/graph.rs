//! The dependency graph: every edge between units, each with its kind,
//! from manifests, declarations, inputs, and artifacts; and the walk
//! that carries a change's impact from the units it touches to every
//! unit that depends on them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use map_kdl::types::{CheckName, EdgeEffect, InputKind};
pub use map_kdl::types::{EdgeKind, Ordering};

use crate::classify::Classification;
use crate::identity::Identities;
use crate::imports::{self, Imports};
use crate::infer;
use crate::{Catalog, Finding, Model, Site, Tree, glob};

/// The prefix that names an input as a unit of the graph.
pub const INPUT_PREFIX: &str = "input:";

/// How much a change means for a unit, from least to most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    None,
    Internal,
    Public,
    Breaking,
}

impl Impact {
    /// Every impact by its spelling, least first.
    pub const ALL: [(&'static str, Impact); 4] = [
        ("none", Impact::None),
        ("internal", Impact::Internal),
        ("public", Impact::Public),
        ("breaking", Impact::Breaking),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Impact::None => "none",
            Impact::Internal => "internal",
            Impact::Public => "public",
            Impact::Breaking => "breaking",
        }
    }

    /// The impact spelled `text`.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(spelled, _)| *spelled == text)
            .map(|(_, impact)| *impact)
    }
}

/// One edge: `consumer` depends on `dependency`, with what that means
/// fixed by its kind. One consumer, dependency, and kind is one edge,
/// however many sources state it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub consumer: String,
    pub dependency: String,
    pub kind: EdgeKind,
    /// Each source that states the edge.
    pub origins: BTreeSet<Origin>,
    /// Which side of a runtime edge is delivered first, when a binding
    /// orders it.
    pub ordering: Option<Ordering>,
    pub rebuild: Option<EdgeEffect>,
    pub release: Option<EdgeEffect>,
}

/// A source that states an edge.
///
/// The variants are declared in the order of their spellings, so a set
/// of origins sorts as its printed form does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// An artifact made `from` another, by the source artifact's name.
    Artifact(String),
    /// A binding an input's inference reads, by the binding's kind.
    Binding(String),
    /// An `edge` the map declares.
    Declared,
    /// An input's consumer, by the input's name.
    Input(String),
    /// A manifest a kind reads, by the kind.
    Manifest(String),
    /// An input's `produced-by`.
    ProducedBy,
}

impl Origin {
    /// The source's kind: `artifact`, `binding`, `declared`, `input`,
    /// `manifest` or `produced-by`.
    pub fn kind(&self) -> &'static str {
        match self {
            Origin::Artifact(_) => "artifact",
            Origin::Binding(_) => "binding",
            Origin::Declared => "declared",
            Origin::Input(_) => "input",
            Origin::Manifest(_) => "manifest",
            Origin::ProducedBy => "produced-by",
        }
    }

    /// What the source names: the artifact, binding kind, input or
    /// manifest kind; none for a declaration or a producer.
    pub fn name(&self) -> Option<&str> {
        match self {
            Origin::Artifact(name)
            | Origin::Binding(name)
            | Origin::Input(name)
            | Origin::Manifest(name) => Some(name),
            Origin::Declared | Origin::ProducedBy => None,
        }
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::Artifact(name) => write!(f, "artifact:{name}"),
            Origin::Binding(kind) => write!(f, "binding:{kind}"),
            Origin::Declared => f.write_str("declared"),
            Origin::Input(name) => write!(f, "{INPUT_PREFIX}{name}"),
            Origin::Manifest(kind) => write!(f, "manifest:{kind}"),
            Origin::ProducedBy => f.write_str("produced-by"),
        }
    }
}

/// The dependency graph of a classified map.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    edges: BTreeMap<(String, String, &'static str), Edge>,
    /// The line of each unit in one, by unit.
    lines: BTreeMap<String, String>,
    units: BTreeSet<String>,
    findings: Vec<Finding>,
    /// The imports `check undeclared-import` and the rules that limit
    /// the names or the subpaths an import takes read, read only when
    /// the map declares either.
    pub(crate) imports: Option<Imports>,
    /// The dependencies manifests name that no unit of the map is known
    /// by, ordered by unit, name and kind: what a rule's `outside` term
    /// selects. They are never edges.
    pub(crate) unmapped: Vec<infer::Unmapped>,
}

/// A unit a walk reached: its effective impact and the path that first
/// carried that impact to it, as units joined by edge kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    pub impact: Impact,
    pub path: Vec<String>,
    /// The same path with every edge named by its kind alone.
    pub via: Vec<String>,
    /// The most impact that arrived where it counts toward a release:
    /// at a seed, or over an edge whose release effect is `if-public`.
    pub releasing: Impact,
    /// Whether an edge whose release effect is `always` fired here.
    pub forced: bool,
    /// Whether a breaking impact arrived over a contract edge.
    pub contract_breaking: bool,
    /// Whether the unit is seeded or reached over an edge other than
    /// `generates`; a unit only a generator reaches is verified, never
    /// rebuilt for delivery.
    pub built: bool,
}

/// An edge a walk did not cross.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stopped {
    pub unit: String,
    pub kind: String,
    pub to: String,
    pub why: StopReason,
}

/// Why a walk did not cross an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StopReason {
    /// The edge's kind carries no impact.
    Kind,
    /// The edge declares `rebuild=never`.
    RebuildNever,
    /// The edge declares `rebuild=if-public` and less arrived.
    RebuildIfPublic,
}

/// What a walk reached from its seeds.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    pub reached: BTreeMap<String, Reached>,
    pub stopped: BTreeSet<Stopped>,
}

impl Graph {
    /// Every edge, ordered by consumer, dependency, and kind.
    pub fn edges(&self) -> impl Iterator<Item = &Edge> {
        self.edges.values()
    }

    /// Every unit of the graph: each component, and each input as
    /// `input:<name>`.
    pub fn units(&self) -> impl Iterator<Item = &str> {
        self.units.iter().map(String::as_str)
    }

    /// The line the unit is a member of.
    pub fn line(&self, unit: &str) -> Option<&str> {
        self.lines.get(unit).map(String::as_str)
    }

    /// Every unit the line holds, by path.
    pub fn members<'g>(&'g self, line: &'g str) -> impl Iterator<Item = &'g str> {
        self.lines
            .iter()
            .filter(move |(_, held)| held.as_str() == line)
            .map(|(unit, _)| unit.as_str())
    }

    /// Every edge `unit` depends through, directly or transitively:
    /// the shape of what its build reads, ordered as [`Self::edges`].
    pub fn closure(&self, unit: &str) -> Vec<&Edge> {
        let mut seen = BTreeSet::from([unit]);
        let mut queue = VecDeque::from([unit]);
        while let Some(at) = queue.pop_front() {
            for edge in self.edges.values().filter(|edge| edge.consumer == at) {
                if seen.insert(edge.dependency.as_str()) {
                    queue.push_back(edge.dependency.as_str());
                }
            }
        }
        self.edges
            .values()
            .filter(|edge| seen.contains(edge.consumer.as_str()))
            .collect()
    }

    /// Every finding, ordered by site.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Carry each seed's impact to every unit depending on it. A unit's
    /// effective impact is the most any path brings it; the path kept is
    /// the first, in walk order, to bring that much.
    pub fn reach(&self, seeds: &[(String, Impact)]) -> Reach {
        let mut consumers: BTreeMap<&str, Vec<&Edge>> = BTreeMap::new();
        for edge in self.edges.values() {
            consumers.entry(&edge.dependency).or_default().push(edge);
        }
        let mut reach = Reach::default();
        let mut queue = VecDeque::new();
        for (unit, impact) in seeds {
            let arrival = Arrival {
                impact: *impact,
                releasing: *impact,
                forced: false,
                contract_breaking: false,
                built: true,
            };
            let path = vec![unit.clone()];
            raise(&mut reach, &mut queue, unit, arrival, (path.clone(), path));
        }
        while let Some(unit) = queue.pop_front() {
            let Some(from) = reach.reached.get(&unit).cloned() else {
                continue;
            };
            for edge in consumers.get(unit.as_str()).into_iter().flatten() {
                let arrival = match cross(edge, from.impact) {
                    Ok(arrival) => arrival,
                    Err(why) => {
                        reach.stopped.insert(Stopped {
                            unit: edge.consumer.clone(),
                            kind: edge.kind.member().to_owned(),
                            to: edge.dependency.clone(),
                            why,
                        });
                        continue;
                    }
                };
                let mut path = from.path.clone();
                path.push(edge.label());
                path.push(edge.consumer.clone());
                let mut via = from.via.clone();
                via.push(edge.kind.member().to_owned());
                via.push(edge.consumer.clone());
                raise(&mut reach, &mut queue, &edge.consumer, arrival, (path, via));
            }
        }
        reach
    }
}

/// What arrives at a unit over one edge, or at a seed.
#[derive(Clone, Copy, Debug)]
struct Arrival {
    impact: Impact,
    releasing: Impact,
    forced: bool,
    contract_breaking: bool,
    built: bool,
}

/// Record what arrives at `unit`. Release facts only accumulate; the
/// unit is queued to pass its impact on only when the impact rises, and
/// the path kept is the first to bring the most impact.
fn raise(
    reach: &mut Reach,
    queue: &mut VecDeque<String>,
    unit: &str,
    arrival: Arrival,
    (path, via): (Vec<String>, Vec<String>),
) {
    if let Some(held) = reach.reached.get_mut(unit) {
        held.releasing = held.releasing.max(arrival.releasing);
        held.forced |= arrival.forced;
        held.contract_breaking |= arrival.contract_breaking;
        held.built |= arrival.built;
        if held.impact >= arrival.impact {
            return;
        }
        held.impact = arrival.impact;
        held.path = path;
        held.via = via;
    } else {
        reach.reached.insert(
            unit.to_owned(),
            Reached {
                impact: arrival.impact,
                path,
                via,
                releasing: arrival.releasing,
                forced: arrival.forced,
                contract_breaking: arrival.contract_breaking,
                built: arrival.built,
            },
        );
    }
    queue.push_back(unit.to_owned());
}

/// What crosses `edge` when its dependency holds `impact`: the edge
/// kind's transfer, adjusted by the edge's own `rebuild` and `release`
/// effects; the reason the walk stops there otherwise.
fn cross(edge: &Edge, impact: Impact) -> Result<Arrival, StopReason> {
    let arriving = match edge.rebuild {
        Some(EdgeEffect::Never) => return Err(StopReason::RebuildNever),
        Some(EdgeEffect::IfPublic) if impact < Impact::Public => {
            return Err(StopReason::RebuildIfPublic);
        }
        Some(EdgeEffect::Always) => {
            transfer(edge.kind, impact).unwrap_or(impact.min(Impact::Internal))
        }
        _ => transfer(edge.kind, impact).ok_or(StopReason::Kind)?,
    };
    let effect = edge.release.unwrap_or(match edge.kind {
        EdgeKind::Ships => EdgeEffect::Always,
        EdgeKind::Build | EdgeKind::Contract | EdgeKind::Data => EdgeEffect::IfPublic,
        _ => EdgeEffect::Never,
    });
    Ok(Arrival {
        impact: arriving,
        releasing: match effect {
            EdgeEffect::IfPublic => arriving,
            _ => Impact::None,
        },
        forced: effect == EdgeEffect::Always && arriving > Impact::None,
        contract_breaking: edge.kind == EdgeKind::Contract && arriving == Impact::Breaking,
        built: edge.kind != EdgeKind::Generates,
    })
}

/// The impact arriving at a consumer over an edge of `kind` when the
/// dependency holds `impact`; `None` where the edge carries none, so
/// the walk stops there. A change of no impact crosses no edge.
fn transfer(kind: EdgeKind, impact: Impact) -> Option<Impact> {
    if impact == Impact::None {
        return Some(Impact::None);
    }
    match kind {
        EdgeKind::Build | EdgeKind::Data => Some(impact.min(Impact::Public)),
        EdgeKind::Contract => Some(impact),
        EdgeKind::Generates => Some(Impact::Internal),
        EdgeKind::Ships => Some(impact.max(Impact::Public)),
        _ => None,
    }
}

/// The edge kind an input's consumers get, fixed by the input's kind.
fn input_edge(kind: InputKind) -> EdgeKind {
    match kind {
        InputKind::Contract => EdgeKind::Contract,
        InputKind::Patch => EdgeKind::Build,
        InputKind::Topology => EdgeKind::Runtime,
        InputKind::Generated => EdgeKind::Generates,
        _ => EdgeKind::Data,
    }
}

/// Build the dependency graph of a classified map whose identifiers are
/// resolved. Edges naming a unit the map does not hold are left out
/// here; the link check reports them.
pub fn connect(
    model: &Model,
    catalog: &Catalog,
    tree: &Tree,
    classified: &Classification,
    identities: &Identities,
) -> Graph {
    let mut graph = Graph {
        units: classified.components.keys().cloned().collect(),
        ..Graph::default()
    };
    graph.units.extend(
        model
            .inputs()
            .map(|input| format!("{INPUT_PREFIX}{}", input.name.as_str())),
    );
    let inferred = infer::manifests(
        catalog,
        tree,
        classified,
        identities,
        &mut graph.unmapped,
        &mut graph.findings,
    );
    graph.unmapped.sort();
    graph.unmapped.dedup();
    // A dependency taken from outside the repository is a need the map
    // declares, whatever the machine holds there.
    for outside in infer::outside(catalog, tree, classified) {
        let declared = model.repositories().any(|repository| {
            repository
                .checkout
                .as_deref()
                .is_some_and(|checkout| crate::repository::covers(checkout, &outside.path))
        });
        if !declared {
            graph.findings.push(Finding::new(
                &diagnostics::UNDECLARED_REPOSITORY,
                format!(
                    "{} takes a dependency from {}, which leaves the repository, and no repository declares a checkout there; declare repository NAME {{ origin git=\"URL\"; checkout \"PATH\"; reason \"…\" }} with that path, or the directory above it that holds the checkout",
                    outside.manifest, outside.path
                ),
                Site::new(outside.manifest.clone(), None),
            ));
        }
    }
    // A suppressed manifest edge still backs an import: the manifest
    // lists the dependency. Imports are read for the check and for the
    // rules whose allow lists the names or subpaths an import may take.
    if model
        .checks
        .iter()
        .any(|check| check.value.name == CheckName::UndeclaredImport)
        || model.rules.iter().any(|rule| {
            rule.value
                .allow
                .as_ref()
                .is_some_and(|allow| allow.names.is_some() || allow.subpath.is_some())
        })
    {
        let manifests: BTreeSet<(String, String)> = inferred
            .iter()
            .map(|edge| (edge.consumer.clone(), edge.dependency.clone()))
            .collect();
        graph.imports = Some(imports::read(
            catalog, tree, classified, identities, &manifests,
        ));
    }
    let suppressed: BTreeSet<(&str, &str)> = model
        .suppressions
        .iter()
        .map(|s| (s.value.consumer.as_str(), s.value.dependency.as_str()))
        .collect();
    for edge in inferred {
        if !suppressed.contains(&(edge.consumer.as_str(), edge.dependency.as_str())) {
            graph.add(edge);
        }
    }
    for declared in &model.edges {
        let edge = &declared.value;
        graph.add(Edge {
            rebuild: edge.rebuild,
            release: edge.release,
            ..edge_of(
                &edge.consumer,
                &edge.dependency,
                edge.kind,
                Origin::Declared,
            )
        });
    }
    for declared in model.inputs.values() {
        let input = &declared.value;
        let node = format!("{INPUT_PREFIX}{}", input.name.as_str());
        let kind = input_edge(input.kind);
        for consumer in &input.consumers {
            graph.add(edge_of(
                consumer,
                &node,
                kind,
                Origin::Input(input.name.as_str().to_owned()),
            ));
        }
        if let Some(producer) = &input.produced_by {
            graph.add(edge_of(
                &node,
                producer,
                EdgeKind::Generates,
                Origin::ProducedBy,
            ));
        }
        if let Some(inference) = &input.inference
            && let Some(definition) = catalog.inferences.get(inference.written())
        {
            for edge in infer::bindings(input, definition, tree, identities, &mut graph.findings) {
                graph.add(edge);
            }
        }
    }
    // An artifact made from another artifact ships what that one holds,
    // so its component builds on the source artifact's component.
    let components: BTreeMap<&str, &str> = model
        .artifacts
        .iter()
        .filter_map(|a| Some((a.value.name.as_str(), a.value.component.as_deref()?)))
        .collect();
    for declared in &model.artifacts {
        let artifact = &declared.value;
        if let (Some(component), Some(from)) = (&artifact.component, &artifact.from)
            && let Some(source) = components.get(from.written())
            && component != source
        {
            graph.add(edge_of(
                component,
                source,
                EdgeKind::Build,
                Origin::Artifact(from.written().to_owned()),
            ));
        }
    }
    // A tarball that packs a library beside its binaries ships what that
    // library's unit builds, so its component builds on the library's.
    for declared in &model.artifacts {
        let artifact = &declared.value;
        let Some(component) = &artifact.component else {
            continue;
        };
        for library in artifact.libraries.iter().filter(|path| *path != component) {
            graph.add(edge_of(
                component,
                library,
                EdgeKind::Build,
                Origin::Artifact(artifact.name.as_str().to_owned()),
            ));
        }
    }
    graph.edges.retain(|_, edge| {
        graph.units.contains(&edge.consumer) && graph.units.contains(&edge.dependency)
    });
    for unit in &graph.units {
        if let Some(line) = line_of(model, unit) {
            graph.lines.insert(unit.clone(), line.to_owned());
        }
    }
    graph.findings.sort();
    graph.findings.dedup();
    graph
}

/// The line the unit at `unit` is a member of: the first line, by name,
/// whose components select it. An input is in no line.
pub fn line_of<'m>(model: &'m Model, unit: &str) -> Option<&'m str> {
    if unit.starts_with(INPUT_PREFIX) {
        return None;
    }
    model
        .lines
        .values()
        .map(|declared| &declared.value)
        .find(|line| {
            line.components.iter().any(|pattern| {
                pattern.as_str() == unit || (pattern.contains('*') && glob::unit(pattern, unit))
            })
        })
        .map(|line| line.name.as_str())
}

impl Edge {
    /// How a walk path names the edge: the artifact or the producer
    /// that alone states it, else its kind.
    pub fn label(&self) -> String {
        match self.origins.iter().collect::<Vec<_>>().as_slice() {
            [Origin::ProducedBy] => Origin::ProducedBy.to_string(),
            [Origin::Artifact(name)] => format!("artifact {name}"),
            _ => self.kind.member().to_owned(),
        }
    }
}

impl Graph {
    fn add(&mut self, edge: Edge) {
        if edge.consumer == edge.dependency {
            return;
        }
        let key = (
            edge.consumer.clone(),
            edge.dependency.clone(),
            edge.kind.member(),
        );
        match self.edges.get_mut(&key) {
            Some(held) => {
                held.origins.extend(edge.origins);
                held.ordering = held.ordering.take().or(edge.ordering);
                held.rebuild = held.rebuild.or(edge.rebuild);
                held.release = held.release.or(edge.release);
            }
            None => {
                self.edges.insert(key, edge);
            }
        }
    }
}

/// An edge stated by one source.
pub(crate) fn edge_of(consumer: &str, dependency: &str, kind: EdgeKind, origin: Origin) -> Edge {
    Edge {
        consumer: consumer.to_owned(),
        dependency: dependency.to_owned(),
        kind,
        origins: BTreeSet::from([origin]),
        ordering: None,
        rebuild: None,
        release: None,
    }
}
