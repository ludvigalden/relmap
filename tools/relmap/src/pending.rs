//! `relmap pending`: the changes no release record includes. Git is
//! never touched and rewrite records are never read, so the answer
//! follows the declarations alone.

use std::path::PathBuf;

use serde_json::{Map, json};

use crate::affected;
use crate::vet::{self, Declared, Mapped};
use crate::{Exit, Indexing};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to ask, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) line: Option<String>,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
    pub(crate) indexing: &'a Indexing,
}

/// Run `relmap pending`: every change included in no release record of
/// the lines and channels asked for. A deferral never includes: a
/// change a record defers stays pending.
pub(crate) fn run(args: Args) -> Exit {
    let declared = match vet::declared(args.root.clone(), args.indexing) {
        Ok(declared) => declared,
        Err(exit) => return exit,
    };
    let mapped = match &args.line {
        Some(line) => match vet::classified(args.root.clone()) {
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
            Err(exit) => return exit,
        },
        None => None,
    };
    let mut pending: Vec<String> = Vec::new();
    for slug in declared.changes.keys() {
        if pending_change(&declared, slug, args.channel.as_deref()) {
            pending.push(slug.clone());
        }
    }
    if let (Some(line), Some(map)) = (&args.line, mapped.as_ref()) {
        pending.retain(|slug| reaches(map, &declared, slug, line));
    }
    if args.json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("pending"));
        if let Some(line) = &args.line {
            document.insert("line".into(), json!(line));
        }
        document.insert("changes".into(), json!(pending));
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else {
        for slug in &pending {
            println!("change {slug}");
        }
        println!("pending {} changes", pending.len());
    }
    Exit::Clean
}

/// Whether no release record includes `slug`: a change deferred by a
/// record stays pending, and an ephemeral record, kept for audit
/// alone, includes nothing. With `channel`, only that channel's
/// records include.
pub(crate) fn pending_change(declared: &Declared, slug: &str, channel: Option<&str>) -> bool {
    !declared.releases.iter().any(|release| {
        channel.is_none_or(|asked| release.channel.as_str() == asked)
            && !declared.config.ephemeral(release.channel.as_str())
            && release
                .includes
                .iter()
                .any(|included| included.written() == slug)
            && !release
                .deferrals
                .iter()
                .flat_map(|deferral| &deferral.changes)
                .any(|deferred| deferred.written() == slug)
    })
}

/// Whether the walk of `slug` reaches `line`.
fn reaches(mapped: &Mapped, declared: &Declared, slug: &str, line: &str) -> bool {
    let Some(change) = declared.changes.get(slug) else {
        return false;
    };
    let args = affected::Args {
        root: None,
        change: Some(slug.to_owned()),
        paths: Vec::new(),
        impact: None,
        category: None,
        indexing: &Indexing {
            jobs: 1,
            trace: false,
        },
    };
    let judged = match affected::judge(declared, Some(change), &args) {
        Ok(judged) => judged,
        Err(_) => return false,
    };
    let request = match affected::request(mapped, declared, &judged) {
        Ok(request) => request,
        Err(_) => return false,
    };
    let affected = map_model::affected(&mapped.model, &mapped.graph, &request);
    affected.lines.iter().any(|verdict| verdict.line == line)
}
