//! Writing a version into a version file: only the value the file's
//! `toml=`, `json=`, `plist=` or `assign=` argument names changes, and
//! every other byte (comments, layout, quoting) stays as it was.

use std::path::Path;

use map_kdl::types::VersionFile;

/// `bytes`, the manifest's content, with the version `file` names set to
/// `version`.
pub(super) fn with_version(
    manifest: &Path,
    bytes: &[u8],
    file: &VersionFile,
    version: &str,
) -> Result<Vec<u8>, String> {
    if let Some(path) = file.plist.as_deref() {
        return super::plist::with_string(bytes, path, version)
            .map_err(|reason| format!("{} {reason}", manifest.display()));
    }
    if let Some(pointer) = file.yaml.as_deref() {
        return Err(format!(
            "relmap writes no YAML version file; set {pointer} to {version} by hand"
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let written = if let Some(key) = file.assign.as_deref() {
        assigned(text, key, version)
            .ok_or_else(|| format!("{} assigns nothing to {key}", manifest.display()))?
    } else if let Some(query) = file.toml.as_deref() {
        toml(text, query, version).map_err(|reason| format!("{} {reason}", manifest.display()))?
    } else if let Some(query) = file.json.as_deref() {
        json(text, query, version).map_err(|reason| format!("{} {reason}", manifest.display()))?
    } else {
        return Err(format!("{} names no version pointer", manifest.display()));
    };
    Ok(written.into_bytes())
}

/// The keys of a `toml=` or `json=` query: dotted keys or a pointer,
/// read alike.
fn segments(query: &str) -> Vec<String> {
    query
        .trim_start_matches('/')
        .split(['.', '/'])
        .map(|segment| segment.replace("~1", "/").replace("~0", "~"))
        .collect()
}

/// A TOML document with the string at the dotted keys of `query` set to
/// `version`, its comments and layout kept.
fn toml(text: &str, query: &str, version: &str) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| format!("is not TOML: {error}"))?;
    let mut item = document.as_item_mut();
    for segment in segments(query) {
        item = item
            .get_mut(segment.as_str())
            .ok_or_else(|| format!("holds nothing at {query}"))?;
    }
    let Some(value) = item.as_value_mut().filter(|value| value.is_str()) else {
        return Err(format!("holds no string at {query}"));
    };
    set_string(value, version);
    Ok(document.to_string())
}

/// Replace a TOML string value, keeping the space and comments around
/// it.
pub(super) fn set_string(value: &mut toml_edit::Value, text: &str) {
    let decor = value.decor().clone();
    *value = toml_edit::Value::from(text);
    *value.decor_mut() = decor;
}

/// A JSON document with the string at the pointer `query` set to
/// `version`; only that string's bytes change.
fn json(text: &str, query: &str, version: &str) -> Result<String, String> {
    use file_model::json::Kind;
    let root = file_model::json::parse(text).map_err(|error| format!("is not JSON: {error}"))?;
    let mut node = &root;
    for segment in segments(query) {
        node = match &node.kind {
            // A repeated key: the last one stands, as JSON readers take
            // it.
            Kind::Object(members) => members
                .iter()
                .rev()
                .find(|member| member.key == segment)
                .map(|member| &member.value),
            Kind::Array(items) => segment.parse::<usize>().ok().and_then(|at| items.get(at)),
            Kind::Scalar(_) => None,
        }
        .ok_or_else(|| format!("holds nothing at {query}"))?;
    }
    if !matches!(node.kind, Kind::Scalar(file_model::Value::String(_))) {
        return Err(format!("holds no string at {query}"));
    }
    Ok(format!(
        "{}{}{}",
        &text[..node.start],
        file_model::json::quote(version),
        &text[node.end..]
    ))
}

/// `text` with the first line that assigns `key` (as the reader finds
/// it: not a `//` or `#` comment) given `version`, its quotes and the
/// rest of the line kept.
fn assigned(text: &str, key: &str, version: &str) -> Option<String> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start();
        if trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }
        let Some(after_key) = trimmed.strip_prefix(key) else {
            continue;
        };
        let Some(after_equals) = after_key.trim_start_matches([' ', '\t']).strip_prefix('=') else {
            continue;
        };
        let value = after_equals.trim();
        // Where the value lies in the line, without the space around it
        // and one pair of surrounding quotes.
        let value_start = body.len() - after_equals.trim_start().len();
        let mut span = value_start..value_start + value.len();
        if value.len() >= 2
            && ['"', '\'']
                .into_iter()
                .any(|quote| value.starts_with(quote) && value.ends_with(quote))
        {
            span = span.start + 1..span.end - 1;
        }
        return Some(format!(
            "{}{version}{}",
            &text[..start + span.start],
            &text[start + span.end..]
        ));
    }
    None
}
