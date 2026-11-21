//! Dependency rules and the built-in checks over the graph. A rule is
//! broken by any path from a `from` unit to a forbidden one, over its
//! edge kinds, that avoids every `via` unit.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use map_kdl::types::{CheckName, EdgeKind, Rule, Selector};

use crate::graph::INPUT_PREFIX;
use crate::{Finding, Graph, Model, Site, glob};

/// Every finding of the map's rules and checks, ordered by site.
pub fn rules(model: &Model, graph: &Graph) -> Vec<Finding> {
    let mut findings = Vec::new();
    for declared in &model.rules {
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
    let forbidden = |unit: &str| {
        selectable(unit)
            && !via.contains(unit)
            && rule
                .forbid
                .as_ref()
                .is_none_or(|forbid| selects(forbid, unit))
            && !rule
                .allow
                .as_ref()
                .is_some_and(|allow| selects(allow, unit))
    };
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
            report(format!(
                "rule {}: {from} reaches {to} along {}, which the rule forbids ({})",
                rule.name.as_str(),
                path(&came, from, to),
                rule.reason.as_str()
            ));
        }
    }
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
/// each `any` child holds one of its alternatives.
fn selects(selector: &Selector, unit: &str) -> bool {
    selector
        .under
        .iter()
        .all(|root| glob::at_or_below(unit, root))
        && selector.any.iter().all(|branch| alternative(branch, unit))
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
