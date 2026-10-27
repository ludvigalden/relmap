//! `relmap list`: what the classified map holds, one line per entry,
//! sorted, so the output is stable across runs and checkouts. Each set
//! is written in brackets, so a reader can match it whole.

use std::path::PathBuf;

use changelog_model::{Families, Family, Identity};

use crate::paths;
use crate::vet;
use crate::{Exit, Indexing};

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

/// `document <family> <date|-> <identity|-> <path>` for every document
/// the changelog index holds, rewrite records among them, in path
/// order; then `family <family> documents=<n>` for every family.
pub(crate) fn changelog(root: Option<PathBuf>, indexing: &Indexing) -> Exit {
    let (root, index) = match vet::indexed(root, Families::All, indexing) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    for entry in index.entries() {
        let identity = match entry.identity() {
            Some(Identity::Slug(slug)) => slug.clone(),
            Some(Identity::Release { line, version }) => format!("{line}@{version}"),
            Some(Identity::Notes {
                line,
                version,
                unit,
            }) => format!("{line}@{version}:{unit}"),
            _ => "-".to_owned(),
        };
        println!(
            "document {} {} {identity} {}",
            entry.family().as_str(),
            entry.date().unwrap_or("-"),
            paths::shown(&root, entry.path())
        );
    }
    for family in Family::ALL {
        println!(
            "family {} documents={}",
            family.as_str(),
            index.family(family).count()
        );
    }
    Exit::Clean
}

/// `line <line> releases [<version>...]` for every line with a release
/// record, its versions newest first: by date directory, then by
/// version within a day. Then `release <line> <version> date <date>
/// channel <channel> sealed <commit|-> <path>` for each record, in the
/// same order.
pub(crate) fn releases(root: Option<PathBuf>, indexing: &Indexing) -> Exit {
    let (root, releases) = match vet::releases(root, indexing) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    for (line, records) in releases.lines() {
        let versions: Vec<&str> = records.iter().map(|record| record.version()).collect();
        println!("line {line} releases [{}]", versions.join(" "));
    }
    for (line, records) in releases.lines() {
        for record in records {
            println!(
                "release {line} {} date {} channel {} sealed {} {}",
                record.version(),
                record.date(),
                record.channel(),
                record.sealed().unwrap_or("-"),
                paths::shown(&root, record.path())
            );
        }
    }
    Exit::Clean
}
