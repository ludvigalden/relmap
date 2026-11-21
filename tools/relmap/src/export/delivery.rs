//! The `delivery` target: desired state, what should be live and in
//! what order, from the map and the release records. It reads no git:
//! the version files carry what git decided. It is written only from
//! declarations that pass `vet`, current version files and an order
//! with no cycle; otherwise every cause is named and nothing is.

use std::collections::BTreeMap;
use std::path::Path;

use diagnostics::Level;
use release_model::{Ancestry, Desired, DesiredInputs, Inputs, PINS_DIR, Pins, Record};
use serde_json::{Map, Value, json};

use crate::session::Session;
use crate::vet::{self, Family, Mapped};

/// The document's schema identity.
pub(super) const SCHEMA: &str = "relmap.delivery/1.0";

/// The members of a version file git decides: they are taken from the
/// written file, never compared with what the changelog derives.
const FROM_GIT: [&str; 3] = ["heads", "rebuilt_at", "rebuilt_at_reason"];

/// The delivery document, or `None` once each reason it cannot be
/// written is on stderr.
pub(super) fn document(session: &Session<'_>, tree: Option<Value>) -> Option<Value> {
    if !vet::passes(session, Family::Map) || !vet::passes(session, Family::Changelog) {
        return None;
    }
    let root = session.root().ok()?;
    let mapped = session.mapped().ok()?;
    let changelog = session.changelog().ok()?;
    let settled = session.settled().ok()?;
    let records = records(root, mapped, &changelog.index, &changelog.rewrites, settled)?;
    let desired = release_model::desired(&DesiredInputs {
        model: &mapped.model,
        graph: &mapped.graph,
        config: settled,
        index: &changelog.index,
        records: &records,
    });
    let desired = match desired {
        Ok(desired) => desired,
        Err(cycle) => {
            report(
                &diagnostics::DELIVERY_CYCLE,
                &format!(
                    "the lines cannot be delivered in order: {}",
                    cycle.describe()
                ),
                "map",
            );
            return None;
        }
    };
    Some(render(root, mapped, &desired, tree))
}

/// Every version file the changelog derives, as written: what git
/// decided is read from the file, everything else must equal what the
/// changelog derives without git. A missing or differing file is named.
fn records(
    root: &Path,
    mapped: &Mapped,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
) -> Option<Vec<Record>> {
    let pins = match Pins::read(root) {
        Ok(pins) => pins,
        Err(message) => {
            report(&diagnostics::UNREADABLE_RELEASE_FILE, &message, PINS_DIR);
            return None;
        }
    };
    let resolution = changelog_model::resolve_declared(index, rewrites);
    let derived = release_model::derive(&Inputs {
        root,
        model: &mapped.model,
        classified: &mapped.classified,
        identities: &mapped.identities,
        graph: &mapped.graph,
        index,
        config: settled,
        resolution: &resolution,
        ancestry: &Ancestry::default(),
        pins: &pins,
    });
    for problem in &derived.problems {
        report(
            &diagnostics::UNDERIVABLE_RELEASE,
            &format!(
                "release {} derives no version files: {}",
                problem.release, problem.message
            ),
            &problem.release,
        );
    }
    if !derived.problems.is_empty() {
        return None;
    }
    let mut records = derived.records;
    let mut current = true;
    for record in &mut records {
        let file = record.file();
        let Ok(rendered) = vet::rendered(record) else {
            return None;
        };
        let written = std::fs::read(root.join(&file))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let Some(written) = written else {
            report(
                &diagnostics::MISSING_RELEASE_FILE,
                &format!("version file {file} is derived but not written; run relmap map"),
                &file,
            );
            current = false;
            continue;
        };
        let derived: Value = serde_json::from_str(&rendered).unwrap_or(Value::Null);
        if declared_part(&derived) != declared_part(&written) {
            report(
                &diagnostics::STALE_RELEASE_FILE,
                &format!(
                    "version file {file} differs from what the changelog derives; run relmap map"
                ),
                &file,
            );
            current = false;
            continue;
        }
        record.rebuilt_at = written["rebuilt_at"].as_str().map(str::to_owned);
    }
    current.then_some(records)
}

/// A version file without what git decides: its heads, its rebuild
/// commit and each change's commits.
fn declared_part(file: &Value) -> Value {
    let mut file = file.clone();
    if let Value::Object(members) = &mut file {
        for member in FROM_GIT {
            members.remove(member);
        }
        if let Some(Value::Array(changes)) = members.get_mut("changes") {
            for change in changes {
                if let Value::Object(change) = change {
                    change.remove("commits");
                }
            }
        }
    }
    file
}

fn render(root: &Path, mapped: &Mapped, desired: &Desired, tree: Option<Value>) -> Value {
    let kinds: BTreeMap<&str, &str> = mapped
        .model
        .artifacts()
        .map(|artifact| (artifact.name.as_str(), artifact.kind.member()))
        .collect();
    let deliveries: Vec<Value> = desired
        .deliveries
        .iter()
        .map(|delivery| {
            let mut value = Map::new();
            value.insert("id".into(), json!(delivery.id));
            value.insert("component".into(), json!(delivery.component));
            value.insert("line".into(), json!(delivery.line));
            value.insert(
                "artifact".into(),
                json!({
                    "name": delivery.artifact,
                    "kind": kinds.get(delivery.artifact.as_str()).copied().unwrap_or_default(),
                }),
            );
            let target_kind = mapped
                .model
                .target(&delivery.target)
                .map(|target| target.kind.member())
                .unwrap_or_default();
            value.insert(
                "target".into(),
                json!({ "name": delivery.target, "kind": target_kind }),
            );
            if let Some(environment) = &delivery.environment {
                value.insert(
                    "environment".into(),
                    json!({ "name": environment.env, "deployment": environment.name }),
                );
            }
            value.insert("channel".into(), json!(delivery.channel));
            value.insert("version".into(), json!(delivery.version));
            value.insert("build".into(), json!(delivery.build));
            value.insert("after".into(), json!(delivery.after));
            let before: Vec<Value> = delivery
                .before_code
                .iter()
                .map(|input| json!({ "input": input, "files": files(root, mapped, input) }))
                .collect();
            value.insert("before_code".into(), json!(before));
            Value::Object(value)
        })
        .collect();
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    if let Some(tree) = tree {
        document.insert("tree".into(), tree);
    }
    document.insert("deliveries".into(), json!(deliveries));
    document.insert("order".into(), json!(desired.order));
    Value::Object(document)
}

/// Each file of `input`, by path, with the BLAKE3 of its bytes.
fn files(root: &Path, mapped: &Mapped, input: &str) -> Vec<Value> {
    let Some(held) = mapped.index.input(input) else {
        return Vec::new();
    };
    held.files
        .iter()
        .filter_map(|path| {
            let bytes = std::fs::read(root.join(path)).ok()?;
            Some(json!({
                "path": path,
                "hash": format!("blake3:{}", blake3::hash(&bytes).to_hex()),
            }))
        })
        .collect()
}

fn report(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}
