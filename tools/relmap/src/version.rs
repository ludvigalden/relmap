//! `relmap version`: the version a build of one component presents:
//! unknown while a change needing its release is unreleased or a
//! commit on its line uncovered, or when git is unavailable to look;
//! dirty while forced on this device.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use changelog_model::{GitError, Verdict};
use map_model::Outcome;
use map_proc::types::Line;
use release_model::{ChannelError, Legs, Marker, Presented};
use serde_json::{Value, json};

use crate::affected;
use crate::coverage::{self, Stop};
use crate::force::{Held, Slot};
use crate::vet::{self, Declared};
use crate::{Exit, Indexing};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The domain the short hash of unreleased changes is taken in, so it
/// never equals a buildprint or any other hash over the same bytes.
const UNRELEASED_DOMAIN: &str = "relmap unreleased v1";

/// How many lowercase hex digits of the hash a presented version
/// carries.
const SHORT_HASH_LEN: usize = 12;

/// What to present, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) component: String,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
    pub(crate) force: bool,
    pub(crate) indexing: &'a Indexing,
}

pub(crate) fn run(args: Args<'_>) -> Exit {
    let mapped = match vet::classified(args.root.clone()) {
        Ok(mapped) => mapped,
        Err(exit) => return exit,
    };
    let component = args.component.as_str();
    let line = match line_of(&mapped, component) {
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
    let declared = match vet::declared(args.root.clone(), args.indexing) {
        Ok(declared) => declared,
        Err(exit) => return exit,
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
    } = match declaring(&mapped, &declared, component, line.name.as_str()) {
        Ok(declaring) => declaring,
        Err(exit) => return exit,
    };
    let root = match canonical(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let undeclared = match undeclared(
        Some(root.clone()),
        args.indexing,
        &mapped,
        line.name.as_str(),
    ) {
        Ok(undeclared) => undeclared,
        Err(exit) => return exit,
    };
    let evaluated = undeclared.is_some();
    let undeclared = undeclared.unwrap_or_default();
    let forced = match forced(&root, component, &requiring, args.force) {
        Ok(forced) => forced,
        Err(exit) => return exit,
    };
    let legs = Legs {
        unreleased: short_hash(&declared, &unreleased),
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
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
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
/// changes that need its release, and the ones among them no release
/// of its line includes yet.
pub(crate) struct Declaring {
    pub(crate) requiring: BTreeSet<String>,
    pub(crate) unreleased: Vec<String>,
}

/// The declared leg of a build of `component` on `line`, read from the
/// map and the declared changes alone.
pub(crate) fn declaring(
    mapped: &vet::Mapped,
    declared: &Declared,
    component: &str,
    line: &str,
) -> Result<Declaring, Exit> {
    let outcomes = affected::outcomes(mapped, declared, component).map_err(|message| {
        eprintln!("relmap: {message}");
        Exit::Findings
    })?;
    let requiring: BTreeSet<String> = outcomes
        .into_iter()
        .filter(|(_, here)| here.contains(&Outcome::ReleaseRequired))
        .map(|(id, _)| id)
        .collect();
    let unreleased: Vec<String> = requiring
        .iter()
        .filter(|id| !released(declared, line, id))
        .cloned()
        .collect();
    Ok(Declaring {
        requiring,
        unreleased,
    })
}

/// Every line's changes that need its release and that no release of
/// the line includes yet, by line then change id: the declared leg of
/// every member's build, gathered per line.
pub(crate) fn unreleased_by_line(
    mapped: &vet::Mapped,
    declared: &Declared,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
    let mut found: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for (id, change) in &declared.changes {
        let walked = affected::walk(mapped, declared, id, change)?;
        for unit in &walked.units {
            if let (Outcome::ReleaseRequired, Some(line)) = (unit.outcome, &unit.line)
                && !released(declared, line, id)
            {
                found.entry(line.clone()).or_default().insert(id.clone());
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|(line, ids)| (line, ids.into_iter().collect()))
        .collect())
}

/// The uncovered commits on `line` since its last release, with their
/// subjects, whatever the coverage policy (it decides failure, not
/// content). `None` when git is unavailable; any other stop is an exit.
fn undeclared(
    root: Option<PathBuf>,
    indexing: &Indexing,
    mapped: &vet::Mapped,
    line: &str,
) -> Result<Option<Vec<(String, String)>>, Exit> {
    let (root, index, rewrites) = vet::rewritten(root, indexing)?;
    let settled = vet::settled(Some(root.clone()))?;
    let report = match coverage::assess_unread(&root, &index, &rewrites, &settled, mapped, None) {
        Ok((report, _)) => report,
        Err(Stop::Exit(exit)) => return Err(exit),
        Err(Stop::Git(error)) => {
            if let Some(why) = unavailable(&root, &error) {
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

/// Whether a release record of `line`, on any channel and sealed or
/// not, includes `id` without deferring it. A preview kept only for
/// audit still released what it includes.
fn released(declared: &Declared, line: &str, id: &str) -> bool {
    declared.releases.iter().any(|release| {
        release.line.as_str() == line
            && release
                .includes
                .iter()
                .any(|included| included.written() == id)
            && !release
                .deferrals
                .iter()
                .flat_map(|deferral| &deferral.changes)
                .any(|deferred| deferred.written() == id)
    })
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

/// The canonical repository root, which keys the device state.
pub(crate) fn canonical(root: Option<&Path>) -> Result<PathBuf, Exit> {
    let root = root.unwrap_or(Path::new("."));
    root.canonicalize().map_err(|error| {
        eprintln!("relmap: cannot open root {}: {error}", root.display());
        Exit::Usage
    })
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
