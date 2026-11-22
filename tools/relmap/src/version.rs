//! `relmap version`: the version a build of one component presents:
//! unknown while a change its release needs is unreleased on its
//! channel, a commit on its line is uncovered, or git cannot look;
//! dirty while forced on this device.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use changelog_model::{GitError, Verdict};
use map_kdl::types::Line;
use map_model::Outcome;
use release_model::{ChannelError, Legs, Marker, Presented, ReleaseState};
use serde_json::{Value, json};

use crate::Exit;
use crate::affected;
use crate::coverage::{self, Stop};
use crate::force::{Held, Slot};
use crate::session::Session;
use crate::vet::{self, Declared};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The domain the short hash of unreleased changes is taken in, so it
/// never equals a buildprint or any other hash over the same bytes.
const UNRELEASED_DOMAIN: &str = "relmap unreleased v1";

/// How many lowercase hex digits of the hash a presented version
/// carries.
const SHORT_HASH_LEN: usize = 12;

/// What to present, as the command line gives it.
pub(crate) struct Args {
    pub(crate) component: String,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
    pub(crate) force: bool,
}

pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let mapped = match session.mapped() {
        Ok(mapped) => mapped,
        Err(failure) => return failure.into(),
    };
    let component = args.component.as_str();
    let line = match line_of(mapped, component) {
        Ok(line) => line,
        Err(exit) => return exit,
    };
    let channels: Vec<&str> = line
        .channels
        .iter()
        .map(|channel| channel.as_str())
        .collect();
    let channel = match release_model::channel(&channels, args.channel.as_deref()) {
        Ok(channel) => channel,
        Err(ChannelError::Undeclared(asked)) => {
            eprintln!(
                "relmap: line {} does not release on channel {asked}; its channels are {}",
                line.name.as_str(),
                channels.join(" ")
            );
            return Exit::Usage;
        }
        Err(_) => {
            eprintln!(
                "relmap: line {} releases on {}; name one with --channel",
                line.name.as_str(),
                channels.join(" ")
            );
            return Exit::Usage;
        }
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let base = release_model::base(
        &declared.records,
        &declared.config,
        line.name.as_str(),
        &channel,
        line.initial_version.as_str(),
    );
    let Declaring {
        requiring,
        unreleased,
    } = match declaring(
        mapped,
        declared,
        component,
        line.name.as_str(),
        Some(&channel),
    ) {
        Ok(declaring) => declaring,
        Err(exit) => return exit,
    };
    let root = match session.root() {
        Ok(root) => root,
        Err(failure) => return failure.into(),
    };
    let undeclared = match undeclared(session, mapped, line.name.as_str()) {
        Ok(undeclared) => undeclared,
        Err(exit) => return exit,
    };
    let evaluated = undeclared.is_some();
    let undeclared = undeclared.unwrap_or_default();
    let forced = match forced(root, component, &requiring, args.force) {
        Ok(forced) => forced,
        Err(exit) => return exit,
    };
    let legs = Legs {
        unreleased: short_hash(declared, &unreleased),
        undeclared: !evaluated || !undeclared.is_empty(),
        forced,
    };
    let marker = release_model::marker(&legs);
    let presented = Presented {
        base: base.version.clone(),
        marker: marker.clone(),
    };
    if args.json {
        let document = json!({
            "schema": SCHEMA,
            "query": "version",
            "component": component,
            "line": line.name.as_str(),
            "channel": channel,
            "base": base.version,
            "base_from": base.source.word(),
            "presented": presented.to_string(),
            "state": state(&legs, &marker, evaluated, &undeclared),
        });
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        println!("{presented}");
    }
    Exit::Clean
}

/// The release line of `component`, which must be a component of the
/// map in some line; a usage error naming why otherwise.
pub(crate) fn line_of<'m>(mapped: &'m vet::Mapped, component: &str) -> Result<&'m Line, Exit> {
    if mapped
        .classified
        .components()
        .all(|(path, _)| path != component)
    {
        eprintln!("relmap: {component} is not a component of the map");
        return Err(Exit::Usage);
    }
    mapped
        .graph
        .line(component)
        .and_then(|name| mapped.model.lines().find(|line| line.name.as_str() == name))
        .ok_or_else(|| {
            eprintln!(
                "relmap: {component} is in no release line, so it has no version to present; relmap fingerprint {component} identifies its build"
            );
            Exit::Usage
        })
}

/// What the declared changes say about a build of one component: the
/// changes that need its release, and the ones among them its line has
/// not released on the channel the build targets.
pub(crate) struct Declaring {
    pub(crate) requiring: BTreeSet<String>,
    pub(crate) unreleased: Vec<String>,
}

/// The declared leg of a build of `component` on `line` targeting
/// `channel`, or released on any channel that is not ephemeral when
/// none is given, read from the map and the declared changes alone.
pub(crate) fn declaring(
    mapped: &vet::Mapped,
    declared: &Declared,
    component: &str,
    line: &str,
    channel: Option<&str>,
) -> Result<Declaring, Exit> {
    let fail = |message: String| {
        eprintln!("relmap: {message}");
        Exit::Findings
    };
    let outcomes = affected::outcomes(mapped, declared, component).map_err(fail)?;
    let requiring: BTreeSet<String> = outcomes
        .into_iter()
        .filter(|(_, here)| here.contains(&Outcome::ReleaseRequired))
        .map(|(id, _)| id)
        .collect();
    let released = ReleaseState::new(&declared.records, &declared.config)
        .released_changes(Some(line), channel)
        .map_err(fail)?;
    let unreleased: Vec<String> = requiring
        .iter()
        .filter(|id| !released.contains(*id))
        .cloned()
        .collect();
    Ok(Declaring {
        requiring,
        unreleased,
    })
}

/// Every line's changes that need its release, by line then change id,
/// and of them those the line has not released on any channel that is
/// not ephemeral: what decide counts as waiting for a release record.
pub(crate) fn needs_by_line(
    mapped: &vet::Mapped,
    declared: &Declared,
) -> Result<(ByLine, ByLine), String> {
    let state = ReleaseState::new(&declared.records, &declared.config);
    let mut released: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut needs: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut found: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for (id, change) in &declared.changes {
        let walked = affected::walk(mapped, declared, id, change)?;
        for unit in &walked.units {
            let (Outcome::ReleaseRequired, Some(line)) = (unit.outcome, &unit.line) else {
                continue;
            };
            if !released.contains_key(line) {
                released.insert(line.clone(), state.released_changes(Some(line), None)?);
            }
            needs.entry(line.clone()).or_default().insert(id.clone());
            if !released[line].contains(id) {
                found.entry(line.clone()).or_default().insert(id.clone());
            }
        }
    }
    let listed = |by: std::collections::BTreeMap<String, BTreeSet<String>>| -> ByLine {
        by.into_iter()
            .map(|(line, ids)| (line, ids.into_iter().collect()))
            .collect()
    };
    Ok((listed(needs), listed(found)))
}

/// Change ids by line.
pub(crate) type ByLine = std::collections::BTreeMap<String, Vec<String>>;

/// The uncovered commits on `line` since its last release, with their
/// subjects, whatever the coverage policy (it decides failure, not
/// content). `None` when git is unavailable; any other stop is an exit.
fn undeclared(
    session: &Session<'_>,
    mapped: &vet::Mapped,
    line: &str,
) -> Result<Option<Vec<(String, String)>>, Exit> {
    let (root, index, rewrites) = vet::rewritten(session)?;
    let settled = session.settled()?;
    let report = match coverage::assess_unread(root, index, rewrites, settled, mapped, &[]) {
        Ok((report, _)) => report,
        Err(Stop::Exit(exit)) => return Err(exit),
        Err(Stop::Git(error)) => {
            if let Some(why) = unavailable(root, &error) {
                eprintln!(
                    "relmap: note: {why}, so undeclared commits were not looked for and the build is unknown"
                );
                return Ok(None);
            }
            coverage::git_error(&error);
            return Err(Exit::Findings);
        }
    };
    Ok(Some(
        report
            .in_scope
            .into_iter()
            .filter(|row| row.verdict == Verdict::Uncovered && row.lines.iter().any(|l| l == line))
            .map(|row| (row.commit, row.subject))
            .collect(),
    ))
}

/// Why git is unavailable to `root`, when that is what `error` means:
/// git cannot be found, or `root` lies in no repository. A `.git` entry
/// git would have reached and rejected is a broken repository, not an
/// absent one, and is not excused.
fn unavailable(root: &Path, error: &GitError) -> Option<&'static str> {
    match error {
        GitError::Spawn(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some("git is not on PATH")
        }
        GitError::Failed { stderr, .. }
            if stderr.contains("not a git repository") && !holds_git_entry(root) =>
        {
            Some("the root is in no git repository")
        }
        _ => None,
    }
}

/// Whether a `.git` entry lies where git looks for one from `root`: at
/// `root`, then upward, never into a GIT_CEILING_DIRECTORIES entry.
fn holds_git_entry(root: &Path) -> bool {
    let ceilings: Vec<PathBuf> = std::env::var_os("GIT_CEILING_DIRECTORIES")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    if root.join(".git").exists() {
        return true;
    }
    root.ancestors()
        .skip(1)
        .take_while(|dir| !ceilings.iter().any(|ceiling| ceiling == dir))
        .any(|dir| dir.join(".git").exists())
}

/// The short hash of the unreleased changes: their declared content,
/// without commit references, in id order. `None` when there are none.
pub(crate) fn short_hash(declared: &Declared, unreleased: &[String]) -> Option<String> {
    if unreleased.is_empty() {
        return None;
    }
    let contents: Vec<Value> = unreleased
        .iter()
        .filter_map(|id| declared.changes.get(id))
        .map(affected::content)
        .collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(UNRELEASED_DOMAIN.as_bytes());
    hasher.update(&[0]);
    hasher.update(Value::Array(contents).to_string().as_bytes());
    let mut hex = hasher.finalize().to_hex().to_string();
    hex.truncate(SHORT_HASH_LEN);
    Some(hex)
}

/// Whether the build is forced. A recorded state holds until a change
/// needing the component's release appears that it did not record,
/// which clears it; an unreadable one counts as absent.
fn forced(
    root: &Path,
    component: &str,
    requiring: &BTreeSet<String>,
    force: bool,
) -> Result<bool, Exit> {
    let slot = Slot::of(root, component);
    if force {
        let Some(slot) = slot else {
            eprintln!("relmap: no user cache directory (HOME is unset); cannot force {component}");
            return Err(Exit::Findings);
        };
        return match slot.save(requiring) {
            Ok(()) => Ok(true),
            Err(error) => {
                eprintln!(
                    "relmap: cannot record {component} as forced in {}: {error}",
                    slot.path().display()
                );
                Err(Exit::Findings)
            }
        };
    }
    let Some(slot) = slot else {
        return Ok(false);
    };
    match slot.load() {
        Held::Absent => Ok(false),
        Held::Corrupt(detail) => {
            eprintln!(
                "relmap: note: ignoring the forced-build state {} ({detail})",
                slot.path().display()
            );
            Ok(false)
        }
        Held::Forced(recorded) if requiring.is_subset(&recorded) => Ok(true),
        Held::Forced(_) => {
            if let Err(error) = slot.clear() {
                eprintln!(
                    "relmap: note: a new change cleared the forced build of {component}, but {} stays: {error}",
                    slot.path().display()
                );
            }
            Ok(false)
        }
    }
}

/// What the build is, beside its presented string: each marker's
/// cause, whether undeclared commits were looked for, and the short
/// hash when the presented version carries it.
pub(crate) fn state(
    legs: &Legs,
    marker: &Marker,
    evaluated: bool,
    undeclared: &[(String, String)],
) -> Value {
    let mut state = json!({
        "unknown": legs.unreleased.is_some() || legs.undeclared,
        "dirty": legs.forced,
        "undeclared_evaluated": evaluated,
        "undeclared": undeclared
            .iter()
            .map(|(commit, subject)| json!({ "commit": commit, "subject": subject }))
            .collect::<Vec<_>>(),
    });
    if let Marker::Unknown {
        short_hash: Some(hash),
    } = marker
    {
        state["short_hash"] = json!(hash);
    }
    state
}
