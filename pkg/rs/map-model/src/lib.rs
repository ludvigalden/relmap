//! The repository map as one model, read from `map/`: [`classify`],
//! [`identify`], [`connect`] and [`link`] add the tree, ids, graph and
//! references; [`Index`] is the view run planning reads.

mod affected;
mod attributes;
mod build;
mod catalog;
mod classify;
mod finding;
mod gitconfig;
mod glob;
mod graph;
mod hcl;
mod identity;
mod ignored;
mod imports;
mod index;
mod infer;
mod link;
mod repository;
mod rules;
mod script;
pub mod target;
mod template;
mod tree;
mod wildmatch;

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{
    Apply, Area, Artifact, Check, Edge as EdgeDecl, Exclude, Input, Line, Rule, Severity, Suppress,
    Target, Unit, Untracked, Workspace,
};

pub use affected::{
    Affected, Bump, LineOutcome, LineVerdict, Outcome, REPOSITORY_UNIT, Request, Seed, UnitOutcome,
    affected, claims, lines_reached, seed,
};
pub use build::build;
pub use build::is_local;
pub use catalog::Catalog;
pub use classify::{Classification, Component, FileClass, Placement, Selection, classify, status};
pub use finding::{Finding, Level, Site};
pub use glob::{matches, selects};
pub use graph::{
    Edge, EdgeKind, Graph, INPUT_PREFIX, Impact, Ordering, Origin, Reach, Reached, StopReason,
    Stopped, connect, line_of,
};
pub use identity::{
    Claim, Identities, PartIdentity, Source, UnitIdentity, document, extract, identify,
};
pub use ignored::git_ignores;
pub use index::{
    Dir, Direction, File, Index, IndexInput, IndexUnit, IndexWorkspace, Targets, UnitEdge,
    Unresolved,
};
pub use link::{areas, channels, link};
pub use repository::{Repository, checkout_path, origin_key};
pub use rules::rules;
pub use tree::{Selected, Tree};

/// A resolved map. Every collection is keyed and ordered by its
/// declared name or path, so iteration never depends on the order the
/// documents were read in.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    workspaces: BTreeMap<(String, String), (Workspace, Site)>,
    units: BTreeMap<String, (Unit, Site)>,
    components: BTreeSet<String>,
    parts: BTreeMap<String, BTreeSet<String>>,
    lines: BTreeMap<String, Declared<Line>>,
    inputs: BTreeMap<String, Declared<Input>>,
    edges: Vec<Declared<EdgeDecl>>,
    suppressions: Vec<Declared<Suppress>>,
    artifacts: Vec<Declared<Artifact>>,
    targets: BTreeMap<String, Declared<Target>>,
    /// Each unit a rule requires its edges to pass through.
    vias: Vec<Declared<String>>,
    rules: Vec<Declared<Rule>>,
    checks: Vec<Declared<Check>>,
    imported: BTreeSet<String>,
    applies: Vec<(Apply, Site)>,
    excludes: Vec<Exclude>,
    untracked: Vec<Untracked>,
    /// The repositories this one needs, by name.
    repositories: BTreeMap<String, Repository>,
    /// The only places the tree is read.
    areas: Vec<Declared<Area>>,
    /// Ignored paths a local document lets the walk enter.
    includes: Vec<String>,
    /// Directory names tools create; never walked, at any depth.
    prune: BTreeSet<String>,
    selectors: Vec<SelectorUse>,
    unknown_unit: Severity,
}

/// A declaration as the map wrote it, with where it was written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declared<T> {
    pub(crate) value: T,
    pub(crate) site: Site,
}

impl<T> Declared<T> {
    pub(crate) fn new(value: T, site: Site) -> Self {
        Self { value, site }
    }
}

/// One place the map selects units by a pattern rather than by path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SelectorUse {
    pub(crate) form: Form,
    pub(crate) pattern: String,
    pub(crate) site: Site,
}

/// How a selector picks units: a path pattern whose `*` matches within
/// one segment, or every unit at or below a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Form {
    Glob,
    Under,
}

impl Model {
    /// Each workspace override, by its path and the kind it overrides.
    pub fn workspaces(&self) -> impl Iterator<Item = (&str, &str, &Workspace)> {
        self.workspaces
            .iter()
            .map(|((path, kind), (workspace, _))| (path.as_str(), kind.as_str(), workspace))
    }

    /// Each unit override, by the path or path selector it is keyed by.
    pub fn units(&self) -> impl Iterator<Item = (&str, &Unit)> {
        self.units
            .iter()
            .map(|(path, (unit, _))| (path.as_str(), unit))
    }

    /// The path of every component the map declares.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.components.iter().map(String::as_str)
    }

    /// Each part the map declares through `includes`, with every
    /// component that contains it. A part has no owner: its containing
    /// components are equal members.
    pub fn parts(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &str>)> {
        self.parts
            .iter()
            .map(|(path, within)| (path.as_str(), within.iter().map(String::as_str)))
    }

    /// Each release line, by name.
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.lines.values().map(|line| &line.value)
    }

    /// Each release line with where it is declared, by name.
    pub fn line_sites(&self) -> impl Iterator<Item = (&Line, &Site)> {
        self.lines.values().map(|line| (&line.value, &line.site))
    }

    /// Each input, by name.
    pub fn inputs(&self) -> impl Iterator<Item = &Input> {
        self.inputs.values().map(|input| &input.value)
    }

    /// The input named `name`.
    pub fn input(&self, name: &str) -> Option<&Input> {
        self.inputs.get(name).map(|input| &input.value)
    }

    /// Each artifact, in declaration order.
    pub fn artifacts(&self) -> impl Iterator<Item = &Artifact> {
        self.artifacts.iter().map(|artifact| &artifact.value)
    }

    /// Each delivery target, by name.
    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        self.targets.values().map(|target| &target.value)
    }

    /// The delivery target named `name`.
    pub fn target(&self, name: &str) -> Option<&Target> {
        self.targets.get(name).map(|target| &target.value)
    }

    /// Each delivery target with where it is declared, by name.
    pub fn target_sites(&self) -> impl Iterator<Item = (&Target, &Site)> {
        self.targets
            .values()
            .map(|target| (&target.value, &target.site))
    }

    /// Each input with where it is declared, by name.
    pub fn input_sites(&self) -> impl Iterator<Item = (&Input, &Site)> {
        self.inputs
            .values()
            .map(|input| (&input.value, &input.site))
    }

    /// Each artifact with where it is declared, in declaration order.
    pub fn artifact_sites(&self) -> impl Iterator<Item = (&Artifact, &Site)> {
        self.artifacts
            .iter()
            .map(|artifact| (&artifact.value, &artifact.site))
    }

    /// Each area pattern the map declares, with whether the area holds
    /// fixture data.
    pub fn areas(&self) -> impl Iterator<Item = (&str, bool)> {
        self.areas.iter().flat_map(|declared| {
            let fixture = declared.value.role.is_some();
            declared
                .value
                .paths
                .iter()
                .map(move |path| (path.as_str(), fixture))
        })
    }

    /// The library profiles the map names: those it imports a document
    /// of, and those it applies.
    pub fn named_profiles(&self) -> BTreeSet<&str> {
        self.imported
            .iter()
            .map(String::as_str)
            .chain(self.applies.iter().map(|(apply, _)| apply.profile.as_str()))
            .collect()
    }

    /// Each area's patterns as declared, with whether it holds fixture
    /// data and where it is declared.
    pub fn area_declarations(&self) -> impl Iterator<Item = (&[String], bool, &Site)> {
        self.areas.iter().map(|declared| {
            (
                declared.value.paths.as_slice(),
                declared.value.role.is_some(),
                &declared.site,
            )
        })
    }

    /// The repositories this one needs, in the order of their names.
    pub fn repositories(&self) -> impl Iterator<Item = &Repository> {
        self.repositories.values()
    }

    /// The paths each `untracked` declares, with its reason.
    pub fn untracked_paths(&self) -> impl Iterator<Item = (&str, &str)> {
        self.untracked.iter().flat_map(|untracked| {
            untracked
                .under
                .iter()
                .map(move |path| (path.as_str(), untracked.reason.as_str()))
        })
    }

    /// Whether a tool in effect declares that it creates directories
    /// named `name`.
    pub fn pruned(&self, name: &str) -> bool {
        self.prune.contains(name)
    }

    /// Whether git's ignore rules are lifted for `path`: a local
    /// document includes it, or a path below it.
    pub(crate) fn included(&self, path: &str) -> bool {
        self.includes
            .iter()
            .any(|include| glob::at_or_below(include, path))
    }

    /// The reason a file is excluded from the map, when an `exclude`
    /// names it: `path` entries are paths from the root, `dir` entries
    /// are directory names at any depth.
    pub fn excluded(&self, path: &str) -> Option<&str> {
        self.exclusion(path, false)
    }

    /// The reason the directory at `path` is excluded, as [`Self::excluded`]
    /// decides for a file, with the directory's own name counted.
    pub(crate) fn excluded_dir(&self, path: &str) -> Option<&str> {
        self.exclusion(path, true)
    }

    fn exclusion(&self, path: &str, dir: bool) -> Option<&str> {
        self.excludes
            .iter()
            .find(|exclude| {
                exclude
                    .paths
                    .iter()
                    .any(|root| glob::at_or_below(path, root.as_str()))
                    || exclude
                        .dirs
                        .iter()
                        .any(|name| glob::has_dir(path, name.as_str(), dir))
            })
            .map(|exclude| exclude.reason.as_str())
    }

    /// The reason a path is declared untracked, when an `untracked`
    /// names a directory at or above it.
    pub fn untracked(&self, path: &str) -> Option<&str> {
        self.untracked
            .iter()
            .find(|untracked| {
                untracked
                    .under
                    .iter()
                    .any(|root| glob::at_or_below(path, root.as_str()))
            })
            .map(|untracked| untracked.reason.as_str())
    }
}
