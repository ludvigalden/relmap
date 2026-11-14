//! INI: `key = value` lines, optionally under `[section]` headers, with
//! `#` and `;` comments. Its values are text: the value model holds
//! every one as a string, the keys before the first section at the top
//! and each section as an object of its own.

use crate::value::Value;

/// Reads an INI document. A section written twice is one section.
pub fn read(text: &str) -> Result<Value, String> {
    let mut root = Value::object();
    let mut section: Option<String> = None;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let Some(name) = rest.strip_suffix(']') else {
                return Err(format!(
                    "line {}: a section header does not close",
                    number + 1
                ));
            };
            let name = name.trim().to_owned();
            if root.member(&name).is_none() {
                root.insert(&name, Value::object());
            } else if !matches!(root.member(&name), Some(Value::Object(_))) {
                return Err(format!(
                    "line {}: [{name}] repeats a key's name",
                    number + 1
                ));
            }
            section = Some(name);
            continue;
        }
        let Some(split) = line.find(['=', ':']) else {
            return Err(format!(
                "line {}: {line:?} is neither a section nor key = value",
                number + 1
            ));
        };
        let key = line[..split].trim().to_owned();
        let value = Value::String(line[split + 1..].trim().to_owned());
        match &section {
            None => root.insert(&key, value),
            Some(name) => {
                if let Some(held) = root.member_mut(name) {
                    held.insert(&key, value);
                }
            }
        }
    }
    Ok(root)
}

/// The value with every scalar as the text an INI file holds.
pub fn normalize(value: &Value) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .map(|(key, value)| (key.clone(), normalize(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
        scalar => Value::String(scalar.scalar_text().unwrap_or_default()),
    }
}

/// `value` as an INI document: its scalar members first, then a section
/// per object member, a blank line between sections.
pub fn render(value: &Value) -> Result<String, String> {
    let Value::Object(members) = value else {
        return Err(format!(
            "an INI document is a set of keys, not {}",
            value.kind()
        ));
    };
    let mut out = String::new();
    for (key, value) in members {
        match value {
            Value::Object(_) => {}
            Value::Array(_) => return Err(format!("INI has no arrays, which {key} holds")),
            scalar => {
                out.push_str(&format!(
                    "{key} = {}\n",
                    scalar.scalar_text().unwrap_or_default()
                ));
            }
        }
    }
    for (name, value) in members {
        let Value::Object(inner) = value else {
            continue;
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[{name}]\n"));
        for (key, value) in inner {
            match value {
                Value::Object(_) | Value::Array(_) => {
                    return Err(format!(
                        "INI nests no deeper than a section, which [{name}] {key} does"
                    ));
                }
                scalar => out.push_str(&format!(
                    "{key} = {}\n",
                    scalar.scalar_text().unwrap_or_default()
                )),
            }
        }
    }
    Ok(out)
}
