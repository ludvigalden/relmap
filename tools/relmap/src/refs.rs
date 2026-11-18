//! `relmap list refs`: every commit ref the changelog writes, followed
//! through the rewrite records and resolved in the repository's
//! history. It reads git, as `decide`, `coverage`, `version`, the
//! hooks and the run verbs do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{GitError, Owner, Resolution, Rewrites, Via};
use serde_json::{Map, Value, json};

use crate::paths;
use crate::session::Session;
use crate::vet;
use crate::{Exit, Indexing};

/// Resolve every ref of the repository at `root` and print, one line
/// each and in this order:
///
/// - `head <commit>`;
/// - `ref <path> <field> <raw> -> <commit> via <how>` for a resolved
///   ref, `ref <path> <field> <raw> unresolved <reason>` otherwise;
/// - `replaced <commit> stored <date> repository <date|-> <verdict>`
///   for every commit a rewrite record replaces;
/// - `squash <commit> records [<slug>...]` for every replacement
///   commit;
/// - `refs total=<n> resolved=<n> unresolved=<n>`.
///
/// Any unresolved ref or fallback target fails the run.
pub(crate) fn run(session: &Session<'_>) -> Exit {
    let (root, index, rewrites) = match vet::rewritten(session) {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    let indexing = session.indexing();
    let resolution = match changelog_model::resolve(root, index, rewrites) {
        Ok(resolution) => resolution,
        Err(error) => {
            git_error(&error);
            return Exit::Findings;
        }
    };
    if indexing.trace {
        for probe in resolution.probes() {
            eprintln!(
                "trace: refs git {} names={}",
                probe.command(),
                probe.inputs()
            );
        }
        eprintln!(
            "trace: refs done rounds=1 git-processes={}",
            resolution.probes().len()
        );
    }
    let mut exit = print(root, &resolution, rewrites);
    for (record, target, why) in resolution.unresolved_targets() {
        let code = &diagnostics::UNRESOLVED_FALLBACK;
        let at = rewrites
            .fallbacks()
            .iter()
            .find(|fallback| fallback.record() == record)
            .map_or_else(
                || "changelog/rewrites".to_owned(),
                |fallback| paths::shown(root, fallback.path()),
            );
        eprintln!(
            "{}",
            diagnostics::render(
                code.level(),
                code,
                &format!(
                    "rewrite {record} falls back to {target}, which does not resolve: {}",
                    why.reason()
                ),
                &at,
                None,
            )
        );
        exit = Exit::Findings;
    }
    exit
}

fn print(root: &Path, resolution: &Resolution, rewrites: &Rewrites) -> Exit {
    println!("head {}", resolution.head());
    let mut unresolved = 0usize;
    for found in resolution.refs() {
        let shown = paths::shown(root, found.path());
        let field = found.owner().field();
        match found.outcome() {
            Ok((commit, via)) => println!(
                "ref {shown} {field} {} -> {commit} via {}",
                found.raw(),
                via_text(via)
            ),
            Err(why) => {
                unresolved += 1;
                println!(
                    "ref {shown} {field} {} unresolved {}",
                    found.raw(),
                    why.reason()
                );
            }
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for replaced in rewrites.replaced() {
        if !seen.insert(replaced.hash()) {
            continue;
        }
        let stored = replaced.committed();
        let repository = resolution.committed(replaced.hash());
        let verdict = match repository {
            Some(date) if date == stored => "match",
            Some(_) => "differs",
            None => "absent",
        };
        println!(
            "replaced {} stored {stored} repository {} {verdict}",
            replaced.hash(),
            repository.unwrap_or("-")
        );
    }
    for (commit, records) in rewrites.squashes() {
        let records: Vec<&str> = records.into_iter().collect();
        println!("squash {commit} records [{}]", records.join(" "));
    }
    let total = resolution.refs().len();
    println!(
        "refs total={total} resolved={} unresolved={unresolved}",
        total - unresolved
    );
    if unresolved > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    }
}

fn via_text(via: &Via) -> String {
    match via {
        Via::Direct => "direct".to_owned(),
        Via::Replace(records) => format!("replace:{}", records.join(",")),
        Via::Fallback { replaced, record } if replaced.is_empty() => {
            format!("fallback:{record}")
        }
        Via::Fallback { replaced, record } => {
            format!("replace:{},fallback:{record}", replaced.join(","))
        }
        _ => "other".to_owned(),
    }
}

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to ask, as the command line gives it.
pub(crate) struct CheckArgs {
    pub(crate) json: bool,
}

/// One unresolved ref, with the correction that would resolve it.
struct Unresolved {
    file: String,
    field: Option<&'static str>,
    raw: String,
    reason: &'static str,
    suggest: String,
}

/// Run `relmap refs check`: every ref of the changelog followed through
/// the rewrites and resolved against the repository's history; each
/// unresolved ref with the reason and the `relmap rewrites add`
/// command that proposes the correction, and each replace pair no ref
/// names as a note. The misplaced-file check this once shared is gone:
/// a rewrite never re-dates a change, so no file is misplaced.
pub(crate) fn check(session: &Session<'_>, args: CheckArgs) -> Exit {
    let (root, index, rewrites) = match vet::rewritten(session) {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    let indexing = session.indexing();
    let resolution = match changelog_model::resolve(root, index, rewrites) {
        Ok(resolution) => resolution,
        Err(error) => {
            git_error(&error);
            return Exit::Findings;
        }
    };
    let unresolved: Vec<Unresolved> = match unresolved(root, &resolution, indexing) {
        Ok(unresolved) => unresolved,
        Err(error) => {
            git_error(&error);
            return Exit::Findings;
        }
    };
    let unused: Vec<&changelog_model::Replacement> = changelog_model::unused(index, rewrites);
    let failed = !unresolved.is_empty() || !resolution.unresolved_targets().is_empty();
    if args.json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("refs check"));
        document.insert("head".into(), json!(resolution.head()));
        let refs: Vec<Value> = unresolved
            .iter()
            .map(|found| {
                let mut value = Map::new();
                value.insert("file".into(), json!(found.file));
                value.insert("ref".into(), json!(found.raw));
                if let Some(field) = found.field {
                    value.insert("field".into(), json!(field));
                }
                value.insert("reason".into(), json!(found.reason));
                value.insert("suggest".into(), json!(found.suggest));
                Value::Object(value)
            })
            .collect();
        document.insert("unresolved_refs".into(), json!(refs));
        let unused: Vec<Value> = unused
            .iter()
            .map(|pair| {
                json!({
                    "record": pair.record(),
                    "from": pair.from(),
                })
            })
            .collect();
        document.insert("unused".into(), json!(unused));
        if let Err(exit) = vet::print_document(&Value::Object(document)) {
            return exit;
        }
    } else {
        println!("head {}", resolution.head());
        for found in &unresolved {
            let field = found.field.unwrap_or("commit");
            println!(
                "unresolved {} {field} {} ({})",
                found.file, found.raw, found.reason
            );
            println!("suggest {}", found.suggest);
        }
        for pair in &unused {
            println!("unused replacement {} of {}", pair.from(), pair.record());
        }
        println!(
            "refs check total={} resolved={} unresolved={} unused={}",
            resolution.refs().len(),
            resolution.refs().len() - unresolved.len(),
            unresolved.len(),
            unused.len()
        );
    }
    if failed { Exit::Findings } else { Exit::Clean }
}

/// Every unresolved ref, with the correction proposal its group
/// suggests: the first commit of the repository's first-parent history
/// that added each document, which is the commit a squash or replace
/// correction names.
fn unresolved(
    root: &Path,
    resolution: &Resolution,
    indexing: &Indexing,
) -> Result<Vec<Unresolved>, GitError> {
    let docs: Vec<PathBuf> = resolution
        .refs()
        .iter()
        .filter(|found| found.outcome().is_err())
        .map(|found| found.path().to_path_buf())
        .collect();
    let mut docs = docs;
    docs.sort();
    docs.dedup();
    let (adders, probes) = changelog_model::adders(root, &docs)?;
    if indexing.trace {
        for probe in &probes {
            eprintln!(
                "trace: refs git {} names={}",
                probe.command(),
                probe.inputs()
            );
        }
    }
    // One group per adding commit: its change refs share a fallback
    // record named for the slugs' shared prefix; a release ref takes a
    // replace pair, because a changes-scoped fallback never covers it.
    let mut groups: BTreeMap<&str, Vec<&changelog_model::Ref>> = BTreeMap::new();
    for found in resolution.refs() {
        if found.outcome().is_err()
            && let Some(adder) = adders.get(found.path())
        {
            groups.entry(adder).or_default().push(found);
        }
    }
    let mut proposed = Vec::new();
    for (adder, refs) in &groups {
        let slugs: Vec<&str> = refs
            .iter()
            .filter_map(|found| match found.owner() {
                Owner::Change(slug) => Some(slug.as_str()),
                _ => None,
            })
            .collect();
        let prefix = shared_prefix(&slugs);
        for found in refs {
            let field = match found.owner() {
                Owner::Change(_) => None,
                _ => Some("sealed at"),
            };
            let suggest = match field {
                None => {
                    let slug = format!("{prefix}-squash");
                    let scope = if slugs.len() > 1 {
                        format!("{prefix}-*")
                    } else {
                        slugs.first().copied().unwrap_or(prefix).to_owned()
                    };
                    format!("relmap rewrites add {slug} --fallback {adder} --changes '{scope}'")
                }
                Some(_) => format!(
                    "relmap rewrites add {prefix}-explicit --replace {}={adder}: a changes-scoped fallback does not cover release refs",
                    found.raw()
                ),
            };
            let Err(reason) = found.outcome() else {
                continue;
            };
            proposed.push(Unresolved {
                file: paths::shown(root, found.path()),
                field,
                raw: found.raw().to_owned(),
                reason: reason.reason(),
                suggest,
            });
        }
    }
    proposed.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.raw.cmp(&b.raw)));
    Ok(proposed)
}

/// The longest prefix of `slugs` that ends at a `-` boundary, or the
/// one slug there is.
fn shared_prefix<'a>(slugs: &[&'a str]) -> &'a str {
    let Some(first) = slugs.first() else {
        return "rewrite";
    };
    let mut prefix = *first;
    for slug in &slugs[1..] {
        while !slug.starts_with(prefix) {
            prefix = match prefix.rsplit_once('-') {
                Some((shorter, _)) => shorter,
                None => return "",
            };
        }
    }
    prefix
}

/// Write why the repository could not be asked; it always names git.
fn git_error(error: &GitError) {
    match error {
        GitError::Spawn(error) => {
            eprintln!("relmap: git cannot be run ({error}); resolving commit refs needs git");
        }
        GitError::Failed { command, stderr } => {
            eprintln!("relmap: {command} failed: {stderr}");
        }
        GitError::Output { command, detail } => {
            eprintln!("relmap: git {command} answered unreadably: {detail}");
        }
        _ => eprintln!("relmap: git could not resolve the commit refs"),
    }
}
