//! `relmap list`: what the classified map holds, one line per entry,
//! sorted, so the output is stable across runs and checkouts. Each set
//! is written in brackets, so a reader can match it whole.

use std::path::PathBuf;

use crate::Exit;
use crate::vet;

/// `part <path> components [<component>...]` for every part.
pub(crate) fn parts(root: Option<PathBuf>) -> Exit {
    let classified = match vet::classified(root) {
        Ok(found) => found.classified,
        Err(exit) => return exit,
    };
    for (part, within) in classified.parts() {
        let within: Vec<&str> = within.collect();
        println!("part {part} components [{}]", within.join(" "));
    }
    Exit::Clean
}

/// `component <path> kinds [<kind>...]` for every component.
pub(crate) fn components(root: Option<PathBuf>) -> Exit {
    let classified = match vet::classified(root) {
        Ok(found) => found.classified,
        Err(exit) => return exit,
    };
    for (path, component) in classified.components() {
        let kinds: Vec<&str> = component.kinds().collect();
        println!("component {path} kinds [{}]", kinds.join(" "));
    }
    Exit::Clean
}

/// `profile <name> on|off [<reason>...]` for every built-in profile.
pub(crate) fn profiles(root: Option<PathBuf>) -> Exit {
    let classified = match vet::classified(root) {
        Ok(found) => found.classified,
        Err(exit) => return exit,
    };
    for (name, why) in classified.profiles() {
        let state = if why.is_empty() { "off" } else { "on" };
        println!("profile {name} {state} [{}]", why.join(" "));
    }
    Exit::Clean
}

/// `selector <form> <pattern> components [<component>...]` for every
/// distinct selector the map writes.
pub(crate) fn selectors(root: Option<PathBuf>) -> Exit {
    let classified = match vet::classified(root) {
        Ok(found) => found.classified,
        Err(exit) => return exit,
    };
    for selection in classified.selections() {
        let picked: Vec<&str> = selection.components().collect();
        println!(
            "selector {} {} components [{}]",
            selection.form(),
            selection.pattern(),
            picked.join(" ")
        );
    }
    Exit::Clean
}

/// `edge <consumer> <dependency> kind <kind> from [<origin>...]` for
/// every edge of the graph, with ` ordering <order>` where a binding
/// orders delivery.
pub(crate) fn edges(root: Option<PathBuf>) -> Exit {
    let graph = match vet::classified(root) {
        Ok(found) => found.graph,
        Err(exit) => return exit,
    };
    for edge in graph.edges() {
        let origins: Vec<&str> = edge.origins.iter().map(String::as_str).collect();
        let ordering = edge
            .ordering
            .as_ref()
            .map(|order| format!(" ordering {order}"))
            .unwrap_or_default();
        println!(
            "edge {} {} kind {} from [{}]{ordering}",
            edge.consumer,
            edge.dependency,
            edge.kind,
            origins.join(" ")
        );
    }
    Exit::Clean
}
