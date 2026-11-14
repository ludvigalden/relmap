//! Operations on the values of a structured document: an RFC 7386
//! merge patch, and `set`, `delete`, `append` and `remove` at an RFC
//! 6901 pointer. A JSON or TOML document is read into one value model
//! (JSON's), changed, and written back in its own format.
//!
//! The operations are the ones an owned file's `configure` block and a
//! work copy's `edit` share; nothing here reads or writes a file.

use serde_json::{Map, Value};

/// One operation, in the order written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Objects merge, `null` deletes, any other value replaces.
    Merge(Value),
    Set(String, Value),
    Delete(String),
    /// Array elements added, each one that is not already there.
    Append(String, Vec<Value>),
    /// Every element equal to one of the values removed.
    Remove(String, Vec<Value>),
}

/// The formats a document is read and written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocFormat {
    Json,
    Toml,
}

impl DocFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            DocFormat::Json => "json",
            DocFormat::Toml => "toml",
        }
    }
}

/// The value a document holds.
pub fn read(format: DocFormat, text: &str) -> Result<Value, String> {
    match format {
        DocFormat::Json => serde_json::from_str(text).map_err(|error| error.to_string()),
        DocFormat::Toml => text
            .parse::<toml::Table>()
            .map(|table| from_toml(toml::Value::Table(table)))
            .map_err(|error| error.to_string().trim().to_owned()),
    }
}

/// The document text of a value: JSON indented by two spaces, TOML with
/// one table header per nested table. A TOML document must be a table.
pub fn write(format: DocFormat, value: &Value) -> Result<String, String> {
    match format {
        DocFormat::Json => serde_json::to_string_pretty(value)
            .map(|mut text| {
                text.push('\n');
                text
            })
            .map_err(|error| error.to_string()),
        DocFormat::Toml => match value {
            Value::Object(table) => {
                let mut out = String::new();
                toml_table(&mut out, &[], table);
                Ok(out)
            }
            _ => Err("a TOML document is a table".to_owned()),
        },
    }
}

fn from_toml(value: toml::Value) -> Value {
    match value {
        toml::Value::String(text) => Value::String(text),
        toml::Value::Integer(number) => Value::from(number),
        toml::Value::Float(number) => {
            serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
        }
        toml::Value::Boolean(flag) => Value::Bool(flag),
        toml::Value::Datetime(stamp) => Value::String(stamp.to_string()),
        toml::Value::Array(items) => Value::Array(items.into_iter().map(from_toml).collect()),
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, value)| (key, from_toml(value)))
                .collect(),
        ),
    }
}

/// A number as written, as a value: its integer form where it has
/// one.
pub fn number(text: &str) -> Value {
    if let Ok(number) = text.parse::<i64>() {
        Value::from(number)
    } else {
        text.parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map_or_else(|| Value::String(text.to_owned()), Value::Number)
    }
}

/// The reference tokens of a pointer: `""` is the document, `/a/b` its
/// member `a`'s member `b`; `~1` is `/` and `~0` is `~`.
pub fn tokens(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(format!("pointer {pointer:?} does not start with /"));
    };
    Ok(rest
        .split('/')
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .collect())
}

/// The value at the tokens, made when `create` is set: missing members
/// become objects. A token that crosses a scalar, or an array index
/// that is out of range, is an error naming the pointer.
fn locate<'a>(
    root: &'a mut Value,
    tokens: &[String],
    pointer: &str,
    create: bool,
) -> Result<Option<&'a mut Value>, String> {
    let mut at = root;
    for token in tokens {
        at = match at {
            Value::Object(members) => {
                if !members.contains_key(token) {
                    if !create {
                        return Ok(None);
                    }
                    members.insert(token.clone(), Value::Object(Map::new()));
                }
                members.get_mut(token).expect("inserted above")
            }
            Value::Array(items) => {
                let index: usize = token.parse().map_err(|_| {
                    format!("pointer {pointer}: {token:?} is no index of the array it crosses")
                })?;
                let length = items.len();
                match items.get_mut(index) {
                    Some(item) => item,
                    None => {
                        return Err(format!(
                            "pointer {pointer}: index {index} is past the array's {length} element(s)"
                        ));
                    }
                }
            }
            _ => {
                return Err(format!(
                    "pointer {pointer} crosses a value that is neither an object nor an array"
                ));
            }
        };
    }
    Ok(Some(at))
}

/// RFC 7386: the patch merged into the target.
pub fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(members) = target else {
        return;
    };
    for (key, value) in patch {
        if value.is_null() {
            members.remove(key);
        } else {
            merge(
                members
                    .entry(key.clone())
                    .or_insert_with(|| Value::Object(Map::new())),
                value,
            );
        }
    }
}

/// Applies one operation to a document's value.
pub fn apply(document: &mut Value, op: &Op) -> Result<(), String> {
    match op {
        Op::Merge(patch) => {
            merge(document, patch);
            Ok(())
        }
        Op::Set(pointer, value) => {
            let tokens = tokens(pointer)?;
            let Some((last, parents)) = tokens.split_last() else {
                *document = value.clone();
                return Ok(());
            };
            let parent = locate(document, parents, pointer, true)?.expect("created");
            match parent {
                Value::Object(members) => {
                    members.insert(last.clone(), value.clone());
                    Ok(())
                }
                Value::Array(items) if last == "-" => {
                    items.push(value.clone());
                    Ok(())
                }
                Value::Array(items) => {
                    let index: usize = last
                        .parse()
                        .map_err(|_| format!("pointer {pointer}: {last:?} is no index"))?;
                    match items.get_mut(index) {
                        Some(item) => {
                            *item = value.clone();
                            Ok(())
                        }
                        None => Err(format!(
                            "pointer {pointer}: index {index} is past the end of the array"
                        )),
                    }
                }
                _ => Err(format!(
                    "pointer {pointer} crosses a value that is neither an object nor an array"
                )),
            }
        }
        Op::Delete(pointer) => {
            let tokens = tokens(pointer)?;
            let Some((last, parents)) = tokens.split_last() else {
                *document = Value::Null;
                return Ok(());
            };
            match locate(document, parents, pointer, false)? {
                Some(Value::Object(members)) => {
                    members.remove(last);
                    Ok(())
                }
                Some(Value::Array(items)) => {
                    if let Ok(index) = last.parse::<usize>()
                        && index < items.len()
                    {
                        items.remove(index);
                    }
                    Ok(())
                }
                Some(_) => Err(format!(
                    "pointer {pointer} crosses a value that is neither an object nor an array"
                )),
                None => Ok(()),
            }
        }
        Op::Append(pointer, values) => {
            let tokens = tokens(pointer)?;
            let target = locate(document, &tokens, pointer, true)?.expect("created");
            if target.as_object().is_some_and(Map::is_empty) {
                *target = Value::Array(Vec::new());
            }
            let Value::Array(items) = target else {
                return Err(format!("append {pointer}: the value there is no array"));
            };
            for value in values {
                if !items.contains(value) {
                    items.push(value.clone());
                }
            }
            Ok(())
        }
        Op::Remove(pointer, values) => {
            let tokens = tokens(pointer)?;
            match locate(document, &tokens, pointer, false)? {
                Some(Value::Array(items)) => {
                    items.retain(|item| !values.contains(item));
                    Ok(())
                }
                Some(_) => Err(format!("remove {pointer}: the value there is no array")),
                None => Ok(()),
            }
        }
    }
}

// ---- TOML text --------------------------------------------------------

fn toml_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
    if bare {
        key.to_owned()
    } else {
        toml_string(key)
    }
}

fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ch if (ch as u32) < 0x20 || ch as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn toml_inline(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                number.to_string()
            } else {
                let float = number.as_f64()?;
                let text = format!("{float:?}");
                if text.contains(['.', 'e', 'E']) || text.contains("inf") || text.contains("NaN") {
                    text
                } else {
                    format!("{text}.0")
                }
            }
        }
        Value::String(text) => toml_string(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(toml_inline).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(members) => {
            let parts: Vec<String> = members
                .iter()
                .filter_map(|(key, value)| {
                    toml_inline(value).map(|text| format!("{} = {text}", toml_key(key)))
                })
                .collect();
            if parts.is_empty() {
                "{}".to_owned()
            } else {
                format!("{{ {} }}", parts.join(", "))
            }
        }
    })
}

fn is_table_array(value: &Value) -> bool {
    matches!(value, Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_object))
}

fn toml_table(out: &mut String, path: &[String], table: &Map<String, Value>) {
    for (key, value) in table {
        if value.is_object() || is_table_array(value) {
            continue;
        }
        if let Some(text) = toml_inline(value) {
            out.push_str(&format!("{} = {text}\n", toml_key(key)));
        }
    }
    let header = |path: &[String]| -> String {
        path.iter()
            .map(|key| toml_key(key))
            .collect::<Vec<_>>()
            .join(".")
    };
    for (key, value) in table {
        let mut nested = path.to_vec();
        nested.push(key.clone());
        match value {
            Value::Object(members) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&format!("[{}]\n", header(&nested)));
                toml_table(out, &nested, members);
            }
            Value::Array(items) if is_table_array(value) => {
                for item in items {
                    if let Value::Object(members) = item {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&format!("[[{}]]\n", header(&nested)));
                        toml_table(out, &nested, members);
                    }
                }
            }
            _ => {}
        }
    }
}
