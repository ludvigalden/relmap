//! `relmap changes draft` and `place`: a branch's change records,
//! proposed from its uncovered commits and filed by their date. `draft`
//! only writes records, `place` only moves them and re-creates locks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use changelog_model::{MapNames, Misfiled, UncoveredRow};
use diagnostics::Failure;
use serde_json::{Value, json};

use crate::Exit;
use crate::coverage;
use crate::lock;
use crate::paths;
use crate::refs;
use crate::session::Session;
use crate::vet;

/// The JSON documents' shape version.
const SCHEMA: u32 = 1;

/// The change family's directory, from the root.
const CHANGES: &str = "changelog/changes";

/// What `changes draft` was asked.
pub(crate) struct DraftArgs {
    pub(crate) base: String,
    pub(crate) write: bool,
    pub(crate) json: bool,
    pub(crate) no_commits: bool,
}

/// One proposed change record.
struct Draft {
    /// The record's path, from the root.
    path: String,
    slug: String,
    /// The `YYYY/MM/DD` date directory: the UTC day of its newest
    /// commit.
    date: String,
    units: Vec<String>,
    touches: Vec<String>,
    /// Oldest first.
    commits: Vec<String>,
    text: String,
}

/// Run `relmap changes draft`: one record per distinct set of units
/// the uncovered commits of `BASE..HEAD` change, each naming its
/// commits oldest first and the units as touches, filed by its newest
/// commit, with an empty `summary` for the author to write. Printed, or
/// written with `--write`, which refuses a path that exists. A commit a
/// record names already is not drafted again.
pub(crate) fn draft(session: &Session<'_>, args: &DraftArgs) -> Exit {
    let loaded = (|| {
        let changelog = session.changelog()?;
        Ok::<_, Failure>((
            session.root()?,
            changelog,
            session.settled()?,
            session.mapped()?,
        ))
    })();
    let (root, changelog, settled, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let base = match coverage::base_of(root, &args.base) {
        Ok(base) => base,
        Err(exit) => return exit,
    };
    let (report, read) = match coverage::assess(
        root,
        &changelog.index,
        &changelog.rewrites,
        settled,
        mapped,
        &base.commits,
    ) {
        Ok(assessed) => assessed,
        Err(exit) => return exit,
    };
    let units_of = |path: &str| coverage::units(mapped, path);
    // One draft per distinct unit set, its commits in history order.
    let mut groups: BTreeMap<Vec<String>, Vec<&UncoveredRow>> = BTreeMap::new();
    for row in &report.uncovered {
        groups
            .entry(coverage::units_of_paths(&row.paths, &units_of))
            .or_default()
            .push(row);
    }
    let mut drafts: Vec<Draft> = groups
        .iter()
        .map(|(units, rows)| drafted(units, rows, args.no_commits, &|touch| mapped.claims(touch)))
        .collect();
    let mut written = 0usize;
    if args.write {
        if let Some(taken) = drafts.iter().find(|draft| root.join(&draft.path).exists()) {
            eprintln!(
                "relmap: {} exists already; nothing was written. Edit that record, or rename it and draft again",
                taken.path
            );
            return Exit::Findings;
        }
        for draft in &drafts {
            let path = root.join(&draft.path);
            let wrote = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, &draft.text));
            if let Err(error) = wrote {
                eprintln!("relmap: cannot write {}: {error}", draft.path);
                return Exit::Findings;
            }
            written += 1;
        }
        // Laid out by the formatter `relmap check` holds them to, so a
        // draft commits as written once its summary is.
        let paths: Vec<String> = drafts.iter().map(|draft| draft.path.clone()).collect();
        if !paths.is_empty() {
            crate::run::format_written(root, &paths, "changes draft");
        }
        // What is reported is the text as it lies on disk.
        for draft in &mut drafts {
            if let Ok(text) = std::fs::read_to_string(root.join(&draft.path)) {
                draft.text = text;
            }
        }
    }
    let shallow = read.shallow.as_ref();
    if args.json {
        let rows: Vec<Value> = drafts
            .iter()
            .map(|draft| {
                json!({
                    "path": draft.path,
                    "slug": draft.slug,
                    "date": draft.date,
                    "units": draft.units,
                    "touches": draft.touches,
                    "commits": draft.commits,
                    "text": draft.text,
                })
            })
            .collect();
        let mut document = json!({
            "schema": SCHEMA,
            "query": "changes draft",
            "head": report.head,
            "base": base.json(),
            "drafts": rows,
            "written": args.write,
        });
        if let (Some(shallow), Value::Object(members)) = (shallow, &mut document) {
            members.insert("shallow".into(), json!({ "commits": shallow.commits() }));
        }
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        outln!("head {}", report.head);
        outln!("{}", base.line());
        for draft in &drafts {
            let verb = if args.write { "wrote" } else { "draft" };
            outln!(
                "{verb} {} commits={} units [{}]",
                draft.path,
                draft.commits.len(),
                draft.units.join(" ")
            );
            if !args.write {
                out!("{}", draft.text);
            }
        }
        outln!(
            "changes draft base={} uncovered={} drafts={} written={written}",
            base.name,
            report.uncovered.len(),
            drafts.len()
        );
    }
    match shallow {
        Some(shallow) => {
            shallow.say();
            Exit::Withheld
        }
        None => Exit::Clean,
    }
}

/// The draft for the commits `rows`, which all change exactly `units`.
fn drafted(
    units: &[String],
    rows: &[&UncoveredRow],
    hashless: bool,
    claims: &dyn Fn(&str) -> bool,
) -> Draft {
    let named: Vec<&String> = units
        .iter()
        .filter(|unit| unit.as_str() != map_model::REPOSITORY_UNIT)
        .collect();
    // The units are the touches; a path the map does not claim never
    // is, since it would fail the link check.
    let mut touches: Vec<String> = named
        .iter()
        .filter(|unit| claims(unit))
        .map(|unit| (*unit).clone())
        .collect();
    if touches.is_empty() {
        touches = rows
            .iter()
            .flat_map(|row| &row.paths)
            .filter(|path| claims(path))
            .cloned()
            .collect();
        touches.sort();
        touches.dedup();
    }
    let commits: Vec<String> = rows.iter().map(|row| row.commit.clone()).collect();
    let newest = rows
        .iter()
        .map(|row| row.date.as_str())
        .max()
        .unwrap_or_default();
    let date = newest.replace('-', "/");
    let first = commits.first().map_or("", String::as_str);
    // Named for the first unit whose path has a segment to name it by;
    // the repository root (`.`) has none.
    let slug = format!(
        "draft-{}-{}",
        named
            .iter()
            .find_map(|unit| segment(unit))
            .unwrap_or_else(|| "repo".to_owned()),
        &first[..first.len().min(8)]
    );
    let mut text = String::from(
        "// Drafted by relmap changes draft. Write the summary, and the category\n// and impact where the configuration's defaults do not fit; then rename\n// the slug together with this file.\n",
    );
    text.push_str(&format!("change {slug} {{\n"));
    for row in rows {
        text.push_str(&format!("    // {}\n", row.subject));
    }
    text.push_str("    summary \"\"\n");
    if touches.is_empty() {
        text.push_str(
            "    // The map claims no path of these commits: name what the change touches.\n",
        );
    } else {
        let quoted: Vec<String> = touches.iter().map(|touch| quoted(touch)).collect();
        text.push_str(&format!("    touches {}\n", quoted.join(" ")));
    }
    // Without commit lines, the record takes the commits of the pull
    // request that adds it; the subjects above say which they are.
    if !hashless {
        for commit in &commits {
            text.push_str(&format!("    commit \"{commit}\"\n"));
        }
    }
    text.push_str("}\n");
    Draft {
        path: format!("{CHANGES}/{date}/{slug}.kdl"),
        slug,
        date,
        units: units.to_vec(),
        touches,
        commits,
        text,
    }
}

/// The last path segment of `unit`, as a slug may hold it: lower-case
/// letters, digits and single dashes; `None` for a unit whose path
/// names nothing a slug can hold.
fn segment(unit: &str) -> Option<String> {
    let last = unit.rsplit(['/', ':']).find(|part| !part.is_empty())?;
    let mut found = String::new();
    for letter in last.chars() {
        let kept = letter.to_ascii_lowercase();
        if kept.is_ascii_lowercase() || kept.is_ascii_digit() {
            found.push(kept);
        } else if !found.is_empty() && !found.ends_with('-') {
            found.push('-');
        }
    }
    let found = found.trim_end_matches('-');
    (!found.is_empty()).then(|| found.to_owned())
}

/// `text` as a quoted KDL string.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What `changes place` was asked.
pub(crate) struct PlaceArgs {
    pub(crate) write: bool,
    pub(crate) json: bool,
}

/// One misfiled record and what became of it.
struct Placed<'a> {
    found: &'a Misfiled,
    to: PathBuf,
    refused: Option<String>,
    moved: bool,
}

/// Run `relmap changes place`: every change record whose directory is
/// not its date (the `RELMAP-PATH005` set), with where it belongs. With
/// `--write` each file is moved, a date directory the move emptied is
/// removed, and every standing lock whose sources moved is re-created,
/// as the hooks re-create a stale lock. A move that would date a change
/// after a release that includes it is refused: that release is dated
/// too early, which is no filing mistake.
pub(crate) fn place(session: &Session<'_>, args: &PlaceArgs) -> Exit {
    let loaded = (|| {
        let changelog = session.changelog()?;
        Ok::<_, Failure>((session.root()?, changelog))
    })();
    let (root, changelog) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let (index, rewrites) = (&changelog.index, &changelog.rewrites);
    let resolution = match changelog_model::resolve(root, index, rewrites) {
        Ok(resolution) => resolution,
        Err(error) => {
            refs::git_error(&error);
            return Exit::Findings;
        }
    };
    let misfiled = changelog_model::misfiled(index, rewrites, &resolution);
    let changes = root.join(CHANGES);
    let mut placed: Vec<Placed<'_>> = misfiled
        .iter()
        .map(|found| {
            let to = found.target(&changes);
            let early = changelog
                .releases
                .lines()
                .flat_map(|(_, records)| records)
                .find(|release| {
                    release.date() < found.belongs()
                        && release.includes().iter().any(|slug| slug == found.slug())
                });
            let refused = match early {
                Some(release) => Some(format!(
                    "release {} {} (dated {}) includes change {}, whose newest commit dates it {}; the release is dated too early, which is not a filing mistake",
                    release.line(),
                    release.version(),
                    release.date(),
                    found.slug(),
                    found.belongs()
                )),
                None if to.exists() => Some(format!(
                    "{} exists already",
                    paths::shown(root, &to)
                )),
                None => None,
            };
            Placed {
                found,
                to,
                refused,
                moved: false,
            }
        })
        .collect();
    let mut exit = Exit::Clean;
    for one in &mut placed {
        let from = paths::shown(root, one.found.path());
        if let Some(why) = &one.refused {
            eprintln!("relmap: {from} is not moved: {why}");
            exit = Exit::Findings;
            continue;
        }
        if !args.write {
            exit = Exit::Findings;
            continue;
        }
        match relocate(&changes, one.found.path(), &one.to) {
            Ok(()) => one.moved = true,
            Err(error) => {
                eprintln!(
                    "relmap: cannot move {from} to {}: {error}",
                    paths::shown(root, &one.to)
                );
                exit = Exit::Findings;
            }
        }
    }
    let moved = placed.iter().filter(|one| one.moved).count();
    // The locks of the periods records moved out of and into no longer
    // match their sources.
    let mut locks = Vec::new();
    if moved > 0 {
        match lock::refresh_quietly(root, args.json) {
            Ok(touched) => locks = touched,
            Err(failed) => exit = failed,
        }
    }
    let refused = placed.iter().filter(|one| one.refused.is_some()).count();
    if args.json {
        let rows: Vec<Value> = placed
            .iter()
            .map(|one| {
                json!({
                    "file": paths::shown(root, one.found.path()),
                    "belongs": format!("{CHANGES}/{}", one.found.belongs()),
                    "to": paths::shown(root, &one.to),
                    "newest": one.found.newest(),
                    "committed": one.found.committed(),
                    "moved": one.moved,
                    "refused": one.refused,
                })
            })
            .collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "changes place",
            "head": resolution.head(),
            "misfiled": rows,
            "locks": locks,
        });
        if let Err(exit) = vet::print_document(&document) {
            return exit;
        }
    } else {
        for one in &placed {
            outln!("{}", refs::misfiled_line(root, one.found));
            if one.moved {
                outln!(
                    "moved {} to {}",
                    paths::shown(root, one.found.path()),
                    paths::shown(root, &one.to)
                );
            }
        }
        outln!(
            "changes place misfiled={} moved={moved} refused={refused}",
            placed.len()
        );
    }
    // A record naming a commit a shallow checkout does not hold was not
    // judged: nothing found there vouches for nothing.
    match refs::cut(root, &resolution) {
        Some(shallow) => {
            shallow.say();
            if exit == Exit::Clean {
                Exit::Withheld
            } else {
                exit
            }
        }
        None => exit,
    }
}

/// Move the record at `from` to `to`, then remove each date directory
/// under `changes` the move left empty, deepest first.
fn relocate(changes: &Path, from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(from, to)?;
    let mut emptied = from.parent();
    while let Some(dir) = emptied {
        if dir == changes || !dir.starts_with(changes) {
            break;
        }
        // Only an empty directory is removed; one that still holds a
        // record, or a lock beside it, ends the walk.
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        emptied = dir.parent();
    }
    Ok(())
}
