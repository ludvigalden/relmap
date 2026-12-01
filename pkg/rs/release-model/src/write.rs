//! The version file writer: relmap's canonical JSON encoding (keys in
//! byte order, two-space indentation, LF, one trailing newline), no
//! timestamp and no provenance, so one record always writes the same
//! bytes.

use diagnostics::json::{EncodeError, pretty};
use serde_json::{Map, Value, json};

use crate::{PINS_DIR, Record, SCHEMA, Stamp};

impl Record {
    /// The record's version file, from the repository root.
    pub fn file(&self) -> String {
        crate::pin::file_of(PINS_DIR, &self.component, &self.version)
    }

    /// The record's version file contents, or the value the encoding
    /// cannot carry.
    pub fn render(&self) -> Result<String, EncodeError> {
        let mut fields = Map::new();
        // A schema 1 file is a sealed release's immutable history: it is
        // rendered as it stands, and no new file is written in it.
        let schema = match self.stamp {
            Stamp::V1 => 1,
            Stamp::V2 { .. } => SCHEMA,
        };
        fields.insert("schema".into(), json!(schema));
        fields.insert("component".into(), json!(self.written));
        fields.insert("path".into(), json!(self.path));
        fields.insert("id".into(), json!(self.id));
        fields.insert("line".into(), json!(self.line));
        fields.insert("version".into(), json!(self.version));
        fields.insert("channel".into(), json!(self.channel));
        fields.insert("release".into(), json!(self.release));
        fields.insert("promotes".into(), json!(self.promotes));
        fields.insert("bump".into(), json!(self.bump));
        fields.insert("reason".into(), json!(self.reason.as_str()));
        let changes: Vec<Value> = self
            .changes
            .iter()
            .map(|change| {
                json!({
                    "id": change.id,
                    "commits": change.commits,
                    "via": change.via,
                })
            })
            .collect();
        fields.insert("changes".into(), Value::Array(changes));
        fields.insert("heads".into(), json!(self.heads));
        fields.insert("rebuilt_at".into(), json!(self.rebuilt_at));
        if let Some(reason) = self.rebuilt_at_reason {
            fields.insert("rebuilt_at_reason".into(), json!(reason));
        }
        fields.insert("identity".into(), json!(self.identity));
        fields.insert("artifacts".into(), json!(self.artifacts));
        if let Stamp::V2 { evidence, .. } = &self.stamp {
            fields.insert("limits".into(), evidence.limits.clone());
            fields.insert("library".into(), evidence.library.clone());
            fields.insert("notes".into(), json!(evidence.notes));
            fields.insert("evidence".into(), json!(evidence.digest));
        }
        pretty(&Value::Object(fields))
    }
}
