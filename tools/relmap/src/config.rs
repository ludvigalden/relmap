//! `relmap config`: the changelog configuration in effect, its layers
//! merged, with the layer each value was taken from.

use changelog_kdl::Value;
use changelog_model::{Setting, Settled};
use serde_json::{Map, Number, Value as Json, json};

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The fields that hold one entry per name; they are written as arrays
/// so the declaration order survives.
const KEYED: [&str; 4] = ["categories", "channels", "exemptions", "exempt-commits"];

pub(crate) fn run(session: &Session<'_>, json: bool) -> Exit {
    let settled = match session.settled() {
        Ok(settled) => settled,
        Err(failure) => return failure.into(),
    };
    if json {
        if let Err(exit) = vet::print_document(&document(settled)) {
            return exit;
        }
    } else {
        println!("layers [{}]", settled.layers().join(" "));
        println!("categories [{}]", settled.category_names().join(" "));
        println!("channels [{}]", settled.channel_names().join(" "));
        for setting in settled.settings() {
            println!(
                "set {} {} from {}",
                shown(setting.path()),
                scalar(setting.value()),
                setting.layer()
            );
        }
    }
    Exit::Clean
}

/// The configuration as one JSON document: its layers, each field, and
/// `from`, each value's configuration path with the layer it was taken
/// from. A path names keyed entries by name, not by their position in
/// the document's arrays.
fn document(settled: &Settled) -> Json {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    document.insert("query".into(), json!("config"));
    document.insert("layers".into(), json!(settled.layers()));
    if let Value::Map(fields) = settled.value() {
        for field in fields.iter().filter(|field| field.key != "layer") {
            let value = if KEYED.contains(&field.key.as_str()) {
                named(&field.value)
            } else {
                converted(&field.value)
            };
            document.insert(field.key.clone(), value);
        }
    }
    let from: Map<String, Json> = settled
        .settings()
        .map(|setting: Setting<'_>| (shown(setting.path()), json!(setting.layer())))
        .collect();
    document.insert("from".into(), Json::Object(from));
    Json::Object(document)
}

/// A keyed map as an array of its entries in order, each with its key
/// as `name`.
fn named(value: &Value) -> Json {
    match value {
        Value::Map(entries) => Json::Array(
            entries
                .iter()
                .map(|entry| {
                    let mut object = Map::new();
                    object.insert("name".into(), json!(entry.key));
                    match converted(&entry.value) {
                        Json::Object(fields) => object.extend(fields),
                        other => {
                            object.insert("value".into(), other);
                        }
                    }
                    Json::Object(object)
                })
                .collect(),
        ),
        other => converted(other),
    }
}

fn converted(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(flag) => Json::Bool(*flag),
        Value::Number(text) => text
            .parse::<i64>()
            .map(|number| Json::Number(Number::from(number)))
            .unwrap_or_else(|_| Json::String(text.clone())),
        Value::String(text) => Json::String(text.clone()),
        Value::List(items) => Json::Array(items.iter().map(converted).collect()),
        Value::Map(entries) => Json::Object(
            entries
                .iter()
                .map(|entry| (entry.key.clone(), converted(&entry.value)))
                .collect(),
        ),
        other => Json::String(format!("{other:?}")),
    }
}

/// A value as one word of a text line: strings quoted, the rest bare.
fn scalar(value: &Value) -> String {
    converted(value).to_string()
}

/// `path` written as a JSON pointer is (RFC 6901), with each keyed entry
/// named by its key.
fn shown(path: &[String]) -> String {
    path.iter()
        .map(|step| format!("/{}", step.replace('~', "~0").replace('/', "~1")))
        .collect()
}
