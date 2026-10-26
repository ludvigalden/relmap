//! `relmap classify`: one line per path with its class, part,
//! components, workspaces, and inputs, or why it is excluded or
//! untracked. A missing value is `-`; a set is in brackets.

use std::path::PathBuf;

use map_model::{Classification, FileClass, Model, Placement};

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
        model, classified, ..
    } = match vet::classified(root) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    if named.is_empty() {
        for (path, placed) in classified.files() {
            println!("file {path} {}", placement(placed));
        }
    } else {
        for path in &named {
            println!("file {path} {}", describe(&model, &classified, path));
        }
    }
    Exit::Clean
}

fn describe(model: &Model, classified: &Classification, path: &str) -> String {
    match map_model::status(model, path) {
        FileClass::Excluded(reason) => format!("excluded \"{reason}\""),
        FileClass::Untracked(reason) => format!("untracked \"{reason}\""),
        FileClass::Placed => match classified.file(path) {
            Some(placed) => placement(placed),
            None => "absent".to_owned(),
        },
    }
}

fn placement(placed: &Placement) -> String {
    let workspaces: Vec<String> = placed
        .workspaces
        .iter()
        .map(|(path, kind)| format!("{path}:{kind}"))
        .collect();
    format!(
        "class {} part {} components [{}] workspaces [{}] inputs [{}]",
        placed.class.as_deref().unwrap_or("-"),
        placed.part.as_deref().unwrap_or("-"),
        joined(placed.components.iter()),
        workspaces.join(" "),
        joined(placed.inputs.iter()),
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
