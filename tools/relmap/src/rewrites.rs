//! `relmap rewrites add`: write the rewrite record `refs check`
//! suggests, with each replaced commit's committer timestamp read from
//! git while git still holds it. It writes one new record and nothing
//! else; it never stages or commits.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use changelog_model::{Family, Identity, Owner};

use crate::Exit;
use crate::git;
use crate::refs;
use crate::session::Session;
use crate::vet;

/// The rewrite family's directory, from the root.
const REWRITES: &str = "changelog/rewrites";

/// What `rewrites add` was asked, as the command line gives it.
pub(crate) struct AddArgs {
    pub(crate) name: String,
    /// `OLD=NEW` pairs.
    pub(crate) replace: Vec<String>,
    pub(crate) fallback: Option<String>,
    /// The change slugs and slug patterns a fallback covers.
    pub(crate) changes: Vec<String>,
    /// `HASH=TIMESTAMP` for replaced commits git can no longer date.
    pub(crate) committed: Vec<String>,
    pub(crate) reason: Option<String>,
}

/// Run `relmap rewrites add NAME`: with `--replace OLD=NEW...` a manual
/// record of replace pairs; with `--fallback NEW --changes PATTERN...` a
/// fallback record listing as replaced every ref of the scoped changes
/// that does not resolve today. Each replaced commit carries the
/// committer timestamp git reports; one git cannot date must be given
/// with `--committed HASH=TIMESTAMP`. The record is filed under the UTC
/// day of its newest target commit, and a path that exists is refused.
pub(crate) fn add(session: &Session<'_>, args: &AddArgs) -> Exit {
    let (root, index, rewrites) = match vet::rewritten(session) {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    if !is_slug(&args.name) {
        eprintln!(
            "relmap: a rewrite record is named in kebab-case (a letter, then letters, digits and dashes), not {:?}",
            args.name
        );
        return Exit::Usage;
    }
    let taken = index
        .family(Family::Rewrites)
        .any(|entry| matches!(entry.identity(), Some(Identity::Slug(slug)) if slug == &args.name));
    if taken {
        eprintln!(
            "relmap: a rewrite record named {} exists already; name this one otherwise",
            args.name
        );
        return Exit::Findings;
    }
    let mut given: BTreeMap<&str, &str> = BTreeMap::new();
    for pair in &args.committed {
        match pair.split_once('=') {
            Some((hash, stamp)) if is_hash(hash) && is_timestamp(stamp) => {
                given.insert(hash, stamp);
            }
            _ => {
                eprintln!(
                    "relmap: --committed takes HASH=TIMESTAMP, a full commit hash and its committer time as YYYY-MM-DDTHH:MM:SSZ, not {pair:?}"
                );
                return Exit::Usage;
            }
        }
    }
    // Each target as the full commit it names.
    let target = |name: &str| -> Result<String, Exit> {
        if name.is_empty() || name.starts_with('-') {
            eprintln!("relmap: a replacement names a commit, not {name:?}");
            return Err(Exit::Usage);
        }
        match changelog_model::commit_named(root, name) {
            Ok((Some(commit), _)) => Ok(commit),
            Ok((None, _)) => {
                eprintln!("relmap: {name} names no commit of the repository");
                if let Some(shallow) = git::shallow(root) {
                    shallow.say();
                    return Err(Exit::Withheld);
                }
                Err(Exit::Findings)
            }
            Err(error) => {
                refs::git_error(&error);
                Err(Exit::Findings)
            }
        }
    };
    let (mode, reason, targets, replaced, body) = if let Some(new) = &args.fallback {
        let to = match target(new) {
            Ok(to) => to,
            Err(exit) => return exit,
        };
        let resolution = match changelog_model::resolve(root, index, rewrites) {
            Ok(resolution) => resolution,
            Err(error) => {
                refs::git_error(&error);
                return Exit::Findings;
            }
        };
        // Every ref of the scoped changes that does not resolve today.
        let unresolved: BTreeSet<&str> = resolution
            .refs()
            .iter()
            .filter(|found| found.outcome().is_err())
            .filter(|found| {
                matches!(found.owner(), Owner::Change(slug)
                    if changelog_model::covers(&args.changes, slug))
            })
            .map(|found| found.raw())
            .collect();
        if unresolved.is_empty() {
            eprintln!(
                "relmap: every ref of the changes {} resolves; a fallback has nothing to re-point",
                args.changes.join(" ")
            );
            return Exit::Findings;
        }
        let mut dated: Vec<(&str, &str)> = Vec::new();
        let mut undated: Vec<&str> = Vec::new();
        for raw in unresolved {
            match resolution
                .committed(raw)
                .or_else(|| given.get(raw).copied())
            {
                Some(stamp) => dated.push((raw, stamp)),
                None => undated.push(raw),
            }
        }
        if !undated.is_empty() {
            return cannot_date(&undated);
        }
        let mut body = format!("    fallback to=\"{to}\" {{\n");
        let scope: Vec<String> = args.changes.iter().map(|one| quoted(one)).collect();
        body.push_str(&format!("        changes {}\n", scope.join(" ")));
        for (raw, stamp) in &dated {
            body.push_str(&format!(
                "        replaced \"{raw}\" committed=\"{stamp}\"\n"
            ));
        }
        body.push_str("    }\n");
        (
            "fallback",
            format!("unresolved refs re-pointed to {to} by relmap rewrites add"),
            vec![to],
            dated.len(),
            body,
        )
    } else {
        let mut pairs: Vec<(&str, String)> = Vec::new();
        for pair in &args.replace {
            let Some((old, new)) = pair.split_once('=').filter(|(old, _)| is_hash(old)) else {
                eprintln!(
                    "relmap: --replace takes OLD=NEW, the replaced commit's full hash and the commit that replaces it, not {pair:?}"
                );
                return Exit::Usage;
            };
            match target(new) {
                Ok(to) => pairs.push((old, to)),
                Err(exit) => return exit,
            }
        }
        // git dates each replaced commit it still holds.
        let mut held: Vec<String> = Vec::new();
        for (old, _) in &pairs {
            match changelog_model::commit_named(root, old) {
                Ok((Some(_), _)) => held.push((*old).to_owned()),
                Ok((None, _)) => {}
                Err(error) => {
                    refs::git_error(&error);
                    return Exit::Findings;
                }
            }
        }
        let dates = match changelog_model::committer_dates(root, &held) {
            Ok((dates, _)) => dates,
            Err(error) => {
                refs::git_error(&error);
                return Exit::Findings;
            }
        };
        let mut body = String::new();
        let mut undated: Vec<&str> = Vec::new();
        for (old, to) in &pairs {
            match dates
                .get(*old)
                .map(String::as_str)
                .or_else(|| given.get(old).copied())
            {
                Some(stamp) => body.push_str(&format!(
                    "    replace from=\"{old}\" to=\"{to}\" committed=\"{stamp}\"\n"
                )),
                None => undated.push(old),
            }
        }
        if !undated.is_empty() {
            return cannot_date(&undated);
        }
        (
            "manual",
            "commits replaced, recorded by relmap rewrites add".to_owned(),
            pairs.iter().map(|(_, to)| to.clone()).collect(),
            pairs.len(),
            body,
        )
    };
    // Filed under the UTC day of its newest target, as the hook files
    // the records it writes.
    let dates = match changelog_model::committer_dates(root, &targets) {
        Ok((dates, _)) => dates,
        Err(error) => {
            refs::git_error(&error);
            return Exit::Findings;
        }
    };
    let Some(day) = dates.values().max().and_then(|stamp| stamp.get(..10)) else {
        eprintln!("relmap: cannot read the committer date of the replacing commit");
        return Exit::Findings;
    };
    let reason = args.reason.clone().unwrap_or(reason);
    let text = format!(
        "rewrite {} mode={mode} {{\n    reason {}\n{body}}}\n",
        args.name,
        quoted(&reason)
    );
    let file = format!("{REWRITES}/{}/{}.kdl", day.replace('-', "/"), args.name);
    match write(root, &file, &text) {
        Ok(()) => {
            // Laid out by the formatter `relmap check` holds it to, so
            // the record commits as written.
            crate::run::format_written(root, std::slice::from_ref(&file), "rewrites add");
            outln!("wrote {file} mode={mode} replaced={replaced}");
            Exit::Clean
        }
        Err(message) => {
            eprintln!("relmap: {message}");
            Exit::Findings
        }
    }
}

/// Say which replaced commits git cannot date, and how to give their
/// timestamps.
fn cannot_date(undated: &[&str]) -> Exit {
    for raw in undated {
        eprintln!(
            "relmap: git cannot date {raw}: the repository does not hold it. Give its committer timestamp: --committed {raw}=YYYY-MM-DDTHH:MM:SSZ"
        );
    }
    Exit::Findings
}

/// Write the new record at `file`, from the root; never over a file.
fn write(root: &Path, file: &str, text: &str) -> Result<(), String> {
    let path = root.join(file);
    if path.exists() {
        return Err(format!("{file} exists already; nothing was written"));
    }
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|error| format!("cannot write {file}: {error}"))
}

/// Whether `name` is a record slug: kebab-case from a letter.
fn is_slug(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// Whether `text` is a full commit hash, SHA-1 or SHA-256.
fn is_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `text` is `YYYY-MM-DDTHH:MM:SSZ`.
fn is_timestamp(text: &str) -> bool {
    let shape = b"dddd-dd-ddTdd:dd:ddZ";
    text.len() == shape.len()
        && text.bytes().zip(shape).all(|(byte, want)| match want {
            b'd' => byte.is_ascii_digit(),
            other => byte == *other,
        })
}

/// `text` as a quoted KDL string.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
