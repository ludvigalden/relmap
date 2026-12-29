//! Pins: where the wanted version comes from, and what satisfies it.

use std::cmp::Ordering;
use std::path::Path;

use regex::Regex;
use serde_json::Value;

use crate::decl::{PinSelect, PinSource};

/// A resolved pin.
#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) value: String,
    /// `declared`, `override`, `default`, or the file it was read from.
    pub(crate) source: String,
    /// The value is a range even where it reads like a version.
    pub(crate) range: bool,
    /// The pin as written, where `value` is what it resolved to among
    /// the tool's versions.
    pub(crate) requested: Option<String>,
    /// The version as its upstream publishes it.
    pub(crate) raw: Option<String>,
    /// A range resolved to the newest version the store holds in it,
    /// not the newest listed.
    pub(crate) installed: bool,
    /// Why a moving pin the lock had settled resolved to another
    /// version: listed again past its re-check interval.
    pub(crate) moved: Option<String>,
    /// Why a pin that follows the newest version was not looked up (a
    /// run offline, a listing that failed), where `value` is what the
    /// store or the declaration has instead.
    pub(crate) unlisted: Option<Unlisted>,
}

/// A newest version that could not be looked up.
#[derive(Clone, Debug)]
pub(crate) struct Unlisted {
    /// What is said of the pin, in one line: `was not looked up (WHY)`.
    pub(crate) why: String,
    /// Where `value` is from instead.
    pub(crate) stands: Stands,
}

/// What stands for a newest version that could not be looked up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stands {
    /// What the lock records of an earlier listing.
    Lock,
    /// The newest version the store holds that the declaration accepts.
    Store,
    /// The declaration's default version: a host the declaration accepts
    /// goes before it.
    Default,
}

impl Pin {
    pub(crate) fn new(value: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            source: source.into(),
            range: false,
            requested: None,
            raw: None,
            installed: false,
            moved: None,
            unlisted: None,
        }
    }
}

impl Pin {
    /// A pin that names no version (`stable`, `lts`): it cannot be
    /// compared with a probed version, only resolved.
    pub(crate) fn moving(&self) -> bool {
        is_moving(&self.value)
    }
}

/// Whether a pin string is not a version: versions start with a digit,
/// optionally after `v`.
pub(crate) fn is_moving(pin: &str) -> bool {
    let digits = pin.strip_prefix('v').unwrap_or(pin);
    !digits.starts_with(|c: char| c.is_ascii_digit())
}

/// A pin holds when the version equals it or extends it by a dot
/// component (`1.24` holds for `1.24.7`); a leading `v` is ignored.
pub(crate) fn satisfies(version: &str, pin: &str) -> bool {
    let version = version.strip_prefix('v').unwrap_or(version);
    let pin = pin.strip_prefix('v').unwrap_or(pin);
    version == pin
        || version
            .strip_prefix(pin)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// Orders two versions by their dot components' leading numbers.
pub(crate) fn compare_versions(a: &str, b: &str) -> Ordering {
    fn parts(text: &str) -> Vec<u64> {
        text.strip_prefix('v')
            .unwrap_or(text)
            .split('.')
            .map(|part| {
                let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().unwrap_or(0)
            })
            .collect()
    }
    let (a, b) = (parts(a), parts(b));
    for index in 0..a.len().max(b.len()) {
        let left = a.get(index).copied().unwrap_or(0);
        let right = b.get(index).copied().unwrap_or(0);
        if left != right {
            return left.cmp(&right);
        }
    }
    Ordering::Equal
}

/// What the pin sources of a tool yield: the first value, or, where
/// none yields one, why each yielded nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Resolution {
    pub(crate) pin: Option<Pin>,
    /// One line per file source that yielded nothing, in the order
    /// tried: the file, where in it the value was looked for, and why.
    pub(crate) misses: Vec<String>,
}

/// The first source that yields a value.
pub(crate) fn resolve(sources: &[PinSource], repo: &Path) -> Result<Resolution, String> {
    let mut misses = Vec::new();
    for source in sources {
        match source {
            PinSource::Literal(value) => {
                return Ok(Resolution {
                    pin: Some(Pin::new(value.clone(), "declared")),
                    misses,
                });
            }
            PinSource::File {
                path,
                select,
                pattern,
                range,
            } => {
                let missed = |why: &str| format!("{path} {}: {why}", where_of(select));
                let text = match std::fs::read_to_string(repo.join(path)) {
                    Ok(text) => text,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        misses.push(missed("the file is missing"));
                        continue;
                    }
                    Err(error) => {
                        misses.push(missed(&format!("the file does not read: {error}")));
                        continue;
                    }
                };
                let Some(mut value) =
                    select_value(&text, select).map_err(|e| format!("pin {path}: {e}"))?
                else {
                    misses.push(missed(absent(select)));
                    continue;
                };
                if let Some(pattern) = pattern {
                    let regex = Regex::new(pattern).map_err(|e| format!("pin {path}: {e}"))?;
                    match capture_version(&regex, &value) {
                        Some(found) => value = found,
                        None => {
                            misses.push(missed(&format!(
                                "match {pattern:?} did not capture in {:?}",
                                value.trim()
                            )));
                            continue;
                        }
                    }
                }
                let value = value.trim().to_owned();
                if value.is_empty() {
                    misses.push(missed("the value is empty"));
                    continue;
                }
                return Ok(Resolution {
                    pin: Some(Pin {
                        range: *range,
                        ..Pin::new(value, path.clone())
                    }),
                    misses,
                });
            }
        }
    }
    Ok(Resolution { pin: None, misses })
}

/// Where in a file a source looks for its value, as written.
fn where_of(select: &PinSelect) -> String {
    match select {
        PinSelect::Text => "(the whole file)".to_owned(),
        PinSelect::Line { pattern, .. } => format!("line {pattern:?}"),
        PinSelect::Toml(key) => format!("{key:?}"),
        PinSelect::Json(pointer) | PinSelect::Yaml(pointer) => format!("{pointer:?}"),
    }
}

/// Why a select found no scalar value in a file that reads.
fn absent(select: &PinSelect) -> &'static str {
    match select {
        PinSelect::Text => "the file is empty",
        PinSelect::Line { .. } => "no line matches",
        PinSelect::Toml(_) => "the key is absent or holds no scalar",
        PinSelect::Json(_) => "the pointer is absent or selects no scalar",
        PinSelect::Yaml(_) => "the pointer is absent in every document or selects no scalar",
    }
}

fn capture_version(regex: &Regex, text: &str) -> Option<String> {
    let found = regex.captures(text)?;
    let hit = found.name("version").or_else(|| found.get(0))?;
    Some(hit.as_str().to_owned())
}

fn select_value(text: &str, select: &PinSelect) -> Result<Option<String>, String> {
    match select {
        PinSelect::Text => Ok(Some(text.trim().to_owned())),
        PinSelect::Line { pattern, capture } => {
            // The first line the expression matches holds the pin.
            let regex = Regex::new(pattern).map_err(|e| e.to_string())?;
            Ok(text.lines().find_map(|line| match capture {
                Some(group) => regex
                    .captures(line)
                    .and_then(|found| found.name(group))
                    .map(|hit| hit.as_str().to_owned()),
                None => capture_version(&regex, line),
            }))
        }
        PinSelect::Toml(key) => {
            let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
            let mut current = toml::Value::Table(table);
            for part in key.split('.') {
                current = match current {
                    toml::Value::Table(mut table) => match table.remove(part) {
                        Some(next) => next,
                        None => return Ok(None),
                    },
                    _ => return Ok(None),
                };
            }
            Ok(match current {
                toml::Value::String(text) => Some(text),
                toml::Value::Integer(n) => Some(n.to_string()),
                toml::Value::Float(n) => Some(n.to_string()),
                _ => None,
            })
        }
        PinSelect::Json(pointer) => {
            let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
            Ok(scalar(value.pointer(pointer)))
        }
        PinSelect::Yaml(pointer) => yaml(text, pointer),
    }
}

fn scalar(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The scalar the pointer selects in the first document of a YAML
/// stream that holds it (pnpm's lockfile opens with a document of its
/// own); later documents are not read. Anchors and aliases are refused.
fn yaml(text: &str, pointer: &str) -> Result<Option<String>, String> {
    use granit_parser::{Event, Parser, options};

    enum Open {
        Map(serde_json::Map<String, Value>, Option<String>),
        Seq(Vec<Value>),
    }
    fn attach(stack: &mut [Open], root: &mut Option<Value>, value: Value) {
        match stack.last_mut() {
            None => {
                root.get_or_insert(value);
            }
            Some(Open::Seq(items)) => items.push(value),
            Some(Open::Map(members, pending)) => match pending.take() {
                Some(key) => {
                    members.insert(key, value);
                }
                None => {
                    *pending = Some(match value {
                        Value::String(key) => key,
                        other => other.to_string(),
                    });
                }
            },
        }
    }
    let options = options! {
        flow_nesting_limit: 64,
        block_nesting_limit: 64,
    };
    let mut stack: Vec<Open> = Vec::new();
    let mut root = None;
    for next in Parser::new_from_str_with_options(text, options) {
        let (event, _) = next.map_err(|error| error.to_string())?;
        match event {
            Event::Alias(_) => return Err("aliases are not read".to_owned()),
            Event::Scalar(_, _, anchor, _)
            | Event::SequenceStart(_, anchor, _)
            | Event::MappingStart(_, anchor, _)
                if anchor != 0 =>
            {
                return Err("anchors are not read".to_owned());
            }
            Event::Scalar(value, _, _, _) => {
                attach(&mut stack, &mut root, Value::String(value.into_owned()));
            }
            Event::SequenceStart(..) => stack.push(Open::Seq(Vec::new())),
            Event::MappingStart(..) => stack.push(Open::Map(serde_json::Map::new(), None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let value = match stack.pop() {
                    Some(Open::Seq(items)) => Value::Array(items),
                    Some(Open::Map(members, _)) => Value::Object(members),
                    None => return Err("a collection closes that never opened".to_owned()),
                };
                attach(&mut stack, &mut root, value);
            }
            Event::DocumentEnd => {
                if let Some(found) =
                    scalar(root.take().as_ref().and_then(|doc| doc.pointer(pointer)))
                {
                    return Ok(Some(found));
                }
            }
            _ => {}
        }
    }
    Ok(scalar(root.as_ref().and_then(|doc| doc.pointer(pointer))))
}
