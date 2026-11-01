//! `relmap fingerprint`: a component's buildprint. It moves only when a
//! declaration moves: a change reaching the component, the edges its
//! build reads through, or its identity. Undeclared edits never move it.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::affected;
use crate::vet::{self, Declared, Mapped};
use crate::{Exit, Indexing};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The domain every buildprint hash is taken in, so a buildprint never
/// equals a hash taken for another purpose over the same bytes.
const DOMAIN: &str = "relmap buildprint v1";

pub(crate) fn run(root: Option<PathBuf>, component: &str, json: bool, indexing: &Indexing) -> Exit {
    let mapped = match vet::classified(root.clone()) {
        Ok(mapped) => mapped,
        Err(exit) => return exit,
    };
    let declared = match vet::declared(root, indexing) {
        Ok(declared) => declared,
        Err(exit) => return exit,
    };
    if mapped
        .classified
        .components()
        .all(|(path, _)| path != component)
    {
        eprintln!("relmap: {component} is not a component of the map");
        return Exit::Usage;
    }
    let reaching = match affected::reaching(&mapped, &declared, component) {
        Ok(reaching) => reaching,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let input = canonical(&mapped, &declared, component, &reaching);
    let mut hasher = blake3::Hasher::new();
    hasher.update(DOMAIN.as_bytes());
    hasher.update(&[0]);
    hasher.update(input.to_string().as_bytes());
    let buildprint = format!("blake3:{}", hasher.finalize().to_hex());
    if json {
        let document = json!({
            "schema": SCHEMA,
            "query": "fingerprint",
            "component": component,
            "buildprint": buildprint,
            "changes": reaching,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else {
        println!("fingerprint {component} {buildprint}");
    }
    Exit::Clean
}

/// The buildprint's input as one JSON value: each reaching change's
/// content without its commit references (a corrected history moves
/// refs, never what was declared), every edge of the component's
/// closure, and its identifiers.
fn canonical(mapped: &Mapped, declared: &Declared, component: &str, reaching: &[String]) -> Value {
    let changes: Vec<Value> = reaching
        .iter()
        .filter_map(|id| declared.changes.get(id))
        .map(affected::content)
        .collect();
    let closure: Vec<Value> = mapped
        .graph
        .closure(component)
        .into_iter()
        .map(|edge| {
            json!([
                edge.consumer,
                edge.dependency,
                edge.kind.member(),
                edge.rebuild.map(|effect| effect.member()),
                edge.release.map(|effect| effect.member()),
            ])
        })
        .collect();
    let identity = mapped.identities.unit(component).map(|unit| {
        let (binaries, _) = unit.binaries();
        json!({
            "key": unit.key,
            "id": unit.id().map(|(id, _)| id),
            "binaries": binaries,
            "claims": unit.claims.iter().map(|claim| json!([claim.dimension, claim.kind, claim.id])).collect::<Vec<_>>(),
        })
    });
    json!({
        "component": component,
        "changes": changes,
        "closure": closure,
        "identity": identity,
    })
}
