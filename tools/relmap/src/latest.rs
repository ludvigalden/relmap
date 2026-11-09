//! `relmap latest`: the newest release record of a line on a channel,
//! found by a descending walk over `changelog/releases/` that stops at
//! the first match and reads nothing else. Git, rewrites, and the
//! changes family are never touched.

use std::path::{Path, PathBuf};

use changelog_model::{Fact, Target, Walk};
use map_proc::types::Line;
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::paths;
use crate::vet::{self, Mapped};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The note every document carries, stating what a walk reads.
const NOTE: &str = "each walk lists years, months, then days in descending order and stops at the first record of (line, channel); it reads release files, never a lock";

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) line: Option<String>,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
}

/// One line's walk, as the output reports it.
struct Row {
    line: String,
    channel: String,
    walk: Walk,
}

impl Row {
    fn value(&self, root: &Path) -> Value {
        let mut value = Map::new();
        value.insert("line".into(), json!(self.line));
        value.insert("channel".into(), json!(self.channel));
        value.insert(
            "version".into(),
            self.walk
                .found
                .as_ref()
                .map_or(Value::Null, |fact| json!(fact.version)),
        );
        if let Some(found) = &self.walk.found {
            value.insert("record".into(), json!(paths::shown(root, &found.path)));
            value.insert("sealed".into(), json!(found.sealed_at.is_some()));
            if let Some(at) = &found.sealed_at {
                value.insert("sealed_at".into(), json!(at));
            }
            if self.channel == "boundary" {
                value.insert("skipped".into(), json!(self.walk.skipped));
            }
        }
        value.insert("read".into(), json!(self.walk.read));
        Value::Object(value)
    }
}

/// Run `relmap latest`: the rows of the lines asked for, or of every
/// line the map declares with a release record.
pub(crate) fn run(args: Args) -> Exit {
    let named = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let root = match named.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("relmap: cannot open root {}: {error}", named.display());
            return Exit::Usage;
        }
    };
    let settled = match vet::settled(Some(root.clone())) {
        Ok(settled) => settled,
        Err(exit) => return exit,
    };
    // The map names the channels each line releases on; a repository
    // without one answers only a named `--channel`.
    let mapped = if root.join("map").is_dir() {
        match vet::classified(Some(root.clone())) {
            Ok(mapped) => Some(mapped),
            Err(exit) => return exit,
        }
    } else {
        None
    };
    if args.channel.is_none() && mapped.is_none() {
        eprintln!("relmap: latest with no --channel needs the map's line channels; map/ is absent");
        return Exit::Usage;
    }
    let lines = |line: &str| -> Vec<String> {
        mapped
            .as_ref()
            .and_then(|mapped| line_decl(mapped, line))
            .map(|found| {
                found
                    .channels
                    .iter()
                    .map(|channel| channel.as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    if let Some(line) = &args.line
        && args.channel.is_none()
        && lines(line).is_empty()
    {
        eprintln!("relmap: no line {line} is declared by the map");
        return Exit::Usage;
    }
    let ephemeral = |channel: &str| settled.ephemeral(channel);
    let releases = root.join("changelog").join("releases");
    let read = |path: &Path| -> Result<Vec<Fact>, String> {
        Ok(vet::one_file(&root, path)?
            .iter()
            .map(|record| Fact::of(record, path))
            .collect())
    };
    let fail = |message: String| -> Exit {
        eprintln!("relmap: {message}");
        Exit::Findings
    };
    let scan = match changelog_model::scan(&releases, &read) {
        Ok(scan) => scan,
        Err(message) => return fail(message),
    };
    let named: Vec<String> = match &args.line {
        Some(line) => vec![line.clone()],
        None => {
            let mut found: Vec<String> = Vec::new();
            for fact in &scan {
                if !found.contains(&fact.line)
                    && mapped
                        .as_ref()
                        .is_some_and(|mapped| line_decl(mapped, &fact.line).is_some())
                {
                    found.push(fact.line.clone());
                }
            }
            found
        }
    };
    let mut rows: Vec<Row> = Vec::new();
    for line in &named {
        if let Some(channel) = &args.channel {
            let walk = match changelog_model::walk(
                &releases,
                line,
                Target::Channel(channel),
                &ephemeral,
                &read,
            ) {
                Ok(walk) => walk,
                Err(message) => return fail(message),
            };
            rows.push(Row {
                line: line.clone(),
                channel: channel.clone(),
                walk,
            });
            continue;
        }
        // A channel row sits where its record was read; a channel with
        // no record holds the line's last rows.
        let mut found: Vec<(usize, String, Walk)> = Vec::new();
        let mut missing: Vec<(String, Walk)> = Vec::new();
        for channel in lines(line) {
            let walk = match changelog_model::walk(
                &releases,
                line,
                Target::Channel(&channel),
                &ephemeral,
                &read,
            ) {
                Ok(walk) => walk,
                Err(message) => return fail(message),
            };
            match walk.found.as_ref().map(|fact| position(&scan, fact)) {
                Some(at) => found.push((at, channel, walk)),
                None => missing.push((channel, walk)),
            }
        }
        found.sort_by_key(|(at, _, _)| *at);
        rows.extend(found.into_iter().map(|(_, channel, walk)| Row {
            line: line.clone(),
            channel,
            walk,
        }));
        rows.extend(missing.into_iter().map(|(channel, walk)| Row {
            line: line.clone(),
            channel,
            walk,
        }));
        let boundary =
            match changelog_model::walk(&releases, line, Target::Boundary, &ephemeral, &read) {
                Ok(boundary) => boundary,
                Err(message) => return fail(message),
            };
        let shown: Vec<&Fact> = rows
            .iter()
            .filter_map(|row| row.walk.found.as_ref())
            .collect();
        if let Some(bounded) = &boundary.found
            && !shown.iter().any(|fact| fact.path == bounded.path)
        {
            rows.push(Row {
                line: line.clone(),
                channel: "boundary".to_owned(),
                walk: boundary,
            });
        }
    }
    print(&rows, &root, args.json);
    Exit::Clean
}

/// Write the rows: one JSON document, or one line per row.
fn print(rows: &[Row], root: &Path, json: bool) {
    if json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("latest"));
        document.insert("note".into(), json!(NOTE));
        let results: Vec<Value> = rows.iter().map(|row| row.value(root)).collect();
        document.insert("results".into(), json!(results));
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
        return;
    }
    for row in rows {
        match row.walk.found.as_ref() {
            Some(found) => println!(
                "latest {} {} {} at {}",
                row.line,
                row.channel,
                found.version,
                found.sealed_at.as_deref().unwrap_or("-")
            ),
            None => println!("latest {} {} none", row.line, row.channel),
        }
    }
    println!("latest rows={}", rows.len());
}

/// The map's declaration of `line`.
fn line_decl(mapped: &Mapped, line: &str) -> Option<Line> {
    mapped
        .model
        .lines()
        .find(|found| found.name.as_str() == line)
        .cloned()
}

/// Where `fact` was read in `scan`, by its document.
fn position(scan: &[Fact], fact: &Fact) -> usize {
    scan.iter()
        .position(|other| other.path == fact.path)
        .unwrap_or(usize::MAX)
}
