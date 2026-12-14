//! The `records FILE` expectation: stdout's JSON lines against the
//! file's, record by record. Durations, the case's place, scratch names,
//! store keys, platforms, work-copy keys and the host's own programs
//! vary, so are levelled first.

use std::path::Path;

use serde_json::Value;

/// Where a case ran: its composed tree, and the directory that holds
/// the tree, the case's home and its temporary files.
pub(crate) struct Places<'a> {
    pub(crate) tree: &'a Path,
    pub(crate) case: &'a Path,
    /// Write the levelled records to the expected file instead of
    /// comparing.
    pub(crate) bless: bool,
    /// An in-history case's commits, fixture hash to real: what a file
    /// the run wrote names is mapped back before it is compared.
    pub(crate) history: Option<&'a std::collections::BTreeMap<String, String>>,
}

/// The text after the first run of ASCII digits (and `-`) at `at`.
fn skip_number(text: &str) -> &str {
    text.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '-')
}

/// `text` with every `marker<digits…>` run cut down to the marker.
fn level_numbered(text: &str, marker: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(marker) {
        out.push_str(&rest[..at + marker.len()]);
        rest = skip_number(&rest[at + marker.len()..]);
    }
    out.push_str(rest);
    out
}

/// `text` with every `marker<hex…>` run cut down to the marker and `*`.
fn level_hex(text: &str, marker: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(marker) {
        out.push_str(&rest[..at + marker.len()]);
        let after = &rest[at + marker.len()..];
        let hex = after.trim_start_matches(|ch: char| ch.is_ascii_hexdigit());
        if hex.len() != after.len() {
            out.push('*');
        }
        rest = hex;
    }
    out.push_str(rest);
    out
}

/// `text` with the platform and the key of every store entry it names
/// (`store/v1/entries/TOOL/VERSION/PLATFORM/KEY`) cut down to `*`: both
/// follow the machine the case runs on.
fn level_entries(text: &str) -> String {
    const MARKER: &str = "store/v1/entries/";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARKER) {
        let (before, after) = rest.split_at(at + MARKER.len());
        out.push_str(before);
        let mut parts = after.splitn(5, '/');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(tool), Some(version), Some(_), Some(_)) => {
                out.push_str(&format!("{tool}/{version}/*/*"));
                rest = parts.next().map_or("", |tail| {
                    out.push('/');
                    tail
                });
            }
            _ => rest = after,
        }
    }
    out.push_str(rest);
    out
}

fn level_text(text: &str, places: &Places<'_>) -> String {
    let canonical = |path: &Path| {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .into_owned()
    };
    let mut text = text.to_owned();
    for (path, name) in [(places.tree, "%tree%"), (places.case, "%case%")] {
        text = text.replace(&canonical(path), name);
        text = text.replace(&path.to_string_lossy().into_owned(), name);
    }
    let text = level_numbered(&text, "relmap-scratch-");
    let text = level_numbered(&text, "/run-");
    // A work copy's place: keyed by its checkout and its group.
    let text = level_hex(&text, "relmap/work/");
    let text = level_hex(&text, "relmap/work/*/");
    let text = level_entries(&text);
    level_hex(&text, "store:")
}

/// A provenance naming a host program outside the case
/// (`host:/usr/bin/python3`) with its path and version cut to `*`: both
/// are the machine's. One on the case's PATH (`host:%case%/bin/…`)
/// keeps both.
fn level_host_program(
    mut members: serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let outside = members
        .get("binary")
        .and_then(Value::as_str)
        .and_then(|binary| binary.strip_prefix("host:"))
        .is_some_and(|path| path.starts_with('/'));
    if outside {
        members.insert("binary".to_owned(), Value::String("host:*".to_owned()));
        if members.contains_key("version") {
            members.insert("version".to_owned(), Value::String("*".to_owned()));
        }
    }
    members
}

/// A record with what varies between runs levelled.
fn level(value: Value, places: &Places<'_>) -> Value {
    match value {
        Value::String(text) => Value::String(level_text(&text, places)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| level(item, places)).collect())
        }
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .filter(|(key, _)| key != "seconds")
                .map(|(key, value)| match (key.as_str(), value) {
                    // A store entry's key and the platform it was built
                    // for, as the tools records give them.
                    ("key" | "platform", Value::String(_)) => (key, Value::String("*".to_owned())),
                    ("provenance", Value::Object(members)) => {
                        let levelled = level(Value::Object(members), places);
                        match levelled {
                            Value::Object(members) => {
                                (key, Value::Object(level_host_program(members)))
                            }
                            other => (key, other),
                        }
                    }
                    (_, value) => (key, level(value, places)),
                })
                .collect(),
        ),
        other => other,
    }
}

fn lines(text: &str, named: &str, places: &Places<'_>) -> Result<Vec<Value>, String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| {
            serde_json::from_str::<Value>(line)
                .map(|value| level(value, places))
                .map_err(|error| format!("line {} of {named} is not JSON: {error}", index + 1))
        })
        .collect()
}

/// `Ok` when `stdout` holds the records `expected` holds, in order.
pub(crate) fn matches(stdout: &str, expected: &Path, places: &Places<'_>) -> Result<(), String> {
    if places.bless {
        let mut text = String::new();
        for record in lines(stdout, "stdout", places)? {
            text.push_str(&record.to_string());
            text.push('\n');
        }
        if let Some(parent) = expected.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        return std::fs::write(expected, text)
            .map_err(|error| format!("cannot write {}: {error}", expected.display()));
    }
    let text = std::fs::read_to_string(expected)
        .map_err(|error| format!("cannot read {}: {error}", expected.display()))?;
    let want = lines(&text, &expected.display().to_string(), places)?;
    let got = lines(stdout, "stdout", places)?;
    for (index, (got, want)) in got.iter().zip(&want).enumerate() {
        if got != want {
            return Err(format!("record {} is {got}, expected {want}", index + 1));
        }
    }
    if got.len() != want.len() {
        return Err(format!(
            "{} record(s), expected {}; the levelled records are:\n{}",
            got.len(),
            want.len(),
            got.iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    Ok(())
}
