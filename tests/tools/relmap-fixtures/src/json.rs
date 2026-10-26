//! The `json FILE` expectation: stdout and the expected file each hold
//! one JSON document, compared structurally. Objects are maps, so key
//! order does not matter; arrays are sequences, so element order does.

use std::path::Path;

use serde_json::Value;

/// `Ok` when `stdout` is the document `expected` holds; otherwise the
/// JSON pointer of the first difference and both values there.
pub(crate) fn matches(stdout: &str, expected: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(expected)
        .map_err(|error| format!("cannot read {}: {error}", expected.display()))?;
    let want: Value = serde_json::from_str(&text)
        .map_err(|error| format!("{} is not JSON: {error}", expected.display()))?;
    let got: Value =
        serde_json::from_str(stdout).map_err(|error| format!("stdout is not JSON: {error}"))?;
    match first_difference(&got, &want, String::new()) {
        None => Ok(()),
        Some((at, got, want)) => Err(format!(
            "at {} found {got}, expected {want}",
            if at.is_empty() { "/" } else { &at }
        )),
    }
}

/// The pointer of the first place `got` and `want` differ, walking
/// object keys in sorted order, with the two values found there.
fn first_difference(got: &Value, want: &Value, at: String) -> Option<(String, String, String)> {
    let shown =
        |value: Option<&Value>| value.map_or_else(|| "nothing".to_owned(), Value::to_string);
    match (got, want) {
        (Value::Object(got), Value::Object(want)) => {
            let mut keys: Vec<&String> = got.keys().chain(want.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter().find_map(|key| {
                let here = format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (got.get(key), want.get(key)) {
                    (Some(got), Some(want)) => first_difference(got, want, here),
                    (got, want) => Some((here, shown(got), shown(want))),
                }
            })
        }
        (Value::Array(got), Value::Array(want)) => {
            (0..got.len().max(want.len())).find_map(|index| {
                let here = format!("{at}/{index}");
                match (got.get(index), want.get(index)) {
                    (Some(got), Some(want)) => first_difference(got, want, here),
                    (got, want) => Some((here, shown(got), shown(want))),
                }
            })
        }
        _ if got == want => None,
        _ => Some((at, got.to_string(), want.to_string())),
    }
}
