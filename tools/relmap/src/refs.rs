//! `relmap list refs`: every commit ref the changelog writes, followed
//! through the rewrite records and resolved in the repository's
//! history. It reads git, as `decide`, `coverage`, `version`, the
//! hooks and the run verbs do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{GitError, Misfiled, Owner, Resolution, Rewrites, Unresolved as Why, Via};
use serde_json::{Map, Value, json};

use crate::git::{self, Shallow};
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
/// Any unresolved ref or fallback target fails the run. In a shallow
/// checkout a commit the repository does not hold reads `not in this
/// shallow clone`; when nothing else failed the run ends saying so and
/// exits 3, since it could not look; a commit HEAD does not reach is
/// treated alike, the history that would reach it being cut.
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
    let shallow = cut(root, &resolution);
    let mut cut_short = false;
    let mut exit = Exit::Clean;
    for unresolved in print(root, &resolution, rewrites, shallow.as_ref()) {
        if git::beyond(unresolved, shallow.as_ref()) {
            cut_short = true;
        } else {
            exit = Exit::Findings;
        }
    }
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
                    git::reason(*why, shallow.as_ref())
                ),
                &at,
                None,
            )
        );
        if git::beyond(*why, shallow.as_ref()) {
            cut_short = true;
        } else {
            exit = Exit::Findings;
        }
    }
    closing(exit, cut_short, shallow.as_ref())
}

/// The shallow probe, asked only when the resolution met a commit the
/// repository does not hold or HEAD does not reach: what a cut history
/// cannot say.
pub(crate) fn cut(root: &Path, resolution: &Resolution) -> Option<Shallow> {
    let unsure = |why: Why| matches!(why, Why::Missing | Why::NotAncestor);
    let missing = resolution
        .refs()
        .iter()
        .any(|found| found.outcome().err().is_some_and(unsure))
        || resolution
            .unresolved_targets()
            .iter()
            .any(|(_, _, why)| unsure(*why));
    if missing { git::shallow(root) } else { None }
}

/// The exit of a run that met commits a shallow checkout does not hold:
/// the closing line, and exit 3 where nothing else failed.
fn closing(exit: Exit, cut_short: bool, shallow: Option<&Shallow>) -> Exit {
    match shallow {
        Some(shallow) if cut_short => {
            shallow.say();
            if exit == Exit::Clean {
                Exit::Withheld
            } else {
                exit
            }
        }
        _ => exit,
    }
}

/// Print the refs; why each unresolved one does not resolve.
fn print(
    root: &Path,
    resolution: &Resolution,
    rewrites: &Rewrites,
    shallow: Option<&Shallow>,
) -> Vec<Why> {
    outln!("head {}", resolution.head());
    let mut unresolved = Vec::new();
    for found in resolution.refs() {
        let shown = paths::shown(root, found.path());
        let field = found.owner().field();
        match found.outcome() {
            Ok((commit, via)) => outln!(
                "ref {shown} {field} {} -> {commit} via {}",
                found.raw(),
                via_text(via)
            ),
            Err(why) => {
                unresolved.push(why);
                outln!(
                    "ref {shown} {field} {} unresolved {}",
                    found.raw(),
                    git::reason(why, shallow)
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
        outln!(
            "replaced {} stored {stored} repository {} {verdict}",
            replaced.hash(),
            repository.unwrap_or("-")
        );
    }
    for (commit, records) in rewrites.squashes() {
        let records: Vec<&str> = records.into_iter().collect();
        outln!("squash {commit} records [{}]", records.join(" "));
    }
    let total = resolution.refs().len();
    outln!(
        "refs total={total} resolved={} unresolved={}",
        total - unresolved.len(),
        unresolved.len()
    );
    unresolved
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
    /// Whether a shallow checkout cannot say it: the commit, or the
    /// history that reaches it, is behind the cut.
    beyond: bool,
    /// The `relmap rewrites add` command that writes the correction;
    /// none for a commit a shallow checkout does not hold, which needs
    /// a deeper checkout and no record.
    suggest: Option<String>,
}

/// The `misfiled` line of one record, as `refs check` and `changes
/// place` print it.
pub(crate) fn misfiled_line(root: &Path, found: &Misfiled) -> String {
    format!(
        "misfiled {} belongs in changelog/changes/{} (newest commit {} committed {})",
        paths::shown(root, found.path()),
        found.belongs(),
        found.newest(),
        found.committed()
    )
}

/// The `RELMAP-PATH005` message of one record.
pub(crate) fn misfiled_message(root: &Path, found: &Misfiled) -> String {
    format!(
        "change record {} belongs in changelog/changes/{}: its newest commit {} was committed {}",
        paths::shown(root, found.path()),
        found.belongs(),
        found.newest(),
        found.committed()
    )
}

/// Run `relmap refs check`: every ref of the changelog followed through
/// the rewrites and resolved against the repository's history; each
/// unresolved ref with the reason and the `relmap rewrites add`
/// command that writes the correction, each change record filed under
/// another directory than its date (`RELMAP-PATH005`), and each replace
/// pair no ref names as a note.
///
/// A record's date is the UTC day of the newest committer timestamp
/// among the commits it names as written, a commit the repository does
/// not hold taking the timestamp its rewrite record stores; a rewrite
/// never re-dates a change, and a record with a commit that cannot be
/// dated is not judged. In a shallow checkout a commit the repository
/// does not hold reads `not in this shallow clone`, one HEAD does not
/// reach `ancestry not in this shallow clone`, and neither takes a
/// suggestion; when those are the only failures the run exits 3.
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
    let shallow = cut(root, &resolution);
    let unresolved: Vec<Unresolved> =
        match unresolved(root, &resolution, indexing, shallow.as_ref()) {
            Ok(unresolved) => unresolved,
            Err(error) => {
                git_error(&error);
                return Exit::Findings;
            }
        };
    let misfiled = changelog_model::misfiled(index, rewrites, &resolution);
    let unused: Vec<&changelog_model::Replacement> = changelog_model::unused(index, rewrites);
    let beyond = |why: &Why| git::beyond(*why, shallow.as_ref());
    let cut_short = unresolved.iter().any(|found| found.beyond)
        || resolution
            .unresolved_targets()
            .iter()
            .any(|(_, _, why)| beyond(why));
    let failed = unresolved.iter().any(|found| !found.beyond)
        || resolution
            .unresolved_targets()
            .iter()
            .any(|(_, _, why)| !beyond(why))
        || !misfiled.is_empty();
    for found in &misfiled {
        eprintln!(
            "{}",
            diagnostics::render(
                diagnostics::Level::Error,
                &diagnostics::CHANGE_MISFILED,
                &misfiled_message(root, found),
                &paths::shown(root, found.path()),
                None,
            )
        );
    }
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
                if let Some(suggest) = &found.suggest {
                    value.insert("suggest".into(), json!(suggest));
                }
                Value::Object(value)
            })
            .collect();
        document.insert("unresolved_refs".into(), json!(refs));
        let filed: Vec<Value> = misfiled
            .iter()
            .map(|found| {
                json!({
                    "file": paths::shown(root, found.path()),
                    "belongs": format!("changelog/changes/{}", found.belongs()),
                    "newest": found.newest(),
                    "committed": found.committed(),
                })
            })
            .collect();
        document.insert("misfiled".into(), json!(filed));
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
        if let Some(shallow) = &shallow {
            document.insert("shallow".into(), json!({ "commits": shallow.commits() }));
        }
        if let Err(exit) = vet::print_document(&Value::Object(document)) {
            return exit;
        }
    } else {
        outln!("head {}", resolution.head());
        for found in &unresolved {
            let field = found.field.unwrap_or("commit");
            outln!(
                "unresolved {} {field} {} ({})",
                found.file,
                found.raw,
                found.reason
            );
            if let Some(suggest) = &found.suggest {
                outln!("suggest {suggest}");
            }
        }
        for found in &misfiled {
            outln!("{}", misfiled_line(root, found));
        }
        for pair in &unused {
            outln!("unused replacement {} of {}", pair.from(), pair.record());
        }
        outln!(
            "refs check total={} resolved={} unresolved={} unused={} misfiled={}",
            resolution.refs().len(),
            resolution.refs().len() - unresolved.len(),
            unresolved.len(),
            unused.len(),
            misfiled.len()
        );
    }
    closing(
        if failed { Exit::Findings } else { Exit::Clean },
        cut_short,
        shallow.as_ref(),
    )
}

/// Every unresolved ref, with its group's proposal: a runnable `relmap
/// rewrites add` naming the first-parent commit that added each
/// document; a replaced commit git cannot date leaves `--committed` to
/// the author.
fn unresolved(
    root: &Path,
    resolution: &Resolution,
    indexing: &Indexing,
    shallow: Option<&Shallow>,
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
    // A commit git cannot date needs its timestamp from the author.
    let undated = |raw: &str| -> String {
        if resolution.committed(raw).is_some() {
            String::new()
        } else {
            format!(" --committed {raw}=YYYY-MM-DDTHH:MM:SSZ")
        }
    };
    let mut proposed = Vec::new();
    for (adder, refs) in &groups {
        let mut slugs: Vec<&str> = refs
            .iter()
            .filter_map(|found| match found.owner() {
                Owner::Change(slug) => Some(slug.as_str()),
                _ => None,
            })
            .collect();
        slugs.sort_unstable();
        slugs.dedup();
        let prefix = shared_prefix(&slugs);
        let short = &adder[..adder.len().min(12)];
        let fallback = {
            let listed = || {
                slugs
                    .iter()
                    .map(|slug| format!("'{slug}'"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let pattern = format!("{prefix}-*");
            let (slug, scope) = if prefix.is_empty() {
                (format!("squash-{short}"), listed())
            } else if slugs.len() > 1
                && slugs
                    .iter()
                    .all(|slug| changelog_model::covers(std::slice::from_ref(&pattern), slug))
            {
                (format!("{prefix}-squash"), format!("'{pattern}'"))
            } else {
                (format!("{prefix}-squash"), listed())
            };
            let mut raws: Vec<&str> = refs
                .iter()
                .filter(|found| matches!(found.owner(), Owner::Change(_)))
                .map(|found| found.raw())
                .collect();
            raws.sort_unstable();
            raws.dedup();
            let committed: String = raws.iter().map(|raw| undated(raw)).collect();
            format!("relmap rewrites add {slug} --fallback {adder} --changes {scope}{committed}")
        };
        for found in refs {
            let Err(why) = found.outcome() else {
                continue;
            };
            let field = match found.owner() {
                Owner::Change(_) => None,
                _ => Some("sealed at"),
            };
            let beyond = git::beyond(why, shallow);
            let suggest = match field {
                _ if beyond => None,
                None => Some(fallback.clone()),
                // A changes-scoped fallback does not cover release refs.
                Some(_) => {
                    let slug = if prefix.is_empty() {
                        format!("explicit-{short}")
                    } else {
                        format!("{prefix}-explicit")
                    };
                    Some(format!(
                        "relmap rewrites add {slug} --replace {}={adder}{}",
                        found.raw(),
                        undated(found.raw())
                    ))
                }
            };
            proposed.push(Unresolved {
                file: paths::shown(root, found.path()),
                field,
                raw: found.raw().to_owned(),
                reason: git::reason(why, shallow),
                beyond,
                suggest,
            });
        }
    }
    // A record no commit has added yet (drafted, or staged) names what
    // does not resolve all the same: it fails, with no rewrite to
    // suggest, as no commit of its own could have been rewritten.
    for found in resolution.refs() {
        let Err(why) = found.outcome() else {
            continue;
        };
        if adders.contains_key(found.path()) {
            continue;
        }
        proposed.push(Unresolved {
            file: paths::shown(root, found.path()),
            field: match found.owner() {
                Owner::Change(_) => None,
                _ => Some("sealed at"),
            },
            raw: found.raw().to_owned(),
            reason: git::reason(why, shallow),
            beyond: git::beyond(why, shallow),
            suggest: None,
        });
    }
    proposed.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.raw.cmp(&b.raw)));
    Ok(proposed)
}

/// The longest prefix of `slugs` that ends at a `-` boundary, or the
/// one slug there is.
fn shared_prefix<'a>(slugs: &[&'a str]) -> &'a str {
    let Some(first) = slugs.first() else {
        return "";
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
pub(crate) fn git_error(error: &GitError) {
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
