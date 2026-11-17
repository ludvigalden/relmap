//! The one JSON encoding relmap writes: byte-sorted keys, minimal
//! escaping, integers only, so key order never depends on how a JSON
//! map keeps its keys. NDJSON records are compact; documents are pretty.

use std::fmt::{self, Write as _};

use serde_json::Value;

/// A value the encoding cannot carry.
#[derive(Debug)]
#[non_exhaustive]
pub enum EncodeError {
    /// A number that is not an integer: exports carry no floating point.
    NotInteger(String),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInteger(number) => write!(f, "{number} is not an integer"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// `value` as one line: its encoding and a single LF.
pub fn line(value: &Value) -> Result<String, EncodeError> {
    let mut out = String::new();
    encode(value, None, &mut out)?;
    out.push('\n');
    Ok(out)
}

/// `value` as a document: two-space indentation, every scalar, key and
/// closing bracket on its own line, empty containers as `[]` and `{}`,
/// and a final LF.
pub fn pretty(value: &Value) -> Result<String, EncodeError> {
    let mut out = String::new();
    encode(value, Some(0), &mut out)?;
    out.push('\n');
    Ok(out)
}

/// The line break and indentation before an element at `depth`, or
/// nothing when the encoding is compact.
fn indent(depth: Option<usize>, out: &mut String) {
    if let Some(depth) = depth {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth * 2));
    }
}

/// `depth` is the nesting of `value` in a pretty encoding, `None` in a
/// compact one.
fn encode(value: &Value, depth: Option<usize>, out: &mut String) -> Result<(), EncodeError> {
    let inner = depth.map(|depth| depth + 1);
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if !(number.is_i64() || number.is_u64()) {
                return Err(EncodeError::NotInteger(number.to_string()));
            }
            out.push_str(&number.to_string());
        }
        Value::String(text) => string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                indent(inner, out);
                encode(item, inner, out)?;
            }
            if !items.is_empty() {
                indent(depth, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            out.push('{');
            for (at, key) in keys.into_iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                indent(inner, out);
                string(key, out);
                out.push(':');
                if depth.is_some() {
                    out.push(' ');
                }
                encode(&fields[key], inner, out)?;
            }
            if !fields.is_empty() {
                indent(depth, out);
            }
            out.push('}');
        }
    }
    Ok(())
}

fn string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            control if u32::from(control) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}
