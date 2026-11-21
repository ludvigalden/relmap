//! The `index` target: each NDJSON line's byte range and the records
//! each commit, version, date and component selects, bound to the
//! exact NDJSON bytes of the same run by size, line count and hash.

use std::collections::{BTreeMap, BTreeSet};

use diagnostics::json::{self as encode, EncodeError};
use serde_json::{Value, json};

/// The document's schema identity.
const SCHEMA: &str = "relmap.changelog-index/1.0";

/// The index of `ndjson`, which must be the bytes the ndjson target
/// writes: LF-terminated lines, one JSON object each.
pub(crate) fn render(ndjson: &str) -> Result<String, EncodeError> {
    let mut ranges = Vec::new();
    let mut by_commit: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut by_version: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_date: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut by_component: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut offset = 0usize;
    for (ordinal, text) in ndjson.split_inclusive('\n').enumerate() {
        let record = text.strip_suffix('\n').unwrap_or(text);
        ranges.push(json!([offset, record.len()]));
        offset += text.len();
        let Ok(value) = serde_json::from_str::<Value>(record) else {
            continue;
        };
        if let Some(date) = value.get("date").and_then(Value::as_str) {
            by_date.entry(date.to_owned()).or_default().insert(ordinal);
        }
        match value.get("kind").and_then(Value::as_str) {
            Some("release") => {
                if let Some(id) = value.get("id").and_then(Value::as_str) {
                    by_version.insert(id.to_owned(), ordinal);
                }
                for component in strings(&value, "components") {
                    by_component.entry(component).or_default().insert(ordinal);
                }
            }
            Some("change") => {
                for commit in value
                    .get("commits")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    by_commit
                        .entry(commit.to_owned())
                        .or_default()
                        .insert(ordinal);
                }
                for component in strings(&value, "affected") {
                    by_component.entry(component).or_default().insert(ordinal);
                }
            }
            _ => {}
        }
    }
    let hash = format!("blake3:{}", blake3::hash(ndjson.as_bytes()).to_hex());
    encode::pretty(&json!({
        "schema": SCHEMA,
        "ndjson": {
            "bytes": ndjson.len(),
            "lines": ranges.len(),
            "hash": hash,
        },
        "ranges": ranges,
        "by_commit": ordinals(by_commit),
        "by_version": by_version,
        "by_date": ordinals(by_date),
        "by_component": ordinals(by_component),
    }))
}

/// The `component` of every object in the record's `field` array.
fn strings(record: &Value, field: &str) -> Vec<String> {
    record
        .get(field)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("component").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

fn ordinals(map: BTreeMap<String, BTreeSet<usize>>) -> BTreeMap<String, Vec<usize>> {
    map.into_iter()
        .map(|(key, set)| (key, set.into_iter().collect()))
        .collect()
}
