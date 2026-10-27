//! The `json FILE` expectation: stdout and the expected file each hold
//! one JSON document, compared structurally. Objects are maps, so key
//! order does not matter; arrays are sequences, so element order does.

use std::path::Path;

use serde_json::Value;

/// `Ok` when `stdout` is the document `expected` holds; otherwise the
/// JSON pointer of the first difference and both values there.
pub(crate) fn matches(stdout: &str, expected: &Path) -> Result<(), String> {
    let want = load(expected)?;
    let got = parse(stdout, "stdout")?;
    difference(&got, &want, String::new())
}

/// `Ok` when the value `pointer` selects in `stdout` equals the value
/// the same pointer selects in `expected`; one pointer, two documents,
/// so an expected file can carry more than the run answers.
pub(crate) fn matches_at(stdout: &str, expected: &Path, pointer: &str) -> Result<(), String> {
    let document = load(expected)?;
    let named = expected.display().to_string();
    let want = at(&document, pointer, &named)?;
    let answer = parse(stdout, "stdout")?;
    let got = at(&answer, pointer, "stdout")?;
    difference(got, want, format!("/{}", pointer.trim_start_matches('/')))
}

/// The JSON document `expected` holds.
fn load(expected: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(expected)
        .map_err(|error| format!("cannot read {}: {error}", expected.display()))?;
    parse(&text, &expected.display().to_string())
}

/// `text` as one JSON document, or why it is none.
fn parse(text: &str, named: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("{named} is not JSON: {error}"))
}

/// The value `pointer` selects in `document`.
fn at<'a>(document: &'a Value, pointer: &str, named: &str) -> Result<&'a Value, String> {
    document
        .pointer(pointer)
        .ok_or_else(|| format!("{named} holds nothing at {pointer}"))
}

/// The first difference of two values, walking them alike.
fn difference(got: &Value, want: &Value, at: String) -> Result<(), String> {
    match first_difference(got, want, at) {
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
