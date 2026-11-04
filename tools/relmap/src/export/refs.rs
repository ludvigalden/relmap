//! The change documents as an export that writes no change records
//! reads them: a streaming parse takes each slug, date directory and
//! commit refs, and decodes nothing else of a change.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use kdlith_parse::{Event, Parser, Value};

use crate::paths;

/// Each change's commit refs as written, in declared order, and its
/// `YYYY/MM/DD` date directory, both by slug.
pub(crate) struct Scanned {
    pub(crate) refs: BTreeMap<String, Vec<String>>,
    pub(crate) dates: BTreeMap<String, String>,
    pub(crate) documents: usize,
}

/// Scan every change document under `root`'s `changelog/changes/`.
pub(crate) fn scan(root: &Path) -> Result<Scanned, String> {
    let dir = root.join("changelog").join("changes");
    let mut scanned = Scanned {
        refs: BTreeMap::new(),
        dates: BTreeMap::new(),
        documents: 0,
    };
    if !dir.is_dir() {
        return Ok(scanned);
    }
    let files = changelog_model::documents(&dir)
        .map_err(|error| format!("cannot read changelog/changes/: {error}"))?;
    for file in files {
        let shown = paths::shown(root, &file);
        let (date, stem) = placed(&dir, &file)
            .ok_or_else(|| format!("{shown} is not filed as changes/YYYY/MM/DD/<slug>.kdl"))?;
        let size = std::fs::metadata(&file)
            .map_err(|error| format!("cannot read {shown}: {error}"))?
            .len();
        if size > kdlith_engine::MAX_DOCUMENT_BYTES {
            return Err(format!(
                "{shown} is larger than {} bytes",
                kdlith_engine::MAX_DOCUMENT_BYTES
            ));
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("cannot read {shown}: {error}"))?;
        let (slug, refs) = change(&text).map_err(|why| format!("{shown}: {why}"))?;
        if slug != stem {
            return Err(format!(
                "{shown}: declares change {slug}, but its file names {stem}"
            ));
        }
        if scanned.refs.insert(slug.clone(), refs).is_some() {
            return Err(format!("{shown}: change {slug} is declared twice"));
        }
        scanned.dates.insert(slug, date);
        scanned.documents += 1;
    }
    Ok(scanned)
}

/// The date directory and file stem of a change document filed as
/// `YYYY/MM/DD/<slug>.kdl` under `dir`.
fn placed(dir: &Path, file: &Path) -> Option<(String, String)> {
    let parts: Vec<&str> = file
        .strip_prefix(dir)
        .ok()?
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let [year, month, day, name] = parts.as_slice() else {
        return None;
    };
    let digits = |text: &str, len: usize| {
        text.len() == len && text.bytes().all(|byte| byte.is_ascii_digit())
    };
    if !(digits(year, 4) && digits(month, 2) && digits(day, 2)) {
        return None;
    }
    let stem = name.strip_suffix(".kdl")?;
    Some((format!("{year}/{month}/{day}"), stem.to_owned()))
}

/// The node a scan is inside.
enum Open {
    /// The document's `change` node, with how many arguments it has had.
    Change(usize),
    /// A `commit` child of the change.
    Commit,
    /// Anything else, which the scan skips.
    Other,
}

/// The slug and commit refs of the one change `text` declares.
fn change(text: &str) -> Result<(String, Vec<String>), String> {
    let mut parser = Parser::new(text);
    let mut open: Vec<Open> = Vec::new();
    let mut changes = 0;
    let mut slug = None;
    let mut refs = Vec::new();
    while let Some(event) = parser.next_event().map_err(|error| error.to_string())? {
        match event.item {
            Event::Node { name, .. } => {
                let node = match (open.as_slice(), name.as_ref()) {
                    ([], "change") => {
                        changes += 1;
                        Open::Change(0)
                    }
                    ([], other) => {
                        return Err(format!(
                            "holds a top-level {other} node; a change document holds one change"
                        ));
                    }
                    ([Open::Change(_)], "commit") => Open::Commit,
                    _ => Open::Other,
                };
                open.push(node);
            }
            Event::Entry(entry) if entry.name.is_none() => match open.last_mut() {
                Some(Open::Change(arguments)) => {
                    if *arguments == 0 {
                        slug = Some(string(&entry.value, "the change's slug")?);
                    }
                    *arguments += 1;
                }
                Some(Open::Commit) => refs.push(string(&entry.value, "a commit ref")?),
                _ => {}
            },
            Event::End => {
                open.pop();
            }
            _ => {}
        }
    }
    if changes != 1 {
        return Err(format!(
            "declares {changes} changes; a change document holds one change"
        ));
    }
    let slug = slug.ok_or("the change names no slug")?;
    Ok((slug, refs))
}

fn string(value: &Value<'_>, what: &str) -> Result<String, String> {
    match value {
        Value::String(text) => Ok(text.as_ref().to_owned()),
        _ => Err(format!("{what} is not a string")),
    }
}
