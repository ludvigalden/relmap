//! `relmap identity`: each component's id, its source, and what each
//! kind reads by dimension, so an override shows what it overrides;
//! each part's id. `--json` writes one JSON document.

use map_model::{PartIdentity, UnitIdentity};
use serde_json::{Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// Print the identifiers of each named component and part, or of every
/// one when none is named.
pub(crate) fn run(session: &Session<'_>, json: bool, paths: &[String]) -> Exit {
    let mapped = match session.mapped() {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    let identities = &mapped.identities;
    let wanted = |path: &str| paths.is_empty() || paths.iter().any(|p| p == path);
    let units: Vec<(&str, &UnitIdentity)> = identities
        .units()
        .filter(|(path, _)| wanted(path))
        .collect();
    let parts: Vec<(&str, &PartIdentity)> = identities
        .parts()
        .filter(|(path, _)| wanted(path))
        .collect();
    if let Some(missing) = paths
        .iter()
        .find(|path| !units.iter().any(|(p, _)| p == path) && !parts.iter().any(|(p, _)| p == path))
    {
        eprintln!("relmap: {missing} is neither a component nor a part of the map");
        return Exit::Usage;
    }
    if json {
        if let Err(exit) = print_json(mapped, &units, &parts) {
            return exit;
        }
    } else {
        for (path, unit) in &units {
            println!("{}", unit_line(path, unit));
        }
        for (path, part) in &parts {
            println!(
                "part {path} kind {} dimension {} id {}",
                part.kind,
                part.dimension,
                part.id.as_deref().unwrap_or("-")
            );
        }
    }
    Exit::Clean
}

/// `unit <path> id <id> <source> claims [<dimension>:<kind>=<id>...]
/// binaries [<name>...]`; `-` for a missing value.
fn unit_line(path: &str, unit: &UnitIdentity) -> String {
    let (id, source) = unit
        .id()
        .map_or(("-", "-"), |(id, source)| (id, source.as_str()));
    let claims: Vec<String> = unit
        .claims
        .iter()
        .map(|claim| {
            format!(
                "{}:{}={}",
                claim.dimension,
                claim.kind,
                claim.id.as_deref().unwrap_or("-")
            )
        })
        .collect();
    let (binaries, binaries_source) = unit.binaries();
    format!(
        "unit {path} id {id} {source} claims [{}] binaries [{}] {}",
        claims.join(" "),
        binaries.join(" "),
        binaries_source.as_str()
    )
}

fn print_json(
    mapped: &vet::Mapped,
    units: &[(&str, &UnitIdentity)],
    parts: &[(&str, &PartIdentity)],
) -> Result<(), Exit> {
    let units: Vec<Value> = units
        .iter()
        .map(|(path, unit)| {
            let (id, source) = unit.id().map_or((None, None), |(id, source)| {
                (Some(id), Some(source.as_str()))
            });
            json!({
                "unit": path,
                "key": unit.key,
                "id": id,
                "source": source,
                "binaries": {
                    "names": unit.binaries().0,
                    "source": unit.binaries().1.as_str(),
                },
                "claims": unit.claims.iter().map(|claim| json!({
                    "dimension": claim.dimension,
                    "kind": claim.kind,
                    "id": claim.id,
                    "binaries": claim.binaries,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let parts: Vec<Value> = parts
        .iter()
        .map(|(path, part)| {
            json!({
                "part": path,
                "kind": part.kind,
                "dimension": part.dimension,
                "id": part.id,
            })
        })
        .collect();
    let document = json!({
        "schema": SCHEMA,
        "query": "identity",
        "units": units,
        "parts": parts,
    });
    vet::print_json(document, Some(mapped))
}
