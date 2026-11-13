//! Paths into JSON documents: keys joined by dots, `[*]` every element,
//! `[N]` one element, `[key=value]` the elements whose key equals the
//! value, `[key]` those whose key is truthy. A path is split into its
//! segments before placeholders are bound, so a placeholder is one key
//! whatever it holds (`{version}.shasum` reads the key `0.13.0`).

use serde_json::Value;

use crate::template::Template;

/// A value as text.
pub(crate) fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// The segments of a path: keys, and bracketed selectors with their
/// brackets.
pub(crate) fn segments(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for c in path.chars() {
        match c {
            '[' if depth == 0 => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
                depth += 1;
                current.push(c);
            }
            ']' if depth == 1 => {
                current.push(c);
                out.push(std::mem::take(&mut current));
                depth = 0;
            }
            '.' if depth == 0 => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The segments of a path template, each bound by `lookup`.
pub(crate) fn bound(
    path: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    segments(path)
        .iter()
        .map(|segment| Template::parse(segment)?.finish(lookup))
        .collect()
}

/// A path that ends in a value of each record: the records (through
/// the last `[*]`), and the value's path inside each.
pub(crate) fn split_records(path: &str) -> (String, String) {
    match path.rfind("[*]") {
        Some(at) => (
            path[..at + 3].to_owned(),
            path[at + 3..].trim_start_matches('.').to_owned(),
        ),
        None => (String::new(), path.to_owned()),
    }
}

/// Every value at a path; `null` counts as absent. An empty path is
/// the document itself.
pub(crate) fn eval<'a>(value: &'a Value, path: &[String]) -> Vec<&'a Value> {
    let mut current: Vec<&Value> = vec![value];
    for step in path {
        let mut next: Vec<&Value> = Vec::new();
        if let Some(inner) = step.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            for value in current {
                let items: Vec<&Value> = match value {
                    Value::Array(items) => items.iter().collect(),
                    Value::Object(fields) if inner == "*" => fields.values().collect(),
                    other => vec![other],
                };
                if let Ok(index) = inner.parse::<usize>() {
                    if let Value::Array(items) = value
                        && let Some(item) = items.get(index)
                    {
                        next.push(item);
                    }
                    continue;
                }
                for item in items {
                    let keep = if inner == "*" {
                        true
                    } else if let Some((key, wanted)) = inner.split_once('=') {
                        item.get(key).is_some_and(|found| text(found) == wanted)
                    } else {
                        item.get(inner).is_some_and(truthy)
                    };
                    if keep {
                        next.push(item);
                    }
                }
            }
        } else {
            for value in current {
                if let Some(found) = value.get(step.as_str())
                    && !found.is_null()
                {
                    next.push(found);
                }
            }
        }
        current = next;
    }
    current
}
