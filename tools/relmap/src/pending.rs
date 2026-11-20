//! `relmap pending`: the declared changes not released. Git is never
//! touched and rewrite records are never read, so the answer follows
//! the declarations alone.

use serde_json::{Map, Value, json};

use crate::Exit;
use crate::affected;
use crate::session::Session;
use crate::vet::{self, Declared, Mapped};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) line: Option<String>,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
}

/// Run `relmap pending`: every change the line asked for (any line by
/// default) has not released on the channel asked for (any channel
/// that is not ephemeral by default). A deferral never releases: a
/// change a record defers stays pending.
pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let mapped = match &args.line {
        Some(line) => match session.mapped() {
            Ok(mapped) => {
                if mapped
                    .model
                    .lines()
                    .all(|found| found.name.as_str() != line)
                {
                    eprintln!("relmap: no line {line} is declared by the map");
                    return Exit::Usage;
                }
                Some(mapped)
            }
            Err(failure) => return failure.into(),
        },
        None => None,
    };
    let state = release_model::ReleaseState::new(&declared.records, &declared.config);
    let released = match state.released_changes(args.line.as_deref(), args.channel.as_deref()) {
        Ok(released) => released,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let mut pending: Vec<String> = declared
        .changes
        .keys()
        .filter(|slug| !released.contains(*slug))
        .cloned()
        .collect();
    if let (Some(line), Some(map)) = (&args.line, mapped) {
        pending.retain(|slug| reaches(map, declared, slug, line));
    }
    if args.json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("pending"));
        if let Some(line) = &args.line {
            document.insert("line".into(), json!(line));
        }
        document.insert("changes".into(), json!(pending));
        if let Err(exit) = vet::print_json(Value::Object(document), mapped) {
            return exit;
        }
    } else {
        for slug in &pending {
            println!("change {slug}");
        }
        println!("pending {} changes", pending.len());
    }
    Exit::Clean
}

/// Whether the walk of `slug` reaches `line`.
fn reaches(mapped: &Mapped, declared: &Declared, slug: &str, line: &str) -> bool {
    let Some(change) = declared.changes.get(slug) else {
        return false;
    };
    affected::walk(mapped, declared, slug, change)
        .is_ok_and(|walked| walked.lines.iter().any(|verdict| verdict.line == line))
}
