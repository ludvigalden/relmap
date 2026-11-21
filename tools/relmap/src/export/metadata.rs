//! The `metadata` target: for each line, its current release and the
//! window of its last N stable releases, maintenance releases left
//! out, each with its summary and the commits it is connected to.

use std::collections::BTreeMap;

use changelog_kdl::ItemKind;
use changelog_model::Family;
use diagnostics::json::{self as encode, EncodeError};
use serde_json::{Map, Value, json};

use super::Model;
use super::ndjson::day;
use super::select::{self, Kept, stable};

/// The document's schema identity.
const SCHEMA: &str = "relmap.changelog-metadata/1.0";

/// The metadata file, pretty-printed, each line's window
/// `size` stable releases long at most.
pub(crate) fn render(model: &Model<'_>, state: &Value, size: usize) -> Result<String, EncodeError> {
    let summaries = summaries(model);
    let mut lines = Vec::new();
    for (name, line) in &model.selection.lines {
        let current = line.current.map(|release| {
            json!({
                "channel": release.channel(),
                "date": day(release.date()),
                "stable": stable(release),
                "version": release.version(),
            })
        });
        let versions: Vec<Value> = line
            .kept
            .iter()
            .filter(|kept| kept.stable && !model.config.maintenance(kept.release.channel()))
            .take(size)
            .map(|kept| version(model, &summaries, kept))
            .collect();
        lines.push(json!({
            "current": current.unwrap_or(Value::Null),
            "line": name,
            "versions": versions,
            "window_size": size,
        }));
    }
    encode::pretty(&json!({ "lines": lines, "schema": SCHEMA, "state": state }))
}

/// The window size the configuration settles on.
pub(crate) fn window_size(config: &changelog_model::Settled) -> Result<usize, String> {
    let window = config
        .metadata_window()
        .ok_or("the changelog configuration settles no metadata window")?;
    usize::try_from(window)
        .ok()
        .filter(|size| *size > 0)
        .ok_or_else(|| format!("the metadata window {window} is not a positive size"))
}

/// One window version: what the record says and its connected commits.
fn version(model: &Model<'_>, summaries: &BTreeMap<(&str, &str), &str>, kept: &Kept<'_>) -> Value {
    let release = kept.release;
    let mut fields = Map::new();
    fields.insert("date".into(), json!(day(release.date())));
    fields.insert("version".into(), json!(release.version()));
    if let Some(summary) = summaries.get(&(release.line(), release.version())) {
        fields.insert("summary".into(), json!(summary));
    }
    if let Some((latest, count)) = select::connected(&kept.carries, &model.commits, &model.dates) {
        fields.insert(
            "commits".into(),
            json!({ "count": count, "latest": latest }),
        );
    }
    Value::Object(fields)
}

/// Each release record's one-line summary, by (line, version).
fn summaries<'i>(model: &Model<'i>) -> BTreeMap<(&'i str, &'i str), &'i str> {
    model
        .index
        .family(Family::Releases)
        .flat_map(|entry| entry.values())
        .filter_map(|value| match value {
            ItemKind::Release(record) => Some((
                (record.line.as_str(), record.version.as_str()),
                record.summary.as_str(),
            )),
            _ => None,
        })
        .collect()
}
