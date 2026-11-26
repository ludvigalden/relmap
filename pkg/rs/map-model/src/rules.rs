//! Dependency rules and the built-in checks. A rule is broken by a
//! path from a `from` unit to a forbidden one, over its edge kinds,
//! avoiding every `via` unit, or by an import of an allowed unit past
//! its `subpath` or `names`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use map_kdl::types::{CheckName, EdgeKind, Names, Rule, Selector, Subpath};

use crate::graph::INPUT_PREFIX;
use crate::imports::{Take, Taken};
use crate::{Finding, Graph, Model, Site, glob};

/// Every finding of the map's rules and checks, ordered by site.
pub fn rules(model: &Model, graph: &Graph) -> Vec<Finding> {
    let mut findings = Vec::new();
    for declared in &model.rules {
        let allow = declared.value.allow.as_ref();
        let name = declared.value.name.as_str();
        if allow
            .and_then(|allow| allow.names.as_ref())
            .is_some_and(|names| names.patterns.is_empty())
        {
            findings.push(Finding::new(
                &diagnostics::NAMES_EMPTY,
                format!(
                    "rule {name}: its allow lists names with no pattern, so it allows no import; list the names an import may take"
                ),
                declared.site.clone(),
            ));
        }
        if allow
            .and_then(|allow| allow.subpath.as_ref())
            .is_some_and(|subpath| subpath.patterns.is_empty())
        {
            findings.push(Finding::new(
                &diagnostics::SUBPATH_EMPTY,
                format!(
                    "rule {name}: its allow lists subpath with no pattern, so it allows no import; list the subpaths an import may name"
                ),
                declared.site.clone(),
            ));
        }
        violations(&declared.value, graph, &mut |message| {
            findings.push(Finding::new(
                &diagnostics::RULE_VIOLATION,
                message,
                declared.site.clone(),
            ));
        });
    }
    for declared in &model.checks {
        let check = &declared.value;
        match check.name {
            CheckName::Cycles => {
                let kinds = match &check.edges {
                    Some(list) => list.as_str().split(' ').map(str::to_owned).collect(),
                    None => all_kinds(),
                };
                for message in cycles(graph, &kinds) {
                    findings.push(Finding::new(
                        &diagnostics::DEPENDENCY_CYCLE,
                        message,
                        declared.site.clone(),
                    ));
                }
            }
            CheckName::UndeclaredImport => match &graph.imports {
                Some(imports) if imports.files > 0 => {
                    for found in &imports.undeclared {
                        findings.push(Finding::new(
                            &diagnostics::UNDECLARED_IMPORT,
                            format!(
                                "check undeclared-import: {} imports {} from {}, and no manifest of {} depends on it",
                                found.file,
                                found.name,
                                found.unit,
                                found.components.join(" or ")
                            ),
                            Site::new(found.file.clone(), Some(found.at)),
                        ));
                    }
                    for (path, why) in &imports.unread {
                        findings.push(Finding::new(
                            &diagnostics::CHECK_NOT_EVALUATED,
                            format!(
                                "check undeclared-import is not evaluated for {path}: it cannot be read: {why}"
                            ),
                            Site::new(path.clone(), None),
                        ));
                    }
                }
                _ => findings.push(Finding::new(
                    &diagnostics::CHECK_NOT_EVALUATED,
                    "check undeclared-import is not evaluated: no file of the map belongs to a kind that infers imports".to_owned(),
                    declared.site.clone(),
                )),
            },
        }
    }
    findings.sort();
    findings.dedup();
    findings
}

/// Every edge kind, by its spelling.
fn all_kinds() -> BTreeSet<String> {
    EdgeKind::MEMBERS
        .iter()
        .map(|(spelled, _)| (*spelled).to_owned())
        .collect()
}

/// The dependencies of each unit over edges of `kinds`, each with the
/// first kind, in edge order, that joins the two.
fn adjacency<'g>(
    graph: &'g Graph,
    kinds: &BTreeSet<String>,
) -> BTreeMap<&'g str, Vec<(&'g str, &'static str)>> {
    let mut next: BTreeMap<&str, Vec<(&str, &'static str)>> = BTreeMap::new();
    for edge in graph.edges() {
        let kind = edge.kind.member();
        if !kinds.contains(kind) {
            continue;
        }
        let out = next.entry(edge.consumer.as_str()).or_default();
        if !out.iter().any(|(to, _)| *to == edge.dependency) {
            out.push((edge.dependency.as_str(), kind));
        }
    }
    next
}

/// Report each pair one rule forbids, through `report`.
fn violations(rule: &Rule, graph: &Graph, report: &mut dyn FnMut(String)) {
    let kinds = if rule.edges.is_empty() {
        all_kinds()
    } else {
        rule.edges
            .iter()
            .map(|kind| kind.member().to_owned())
            .collect()
    };
    let next = adjacency(graph, &kinds);
    let via: BTreeSet<&str> = rule.via.iter().map(String::as_str).collect();
    // Only a rule whose `forbid` names `outside` judges the dependencies
    // outside the map; every other rule judges units alone, as before.
    let judges_outside = rule.forbid.as_ref().is_some_and(names_outside);
    let forbidden = |unit: &str| {
        selectable(unit)
            && !via.contains(unit)
            && rule
                .forbid
                .as_ref()
                .is_none_or(|forbid| selects(forbid, unit))
    };
    let allowed = |unit: &str| {
        rule.allow
            .as_ref()
            .is_some_and(|allow| selects(allow, unit))
    };
    let limits = rule.allow.as_ref().and_then(Limits::of);
    for from in graph
        .units()
        .filter(|unit| selectable(unit) && selects(&rule.from, unit))
    {
        // Breadth first, so the path kept to each unit is a shortest
        // one; a via unit is never entered, so no path kept passes it.
        let mut came: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
        let mut queue = VecDeque::from([from]);
        while let Some(at) = queue.pop_front() {
            for &(to, kind) in next.get(at).into_iter().flatten() {
                if to == from || via.contains(to) || came.contains_key(to) {
                    continue;
                }
                came.insert(to, (at, kind));
                queue.push_back(to);
            }
        }
        for (&to, _) in came.iter().filter(|(to, _)| forbidden(to)) {
            if !allowed(to) {
                report(format!(
                    "rule {}: {from} reaches {to} along {}, which the rule forbids ({})",
                    rule.name.as_str(),
                    path(&came, from, to),
                    rule.reason.as_str()
                ));
            } else if let Some(limits) = &limits {
                taken(rule, limits, graph, &next, from, &came, to, report);
            }
        }
        if judges_outside {
            unmapped(rule, graph, &kinds, from, &came, report);
        }
    }
}

/// Report each dependency outside the map the rule forbids that a
/// manifest of `from`, or of a unit it reaches, names over the rule's
/// edge kinds: once per name, at the nearest such unit.
fn unmapped(
    rule: &Rule,
    graph: &Graph,
    kinds: &BTreeSet<String>,
    from: &str,
    came: &BTreeMap<&str, (&str, &str)>,
    report: &mut dyn FnMut(String),
) {
    let steps = |unit: &str| {
        let mut count = 0;
        let mut at = unit;
        while at != from {
            at = came[at].0;
            count += 1;
        }
        count
    };
    let mut nearest: BTreeMap<&str, (usize, &str, &str)> = BTreeMap::new();
    for dependency in &graph.unmapped {
        let unit = dependency.unit.as_str();
        if !(unit == from || came.contains_key(unit)) || !kinds.contains(dependency.kind) {
            continue;
        }
        let name = dependency.name.as_str();
        let forbidden = rule
            .forbid
            .as_ref()
            .is_some_and(|forbid| selects_outside(forbid, name))
            && !rule
                .allow
                .as_ref()
                .is_some_and(|allow| selects_outside(allow, name));
        if !forbidden {
            continue;
        }
        let candidate = (steps(unit), unit, dependency.kind);
        nearest
            .entry(name)
            .and_modify(|kept| *kept = (*kept).min(candidate))
            .or_insert(candidate);
    }
    for (name, (_, unit, kind)) in nearest {
        let along = if unit == from {
            from.to_owned()
        } else {
            path(came, from, unit)
        };
        report(format!(
            "rule {}: {from} reaches {name}, which is outside the map, along {along} -{kind}-> {name}, which the rule forbids ({})",
            rule.name.as_str(),
            rule.reason.as_str()
        ));
    }
}

/// What an allow limits the imports of a unit it selects to: the
/// subpaths they name, the names they take, or both.
struct Limits<'a> {
    subpath: Option<&'a Subpath>,
    names: Option<&'a Names>,
    /// The limits as a reader is told them: `the subpaths events and
    /// the names Group*`.
    listed: String,
}

impl<'a> Limits<'a> {
    fn of(allow: &'a Selector) -> Option<Self> {
        let subpath = allow.subpath.as_ref();
        let names = allow.names.as_ref();
        let listed = [
            subpath.map(|subpath| match subpath.patterns.as_slice() {
                [] => "no subpath".to_owned(),
                patterns => format!("the subpaths {}", patterns.join(" ")),
            }),
            names.map(|names| {
                format!(
                    "the names {}{}",
                    names.patterns.join(" "),
                    if names.type_only == Some(true) {
                        ", as types"
                    } else {
                        ""
                    }
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" and ");
        (subpath.is_some() || names.is_some()).then_some(Self {
            subpath,
            names,
            listed,
        })
    }
}

/// Report each import of `to`, by `from` or a unit it reaches with an
/// edge into `to`, at a subpath or taking a name the allow's limits do
/// not list. A unit with no file whose imports are read cannot be
/// judged.
#[allow(clippy::too_many_arguments)]
fn taken(
    rule: &Rule,
    limits: &Limits,
    graph: &Graph,
    next: &BTreeMap<&str, Vec<(&str, &'static str)>>,
    from: &str,
    came: &BTreeMap<&str, (&str, &str)>,
    to: &str,
    report: &mut dyn FnMut(String),
) {
    let listed = &limits.listed;
    let imports = graph.imports.as_ref();
    let importers = std::iter::once(from).chain(came.keys().copied());
    for importer in importers.filter(|importer| *importer != to) {
        let Some(&(_, kind)) = next
            .get(importer)
            .and_then(|out| out.iter().find(|(dependency, _)| *dependency == to))
        else {
            continue;
        };
        let along = if importer == from {
            format!("{from} -{kind}-> {to}")
        } else {
            format!("{} -{kind}-> {to}", path(came, from, importer))
        };
        let prefix = format!(
            "rule {}: {from} reaches {to} along {along}",
            rule.name.as_str()
        );
        let suffix = format!(
            "which the rule allows only for {listed} ({})",
            rule.reason.as_str()
        );
        if !imports.is_some_and(|imports| imports.read.contains(importer)) {
            report(format!(
                "{prefix}, and no file of {importer} has its imports read, so what it imports from it cannot be judged; the rule allows it only for {listed} ({})",
                rule.reason.as_str()
            ));
            continue;
        }
        for take in imports.into_iter().flat_map(|imports| &imports.takes) {
            if !owned_by(take, importer) || !imports_unit(take, to) {
                continue;
            }
            let site = match take.at {
                Some((line, column)) => format!("{}:{line}:{column}", take.file),
                None => take.file.clone(),
            };
            if let Some(subpath) = limits.subpath {
                match &take.subpath {
                    None => report(format!(
                        "{prefix}, and {site} imports it without naming a subpath of it (a relative import, a Rust use and a file that cannot be read name none), {suffix}"
                    )),
                    Some(at) if !subpath.patterns.iter().any(|p| glob::matches(p, at)) => {
                        report(format!(
                            "{prefix}, and {site} imports it at subpath {at}, {suffix}"
                        ));
                    }
                    Some(_) => {}
                }
            }
            let Some(names) = limits.names else {
                continue;
            };
            let type_only = names.type_only == Some(true);
            match &take.taken {
                Taken::Every {
                    form,
                    type_only: typed,
                } => {
                    let every = names.patterns.iter().any(|p| p.bytes().all(|b| b == b'*'));
                    if !every || (type_only && !typed) {
                        report(format!(
                            "{prefix}, and {site} takes every name from it by {form}, {suffix}"
                        ));
                    }
                }
                Taken::Names(list) => {
                    for (name, typed) in list {
                        let matched = names.patterns.iter().any(|p| glob::matches(p, name));
                        if !matched {
                            report(format!(
                                "{prefix}, and {site} takes {name} from it, {suffix}"
                            ));
                        } else if type_only && !typed {
                            report(format!(
                                "{prefix}, and {site} takes {name} from it as a value, {suffix}"
                            ));
                        }
                    }
                }
            }
        }
    }
}

/// Whether the import is a file's of `unit`, a component or a part.
fn owned_by(take: &Take, unit: &str) -> bool {
    take.components.contains(unit) || take.part.as_deref() == Some(unit)
}

/// Whether the import names `unit`, or the component holding it; a
/// file that cannot be read names every unit.
fn imports_unit(take: &Take, unit: &str) -> bool {
    take.unit
        .as_deref()
        .is_none_or(|named| named == unit || (named != "." && glob::at_or_below(unit, named)))
}

/// The path a breadth-first walk from `from` kept to `to`, each edge
/// written with its kind; `to` may be `from` itself, closing a cycle.
fn path(came: &BTreeMap<&str, (&str, &str)>, from: &str, to: &str) -> String {
    let mut steps = Vec::new();
    let mut at = to;
    loop {
        let (before, kind) = came[at];
        steps.push(format!(" -{kind}-> {at}"));
        at = before;
        if at == from {
            break;
        }
    }
    steps.reverse();
    format!("{from}{}", steps.concat())
}

/// Whether a unit can be selected: inputs are walked through and never
/// selected, and the repository root is below no path.
fn selectable(unit: &str) -> bool {
    !unit.starts_with(INPUT_PREFIX) && unit != "."
}

/// Whether a selector selects `unit`: every `under` term holds, and
/// each `any` child holds one of its alternatives. An `outside` term
/// holds for no unit.
fn selects(selector: &Selector, unit: &str) -> bool {
    selector.outside.is_none()
        && selector
            .under
            .iter()
            .all(|root| glob::at_or_below(unit, root))
        && selector.any.iter().all(|branch| alternative(branch, unit))
}

/// Whether a selector, or any selector nested in it, has an `outside`
/// term.
fn names_outside(selector: &Selector) -> bool {
    selector.outside.is_some() || selector.any.iter().any(names_outside)
}

/// Whether a selector selects the dependency outside the map named
/// `name`: it names `outside` somewhere, every term holds (an `under`
/// term holds for no such dependency), and each `any` child holds one
/// of its alternatives.
fn selects_outside(selector: &Selector, name: &str) -> bool {
    names_outside(selector)
        && selector.under.is_empty()
        && selector
            .outside
            .as_ref()
            .is_none_or(|term| outside_matches(&term.patterns, name))
        && selector
            .any
            .iter()
            .all(|branch| outside_alternative(branch, name))
}

/// Whether one of an `any` node's terms selects the dependency outside
/// the map named `name`.
fn outside_alternative(branch: &Selector, name: &str) -> bool {
    branch
        .outside
        .as_ref()
        .is_some_and(|term| outside_matches(&term.patterns, name))
        || branch
            .any
            .iter()
            .any(|nested| outside_alternative(nested, name))
}

/// Whether an `outside` term's patterns select `name`: every name when
/// it lists none, else a name one pattern matches, `*` matching any run
/// of characters.
fn outside_matches(patterns: &[String], name: &str) -> bool {
    patterns.is_empty() || patterns.iter().any(|pattern| glob::matches(pattern, name))
}

/// Whether one of an `any` node's terms selects `unit`.
fn alternative(branch: &Selector, unit: &str) -> bool {
    branch
        .under
        .iter()
        .any(|root| glob::at_or_below(unit, root))
        || branch.any.iter().any(|nested| alternative(nested, unit))
}

/// Each cycle over edges of `kinds`, one per set of units that all
/// reach one another, in name order: the shortest cycle through the
/// set's first unit, with the set's other members when it holds more.
fn cycles(graph: &Graph, kinds: &BTreeSet<String>) -> Vec<String> {
    let next = adjacency(graph, kinds);
    let reached: BTreeMap<&str, BTreeMap<&str, (&str, &str)>> = graph
        .units()
        .map(|unit| (unit, walk(&next, unit)))
        .collect();
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    let mut found = Vec::new();
    for (&unit, came) in &reached {
        if placed.contains(unit) || !came.contains_key(unit) {
            continue;
        }
        let set: BTreeSet<&str> = came
            .keys()
            .copied()
            .filter(|other| reached[other].contains_key(unit))
            .collect();
        placed.extend(set.iter().copied());
        let shown = path(came, unit, unit);
        let others: Vec<&str> = set
            .iter()
            .copied()
            .filter(|member| !shown.split(' ').any(|word| word == *member))
            .collect();
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let mut message = format!("dependency cycle over {}: {shown}", kinds.join(" "));
        if !others.is_empty() {
            message.push_str(&format!("; the cycle also joins {}", others.join(" ")));
        }
        found.push(message);
    }
    found
}

/// Breadth first from `from`: the edge each unit was first reached
/// over, `from` itself included when a cycle returns to it.
fn walk<'g>(
    next: &BTreeMap<&'g str, Vec<(&'g str, &'static str)>>,
    from: &'g str,
) -> BTreeMap<&'g str, (&'g str, &'static str)> {
    let mut came = BTreeMap::new();
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        for &(to, kind) in next.get(at).into_iter().flatten() {
            if came.contains_key(to) {
                continue;
            }
            came.insert(to, (at, kind));
            if to != from {
                queue.push_back(to);
            }
        }
    }
    came
}
