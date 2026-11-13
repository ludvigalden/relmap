//! `relmap classify`: one line per path with its class, part,
//! components, workspaces, and inputs, then the nearest unit of each
//! kind at or above it and its tags as the index holds them; or why it
//! is excluded, untracked, or outside every area. A missing value is
//! `-`; a set is in brackets.

use std::path::PathBuf;

use map_model::{Classification, FileClass, Index, Model, Placement};

use crate::Exit;
use crate::vet;

/// Classify each of `paths`, or every file of the tree when none is
/// named.
pub(crate) fn run(root: Option<PathBuf>, paths: &[String]) -> Exit {
    let mut named = Vec::new();
    for path in paths {
        match normalize(path) {
            Some(path) => named.push(path),
            None => {
                eprintln!("relmap: {path} is not a path relative to the repository root");
                return Exit::Usage;
            }
        }
    }
    let vet::Mapped {
        model,
        classified,
        index,
        ..
    } = match vet::classified(root) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    if named.is_empty() {
        for (path, placed) in classified.files() {
            println!("file {path} {}", placement(placed, &index, path));
        }
    } else {
        for path in &named {
            println!(
                "file {path} {}",
                describe(&model, &classified, &index, path)
            );
        }
    }
    Exit::Clean
}

fn describe(model: &Model, classified: &Classification, index: &Index, path: &str) -> String {
    match map_model::status(model, path) {
        FileClass::Excluded(reason) => format!("excluded \"{reason}\""),
        FileClass::Untracked(reason) => format!("untracked \"{reason}\""),
        FileClass::Placed => match classified.file(path) {
            Some(placed) => placement(placed, index, path),
            None if !index.in_area(path) => "outside every area".to_owned(),
            None => "absent".to_owned(),
        },
    }
}

fn placement(placed: &Placement, index: &Index, path: &str) -> String {
    let file = index.file(path);
    let units: Vec<String> = file
        .iter()
        .flat_map(|file| &file.units)
        .map(|(kind, root)| format!("{kind}:{root}"))
        .collect();
    let tags: Vec<&str> = file
        .iter()
        .flat_map(|file| &file.tags)
        .map(String::as_str)
        .collect();
    let role = if file.is_some_and(|file| file.fixture) {
        " role fixture"
    } else {
        ""
    };
    let workspaces: Vec<String> = placed
        .workspaces
        .iter()
        .map(|(path, kind)| format!("{path}:{kind}"))
        .collect();
    format!(
        "class {} part {} components [{}] workspaces [{}] inputs [{}] units [{}] tags [{}]{role}",
        placed.class.as_deref().unwrap_or("-"),
        placed.part.as_deref().unwrap_or("-"),
        joined(placed.components.iter()),
        workspaces.join(" "),
        joined(placed.inputs.iter()),
        units.join(" "),
        tags.join(" "),
    )
}

fn joined<'a>(items: impl Iterator<Item = &'a String>) -> String {
    items.map(String::as_str).collect::<Vec<_>>().join(" ")
}

/// `path` as the map spells it: `/`-separated, relative, without `.`
/// segments; `None` for an absolute path or one that climbs out.
fn normalize(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if segments.is_empty() || segments.contains(&"..") {
        return None;
    }
    Some(segments.join("/"))
}
