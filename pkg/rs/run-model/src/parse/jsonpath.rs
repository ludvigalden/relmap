//! Field paths over JSON values: `a.b[*].c`, `[key]` (the element's
//! `key` is truthy) and `[key=value]`.

use serde_json::Value;

/// A value as the text parsers compare and report.
pub fn text(value: &Value) -> String {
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

fn steps(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = path;
    while !rest.is_empty() {
        if rest.starts_with('[') {
            let end = rest.find(']').map_or(rest.len(), |at| at + 1);
            out.push(&rest[..end]);
            rest = &rest[end..];
        } else if let Some(after) = rest.strip_prefix('.') {
            rest = after;
        } else {
            let end = rest.find(['.', '[', ']']).unwrap_or(rest.len());
            if end == 0 {
                rest = &rest[1..];
                continue;
            }
            out.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    out
}

/// Every value at a path. A final array is flattened one level; `null`
/// counts as absent.
pub fn eval<'a>(value: &'a Value, path: &str) -> Vec<&'a Value> {
    let mut current: Vec<&Value> = vec![value];
    for step in steps(path) {
        let mut next: Vec<&Value> = Vec::new();
        if let Some(inner) = step.strip_prefix('[') {
            let cond = inner.strip_suffix(']').unwrap_or(inner);
            for value in current {
                let items: Vec<&Value> = match value {
                    Value::Array(items) => items.iter().collect(),
                    other => vec![other],
                };
                for item in items {
                    let keep = if cond == "*" {
                        true
                    } else if let Some((key, wanted)) = cond.split_once('=') {
                        item.get(key).is_some_and(|found| text(found) == wanted)
                    } else {
                        item.get(cond).is_some_and(truthy)
                    };
                    if keep {
                        next.push(item);
                    }
                }
            }
        } else {
            for value in current {
                if let Some(found) = value.get(step)
                    && !found.is_null()
                {
                    next.push(found);
                }
            }
        }
        current = next;
    }
    let mut flat = Vec::new();
    for value in current {
        match value {
            Value::Array(items) => flat.extend(items.iter()),
            other => flat.push(other),
        }
    }
    flat
}

/// The values at a path, as text.
pub fn texts(value: &Value, path: &str) -> Vec<String> {
    // A field node written without a path (`rule default="build"`) reads
    // nothing from the record: only its default and rewrites apply.
    if path.is_empty() {
        return Vec::new();
    }
    eval(value, path).into_iter().map(text).collect()
}
