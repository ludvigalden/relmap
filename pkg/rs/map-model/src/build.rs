//! Building the model from a linked reading of `map/`. Components are
//! the paths the map names as components; selectors such as `pkg/rs/*`
//! stay as written here and expand when the model meets the file tree.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{Kind, Selector, Severity, Unit};
use map_kdl::{Item, Location, Origin, Reading, TypedItem};

use crate::catalog::library_profile;
use crate::{Declared, Finding, Form, Model, SelectorUse, Site};

/// Build the model of a linked reading, or every rejection it holds,
/// ordered by site.
pub fn build(reading: &Reading<Item>) -> Result<Model, Vec<Finding>> {
    let mut model = Model {
        workspaces: BTreeMap::new(),
        units: BTreeMap::new(),
        components: BTreeSet::new(),
        parts: BTreeMap::new(),
        lines: BTreeMap::new(),
        inputs: BTreeMap::new(),
        edges: Vec::new(),
        suppressions: Vec::new(),
        artifacts: Vec::new(),
        targets: BTreeMap::new(),
        vias: Vec::new(),
        rules: Vec::new(),
        checks: Vec::new(),
        imported: BTreeSet::new(),
        applies: Vec::new(),
        excludes: Vec::new(),
        untracked: Vec::new(),
        repositories: BTreeMap::new(),
        areas: Vec::new(),
        includes: Vec::new(),
        prune: BTreeSet::new(),
        selectors: Vec::new(),
        unknown_unit: Severity::Warn,
    };
    let mut workspace_sites: BTreeMap<(String, String), Site> = BTreeMap::new();
    let mut unit_sites: BTreeMap<String, Site> = BTreeMap::new();
    let mut findings = Vec::new();
    for item in reading.items() {
        if let TypedItem::Import(request) = item {
            model.imported.extend(
                request
                    .targets
                    .iter()
                    .filter_map(|target| library_profile(target))
                    .map(str::to_owned),
            );
            continue;
        }
        let (value, site) = match item {
            TypedItem::Record {
                value,
                site,
                origin,
                ..
            }
            | TypedItem::Declaration {
                value,
                site,
                origin,
                ..
            } => (value, site_of(origin, *site)),
            _ => continue,
        };
        match value {
            Item::WorkspaceRecord(workspace) => {
                let key = (
                    workspace.path.as_str().to_owned(),
                    workspace.kind.written().to_owned(),
                );
                match workspace_sites.entry(key) {
                    Entry::Occupied(earlier) => findings.push(
                        Finding::new(
                            &diagnostics::REPEATED_WORKSPACE,
                            format!(
                                "workspace \"{}\" kind={} is overridden more than once; merge the overrides into one node",
                                earlier.key().0,
                                earlier.key().1
                            ),
                            site,
                        )
                        .with_earlier(earlier.get().clone()),
                    ),
                    Entry::Vacant(slot) => {
                        model
                            .workspaces
                            .insert(slot.key().clone(), (workspace.clone(), site.clone()));
                        slot.insert(site.clone());
                    }
                }
            }
            Item::Unit(unit) => {
                if is_selector(&unit.path) {
                    model.selectors.push(SelectorUse {
                        form: Form::Glob,
                        pattern: unit.path.clone(),
                        site: site.clone(),
                    });
                }
                if is_selector(&unit.path) && !unit.includes.is_empty() {
                    findings.push(Finding::new(
                        &diagnostics::SELECTOR_INCLUDES,
                        format!(
                            "unit \"{}\" is a selector and cannot include parts; declare includes on one component path",
                            unit.path
                        ),
                        site.clone(),
                    ));
                }
                match unit_sites.entry(unit.path.clone()) {
                    Entry::Occupied(earlier) => findings.push(
                        Finding::new(
                            &diagnostics::REPEATED_UNIT,
                            format!(
                                "unit \"{}\" is overridden more than once; merge the overrides into one node",
                                unit.path
                            ),
                            site,
                        )
                        .with_earlier(earlier.get().clone()),
                    ),
                    Entry::Vacant(slot) => {
                        slot.insert(site.clone());
                        model
                            .units
                            .insert(unit.path.clone(), (unit.clone(), site));
                    }
                }
            }
            Item::Artifact(artifact) => {
                model.components.extend(artifact.component.iter().cloned());
                model.artifacts.push(Declared::new(artifact.clone(), site));
            }
            Item::Target(target) => {
                crate::target::check(target, &site, &mut findings);
                model.targets.insert(
                    target.name.as_str().to_owned(),
                    Declared::new(target.clone(), site),
                );
            }
            Item::Edge(edge) => model.edges.push(Declared::new(edge.clone(), site)),
            Item::Suppress(suppress) => {
                model
                    .suppressions
                    .push(Declared::new(suppress.clone(), site));
            }
            Item::Line(line) => {
                model.selectors.extend(
                    line.components
                        .iter()
                        .filter(|path| is_selector(path))
                        .map(|path| SelectorUse {
                            form: Form::Glob,
                            pattern: path.clone(),
                            site: site.clone(),
                        }),
                );
                model.components.extend(
                    line.components
                        .iter()
                        .filter(|path| !is_selector(path))
                        .cloned(),
                );
                model.lines.insert(
                    line.name.as_str().to_owned(),
                    Declared::new(line.clone(), site),
                );
            }
            Item::Input(input) => {
                model.inputs.insert(
                    input.name.as_str().to_owned(),
                    Declared::new(input.clone(), site),
                );
            }
            Item::Rule(rule) => {
                let mut under = Vec::new();
                for selector in [Some(&rule.from), rule.forbid.as_ref(), rule.allow.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    unders(selector, &mut under);
                }
                model.vias.extend(
                    rule.via
                        .iter()
                        .map(|via| Declared::new(via.clone(), site.clone())),
                );
                model
                    .selectors
                    .extend(under.into_iter().map(|pattern| SelectorUse {
                        form: Form::Under,
                        pattern,
                        site: site.clone(),
                    }));
                model.rules.push(Declared::new(rule.clone(), site));
            }
            Item::Check(check) => model.checks.push(Declared::new(check.clone(), site)),
            Item::Apply(apply) => model.applies.push((apply.clone(), site)),
            Item::Exclude(exclude) => {
                for value in exclude.dirs.iter().filter(|value| !is_dir_name(value)) {
                    findings.push(Finding::new(
                        &diagnostics::EXCLUDE_DIR_NOT_A_NAME,
                        format!(
                            "exclude dir \"{value}\" is no directory name; dir matches one name at any depth, so name one directory, or write path \"{value}\" for a path from the root"
                        ),
                        site.clone(),
                    ));
                }
                model.excludes.push(exclude.clone());
            }
            Item::Untracked(untracked) => model.untracked.push(untracked.clone()),
            Item::Repository(repository) => {
                if let Some(declared) = crate::repository::declare(repository, &site, &mut findings)
                {
                    model.repositories.insert(declared.name.clone(), declared);
                }
            }
            Item::Area(area) => {
                for pattern in area.paths.iter().filter(|pattern| !is_area(pattern)) {
                    findings.push(Finding::new(
                        &diagnostics::INVALID_AREA,
                        format!(
                            "area \"{pattern}\" is no area pattern; write a path from the root, where * matches within one segment"
                        ),
                        site.clone(),
                    ));
                }
                model.areas.push(Declared::new(area.clone(), site));
            }
            Item::Include(include) => {
                if !is_local(site.path()) {
                    findings.push(Finding::new(
                        &diagnostics::INCLUDE_OUTSIDE_LOCAL,
                        "include is read only from a document under map.local/; a committed map cannot include an ignored path".to_owned(),
                        site.clone(),
                    ));
                }
                for path in include.paths.iter().filter(|path| !is_area(path)) {
                    findings.push(Finding::new(
                        &diagnostics::INVALID_AREA,
                        format!(
                            "include \"{path}\" is no path pattern; write a path from the root, where * matches within one segment"
                        ),
                        site.clone(),
                    ));
                }
                model.includes.extend(include.paths.iter().cloned());
            }
            Item::Tool(tool) => prune(&tool.prune, &site, &mut model, &mut findings),
            Item::Configure(configure) => {
                if let Some(names) = &configure.prune {
                    prune(names, &site, &mut model, &mut findings);
                }
            }
            Item::Policy(policy) => {
                if let Some(severity) = policy.unknown_unit {
                    model.unknown_unit = severity;
                }
            }
            _ => {}
        }
    }
    if !findings.is_empty() {
        findings.sort();
        return Err(findings);
    }
    for (workspace, site) in model.workspaces.values() {
        if let Some(scope) = &workspace.default_scope {
            model
                .selectors
                .extend(scope.members.iter().map(|pattern| SelectorUse {
                    form: Form::Glob,
                    pattern: pattern.clone(),
                    site: site.clone(),
                }));
        }
    }
    model.selectors.sort();
    model.components.extend(
        model
            .units
            .values()
            .map(|(unit, _)| unit)
            .filter(|unit| {
                !is_selector(&unit.path) && (unit.component.is_some() || !unit.includes.is_empty())
            })
            .map(|unit| unit.path.clone()),
    );
    for (unit, _) in model.units.values() {
        let nested = nested(reading, unit);
        for part in &unit.includes {
            let within = model.parts.entry(part.as_str().to_owned()).or_default();
            within.insert(unit.path.clone());
            if nested && let Some(module) = enclosing(&model.components, part.as_str(), &unit.path)
            {
                within.insert(module.to_owned());
            }
        }
    }
    Ok(model)
}

/// The directory the uncommitted local map documents live under, as a
/// reading shows their paths.
pub(crate) const LOCAL_DIR: &str = "map.local/";

/// Whether a document path, as a reading shows it, lies under the
/// local map directory.
pub fn is_local(path: &str) -> bool {
    path.starts_with(LOCAL_DIR) || path.contains(&format!("/{LOCAL_DIR}"))
}

/// Add the directory names a tool creates to the model; a value that
/// is no directory name is reported.
fn prune(names: &[String], site: &Site, model: &mut Model, findings: &mut Vec<Finding>) {
    for name in names {
        if is_dir_name(name) {
            model.prune.insert(name.clone());
        } else {
            findings.push(Finding::new(
                &diagnostics::PRUNE_NOT_A_NAME,
                format!(
                    "prune \"{name}\" is no directory name; prune matches one name at any depth"
                ),
                site.clone(),
            ));
        }
    }
}

/// Whether an area or include value is a path from the root whose
/// segments may hold `*`: no empty, `.`, `..` or `**` segment, and the
/// root itself only as `.`.
fn is_area(pattern: &str) -> bool {
    pattern == "."
        || (!pattern.is_empty()
            && pattern.split('/').all(|segment| {
                !segment.is_empty() && segment != "." && segment != ".." && !segment.contains("**")
            }))
}

/// Whether an exclude's `dir` value is one path segment that a
/// directory can be named: a value holding `/`, or `.` and `..`, would
/// match no directory at all.
fn is_dir_name(value: &str) -> bool {
    !value.is_empty() && !value.contains('/') && value != "." && value != ".."
}

/// Every `under` path a selector names, its `any` branches included.
fn unders(selector: &Selector, found: &mut Vec<String>) {
    found.extend(selector.under.iter().cloned());
    for branch in &selector.any {
        unders(branch, found);
    }
}

/// Whether `unit` declares a component kind that sits within another
/// kind, such as a Go main package within its module. The parts such a
/// component includes stay parts of the component enclosing them.
fn nested(reading: &Reading<Item>, unit: &Unit) -> bool {
    unit.component.as_ref().is_some_and(|component| {
        reading
            .resolve::<Kind>(&component.kind)
            .is_ok_and(|resolved| {
                resolved
                    .declaration()
                    .is_some_and(|kind| kind.within.is_some())
            })
    })
}

/// The deepest component other than `except` whose path encloses `path`;
/// `.` is the repository root and encloses every path.
fn enclosing<'a>(components: &'a BTreeSet<String>, path: &str, except: &str) -> Option<&'a str> {
    components
        .iter()
        .map(String::as_str)
        .filter(|candidate| *candidate != except && encloses(candidate, path))
        .max_by_key(|candidate| depth(candidate))
}

fn encloses(ancestor: &str, path: &str) -> bool {
    ancestor == "."
        || path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The number of path segments; the root `.` has none.
fn depth(path: &str) -> usize {
    if path == "." {
        0
    } else {
        path.split('/').count()
    }
}

/// Whether a unit key is a selector over paths rather than one path.
fn is_selector(path: &str) -> bool {
    path.contains('*')
}

fn site_of(origin: &Origin, site: Option<Location>) -> Site {
    Site::new(
        origin.path.clone(),
        site.map(|at| (at.span.start.line, at.span.start.column)),
    )
}
