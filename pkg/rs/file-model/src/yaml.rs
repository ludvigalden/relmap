//! YAML: the first document read into the value model (plain scalars
//! resolved as the YAML 1.2 core schema resolves them), and a renderer
//! in block style. YAML files are not edited in place: a file that
//! changes is rendered and formatted again.

use granit_parser::{Event, Parser, ScalarStyle, options};

use crate::json::quote;
use crate::value::{Value, float_text};

/// Reads the first document of a YAML stream. Anchors and aliases are
/// refused: an owned file is written without them.
pub fn read(text: &str) -> Result<Value, String> {
    Ok(documents(text, true)?
        .into_iter()
        .next()
        .unwrap_or(Value::Null))
}

/// Reads every document of a YAML stream, in order: what a file holds
/// is compared document by document, so a second document is never
/// overlooked.
pub fn read_all(text: &str) -> Result<Vec<Value>, String> {
    documents(text, false)
}

/// The documents of a stream: the first only when `first`.
fn documents(text: &str, first: bool) -> Result<Vec<Value>, String> {
    enum Open {
        Map(Vec<(String, Value)>, Option<String>),
        Seq(Vec<Value>),
    }
    fn attach(stack: &mut [Open], root: &mut Option<Value>, value: Value) -> Result<(), String> {
        match stack.last_mut() {
            None => {
                root.get_or_insert(value);
            }
            Some(Open::Seq(items)) => items.push(value),
            Some(Open::Map(members, pending)) => match pending.take() {
                Some(key) => {
                    if let Some(held) = members.iter_mut().find(|(name, _)| *name == key) {
                        held.1 = value;
                    } else {
                        members.push((key, value));
                    }
                }
                None => {
                    *pending = Some(match value {
                        Value::String(key) | Value::Datetime(key) => key,
                        Value::Array(_) | Value::Object(_) => {
                            return Err("a mapping key is a collection".to_owned());
                        }
                        other => other.scalar_text().unwrap_or_default(),
                    });
                }
            },
        }
        Ok(())
    }
    let options = options! {
        flow_nesting_limit: 64,
        block_nesting_limit: 64,
    };
    let mut stack: Vec<Open> = Vec::new();
    let mut root = None;
    let mut out = Vec::new();
    for next in Parser::new_from_str_with_options(text, options) {
        let (event, span) = next.map_err(|error| error.to_string())?;
        match event {
            Event::Alias(_) => {
                return Err(format!("line {}: aliases are not read", span.start.line()));
            }
            Event::Scalar(_, _, anchor, _)
            | Event::SequenceStart(_, anchor, _)
            | Event::MappingStart(_, anchor, _)
                if anchor != 0 =>
            {
                return Err(format!("line {}: anchors are not read", span.start.line()));
            }
            Event::Scalar(value, style, _, tag) => {
                let typed = if style == ScalarStyle::Plain && tag.is_none() {
                    resolve(&value)
                } else {
                    Value::String(value.into_owned())
                };
                attach(&mut stack, &mut root, typed)?;
            }
            Event::SequenceStart(..) => stack.push(Open::Seq(Vec::new())),
            Event::MappingStart(..) => stack.push(Open::Map(Vec::new(), None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let value = match stack.pop() {
                    Some(Open::Seq(items)) => Value::Array(items),
                    Some(Open::Map(members, _)) => Value::Object(members),
                    None => return Err("a collection closes that never opened".to_owned()),
                };
                attach(&mut stack, &mut root, value)?;
            }
            Event::DocumentEnd => {
                out.push(root.take().unwrap_or(Value::Null));
                if first {
                    break;
                }
            }
            _ => {}
        }
    }
    if let Some(value) = root {
        out.push(value);
    }
    Ok(out)
}

/// A plain scalar as the core schema reads it.
fn resolve(text: &str) -> Value {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => {
            return Value::Float(f64::INFINITY);
        }
        "-.inf" | "-.Inf" | "-.INF" => return Value::Float(f64::NEG_INFINITY),
        ".nan" | ".NaN" | ".NAN" => return Value::Float(f64::NAN),
        _ => {}
    }
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
        && let Ok(number) = text.parse::<i64>()
    {
        return Value::Integer(number);
    }
    if let Some(hex) = text.strip_prefix("0x")
        && let Ok(number) = i64::from_str_radix(hex, 16)
    {
        return Value::Integer(number);
    }
    if let Some(octal) = text.strip_prefix("0o")
        && let Ok(number) = i64::from_str_radix(octal, 8)
    {
        return Value::Integer(number);
    }
    let float_like = digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && digits.chars().any(|c| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if float_like && let Ok(number) = text.parse::<f64>() {
        return Value::Float(number);
    }
    Value::String(text.to_owned())
}

/// Whether a string must be quoted to read back as the same string.
fn needs_quotes(text: &str) -> bool {
    if text.is_empty() || text.trim() != text {
        return true;
    }
    if !matches!(resolve(text), Value::String(_)) {
        return true;
    }
    let first = text.chars().next().expect("not empty");
    if "-?:,[]{}#&*!|>'\"%@`".contains(first) {
        return true;
    }
    text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || text.chars().any(|c| c.is_control())
        || matches!(
            text,
            "y" | "Y"
                | "yes"
                | "Yes"
                | "YES"
                | "n"
                | "N"
                | "no"
                | "No"
                | "NO"
                | "on"
                | "On"
                | "ON"
                | "off"
                | "Off"
                | "OFF"
        )
}

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) if number.is_nan() => ".nan".to_owned(),
        Value::Float(number) if number.is_infinite() => {
            if *number > 0.0 {
                ".inf".to_owned()
            } else {
                "-.inf".to_owned()
            }
        }
        Value::Float(number) => float_text(*number),
        Value::String(text) | Value::Datetime(text) => {
            if needs_quotes(text) {
                quote(text)
            } else {
                text.clone()
            }
        }
        Value::Array(_) | Value::Object(_) => unreachable!("not a scalar"),
    }
}

/// `value` as a YAML document in block style, two spaces a level,
/// after the document start marker linters ask for by default.
pub fn render(value: &Value) -> String {
    let mut out = String::from("---\n");
    match value {
        Value::Object(members) if !members.is_empty() => write_members(&mut out, members, 0),
        Value::Array(items) if !items.is_empty() => write_items(&mut out, items, 0),
        other => {
            out.push_str(&inline(other));
            out.push('\n');
        }
    }
    out
}

fn key(text: &str) -> String {
    if needs_quotes(text) {
        quote(text)
    } else {
        text.to_owned()
    }
}

/// An empty collection or a scalar, on one line.
fn inline(value: &Value) -> String {
    match value {
        Value::Array(_) => "[]".to_owned(),
        Value::Object(_) => "{}".to_owned(),
        other => scalar(other),
    }
}

fn nested(value: &Value) -> bool {
    match value {
        Value::Array(items) => !items.is_empty(),
        Value::Object(members) => !members.is_empty(),
        _ => false,
    }
}

fn write_members(out: &mut String, members: &[(String, Value)], depth: usize) {
    let indent = "  ".repeat(depth);
    for (name, value) in members {
        out.push_str(&indent);
        out.push_str(&key(name));
        out.push(':');
        match value {
            Value::Object(inner) if !inner.is_empty() => {
                out.push('\n');
                write_members(out, inner, depth + 1);
            }
            Value::Array(items) if !items.is_empty() => {
                out.push('\n');
                write_items(out, items, depth + 1);
            }
            other => {
                out.push(' ');
                out.push_str(&inline(other));
                out.push('\n');
            }
        }
    }
}

fn write_items(out: &mut String, items: &[Value], depth: usize) {
    let indent = "  ".repeat(depth);
    for item in items {
        out.push_str(&indent);
        out.push('-');
        match item {
            Value::Object(members) if !members.is_empty() => {
                // The first member on the dash's line, the rest under it.
                let mut first = String::new();
                write_members(&mut first, &members[..1], depth + 1);
                out.push(' ');
                out.push_str(first.trim_start());
                write_members(out, &members[1..], depth + 1);
            }
            value if nested(value) => {
                out.push('\n');
                if let Value::Array(inner) = value {
                    write_items(out, inner, depth + 1);
                }
            }
            other => {
                out.push(' ');
                out.push_str(&inline(other));
                out.push('\n');
            }
        }
    }
}
