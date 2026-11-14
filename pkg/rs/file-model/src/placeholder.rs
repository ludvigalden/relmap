//! Placeholders. In a structured file they are expanded only inside
//! string values, as `{ROOT.NAME}`, so the braces of JSON and TOML need
//! no escaping; a string that is exactly one style placeholder
//! expanding to a number or a boolean becomes that type. In `text` and `lines` files
//! they are written `{%ROOT.NAME%}`, so code braces stay literal.

use crate::value::Value;

/// The roots a placeholder may start with; anything else in braces is
/// text.
pub const ROOTS: &[&str] = &[
    "style",
    "var",
    "tool",
    "unit",
    "workspace",
    "to-root",
    "repo",
];

/// What a placeholder's name expands to, or why it cannot: `Err` when
/// the name is not one its place knows.
pub trait Resolve {
    fn resolve(&self, name: &str) -> Result<String, String>;
}

fn is_name(name: &str) -> bool {
    let root = name.split('.').next().unwrap_or_default();
    ROOTS.contains(&root)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Every `{NAME}` in `text` whose root is a placeholder root, with its
/// span.
pub fn find(text: &str) -> Vec<(usize, usize, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find('{') {
        let start = at + open;
        let Some(close) = text[start + 1..].find(['}', '{']) else {
            break;
        };
        let end = start + 1 + close;
        if text.as_bytes()[end] == b'{' {
            at = end;
            continue;
        }
        let name = &text[start + 1..end];
        if is_name(name) {
            found.push((start, end + 1, name));
        }
        at = end + 1;
    }
    found
}

/// Every `{%NAME%}` in `text`, with its span.
pub fn find_template(text: &str) -> Vec<(usize, usize, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find("{%") {
        let start = at + open;
        let Some(close) = text[start + 2..].find("%}") else {
            break;
        };
        let end = start + 2 + close;
        found.push((start, end + 2, text[start + 2..end].trim()));
        at = end + 2;
    }
    found
}

/// The string `text` with its placeholders expanded; a string that is
/// exactly one placeholder may become a number or a boolean.
pub fn expand_string(text: &str, resolver: &dyn Resolve) -> Result<Value, String> {
    let found = find(text);
    if found.is_empty() {
        return Ok(Value::String(text.to_owned()));
    }
    if let [(0, end, name)] = found.as_slice()
        && *end == text.len()
    {
        let expanded = resolver.resolve(name)?;
        // Only a style value is a number or a boolean: a variable read
        // from a manifest, a version or a path is text, whatever it
        // looks like (an edition of 2024 is "2024").
        if !name.starts_with("style.") {
            return Ok(Value::String(expanded));
        }
        return Ok(typed(&expanded));
    }
    let mut out = String::new();
    let mut at = 0;
    for (start, end, name) in found {
        out.push_str(&text[at..start]);
        out.push_str(&resolver.resolve(name)?);
        at = end;
    }
    out.push_str(&text[at..]);
    Ok(Value::String(out))
}

/// A number or a boolean where the text spells one exactly.
fn typed(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => {
            let digits = text.strip_prefix('-').unwrap_or(text);
            if !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
                && let Ok(number) = text.parse::<i64>()
            {
                return Value::Integer(number);
            }
            Value::String(text.to_owned())
        }
    }
}

/// Every string value of `value` expanded.
pub fn expand_value(value: &mut Value, resolver: &dyn Resolve) -> Result<(), String> {
    value.strings_mut(&mut |held| {
        if let Value::String(text) = held {
            *held = expand_string(text, resolver)?;
        }
        Ok(())
    })
}

/// `text` with its `{%NAME%}` placeholders expanded.
pub fn expand_template(text: &str, resolver: &dyn Resolve) -> Result<String, String> {
    let mut out = String::new();
    let mut at = 0;
    for (start, end, name) in find_template(text) {
        out.push_str(&text[at..start]);
        out.push_str(&resolver.resolve(name)?);
        at = end;
    }
    out.push_str(&text[at..]);
    Ok(out)
}

/// The placeholder names a value's strings hold.
pub fn names_in_value(value: &Value) -> Vec<String> {
    let mut names = Vec::new();
    let mut copy = value.clone();
    let _ = copy.strings_mut(&mut |held| {
        if let Value::String(text) = held {
            names.extend(find(text).into_iter().map(|(_, _, name)| name.to_owned()));
        }
        Ok(())
    });
    names
}
