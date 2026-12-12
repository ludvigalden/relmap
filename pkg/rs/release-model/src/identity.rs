//! A version's identity: what was released, never which commits carry
//! it. A seal, a deferral or a corrected commit ref leaves it unchanged.

use changelog_kdl::types::{Change, Release};
use serde_json::{Map, Value, json};

/// The domain every identity hash is taken in.
const IDENTITY_DOMAIN: &str = "relmap version identity v1";

/// The domain each included change's content hash is taken in.
const CHANGE_DOMAIN: &str = "relmap change content v1";

/// The identity of `component`'s file of `release`: a hash over the
/// release record without its seal, deferrals and built digest, each
/// carried change by id with the hash of its content without its commit
/// refs, the artifact names, and the bump.
pub(crate) fn identity(
    component: &str,
    release: &Release,
    changes: &[(&str, Option<&Change>)],
    artifacts: &[String],
    bump: &str,
) -> String {
    let mut record = serde_json::to_value(release).unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut record {
        fields.remove("sealed");
        fields.remove("yanked");
        fields.remove("deferrals");
        // The built digest is evidence of what was built, not content.
        fields.remove("built");
    }
    let mut changes: Vec<Value> = changes
        .iter()
        .map(|(id, change)| {
            let mut content = change
                .map(|change| serde_json::to_value(change).unwrap_or(Value::Null))
                .unwrap_or(Value::Null);
            if let Value::Object(fields) = &mut content {
                fields.remove("commits");
            }
            json!([id, hashed(CHANGE_DOMAIN, &content)])
        })
        .collect();
    changes.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    let mut artifacts = artifacts.to_vec();
    artifacts.sort();
    let input = json!({
        "component": component,
        "release": record,
        "changes": changes,
        "artifacts": artifacts,
        "bump": bump,
    });
    hashed(IDENTITY_DOMAIN, &input)
}

/// `blake3:` and the hash, in `domain`, of `value`'s canonical bytes.
pub(crate) fn hashed(domain: &str, value: &Value) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain.as_bytes());
    hasher.update(&[0]);
    hasher.update(canonical(value).to_string().as_bytes());
    format!("blake3:{}", hasher.finalize().to_hex())
}

/// `value` with every object's keys in byte order, however the JSON
/// map keeps them.
pub(crate) fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort();
            let mut sorted = Map::new();
            for key in keys {
                sorted.insert(key.clone(), canonical(&fields[key]));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}
