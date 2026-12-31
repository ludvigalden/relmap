//! Classification: the model meets the file tree. Profiles are enabled
//! by markers or by the map, each file is placed, and each selector the
//! map writes is expanded over the components found.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{ExtractMethod, Input, Marker, Severity};
use regex::Regex;

use crate::catalog::{BASE_PROFILE, Catalog, ClassDecl, KindDecl, Role, Tier};
use crate::finding::Level;
use crate::identity::document;
use crate::{Finding, Form, Model, Site, Tree, glob};

/// The model of a repository classified against its file tree.
#[derive(Clone, Debug)]
pub struct Classification {
    profiles: BTreeMap<String, Vec<String>>,
    pub(crate) components: BTreeMap<String, Component>,
    parts: BTreeMap<String, BTreeSet<String>>,
    /// Each part's kind and the component it sits within, by part path.
    pub(crate) homes: BTreeMap<String, Home>,
    files: BTreeMap<String, Placement>,
    /// The workspace kinds marked at each directory.
    workspaces: BTreeMap<String, BTreeSet<String>>,
    selections: Vec<Selection>,
    findings: Vec<Finding>,
}

/// The kind a part takes and the component of its kind's `within` kind
/// it sits in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Home {
    pub(crate) kind: String,
    pub(crate) component: String,
}

/// A component: a directory some kind places, or one the map declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Component {
    kinds: BTreeSet<String>,
    /// Whether a kind placed here is also a workspace root, so the
    /// component claims only the classes its kinds name.
    at_workspace: bool,
}

impl Component {
    /// The kinds placed at the component's path.
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.kinds.iter().map(String::as_str)
    }
}

/// Where one file sits in the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Placement {
    pub class: Option<String>,
    pub part: Option<String>,
    pub components: BTreeSet<String>,
    /// Each workspace the file is a marker or manifest of, as
    /// (path, kind).
    pub workspaces: BTreeSet<(String, String)>,
    pub inputs: BTreeSet<String>,
}

/// What one selector of the map expands to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    form: Form,
    pattern: String,
    components: BTreeSet<String>,
}

impl Selection {
    /// `glob` for a path pattern, `under` for every unit at or below a
    /// path.
    pub fn form(&self) -> &'static str {
        match self.form {
            Form::Glob => "glob",
            Form::Under => "under",
        }
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// The components the selector picks, by path.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.components.iter().map(String::as_str)
    }
}

/// How a file relates to the map when it is not placed in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass<'m> {
    Excluded(&'m str),
    Untracked(&'m str),
    Placed,
}

impl Classification {
    /// Each library profile with why it is in effect: `import`, `apply`,
    /// `base`, or `marker <file>`; an empty list for one that is not.
    pub fn profiles(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.profiles
            .iter()
            .map(|(name, reasons)| (name.as_str(), reasons.as_slice()))
    }

    /// Every component, by path.
    pub fn components(&self) -> impl Iterator<Item = (&str, &Component)> {
        self.components
            .iter()
            .map(|(path, component)| (path.as_str(), component))
    }

    /// Every part, with each component that contains it.
    pub fn parts(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &str>)> {
        self.parts
            .iter()
            .map(|(path, within)| (path.as_str(), within.iter().map(String::as_str)))
    }

    /// Every workspace, by path, with the kinds marked at it.
    pub fn workspaces(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &str>)> {
        self.workspaces
            .iter()
            .map(|(path, kinds)| (path.as_str(), kinds.iter().map(String::as_str)))
    }

    /// The placement of every file of the tree, by path.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Placement)> {
        self.files
            .iter()
            .map(|(path, placed)| (path.as_str(), placed))
    }

    /// The placement of the tree's file at `path`.
    pub fn file(&self, path: &str) -> Option<&Placement> {
        self.files.get(path)
    }

    /// Each distinct selector the map writes, with its expansion.
    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    /// Every finding, ordered by site.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

/// Whether `path` is excluded, declared untracked, or placed in the
/// map; a path need not exist to be asked about.
pub fn status<'m>(model: &'m Model, path: &str) -> FileClass<'m> {
    if let Some(reason) = model.untracked(path) {
        FileClass::Untracked(reason)
    } else if let Some(reason) = model.excluded(path) {
        FileClass::Excluded(reason)
    } else {
        FileClass::Placed
    }
}

/// Classify the tree against the model and the catalog.
pub fn classify(model: &Model, catalog: &Catalog, tree: &Tree) -> Classification {
    let mut findings = Vec::new();
    let profiles = enable(model, catalog, tree, &mut findings);
    let contents = contents(catalog, &mut findings);
    let classes = Classes {
        catalog,
        on: catalog
            .classes
            .iter()
            .filter(|(_, class)| {
                class
                    .profile
                    .as_ref()
                    .is_none_or(|profile| profiles.get(profile).is_some_and(|why| !why.is_empty()))
            })
            .map(|(name, class)| (name.as_str(), class))
            .collect(),
        contents: &contents,
        tree,
    };
    let on = |kind: &KindDecl| {
        kind.profile
            .as_ref()
            .is_none_or(|profile| profiles.get(profile).is_some_and(|why| !why.is_empty()))
    };
    let mut components: BTreeMap<String, Component> = BTreeMap::new();
    let mut workspaces: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let enabled = || catalog.kinds.iter().filter(|(_, kind)| on(kind));
    // Fixture data selects no unit: a marker file in a fixture area,
    // one an input covers as other units' data, or one a class with the
    // test tag claims, marks nothing, for any kind. The map's own
    // declarations still stand.
    let fixture = |file: &str| {
        tree.fixture(file)
            || foreign_input(model, file)
            || classes
                .of(file, &mut Vec::new())
                .is_some_and(|class| catalog.tests(&class))
    };
    // A manifest that would nest a workspace is a member of the one
    // around it (pnpm reads no package.json `workspaces`), so an
    // `unless` marker selects nothing under the kind it names.
    for (name, kind) in enabled().filter(|(_, kind)| kind.role == Role::Workspace) {
        let plain = |marker: &Marker, file: &str| fixture(file) || marker.unless.is_some();
        for dir in marked_unless(kind, tree, &plain, &mut findings) {
            workspaces.entry(dir).or_default().insert(name.clone());
        }
    }
    let outer = workspaces.clone();
    for (name, kind) in enabled().filter(|(_, kind)| kind.role == Role::Workspace) {
        let inside = |marker: &Marker, file: &str| {
            fixture(file)
                || marker.unless.as_ref().is_none_or(|workspace| {
                    let dir = glob::parent(file);
                    outer.iter().any(|(root, kinds)| {
                        kinds.contains(workspace.written()) && glob::at_or_below(dir, root)
                    })
                })
        };
        for dir in marked_unless(kind, tree, &inside, &mut findings) {
            workspaces.entry(dir).or_default().insert(name.clone());
        }
    }
    // The workspaces whose own root is a member, by directory and kind.
    let mut rooted: BTreeSet<(String, String)> = BTreeSet::new();
    for (name, kind) in enabled().filter(|(_, kind)| kind.role == Role::Workspace) {
        for (marker, file) in marker_matches(kind, tree, &mut Vec::new()) {
            if let Some(pointer) = &marker.members
                && !fixture(&file)
                && counts_root(tree, &file, pointer, &mut findings)
            {
                rooted.insert((glob::parent(&file).to_owned(), name.clone()));
            }
        }
    }
    // Workspaces first: a component marker's `unless` skips the
    // directories a workspace of the named kind is marked at, save
    // where that workspace counts its root as a member.
    let component_kind = |marker: &Marker| {
        marker.unless.as_ref().is_some_and(|kind| {
            catalog
                .kinds
                .get(kind.written())
                .is_some_and(|decl| decl.role == Role::Component)
        })
    };
    for (name, kind) in enabled().filter(|(_, kind)| kind.role == Role::Component) {
        let unless = |marker: &Marker, file: &str| {
            fixture(file)
                || component_kind(marker)
                || marker.unless.as_ref().is_some_and(|workspace| {
                    let dir = glob::parent(file);
                    workspaces
                        .get(dir)
                        .is_some_and(|kinds| kinds.contains(workspace.written()))
                        && !rooted.contains(&(dir.to_owned(), workspace.written().to_owned()))
                })
        };
        for dir in marked_unless(kind, tree, &unless, &mut findings) {
            components
                .entry(dir)
                .or_default()
                .kinds
                .insert(name.clone());
        }
    }
    // One that names a component kind skips the directories a marker
    // of that kind selected, so those markers are read last.
    let marked = components.clone();
    for (name, kind) in enabled().filter(|(_, kind)| kind.role == Role::Component) {
        let unless = |marker: &Marker, file: &str| {
            fixture(file)
                || !component_kind(marker)
                || marker.unless.as_ref().is_some_and(|other| {
                    marked
                        .get(glob::parent(file))
                        .is_some_and(|component| component.kinds.contains(other.written()))
                })
        };
        for dir in marked_unless(kind, tree, &unless, &mut findings) {
            components
                .entry(dir)
                .or_default()
                .kinds
                .insert(name.clone());
        }
    }
    for (apply, _) in &model.applies {
        for (name, _) in catalog.kinds.iter().filter(|(_, kind)| {
            kind.role == Role::Component && kind.profile.as_deref() == Some(apply.profile.as_str())
        }) {
            for at in &apply.at {
                components
                    .entry(at.as_str().to_owned())
                    .or_default()
                    .kinds
                    .insert(name.clone());
            }
        }
    }
    // A declared component kind replaces whatever the markers inferred
    // at its path: the map's word is the last one.
    for (path, (unit, _)) in &model.units {
        if let Some(component) = unit.component.as_ref().filter(|_| tree.holds(path)) {
            components.entry(path.clone()).or_default().kinds =
                BTreeSet::from([component.kind.written().to_owned()]);
        }
    }
    // An input that names a marker file for consumers elsewhere unmakes
    // the unit it marks, as fixture data does; outside fixture areas and
    // test classes that is seldom meant, so it is said.
    for (input, site) in model.input_sites() {
        for path in &input.paths {
            let file = path.as_str();
            if tree.fixture(file)
                || classes
                    .of(file, &mut Vec::new())
                    .is_some_and(|class| catalog.tests(&class))
            {
                continue;
            }
            let kinds: Vec<&str> = enabled()
                .filter(|(_, kind)| {
                    kind.markers.iter().any(|marker| {
                        marker.unless.is_none()
                            && marks(marker, file.rsplit('/').next().unwrap_or(file))
                    })
                })
                .map(|(name, _)| name.as_str())
                .collect();
            let dir = glob::parent(file);
            let own = input
                .consumers
                .iter()
                .any(|consumer| glob::at_or_below(consumer, dir));
            if own || kinds.is_empty() || !tree.markers().any(|marker| marker == file) {
                continue;
            }
            findings.push(Finding::new(
                &diagnostics::INPUT_COVERS_MARKER,
                format!(
                    "input {} names {file}, a marker file of {} at {dir}, and none of its consumers lies there, so it marks no unit; name what the input reads beside it instead",
                    input.name.as_str(),
                    kinds.join(", "),
                ),
                site.clone(),
            ));
        }
    }
    // A path the map names as a component is one only where the tree
    // holds it; a name that matches nothing is a link error, never an
    // empty component.
    for path in model.components.iter().filter(|path| tree.holds(path)) {
        components.entry(path.clone()).or_default();
    }
    for (path, component) in &mut components {
        component.at_workspace = workspaces.contains_key(path);
    }
    let placer = Placer {
        model,
        catalog,
        classes: &classes,
        profiles: &profiles,
        components: &components,
        workspaces: &workspaces,
    };
    let mut files = BTreeMap::new();
    let mut homes = BTreeMap::new();
    let mut parts: BTreeMap<String, BTreeSet<String>> = model.parts.clone();
    for path in tree.files() {
        let (placed, home) = placer.place(path, &mut findings);
        if let (Some(part), Some(home)) = (&placed.part, home) {
            homes.insert(part.clone(), home);
        }
        if let Some(part) = &placed.part {
            parts
                .entry(part.clone())
                .or_default()
                .extend(placed.components.iter().cloned());
        }
        // Fixture data is data: a file of it needs no class.
        if placed.class.is_none() && !tree.fixture(path) {
            unknown(model.unknown_unit, path, &mut findings);
        }
        files.insert(path.to_owned(), placed);
    }
    let selections = select(model, &components, &mut findings);
    findings.sort();
    findings.dedup();
    Classification {
        profiles,
        components,
        parts,
        homes,
        files,
        workspaces,
        selections,
        findings,
    }
}

/// Each library profile with why it is in effect. The base profile
/// always is; the map turns one on by importing or applying it; any
/// other is on when a file of the tree matches one of its kinds'
/// markers.
fn enable(
    model: &Model,
    catalog: &Catalog,
    tree: &Tree,
    findings: &mut Vec<Finding>,
) -> BTreeMap<String, Vec<String>> {
    let mut profiles = BTreeMap::new();
    for profile in &catalog.profiles {
        let mut why = Vec::new();
        if profile == BASE_PROFILE {
            why.push("base".to_owned());
        }
        if model.imported.contains(profile) {
            why.push("import".to_owned());
        }
        if model
            .applies
            .iter()
            .any(|(apply, _)| apply.profile.as_str() == profile)
        {
            why.push("apply".to_owned());
        }
        let first = catalog
            .kinds
            .values()
            .filter(|kind| kind.profile.as_ref() == Some(profile))
            .flat_map(|kind| {
                let mut silent = Vec::new();
                marker_files(kind, tree, &mut silent)
            })
            .min();
        if let Some(file) = first {
            why.push(format!("marker {file}"));
        }
        profiles.insert(profile.clone(), why);
    }
    for (apply, site) in &model.applies {
        if !catalog.profiles.contains(apply.profile.as_str()) {
            findings.push(Finding::new(
                &diagnostics::UNKNOWN_PROFILE,
                format!(
                    "apply names profile {}, which the profile library does not hold",
                    apply.profile
                ),
                site.clone(),
            ));
        }
    }
    profiles
}

/// The directory of every file matching one of `kind`'s markers,
/// without the files `skip` turns a marker away from.
fn marked_unless(
    kind: &KindDecl,
    tree: &Tree,
    skip: &dyn Fn(&Marker, &str) -> bool,
    findings: &mut Vec<Finding>,
) -> BTreeSet<String> {
    marker_matches(kind, tree, findings)
        .into_iter()
        .filter(|(marker, file)| !skip(marker, file))
        .map(|(_, file)| glob::parent(&file).to_owned())
        .collect()
}

/// Every file of the tree matching one of `kind`'s markers: named as
/// the marker names it, and holding its key when it names one.
fn marker_files(kind: &KindDecl, tree: &Tree, findings: &mut Vec<Finding>) -> Vec<String> {
    marker_matches(kind, tree, findings)
        .into_iter()
        .map(|(_, file)| file)
        .collect()
}

/// Each file matching one of `kind`'s markers, with the marker.
fn marker_matches<'k>(
    kind: &'k KindDecl,
    tree: &Tree,
    findings: &mut Vec<Finding>,
) -> Vec<(&'k Marker, String)> {
    let mut found = Vec::new();
    for marker in &kind.markers {
        for path in tree.markers() {
            let name = path.rsplit('/').next().unwrap_or(path);
            if marks(marker, name) && holds_key(marker, tree, path, findings) {
                found.push((marker, path.to_owned()));
            }
        }
    }
    found
}

/// Whether a file named `name` is one `marker` names: by its name, or,
/// for a marker written with `*`, by a name the pattern matches
/// (`*.tf`).
pub(crate) fn marks(marker: &Marker, name: &str) -> bool {
    if marker.file.contains('*') {
        glob::matches(&marker.file, name)
    } else {
        name == marker.file
    }
}

/// Whether the marker file at `path` holds the key its marker names; a
/// marker naming none holds by the file's presence.
fn holds_key(marker: &Marker, tree: &Tree, path: &str, findings: &mut Vec<Finding>) -> bool {
    if marker.toml.is_none() && marker.json.is_none() {
        return true;
    }
    let unreadable = |findings: &mut Vec<Finding>, why: String| {
        findings.push(Finding::new(
            &diagnostics::UNREADABLE_MARKER,
            format!("marker {path} cannot be read for its key: {why}"),
            Site::new(path.to_owned(), None),
        ));
        false
    };
    let text = match tree.text(path) {
        Ok(text) => text,
        Err(error) => return unreadable(findings, error.to_string()),
    };
    if let Some(key) = &marker.toml {
        return match text.parse::<toml::Table>() {
            Ok(table) => toml_has(&table, key),
            Err(error) => unreadable(findings, error.message().to_owned()),
        };
    }
    if let Some(pointer) = &marker.json {
        return match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) => value.pointer(pointer).is_some(),
            Err(error) => unreadable(findings, error.to_string()),
        };
    }
    true
}

/// Whether the workspace marked by the YAML file at `path` counts its
/// root as a member: the list at `pointer` is absent or empty, or names
/// the root itself.
fn counts_root(tree: &Tree, path: &str, pointer: &str, findings: &mut Vec<Finding>) -> bool {
    let read = tree
        .text(path)
        .map_err(|error| error.to_string())
        .and_then(|text| document(ExtractMethod::Yaml, &text));
    match read {
        Ok(value) => match value.pointer(pointer) {
            // The reader gives a scalar as its text: an empty `packages:`
            // or `packages: ~` is no list either.
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(none)) if matches!(none.as_str(), "" | "~" | "null") => {
                true
            }
            Some(serde_json::Value::Array(members)) => {
                members.is_empty()
                    || members
                        .iter()
                        .any(|member| matches!(member.as_str(), Some("." | "./")))
            }
            Some(_) => false,
        },
        Err(why) => {
            // The file still marks its workspace; only the root stays
            // outside, as where the list names others. A warning: pnpm
            // reads YAML this reader refuses (anchors, say).
            findings.push(
                Finding::new(
                    &diagnostics::UNREADABLE_MARKER,
                    format!("marker {path} cannot be read for its members: {why}"),
                    Site::new(path.to_owned(), None),
                )
                .with_level(Level::Warning),
            );
            false
        }
    }
}

/// Whether a dotted key path names a value of `table`.
fn toml_has(table: &toml::Table, key: &str) -> bool {
    let mut segments = key.split('.');
    let Some(first) = segments.next() else {
        return false;
    };
    let mut value = table.get(first);
    for segment in segments {
        value = value
            .and_then(|value| value.as_table())
            .and_then(|t| t.get(segment));
    }
    value.is_some()
}

fn unknown(severity: Severity, path: &str, findings: &mut Vec<Finding>) {
    let level = match severity {
        Severity::Error => Level::Error,
        Severity::Warn => Level::Warning,
        _ => return,
    };
    findings.push(
        Finding::new(
            &diagnostics::UNCLASSIFIED_PATH,
            format!("{path} is matched by no class; declare one, or exclude the path"),
            Site::new(path.to_owned(), None),
        )
        .with_level(level),
    );
}

/// Expand each distinct selector over the components; one that picks
/// none is reported at every place it is written.
fn select(
    model: &Model,
    components: &BTreeMap<String, Component>,
    findings: &mut Vec<Finding>,
) -> Vec<Selection> {
    let mut selections: BTreeMap<(Form, &str), Selection> = BTreeMap::new();
    for used in &model.selectors {
        let selection = selections
            .entry((used.form, used.pattern.as_str()))
            .or_insert_with(|| Selection {
                form: used.form,
                pattern: used.pattern.clone(),
                components: components
                    .keys()
                    .filter(|path| match used.form {
                        Form::Glob => glob::unit(&used.pattern, path),
                        Form::Under => {
                            path.as_str() != "." && glob::at_or_below(path, &used.pattern)
                        }
                    })
                    .cloned()
                    .collect(),
            });
        if selection.components.is_empty() {
            findings.push(Finding::new(
                &diagnostics::EMPTY_SELECTOR,
                format!(
                    "selector {} \"{}\" matches no component",
                    selection.form(),
                    used.pattern
                ),
                used.site.clone(),
            ));
        }
    }
    selections.into_values().collect()
}

/// Whether one of a class's globs selects the file at `path`. A
/// repository's class reads `in-dir` from the root; a profile cannot
/// know where its kinds sit, so its `in-dir` names a directory at any
/// depth.
fn globbed(path: &str, class: &ClassDecl) -> bool {
    class.globs.iter().any(|(patterns, in_dir)| {
        let from = |anchor: &str| {
            patterns
                .iter()
                .any(|pattern| glob::file(pattern, anchor, path))
        };
        match in_dir.as_deref() {
            None => from("."),
            Some(in_dir) if class.tier == Tier::Repository => from(in_dir),
            Some(in_dir) => {
                std::iter::successors(Some(glob::parent(path)), |dir| Some(glob::parent(dir)))
                    .take_while(|dir| *dir != ".")
                    .any(|dir| {
                        dir.strip_suffix(in_dir)
                            .is_some_and(|above| above.is_empty() || above.ends_with('/'))
                            && from(dir)
                    })
            }
        }
    })
}

impl Catalog {
    /// The library profiles other than the base one with a test class
    /// whose globs alone would claim the file at `path`: what an
    /// unclassified file would be, were those profiles in effect.
    pub fn dormant_test_profiles(&self, path: &str) -> BTreeSet<&str> {
        self.classes
            .iter()
            .filter(|(name, class)| class.content.is_none() && self.tests(name))
            .filter(|(_, class)| globbed(path, class))
            .filter_map(|(_, class)| class.profile.as_deref())
            .filter(|profile| *profile != BASE_PROFILE)
            .collect()
    }
}

/// Places single files once the tree's components and workspaces are
/// known.
struct Placer<'a> {
    model: &'a Model,
    catalog: &'a Catalog,
    classes: &'a Classes<'a>,
    profiles: &'a BTreeMap<String, Vec<String>>,
    components: &'a BTreeMap<String, Component>,
    workspaces: &'a BTreeMap<String, BTreeSet<String>>,
}

impl Placer<'_> {
    fn place(&self, path: &str, findings: &mut Vec<Finding>) -> (Placement, Option<Home>) {
        let class = self.class(path, findings);
        let mut placed = Placement {
            inputs: self.inputs(path),
            ..Placement::default()
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        for (dir, kinds) in self.workspaces {
            if glob::parent(path) != dir.as_str() {
                continue;
            }
            for kind in kinds {
                if self.catalog.kinds.get(kind).is_some_and(|decl| {
                    decl.markers.iter().any(|marker| marks(marker, name))
                        || class
                            .as_ref()
                            .is_some_and(|class| self.names(&decl.manifests, class))
                }) {
                    placed.workspaces.insert((dir.clone(), kind.clone()));
                }
            }
        }
        let mut home = None;
        if let Some(class) = &class
            && let Some((part, within, at)) = self.part(path, class)
        {
            placed.part = Some(part);
            placed.components = within;
            home = Some(at);
        }
        if placed.part.is_none()
            && let Some(component) = self.claimer(path, class.as_deref())
        {
            placed.components.insert(component);
        }
        placed.class = class;
        (placed, home)
    }

    /// Whether `named` names a file of `class`: the class or one it
    /// inherits.
    fn names(&self, named: &BTreeSet<String>, class: &str) -> bool {
        self.catalog
            .class_lineage(class)
            .iter()
            .any(|class| named.contains(*class))
    }

    /// The class a file takes, as [`Classes::of`] places it.
    fn class(&self, path: &str, findings: &mut Vec<Finding>) -> Option<String> {
        self.classes.of(path, findings)
    }

    /// The part a file of `class` belongs to, its kind, and the
    /// components containing it: the nearest of the kind it sits within,
    /// any at its path whose kind holds the class, and every one that
    /// includes it. The first of them is its home.
    fn part(&self, path: &str, class: &str) -> Option<(String, BTreeSet<String>, Home)> {
        let (name, kind, home) = self
            .catalog
            .kinds
            .iter()
            .filter(|(_, kind)| kind.role == Role::Part && self.names(&kind.contains, class))
            .filter(|(_, kind)| self.on(kind))
            .find_map(|(name, kind)| {
                let within = kind.within.as_deref()?;
                let home = self.nearest(path, |component| component.kinds.contains(within))?;
                Some((name, kind, home))
            })?;
        let part = if kind.per_file {
            path.to_owned()
        } else {
            glob::parent(path).to_owned()
        };
        let mut components = BTreeSet::from([home.clone()]);
        if let Some(own) = self.components.get(&part)
            && own.kinds.iter().any(|name| {
                self.catalog
                    .kinds
                    .get(name)
                    .is_some_and(|decl| self.names(&decl.contains, class))
            })
        {
            components.insert(part.clone());
        }
        if let Some(including) = self.model.parts.get(&part) {
            components.extend(including.iter().cloned());
        }
        let home = Home {
            kind: name.clone(),
            component: home,
        };
        Some((part, components, home))
    }

    /// The component a file outside every part belongs to: the nearest
    /// whose kinds name its class or its marker; else the nearest that
    /// is not also a workspace root, which claims every file below it.
    fn claimer(&self, path: &str, class: Option<&str>) -> Option<String> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let dir = glob::parent(path);
        self.nearest(path, |component| {
            component.kinds.iter().any(|kind| {
                self.catalog.kinds.get(kind).is_some_and(|decl| {
                    class.is_some_and(|class| {
                        self.names(&decl.contains, class) || self.names(&decl.manifests, class)
                    })
                })
            })
        })
        .or_else(|| {
            self.components
                .iter()
                .filter(|(at, component)| {
                    *at == dir
                        && component.kinds.iter().any(|kind| {
                            self.catalog.kinds.get(kind).is_some_and(|decl| {
                                decl.markers.iter().any(|marker| marks(marker, name))
                            })
                        })
                })
                .map(|(at, _)| at.clone())
                .next()
        })
        .or_else(|| self.nearest(path, |component| !component.at_workspace))
    }

    /// The deepest component at or above the directory of `path` that
    /// `accept` admits.
    fn nearest(&self, path: &str, accept: impl Fn(&Component) -> bool) -> Option<String> {
        let dir = glob::parent(path);
        self.components
            .iter()
            .filter(|(at, component)| glob::at_or_below(dir, at) && accept(component))
            .max_by_key(|(at, _)| glob::depth(at))
            .map(|(at, _)| at.clone())
    }

    fn on(&self, kind: &KindDecl) -> bool {
        kind.profile.as_ref().is_none_or(|profile| {
            self.profiles
                .get(profile)
                .is_some_and(|why| !why.is_empty())
        })
    }

    /// Every input whose globs or paths name the file.
    fn inputs(&self, path: &str) -> BTreeSet<String> {
        inputs_of(self.model, path)
    }
}

/// Every input whose globs or paths name the file.
fn inputs_of(model: &Model, path: &str) -> BTreeSet<String> {
    model
        .inputs()
        .filter(|input| covers(input, path))
        .map(|input| input.name.as_str().to_owned())
        .collect()
}

/// Whether the globs or paths of `input` name the file.
fn covers(input: &Input, path: &str) -> bool {
    input
        .paths
        .iter()
        .any(|root| glob::at_or_below(path, root.as_str()))
        || input.globs.iter().any(|glob| {
            let anchor = glob.in_dir.as_ref().map_or(".", |dir| dir.as_str());
            glob.patterns
                .iter()
                .any(|pattern| glob::file(pattern, anchor, path))
        })
}

/// Whether an input covers the marker file `file` as other units' data:
/// none of its consumers lies at or below the directory the file would
/// mark. One consumed there names that unit's own files.
fn foreign_input(model: &Model, file: &str) -> bool {
    let dir = glob::parent(file);
    model.inputs().any(|input| {
        covers(input, file)
            && !input
                .consumers
                .iter()
                .any(|consumer| glob::at_or_below(consumer, dir))
    })
}

/// Each class's content expression, compiled; one that does not
/// compile is reported and claims nothing.
fn contents(catalog: &Catalog, findings: &mut Vec<Finding>) -> BTreeMap<String, Option<Regex>> {
    let mut compiled = BTreeMap::new();
    for (name, class) in &catalog.classes {
        let Some(content) = &class.content else {
            continue;
        };
        let regex = Regex::new(content)
            .map_err(|error| {
                findings.push(Finding::new(
                    &diagnostics::INVALID_REGEX,
                    format!(
                        "content of class {name} is no regular expression: {}",
                        brief(&error)
                    ),
                    class.site.clone(),
                ));
            })
            .ok();
        compiled.insert(name.clone(), regex);
    }
    compiled
}

/// The last line of a regex error, which says what is wrong.
pub(crate) fn brief(error: &regex::Error) -> String {
    let text = error.to_string();
    text.lines()
        .last()
        .unwrap_or_default()
        .trim_start_matches("error: ")
        .to_owned()
}

/// What decides a file's class: the catalog's classes of the profiles
/// in effect, and the head of the file where a class asks for it.
struct Classes<'a> {
    catalog: &'a Catalog,
    /// The classes of the map and of the profiles in effect.
    on: Vec<(&'a str, &'a ClassDecl)>,
    contents: &'a BTreeMap<String, Option<Regex>>,
    tree: &'a Tree,
}

impl Classes<'_> {
    /// The class a file takes: of every class whose globs and content
    /// expression match it, those no other match overrides, then the
    /// heaviest; several left is ambiguous.
    fn of(&self, path: &str, findings: &mut Vec<Finding>) -> Option<String> {
        let catalog = self.catalog;
        let mut head: Option<String> = None;
        let matching: BTreeSet<&str> = self
            .on
            .iter()
            .filter(|(_, class)| {
                // A class of content alone reads every file's head.
                (class.globs.is_empty() && class.content.is_some()) || globbed(path, class)
            })
            .filter(|(name, _)| match self.contents.get(*name) {
                None => true,
                Some(None) => false,
                Some(Some(regex)) => {
                    // A file that cannot be read matches no content.
                    let head = head.get_or_insert_with(|| self.tree.head(path).unwrap_or_default());
                    regex.is_match(head)
                }
            })
            .map(|(name, _)| *name)
            .collect();
        let overridden: BTreeSet<&str> = matching
            .iter()
            .flat_map(|name| overrides_of(catalog, name))
            .collect();
        let standing: Vec<&str> = matching
            .iter()
            .copied()
            .filter(|name| !overridden.contains(name))
            .collect();
        let heaviest = standing
            .iter()
            .filter_map(|name| catalog.classes.get(*name).map(|class| class.tier))
            .max()?;
        let top: Vec<&str> = standing
            .into_iter()
            .filter(|name| {
                catalog
                    .classes
                    .get(*name)
                    .is_some_and(|class| class.tier == heaviest)
            })
            .collect();
        if let [only] = top.as_slice() {
            return Some((*only).to_owned());
        }
        findings.push(Finding::new(
            &diagnostics::AMBIGUOUS_CLASS,
            format!(
                "{path} matches classes {} equally; declare which overrides the other",
                top.join(" and ")
            ),
            Site::new(path.to_owned(), None),
        ));
        None
    }
}

/// Every class `name` overrides, directly or through the classes it
/// overrides.
fn overrides_of<'c>(catalog: &'c Catalog, name: &str) -> Vec<&'c str> {
    let mut found = Vec::new();
    let mut next = catalog
        .classes
        .get(name)
        .and_then(|class| class.overrides.as_deref());
    while let Some(overridden) = next {
        if found.contains(&overridden) {
            break;
        }
        found.push(overridden);
        next = catalog
            .classes
            .get(overridden)
            .and_then(|class| class.overrides.as_deref());
    }
    found
}
