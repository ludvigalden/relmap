//! `relmap reach`: where a change to the named paths goes. Each path
//! seeds its components and inputs with one impact; every unit the walk
//! reaches is shown with its impact, line, and path, and every edge it
//! stopped at with its kind.

use map_model::{FileClass, Impact, Reach};
use serde_json::{Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet::{self, Mapped};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// Walk from each of `paths` with `impact`.
pub(crate) fn run(session: &Session<'_>, impact: &str, json: bool, paths: &[String]) -> Exit {
    let Some(impact) = Impact::parse(impact) else {
        eprintln!("relmap: impact {impact} is not one of none, internal, public, breaking");
        return Exit::Usage;
    };
    let mapped = match session.mapped() {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    let mut seeds = Vec::new();
    for path in paths {
        let units = seed(mapped, path);
        if units.is_empty() {
            eprintln!("relmap: {path} belongs to no component or input of the map");
            return Exit::Usage;
        }
        seeds.extend(units.into_iter().map(|unit| (unit, impact)));
    }
    let reach = mapped.graph.reach(&seeds);
    if json {
        if let Err(exit) = print_json(mapped, &reach, paths, impact) {
            return exit;
        }
    } else {
        for (unit, reached) in &reach.reached {
            outln!(
                "reach {unit} impact {} line {} path [{}]",
                reached.impact.as_str(),
                mapped.graph.line(unit).unwrap_or("-"),
                reached.path.join(" ")
            );
        }
        for stopped in &reach.stopped {
            outln!(
                "stopped {} {} to {}",
                stopped.unit,
                stopped.kind,
                stopped.to
            );
        }
    }
    Exit::Clean
}

/// The units a change to `path` seeds: a component or input named as
/// it is, else the components and inputs of the file at `path`.
fn seed(mapped: &Mapped, path: &str) -> Vec<String> {
    if mapped.graph.units().any(|unit| unit == path) {
        return vec![path.to_owned()];
    }
    if !matches!(map_model::status(&mapped.model, path), FileClass::Placed) {
        return Vec::new();
    }
    mapped
        .classified
        .file(path)
        .map(|placed| {
            placed
                .components
                .iter()
                .cloned()
                .chain(
                    placed
                        .inputs
                        .iter()
                        .map(|input| format!("{}{input}", map_model::INPUT_PREFIX)),
                )
                .collect()
        })
        .unwrap_or_default()
}

fn print_json(
    mapped: &Mapped,
    reach: &Reach,
    paths: &[String],
    impact: Impact,
) -> Result<(), Exit> {
    let graph = &mapped.graph;
    let reached: Vec<Value> = reach
        .reached
        .iter()
        .map(|(unit, reached)| {
            json!({
                "unit": unit,
                "impact": reached.impact.as_str(),
                "line": graph.line(unit),
                "path": reached.path,
            })
        })
        .collect();
    let stopped: Vec<Value> = reach
        .stopped
        .iter()
        .map(|stopped| {
            json!({
                "unit": stopped.unit,
                "edge": stopped.kind,
                "to": stopped.to,
            })
        })
        .collect();
    let mut lines: Vec<&str> = reach
        .reached
        .keys()
        .filter_map(|unit| graph.line(unit))
        .collect();
    lines.sort_unstable();
    lines.dedup();
    let document = json!({
        "schema": SCHEMA,
        "query": "reach",
        "paths": paths,
        "impact": impact.as_str(),
        "reached": reached,
        "stopped": stopped,
        "lines": lines,
    });
    vet::print_json(document, Some(mapped))
}
