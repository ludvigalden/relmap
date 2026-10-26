//! Link checks the schema cannot make: the map names units by path in
//! plain strings, and line channels by the names the changelog
//! configuration declares, so relmap resolves each one itself.

use std::collections::BTreeSet;

use crate::classify::Classification;
use crate::{Finding, Model, Site, Tree};

/// A unit reference names no component, or a part path no file.
const UNKNOWN_UNIT: &str = "RELMAP-LINK001";

/// A line names a channel the changelog configuration does not declare.
const UNKNOWN_CHANNEL: &str = "RELMAP-LINK002";

/// Every unit the map names by path that does not exist: an edge's or a
/// suppression's ends, a line's components, an artifact's component, an
/// input's consumers and producer, a rule's `via`, and the parts a unit
/// includes. A component must be one the classification found; an
/// included part must be a path the tree holds.
pub fn link(model: &Model, classified: &Classification, tree: &Tree) -> Vec<Finding> {
    let component = |path: &str| classified.components.contains_key(path);
    let mut findings = Vec::new();
    let mut check = |what: &str, path: &str, exists: bool, site: &Site| {
        if !exists {
            findings.push(Finding::new(
                UNKNOWN_UNIT,
                format!("{what} names unit \"{path}\", which the map does not hold"),
                site.clone(),
            ));
        }
    };
    for edge in &model.edges {
        for path in [&edge.value.consumer, &edge.value.dependency] {
            check("an edge", path, component(path), &edge.site);
        }
    }
    for suppress in &model.suppressions {
        for path in [&suppress.value.consumer, &suppress.value.dependency] {
            check("a suppression", path, component(path), &suppress.site);
        }
    }
    for line in model.lines.values() {
        let what = format!("line {}", line.value.name.as_str());
        for path in line.value.components.iter().filter(|p| !p.contains('*')) {
            check(&what, path, component(path), &line.site);
        }
    }
    for artifact in &model.artifacts {
        let what = format!("artifact {}", artifact.value.name.as_str());
        if let Some(path) = &artifact.value.component {
            check(&what, path, component(path), &artifact.site);
        }
    }
    for input in model.inputs.values() {
        let what = format!("input {}", input.value.name.as_str());
        for path in input.value.consumers.iter().chain(&input.value.produced_by) {
            check(&what, path, component(path), &input.site);
        }
    }
    for via in &model.vias {
        check("a rule's via", &via.value, component(&via.value), &via.site);
    }
    for (path, (unit, site)) in &model.units {
        let what = format!("unit \"{path}\"");
        for part in &unit.includes {
            check(&what, part.as_str(), tree.holds(part.as_str()), site);
        }
    }
    findings.sort();
    findings.dedup();
    findings
}

/// Every line channel the changelog configuration does not declare,
/// given the channel names the configuration settles on.
pub fn channels(model: &Model, declared: &BTreeSet<String>) -> Vec<Finding> {
    let mut findings: Vec<Finding> = model
        .lines
        .values()
        .flat_map(|line| {
            line.value
                .channels
                .iter()
                .filter(|channel| !declared.contains(channel.as_str()))
                .map(|channel| {
                    Finding::new(
                        UNKNOWN_CHANNEL,
                        format!(
                            "line {} names channel {}, which changelog/config.kdl does not declare (declared: {})",
                            line.value.name.as_str(),
                            channel.as_str(),
                            declared.iter().cloned().collect::<Vec<_>>().join(" ")
                        ),
                        line.site.clone(),
                    )
                })
        })
        .collect();
    findings.sort();
    findings
}
