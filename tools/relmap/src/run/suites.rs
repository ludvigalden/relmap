//! A test run's suites: the request's candidates, their known cases, the
//! selection with reasons, and the batches handed to the planner and
//! reported by the executor.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use map_model::{Direction, EdgeKind};
use run_exec::evidence::{self, Evidence};
use run_exec::{CasesContext, Options, Postlude, SuiteContext};
use run_model::cases::SuiteRun;
use run_model::glob::under;
use run_model::index::Index as _;
use run_model::model::ActionKind;
use run_model::scope::{Scope, ScopeError};
use run_model::status::Cause;
use test_model::cases::{Case, SuiteIndex, split_ref};
use test_model::select::{
    self, Candidate, Change, Reading, Reason, Seed, Selection, State, SuiteSelection, WholeRun,
};
use test_model::{Dispatch, Suite};

use super::{Request, World, batching, commits, guard, refuse};
use crate::Exit;
use crate::discovery::{self, Cache, Known};

/// The flags of a test request that say which cases it means.
#[derive(Clone, Debug, Default, clap::Args)]
pub(crate) struct SelectFlags {
    /// Run this case, by NS.SUITE::ID; repeatable
    #[arg(long = "case", value_name = "NS.SUITE::ID")]
    pub(crate) cases: Vec<String>,
    /// Run every case of this suite; a suite that does not run whole
    /// unasked also takes --whole; repeatable
    #[arg(long = "suite", value_name = "NS.SUITE")]
    pub(crate) suites: Vec<String>,
    /// Why the suites named with --suite run whole; kept in the summary
    #[arg(long, value_name = "REASON", requires = "suites")]
    pub(crate) whole: Option<String>,
    /// Keep only the cases carrying this tag or one that descends from
    /// it; repeatable
    #[arg(long = "tag", value_name = "TAG")]
    pub(crate) tags: Vec<String>,
    /// Keep only the cases that cover this id; repeatable
    #[arg(long = "covers", value_name = "ID")]
    pub(crate) covers: Vec<String>,
    /// Leave this case out, with the reason said; repeatable
    #[arg(long = "exclude", value_name = "NS.SUITE::ID=REASON")]
    pub(crate) excludes: Vec<String>,
    /// Test what the paths that differ between the base and the work
    /// tree reach, untracked files included (the base: --base, else the
    /// merge base with the upstream, or the default branch's where that
    /// is later or there is no upstream)
    #[arg(long)]
    pub(crate) changed: bool,
    /// Test what the changed paths listed in this file reach, one
    /// STATUS<TAB>PATH per line as `git diff --name-status` prints
    /// them; `-` reads standard input
    #[arg(long = "paths-from", value_name = "FILE", conflicts_with = "changed")]
    pub(crate) paths_from: Option<String>,
    #[command(flatten)]
    pub(crate) batching: super::batching::BatchFlags,
}

impl SelectFlags {
    /// Whether the request says anything only a test over suites reads.
    pub(crate) fn any(&self) -> bool {
        self.selects() || self.batching.any()
    }

    /// Whether the request names cases, suites or a change at all.
    fn selects(&self) -> bool {
        !self.cases.is_empty()
            || !self.suites.is_empty()
            || self.whole.is_some()
            || !self.tags.is_empty()
            || !self.covers.is_empty()
            || !self.excludes.is_empty()
            || self.changed
            || self.paths_from.is_some()
    }

    /// Whether a filter narrows the request.
    fn filtered(&self) -> bool {
        !self.tags.is_empty() || !self.covers.is_empty()
    }
}

/// The flags of a test run that concern its suites.
#[derive(Clone, Debug, Default, clap::Args)]
pub(crate) struct SuiteFlags {
    #[command(flatten)]
    pub(crate) select: SelectFlags,
    /// Keep the run's evidence tree under this directory instead of the
    /// user's state directory
    #[arg(long, value_name = "DIR", conflicts_with = "no_evidence")]
    pub(crate) evidence: Option<PathBuf>,
    /// Keep no evidence tree; the summary then says `evidence: none`
    #[arg(long)]
    pub(crate) no_evidence: bool,
    /// The earlier run this one answers, by its run id: every case run
    /// here must not have passed there; with no case named, the cases
    /// that did not pass there are the ones run
    #[arg(long, value_name = "RUN-ID", conflicts_with = "no_evidence")]
    pub(crate) confirms: Option<String>,
}

/// What a request's paths and change source come to.
pub(crate) struct Sourced {
    /// The paths the planner is asked about.
    pub(crate) scope: Scope,
    /// The changed paths, when the request names a change source.
    changes: Option<Vec<(Change, String)>>,
    /// The request names a change source and nothing changed: what to
    /// say of it.
    pub(crate) nothing: Option<&'static str>,
}

/// A change source's paths.
struct Listed {
    changes: Vec<(Change, String)>,
    /// Paths a merge of the default branch brought in were left out.
    left_out: bool,
}

/// One line of a change listing: a status and its paths.
fn change_line(line: &str) -> Result<Vec<(Change, String)>, String> {
    let mut fields = line.split('\t');
    let status = fields.next().unwrap_or_default();
    let first = fields.next().filter(|path| !path.is_empty());
    let second = fields.next().filter(|path| !path.is_empty());
    let Some(first) = first else {
        return Err(format!(
            "`{line}` is no change: a line is STATUS<TAB>PATH, as `git diff --name-status` prints it"
        ));
    };
    match (status.chars().next(), second) {
        (Some('A'), None) => Ok(vec![(Change::Added, first.to_owned())]),
        (Some('M' | 'T'), None) => Ok(vec![(Change::Modified, first.to_owned())]),
        (Some('D'), None) => Ok(vec![(Change::Deleted, first.to_owned())]),
        // A rename leaves its old path and makes its new one; a copy
        // only makes one.
        (Some('R'), Some(new)) => Ok(vec![
            (Change::Deleted, first.to_owned()),
            (Change::Added, new.to_owned()),
        ]),
        (Some('C'), Some(new)) => Ok(vec![(Change::Added, new.to_owned())]),
        _ => Err(format!(
            "`{line}` is no change: the status is A, M, T or D with one path, or R or C with the old and the new one"
        )),
    }
}

/// The paths that differ between the base and the work tree, untracked
/// files included, those an unpushed merge of the default branch brought
/// in left out.
fn git_changes(world: &World, options: &Options) -> Result<Listed, String> {
    let root = &world.root;
    let start =
        commits::start(root, options).map_err(|why| format!("--changed needs a base: {why}"))?;
    let base = &start.base;
    // NUL-separated, so a path is read as it is, whatever it holds (a
    // tab, a quote, a line break), never as git quotes it for a reader.
    let Some(diff) = commits::git(
        root,
        &[
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            "--relative",
            base,
            "--",
        ],
    ) else {
        return Err(format!("git cannot compare the work tree with {base}"));
    };
    let mut changes = Vec::new();
    let mut fields = diff.split('\0').filter(|field| !field.is_empty());
    while let Some(status) = fields.next() {
        let first = fields
            .next()
            .ok_or_else(|| format!("git listed the status {status} with no path"))?;
        let paired = status.starts_with(['R', 'C']);
        let second = if paired { fields.next() } else { None };
        match (status.chars().next(), second) {
            (Some('A'), _) => changes.push((Change::Added, first.to_owned())),
            // An unmerged path, in a merge being resolved, is changed.
            (Some('M' | 'T' | 'U'), _) => changes.push((Change::Modified, first.to_owned())),
            (Some('D'), _) => changes.push((Change::Deleted, first.to_owned())),
            (Some('R'), Some(new)) => {
                changes.push((Change::Deleted, first.to_owned()));
                changes.push((Change::Added, new.to_owned()));
            }
            (Some('C'), Some(new)) => changes.push((Change::Added, new.to_owned())),
            _ => {
                return Err(format!(
                    "git listed the status {status}, which is no change"
                ));
            }
        }
    }
    let mut left_out = false;
    if let Some(merged) = start.merged(root) {
        left_out = changes.iter().any(|(_, path)| merged.paths.contains(path));
        changes.retain(|(_, path)| !merged.paths.contains(path));
        let listed: BTreeSet<&String> = changes.iter().map(|(_, path)| path).collect();
        let undone: Vec<_> = merged
            .kept_out
            .iter()
            .filter(|path| !listed.contains(path))
            .map(|path| {
                let held = std::fs::symlink_metadata(root.join(path)).is_ok();
                let change = if held {
                    Change::Modified
                } else {
                    Change::Deleted
                };
                (change, path.clone())
            })
            .collect();
        changes.extend(undone);
    }
    let untracked = commits::git(root, &["ls-files", "-z", "--others", "--exclude-standard"])
        .unwrap_or_default();
    for path in untracked.split('\0').filter(|path| !path.is_empty()) {
        changes.push((Change::Added, path.to_owned()));
    }
    Ok(Listed { changes, left_out })
}

/// The scope and the changes a test request names. Positional paths
/// are typed in the current directory; a change listing names paths
/// from the repository's root.
pub(crate) fn sources(
    world: &World,
    options: &Options,
    request: &Request,
    json: bool,
) -> Result<Sourced, Exit> {
    let flags = &request.suites.select;
    let typed = world.scope(&request.paths, false, json)?;
    if !flags.changed && flags.paths_from.is_none() {
        return Ok(Sourced {
            scope: typed,
            changes: None,
            nothing: None,
        });
    }
    let unreadable = |message: &str| {
        refuse(
            json,
            &diagnostics::CHANGES_UNREADABLE,
            message,
            "the request",
            Cause::Usage,
            Exit::Usage,
        )
    };
    let listed = match &flags.paths_from {
        None => git_changes(world, options),
        Some(from) => {
            let text = if from == "-" {
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .map(|_| text)
                    .map_err(|error| format!("standard input does not read: {error}"))
            } else {
                std::fs::read_to_string(from)
                    .map_err(|error| format!("{from} does not read: {error}"))
            };
            text.and_then(|text| {
                let mut changes = Vec::new();
                for line in text.lines().filter(|line| !line.trim().is_empty()) {
                    changes.extend(change_line(line)?);
                }
                Ok(Listed {
                    changes,
                    left_out: false,
                })
            })
        }
    };
    let Listed {
        changes: listed,
        left_out,
    } = listed.map_err(|message| unreadable(&message))?;
    // Each path once, from the root; one that is gone must be said to
    // be.
    let mut changes: BTreeMap<String, Change> = BTreeMap::new();
    let mut errors: Vec<ScopeError> = Vec::new();
    for (change, path) in listed {
        let Some(path) = run_model::glob::normalize(&path) else {
            errors.push(ScopeError::OutsideRepository(path));
            continue;
        };
        let exists = std::fs::symlink_metadata(world.root.join(&path)).is_ok();
        if !exists && change != Change::Deleted {
            errors.push(ScopeError::Missing(path));
            continue;
        }
        // A path both left and made (renamed away and back) changed.
        changes
            .entry(path)
            .and_modify(|held| {
                if *held != change {
                    *held = Change::Modified;
                }
            })
            .or_insert(change);
    }
    if !errors.is_empty() {
        for error in &errors {
            eprintln!(
                "{}",
                diagnostics::render(
                    diagnostics::Level::Error,
                    run_model::codes::of_scope_error(error),
                    &error.to_string(),
                    "the request",
                    None,
                )
            );
        }
        super::refusal_record(json, Cause::Usage, Exit::Usage);
        return Err(Exit::Usage);
    }
    let mut paths: Vec<String> = changes.keys().cloned().collect();
    if !request.paths.is_empty() {
        paths.extend(typed.paths.iter().cloned());
    }
    paths.sort();
    paths.dedup();
    let nothing = paths.is_empty();
    let scope = if nothing {
        Scope::whole()
    } else {
        // As a hook's staged paths: from the root, one that is gone or
        // lies in no area kept.
        world.scope(&paths, true, json)?
    };
    Ok(Sourced {
        scope,
        changes: Some(
            changes
                .into_iter()
                .map(|(path, change)| (change, path))
                .collect(),
        ),
        nothing: nothing.then_some(if left_out {
            "only what a merge of the default branch brought in differs from the base: the request selects nothing"
        } else {
            "no path differs from the base: the request selects nothing"
        }),
    })
}

fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// The suites the request may run: those whose action the request's
/// `--only` and `--kind` leave in.
fn candidates<'a>(world: &'a World, options: &Options) -> Vec<&'a Suite> {
    if !options.kinds.is_empty() && !options.kinds.contains(&ActionKind::Test) {
        return Vec::new();
    }
    world
        .mapped
        .tests
        .suites
        .values()
        .filter(|suite| world.decls.actions.contains_key(&suite.action))
        .filter(|suite| options.only.is_empty() || options.only.contains(&suite.action))
        .collect()
}

/// A diagnostic of a suite, as the run's report writes it.
fn problem(code: &'static diagnostics::Code, message: &str, at: &str) -> String {
    diagnostics::render(diagnostics::Level::Error, code, message, at, None)
}

/// The members of a suite's record known before it runs.
fn suite_record(
    suite: &Suite,
    index: &SuiteIndex,
    chosen: &SuiteSelection,
    how: Option<&str>,
) -> Vec<(String, String)> {
    let mut discovery = serde_json::Map::new();
    discovery.insert("mode".into(), suite.discovery().into());
    discovery.insert(
        "source".into(),
        index
            .source
            .map_or(serde_json::Value::Null, |source| source.as_str().into()),
    );
    discovery.insert(
        "key".into(),
        index
            .key
            .clone()
            .map_or(serde_json::Value::Null, Into::into),
    );
    let (engine, version) = match &index.engine {
        Some((engine, version)) => (engine.clone().into(), version.clone().into()),
        None => (serde_json::Value::Null, serde_json::Value::Null),
    };
    discovery.insert("engine".into(), engine);
    discovery.insert("engine_version".into(), version);
    discovery.insert("deps".into(), index.knowledge.as_str().into());
    if let Some(how) = how {
        discovery.insert("how".into(), how.into());
    }
    let mut record = vec![
        (
            "discovery".to_owned(),
            serde_json::Value::Object(discovery).to_string(),
        ),
        ("whole".to_owned(), quoted(chosen.whole.as_str())),
    ];
    if !chosen.notes.is_empty() {
        record.push((
            "notes".to_owned(),
            serde_json::json!(chosen.notes).to_string(),
        ));
    }
    record
}

fn reason_json(reason: &Reason) -> serde_json::Value {
    let mut record = serde_json::json!({
        "kind": reason.kind,
        "path": reason.path,
        "change": reason.change.map(Change::letter),
        "via": reason.via,
    });
    if let Some(digests) = &reason.digest {
        record["digest"] = serde_json::json!({
            "base": digests.base,
            "head": digests.head,
            "verdict": digests.verdict,
        });
    }
    record
}

/// One reason as the human view says it, with the digests of its
/// dependency where either side gave one.
fn reason_line(reason: &Reason) -> String {
    let line = reason_words(reason);
    match &reason.digest {
        Some(digests) => format!(
            "{line}  digest {} -> {} ({})",
            digests.base.as_deref().unwrap_or("none"),
            digests.head.as_deref().unwrap_or("none"),
            digests.verdict
        ),
        None => line,
    }
}

fn reason_words(reason: &Reason) -> String {
    let path = reason.path.as_deref().unwrap_or_default();
    match (reason.change, reason.kind) {
        (Some(change), "requires") => format!(
            "requires {} through {path}  changed {}",
            reason.via.join(" "),
            change.letter()
        ),
        (Some(change), kind) => {
            let role = if reason.via.is_empty() {
                String::new()
            } else {
                format!(" ({})", reason.via.join(" "))
            };
            format!("{kind} {path}{role}  changed {}", change.letter())
        }
        (None, kind @ ("exercises" | "binds")) => {
            // The chain: the changed unit, then an edge and the unit it
            // leads to, up to the exercised one.
            let mut chain = String::new();
            let mut parts = reason.via.iter();
            if let Some(start) = parts.next() {
                chain.push_str(start);
            }
            let rest: Vec<&String> = parts.collect();
            for pair in rest.chunks(2) {
                if let [kind, _] = pair {
                    chain.push_str(&format!(" ({kind})"));
                }
                if let [_, unit] = pair
                    && Some(*unit) != reason.via.last()
                {
                    chain.push_str(&format!(" {unit}"));
                }
            }
            if reason.via.len() > 1 {
                format!("{kind} {path} via {chain}")
            } else {
                format!("{kind} {path}  changed")
            }
        }
        (None, kind) => kind.to_owned(),
    }
}

/// What resolves an undecided entry.
/// `labels` are those a whole run asks for.
fn remedy(suite: &str, why: &str, coarse: bool, labels: &[&str]) -> String {
    let with: String = labels
        .iter()
        .map(|label| format!(" --with {label}"))
        .collect();
    let whole = format!("run all of it with --suite {suite} --whole \"REASON\"{with}");
    match why {
        "scope-only" if coarse => format!(
            "only the ids of {suite} are known; run `relmap discover {suite}`, then the same request"
        ),
        "scope-only" => format!(
            "no case of {suite} is known to depend on it and none is known not to; promise the path with `complete` in the suite, or {whole}"
        ),
        "base-unknown" => format!("it is gone and nothing recorded what depended on it; {whole}"),
        "topology-changed" => {
            format!("the map itself changed and nothing recorded how it read before; {whole}")
        }
        "opaque" => format!(
            "the suite declares no discovery, so it is selectable only whole; {whole}, or declare `whole allow`"
        ),
        "not-discovered" => "its cases are unknown; fix its discovery".to_owned(),
        "binding-drift" => {
            "make the case's own binding and the relate rules that bind it agree".to_owned()
        }
        _ => "fix the case or what it names".to_owned(),
    }
}

/// The most selected cases the human view of a run spells out per
/// suite; a plan spells out every one.
const SPELLED: usize = 20;

/// Prepares the suites of a test run: discovers what can be known of
/// each candidate without running it, selects its cases, and puts the
/// batches, the selection's records and the run's evidence tree into
/// `options`. A request no suite is a candidate of is left as it is.
pub(crate) fn prepare(
    world: &World,
    options: &mut Options,
    request: &Request,
    sourced: &Sourced,
    plan_only: bool,
) -> Result<(), Exit> {
    let flags = &request.suites;
    let chosen = &flags.select;
    let json = options.json;
    let usage = |code: &'static diagnostics::Code, message: &str| {
        refuse(
            json,
            code,
            message,
            "the request",
            Cause::Usage,
            Exit::Usage,
        )
    };
    // ---- what the request names ---------------------------------------
    let mut asked = select::Request {
        whole: chosen.whole.clone(),
        suites: chosen.suites.clone(),
        tags: chosen.tags.clone(),
        covers: chosen.covers.clone(),
        with: options.with.clone(),
        ..select::Request::default()
    };
    if chosen
        .whole
        .as_deref()
        .is_some_and(|reason| reason.trim().is_empty())
    {
        return Err(usage(
            &diagnostics::SUITE_NEEDS_WHOLE_REASON,
            "--whole takes the reason the suite runs whole; it is kept in the summary",
        ));
    }
    for reference in &chosen.cases {
        let Some((suite, id)) = split_ref(reference) else {
            return Err(usage(
                &diagnostics::CASE_UNKNOWN,
                &format!("{reference} names no case: a case is NS.SUITE::ID"),
            ));
        };
        asked.cases.push((suite.to_owned(), id.to_owned()));
    }
    for exclude in &chosen.excludes {
        // The reason follows the last `=`: an id may hold one.
        let parsed = exclude
            .rsplit_once('=')
            .filter(|(_, reason)| !reason.trim().is_empty())
            .and_then(|(reference, reason)| Some((split_ref(reference)?, reason)));
        let Some(((suite, id), reason)) = parsed else {
            return Err(usage(
                &diagnostics::EXCLUDE_WITHOUT_REASON,
                &format!(
                    "--exclude {exclude} gives no reason: an exclusion is NS.SUITE::ID=REASON, and the reason is reported"
                ),
            ));
        };
        asked
            .excludes
            .push((suite.to_owned(), id.to_owned(), reason.trim().to_owned()));
    }
    let suites = candidates(world, options);
    if suites.is_empty() && !chosen.selects() && flags.confirms.is_none() {
        return Ok(());
    }
    // A run that answers an earlier one: with nothing named, the cases
    // that did not pass there are what it runs.
    let confirmed = match &flags.confirms {
        None => None,
        Some(run) => {
            let parent = batching::evidence_parent(flags, options);
            let confirmed = batching::confirmed(parent.as_deref(), run)
                .map_err(|why| usage(&diagnostics::CONFIRMS_UNUSABLE, &why))?;
            let named = !request.paths.is_empty()
                || sourced.changes.is_some()
                || !asked.cases.is_empty()
                || !asked.suites.is_empty();
            if !named {
                if confirmed.open.is_empty() {
                    return Err(usage(
                        &diagnostics::CONFIRMS_UNUSABLE,
                        &format!(
                            "the run {run} holds no case that did not pass: there is nothing to confirm"
                        ),
                    ));
                }
                asked.cases.extend(confirmed.open.iter().cloned());
            }
            Some(confirmed)
        }
    };
    let map_index = world.index();
    // A path the request typed, or a changed one, is a seed; the root
    // itself, or no path at all, asks for everything.
    let mut seeds: BTreeMap<String, Change> = BTreeMap::new();
    for (change, path) in sourced.changes.iter().flatten() {
        seeds.insert(path.clone(), *change);
    }
    let mut typed_root = false;
    if !request.paths.is_empty() {
        for path in &sourced.scope.paths {
            if sourced.changes.is_some() && seeds.contains_key(path) {
                continue;
            }
            if path == "." {
                typed_root = true;
            } else {
                seeds.entry(path.clone()).or_insert(Change::Modified);
            }
        }
    }
    asked.everything = (request.paths.is_empty() || typed_root)
        && sourced.changes.is_none()
        && asked.cases.is_empty()
        && asked.suites.is_empty();
    asked.map_changed = seeds.keys().any(|path| under(path, "map"));
    asked.seeds = seeds
        .into_iter()
        .map(|(path, change)| Seed {
            dir: map_index.is_dir(&path),
            path,
            change,
        })
        .collect();
    // Cases named, or kept by what they carry, are all the request asks
    // for: an action bound to no suite has none.
    let cases_only = (request.paths.is_empty() && sourced.changes.is_none())
        && (!asked.cases.is_empty() || !asked.suites.is_empty() || chosen.filtered());

    // ---- what is known of each candidate --------------------------------
    // A plan reads static enumerators and cached listings; a run asks
    // each listing engine, unless cached. The tree is recorded first.
    let statics = crate::test_layer::statics(&world.mapped, &world.root, &world.decls);
    let cache = Cache::of(&world.root, &options.env);
    let listed = suites.iter().any(|suite| suite.engine_discovery.is_some());
    let before = (!plan_only).then(|| guard::snapshot(&world.root)).flatten();
    let mut tree: Option<Arc<Evidence>> = None;
    if !plan_only && listed {
        tree = evidence_tree(world, options, request)?;
    }
    let found: Vec<Known> = if plan_only {
        suites
            .iter()
            .map(|suite| discovery::known(&statics, &cache, suite))
            .collect()
    } else if listed {
        let store = world.store(options)?;
        let listing_options = options.clone();
        let lister =
            run_exec::discover::Lister::open(&world.decls, &store, &listing_options, &world.root)
                .map_err(|error| {
                eprintln!("relmap: no scratch directory: {error}");
                super::refusal_record(json, Cause::SpawnFailed, Exit::Withheld);
                Exit::Withheld
            })?;
        // An action a discovery command takes a capture from runs
        // before the listings; the batches that need it take it as it
        // ended here.
        let ran = super::prerequisites::run(world, &listing_options, &store, &suites);
        options.earlier.clone_from(&ran.earlier);
        let runner = super::discover::Runner {
            statics: &statics,
            cache: &cache,
            lister: &lister,
            evidence: tree.as_deref(),
            clean_head: super::discover::clean_head(world),
            verify: false,
            world,
            prerequisites: &ran,
        };
        suites.iter().map(|suite| runner.discover(suite)).collect()
    } else {
        let head = super::discover::clean_head(world);
        suites
            .iter()
            .map(|suite| {
                let found = discovery::enumerated(&statics, suite);
                if let Some(commit) = &head {
                    cache.file_base(commit, &found.index);
                }
                found
            })
            .collect()
    };
    for note in found.iter().flat_map(|found| &found.notes) {
        options.notes.push(note.clone());
    }
    // What each suite's cases were at the base of the change, where a
    // discovery on exactly that commit recorded it. A listing the
    // caller computed is of a base only the caller knows: it is read
    // against one only where --base names it.
    let base_commit = sourced
        .changes
        .as_ref()
        .and_then(|_| {
            if chosen.paths_from.is_some() {
                options.base.clone()
            } else {
                commits::base(&world.root, options).ok()
            }
        })
        .and_then(|base| {
            commits::git(
                &world.root,
                &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
            )
        });
    let bases: Vec<Option<BTreeMap<String, Case>>> = suites
        .iter()
        .map(|suite| {
            base_commit
                .as_deref()
                .and_then(|commit| cache.base(&suite.name, commit))
        })
        .collect();
    let known: Vec<(&Suite, &SuiteIndex, test_model::Scope)> = suites
        .iter()
        .zip(&found)
        .map(|(suite, found)| {
            (
                *suite,
                &found.index,
                test_model::Scope::of(&world.decls, &map_index, suite),
            )
        })
        .collect();
    let held: Vec<Candidate<'_>> = known
        .iter()
        .zip(&bases)
        .map(|((suite, index, scope), base)| Candidate {
            suite,
            index,
            scope,
            under_request: sourced.scope.is_whole()
                || sourced
                    .scope
                    .paths
                    .iter()
                    .any(|path| scope.touched(&map_index, path)),
            base: base.as_ref(),
        })
        .collect();
    const FOLLOWED: [EdgeKind; 6] = [
        EdgeKind::Build,
        EdgeKind::Contract,
        EdgeKind::Data,
        EdgeKind::Generates,
        EdgeKind::Ships,
        EdgeKind::Runtime,
    ];
    let dependents = |units: &BTreeSet<String>| {
        world.mapped.index.reach_with_witness(
            units.iter().map(String::as_str),
            Direction::Dependents,
            &FOLLOWED,
        )
    };
    let exists = |path: &str| std::fs::symlink_metadata(world.root.join(path)).is_ok();
    let ancestors = |tag: &str| {
        world
            .mapped
            .catalog
            .with_parents(&BTreeSet::from([tag.to_owned()]))
    };
    let tag = |name: &str| world.mapped.catalog.has_tag(name);
    let mut selection: Selection = select::select(
        &asked,
        &held,
        &Reading {
            tests: &world.mapped.tests,
            index: &map_index,
            dependents: &dependents,
            exists: &exists,
            ancestors: &ancestors,
            tag: &tag,
        },
    );
    if !selection.refusals.is_empty() {
        for refusal in &selection.refusals {
            eprintln!("{}", problem(refusal.code, &refusal.message, "the request"));
        }
        super::refusal_record(json, Cause::Usage, Exit::Usage);
        // The discoveries ran and nothing else will: their evidence is
        // of a finished run.
        if let Some(tree) = &tree {
            let _ = tree.finish(r#"{"type":"summary","state":"vacuous","cause":"usage","exit":2}"#);
        }
        return Err(Exit::Usage);
    }

    // ---- the selection's identity -------------------------------------
    let mut digest = blake3::Hasher::new();
    for (chosen, (_, index, _)) in selection.suites.iter().zip(&known) {
        let states: Vec<serde_json::Value> = chosen
            .states
            .iter()
            .filter(|(_, state)| !matches!(state, State::Unaffected))
            .map(|(id, state)| match state {
                State::Selected(reasons) => serde_json::json!([
                    id,
                    "selected",
                    reasons.iter().map(reason_json).collect::<Vec<_>>()
                ]),
                State::Excluded { by, reason } => serde_json::json!([id, "excluded", by, reason]),
                State::Unresolved(why) => serde_json::json!([id, "unresolved", why]),
                State::Unaffected => serde_json::Value::Null,
            })
            .collect();
        let undecided: Vec<serde_json::Value> = chosen
            .undecided
            .iter()
            .map(|entry| serde_json::json!([entry.subject, entry.why, entry.resolved]))
            .collect();
        digest.update(
            serde_json::json!([
                chosen.suite,
                index.source.map(|source| source.as_str()),
                index.knowledge.as_str(),
                index.cases.len(),
                chosen.whole.as_str(),
                chosen.opaque_run,
                states,
                undecided,
            ])
            .to_string()
            .as_bytes(),
        );
        digest.update(b"\n");
    }
    let selection_id = format!("blake3:{}", digest.finalize().to_hex());

    // ---- what the request asks of the batches ---------------------------
    let batching = &chosen.batching;
    let mut refused: Vec<String> = Vec::new();
    for (chosen, (suite, _, _)) in selection.suites.iter().zip(&known) {
        let runs = chosen.opaque_run || !chosen.selected().is_empty();
        if let Some(confirmed) = confirmed.as_ref().filter(|_| runs) {
            if chosen.opaque_run {
                refused.push(format!(
                    "{} runs whole and its cases are unknown: nothing shows which of them did not pass in the run {}",
                    suite.name, confirmed.run
                ));
            }
            for id in chosen.selected() {
                if !confirmed.open.contains(&(suite.name.clone(), id.clone())) {
                    refused.push(format!(
                        "{}::{id} has no record in the run {} that says it did not pass; a run confirms only cases that did not pass in the one it answers",
                        suite.name, confirmed.run
                    ));
                }
            }
        }
    }
    if !refused.is_empty() {
        for why in &refused {
            eprintln!(
                "{}",
                problem(&diagnostics::CONFIRMS_UNUSABLE, why, "the request")
            );
        }
        super::refusal_record(json, Cause::Usage, Exit::Usage);
        return Err(Exit::Usage);
    }
    if batching.solo {
        let unsupported: Vec<String> = selection
            .suites
            .iter()
            .zip(&known)
            .filter(|(chosen, _)| chosen.opaque_run || !chosen.selected().is_empty())
            .filter_map(|(chosen, (suite, _, _))| {
                batching::solo_unsupported(suite, chosen.opaque_run)
            })
            .collect();
        if !unsupported.is_empty() {
            for why in &unsupported {
                eprintln!(
                    "{}",
                    problem(
                        &diagnostics::SOLO_UNSUPPORTED,
                        &format!("--solo runs every case in a batch of its own, and {why}"),
                        "the request"
                    )
                );
            }
            super::refusal_record(json, Cause::Usage, Exit::Usage);
            return Err(Exit::Usage);
        }
    }

    // ---- batches --------------------------------------------------------
    let byte_limit = super::byte_limit();
    let mut context = CasesContext::default();
    let mut unordered: Vec<&str> = Vec::new();
    let mut impossible: Vec<(String, String)> = Vec::new();
    for ((chosen, (suite, index, _)), found) in selection.suites.iter().zip(&known).zip(&found) {
        let selected = chosen.selected();
        // An engine that is handed groups cannot leave out part of
        // one: the cases selected of such a suite are not run, and say
        // so.
        if !found.split.is_empty() && !selected.is_empty() {
            let site = suite
                .site
                .strip_prefix(&format!("{}/", world.root.display()));
            for split in &found.split {
                context.problems.push(problem(
                    &diagnostics::PARTITION_UNPLANNABLE,
                    split,
                    site.unwrap_or(&suite.site),
                ));
            }
            for id in &selected {
                let case = run_model::cases::BatchCase {
                    id: id.clone(),
                    selected: true,
                    origin: index
                        .cases
                        .get(id)
                        .map_or("committed", |case| case.origin.as_str()),
                };
                context.unrun.push(run_model::cases::CaseRecord::not_run(
                    &suite.name,
                    &case,
                    None,
                    "partition-impossible",
                ));
            }
            context.unrun_cause = Some(Cause::PartitionImpossible);
            options.suites.insert(
                suite.action.clone(),
                SuiteRun {
                    suite: suite.name.clone(),
                    batches: Vec::new(),
                },
            );
            continue;
        }
        let runs = chosen.opaque_run || !selected.is_empty();
        // An order reaches only an engine that takes one.
        let order = batching
            .order
            .filter(|_| runs)
            .filter(|_| {
                let takes = batching::takes_order(&world.decls, suite, index);
                if !takes {
                    unordered.push(&suite.name);
                }
                takes
            })
            .map(batching::OrderArg::as_str);
        let batches = if runs {
            test_model::partition(&Dispatch {
                tests: &world.mapped.tests,
                suite,
                index,
                selected: &selected,
                byte_limit,
                selection: &selection_id,
                order,
                whole_unknown: chosen.opaque_run,
                solo: batching.solo,
            })
        } else {
            Vec::new()
        };
        impossible.extend(
            batches
                .iter()
                .filter_map(|batch| batch.needs.impossible.clone())
                .map(|why| (suite.site.clone(), why)),
        );
        options.suites.insert(
            suite.action.clone(),
            SuiteRun {
                suite: suite.name.clone(),
                batches,
            },
        );
    }
    options.cases_only = cases_only;

    // ---- every seed accounted for ----------------------------------------
    // A changed path a plain test action selects has a test of its own.
    let unselected: BTreeSet<String> = {
        let planned = super::plan_request(world, options, request, sourced.scope.clone());
        run_model::plan::plan(&world.decls, &map_index, &planned)
            .unselected
            .into_iter()
            .collect()
    };
    if let Some(order) = batching.order {
        for suite in &unordered {
            options.notes.push(format!(
                "--order {}: the engine of {suite} takes no order; its cases are handed over as always",
                order.as_str()
            ));
        }
        context.summary.push((
            "order".to_owned(),
            serde_json::json!({ "asked": order.as_str(), "ignored_by": unordered }).to_string(),
        ));
    }
    if let Some(confirmed) = &confirmed {
        context
            .summary
            .push(("confirms".to_owned(), quoted(&confirmed.run)));
    }
    // A plan runs nothing, so nothing else says a split is impossible.
    if plan_only {
        let prefix = format!("{}/", world.root.display());
        for (site, why) in &impossible {
            context.problems.push(problem(
                &diagnostics::PARTITION_UNPLANNABLE,
                why,
                site.strip_prefix(&prefix).unwrap_or(site),
            ));
        }
    }
    for seed in &mut selection.seeds {
        if seed.class == "unattributed" && !unselected.contains(&seed.seed.path) {
            seed.class = "attributed";
        }
        context.attributed.insert(seed.seed.path.clone());
        context.records.push(
            serde_json::json!({
                "type": "seed",
                "path": seed.seed.path,
                "change": seed.seed.change.letter(),
                "class": seed.class,
                "reason": seed.reason,
            })
            .to_string(),
        );
    }
    let unattributed: Vec<&str> = selection
        .seeds
        .iter()
        .filter(|seed| seed.class == "unattributed")
        .map(|seed| seed.seed.path.as_str())
        .collect();

    // ---- what the selection says -----------------------------------------
    let mut unresolved: Vec<serde_json::Value> = Vec::new();
    let mut whole_suites: Vec<serde_json::Value> = Vec::new();
    let mut exclusions: BTreeMap<(&str, &str, &str), Vec<&str>> = BTreeMap::new();
    let mut discovery: Option<Cause> = None;
    let mut open = false;
    let mut total_selected = 0;
    let prefix = format!("{}/", world.root.display());
    let mut removed: Vec<serde_json::Value> = Vec::new();
    for ((chosen, (suite, index, _)), found) in selection.suites.iter().zip(&known).zip(&found) {
        // A declaration's place is shown from the root.
        let site = suite.site.strip_prefix(&prefix).unwrap_or(&suite.site);
        for found in &index.problems {
            context
                .problems
                .push(problem(found.fault.code(), &found.message, site));
        }
        // A discovery that failed leaves the run unable to vouch for the
        // suite, whatever of it is run all the same.
        if !index.discovered()
            && let Some(failed) = index.problems.iter().find(|found| found.fault.of_suite())
        {
            discovery.get_or_insert(Cause::Discovery(failed.fault.code().label()));
        }
        // What the listing says of the declared relations is said and
        // withholds nothing.
        for drift in &found.drift {
            context.problems.push(diagnostics::render(
                drift.code.level(),
                drift.code,
                &drift.message,
                site,
                None,
            ));
        }
        for id in &chosen.removed {
            removed.push(serde_json::json!({ "suite": suite.name, "case": id }));
            context
                .explain
                .push(format!("  removed {}", index.reference(id)));
            context.records.push(
                serde_json::json!({
                    "type": "selection",
                    "suite": suite.name,
                    "case": id,
                    "state": "removed",
                })
                .to_string(),
            );
        }
        let coarse = index.source == Some(test_model::cases::Source::Coarse);
        let labels = test_model::select::labels_to_ask(suite, index, &options.with);
        for entry in &chosen.undecided {
            unresolved.push(serde_json::json!({
                "suite": suite.name,
                "case": entry.case.then_some(&entry.subject),
                "subject": (!entry.case).then_some(&entry.subject),
                "why": entry.why,
                "resolved": entry.resolved,
            }));
            if entry.resolved.is_some() {
                continue;
            }
            open = true;
            if entry.why == "not-discovered" {
                let label = index
                    .problems
                    .iter()
                    .find(|found| found.fault.of_suite())
                    .map_or("discovery-failed", |found| found.fault.code().label());
                discovery.get_or_insert(Cause::Discovery(label));
                continue;
            }
            let subject = if entry.case {
                index.reference(&entry.subject)
            } else if entry.subject == suite.name {
                format!("suite {}", suite.name)
            } else {
                format!("{} (suite {})", entry.subject, suite.name)
            };
            context.problems.push(problem(
                &diagnostics::SELECTION_UNRESOLVED,
                &format!(
                    "{subject} is unresolved ({}): {}",
                    entry.why,
                    remedy(&suite.name, entry.why, coarse, &labels)
                ),
                site,
            ));
        }
        let counted = |state: &str| chosen.count(state) as u64;
        total_selected += chosen.count("selected") + usize::from(chosen.opaque_run);
        if chosen.whole != WholeRun::No {
            let reason = match &chosen.whole {
                WholeRun::Named(reason) => reason.clone(),
                _ => None,
            };
            whole_suites.push(serde_json::json!({
                "suite": suite.name,
                "whole": chosen.whole.as_str(),
                "reason": reason,
            }));
        }
        // The human view: the suite, then what is not unaffected.
        let source = index.source.map_or(
            if suite.is_opaque() {
                "opaque"
            } else {
                "not-discovered"
            },
            |source| source.as_str(),
        );
        let whole = match chosen.whole {
            WholeRun::No => String::new(),
            _ => format!("  whole-suite: {}", chosen.whole.as_str()),
        };
        context.explain.push(format!(
            "suite {}  discovered {} ({source})  selected {}  unaffected {}  excluded {}  unresolved {}{whole}",
            suite.name,
            index.cases.len(),
            counted("selected"),
            counted("unaffected"),
            counted("excluded"),
            counted("unresolved"),
        ));
        let spell = plan_only || chosen.count("selected") <= SPELLED;
        let mut filtered: BTreeMap<&str, usize> = BTreeMap::new();
        for (id, state) in &chosen.states {
            let case = index.cases.get(id);
            let origin = case.map_or("committed", |case| case.origin.as_str());
            let mut record = serde_json::json!({
                "type": "selection",
                "suite": suite.name,
                "case": id,
                "state": state.as_str(),
                "origin": origin,
            });
            match state {
                State::Unaffected => continue,
                State::Selected(reasons) => {
                    record["reasons"] = reasons.iter().map(reason_json).collect();
                    if spell {
                        context.explain.push(format!("  selected {id}"));
                        for reason in reasons {
                            context.explain.push(format!("    {}", reason_line(reason)));
                        }
                    }
                }
                State::Excluded { by, reason } => {
                    record["by"] = (*by).into();
                    record["reason"] = reason.clone().into();
                    exclusions
                        .entry((suite.name.as_str(), by, reason.as_str()))
                        .or_default()
                        .push(id);
                    // What a filter of this request left out is said
                    // once, below; what a declaration or the request
                    // names is said case by case, every time.
                    if *by != "filter" || plan_only {
                        context
                            .explain
                            .push(format!("  excluded {id}  by {by}: {reason}"));
                    } else {
                        *filtered.entry(reason.as_str()).or_default() += 1;
                    }
                }
                State::Unresolved(why) => {
                    record["why"] = (*why).into();
                    context.explain.push(format!("  unresolved {id}  {why}"));
                }
            }
            context.records.push(record.to_string());
        }
        for (reason, count) in &filtered {
            context
                .explain
                .push(format!("  excluded {count} case(s)  by filter: {reason}"));
        }
        if !spell {
            context.explain.push(format!(
                "  {} selected cases, each with its reasons, are in the selection records (--json, or `relmap plan test` with the same request)",
                chosen.count("selected")
            ));
        }
        for entry in chosen.undecided.iter().filter(|entry| !entry.case) {
            let resolved = entry
                .resolved
                .map(|how| format!("  {how}"))
                .unwrap_or_default();
            context.explain.push(format!(
                "  unresolved {}  {}{resolved}",
                entry.subject, entry.why
            ));
            context.records.push(
                serde_json::json!({
                    "type": "selection",
                    "suite": suite.name,
                    "case": null,
                    "subject": entry.subject,
                    "state": "unresolved",
                    "why": entry.why,
                    "resolved": entry.resolved,
                })
                .to_string(),
            );
        }
        for note in &chosen.notes {
            context.explain.push(format!("  note {note}"));
        }
        context.suites.push(SuiteContext {
            suite: suite.name.clone(),
            action: suite.action.clone(),
            record: suite_record(suite, index, chosen, found.how),
            discovered: index.cases.len() as u64,
            selected: counted("selected"),
            unaffected: counted("unaffected"),
            excluded: counted("excluded"),
            unresolved: counted("unresolved"),
            opaque: !index.discovered(),
        });
    }
    for seed in &selection.seeds {
        match (seed.class, &seed.reason) {
            ("untested", Some(reason)) => context.explain.push(format!(
                "seed {} {}  untested: {reason}",
                seed.seed.change.letter(),
                seed.seed.path
            )),
            ("unattributed", _) => {
                context.explain.push(format!(
                    "seed {} {}  unattributed",
                    seed.seed.change.letter(),
                    seed.seed.path
                ));
                context.problems.push(problem(
                    &diagnostics::SEED_UNATTRIBUTED,
                    &format!(
                        "{} changed and nothing accounts for it: no case reaches it and no test selects it; name it in a suite's `engine` or a provider's `inputs`, or declare it `untested` with the reason",
                        seed.seed.path
                    ),
                    "the request",
                ));
            }
            _ => {}
        }
    }
    context.selection = discovery
        .or(open.then_some(Cause::SelectionUnresolved))
        .or((!unattributed.is_empty()).then_some(Cause::SeedUnattributed));
    context.empty = context.selection.is_none() && total_selected == 0;
    context
        .summary
        .push(("selection_id".to_owned(), quoted(&selection_id)));
    context.summary.push((
        "selection".to_owned(),
        serde_json::json!({
            "complete": context.selection.is_none(),
            "selected": total_selected,
            "unresolved": unresolved,
            "unattributed": unattributed,
            "removed": removed,
        })
        .to_string(),
    ));
    let exclusions: Vec<serde_json::Value> = exclusions
        .into_iter()
        .map(|((suite, by, reason), cases)| {
            serde_json::json!({
                "suite": suite,
                "by": by,
                "reason": reason,
                "count": cases.len(),
                "cases": cases,
            })
        })
        .collect();
    context.summary.push((
        "exclusions".to_owned(),
        serde_json::Value::Array(exclusions).to_string(),
    ));
    context.summary.push((
        "whole_suites".to_owned(),
        serde_json::Value::Array(whole_suites).to_string(),
    ));
    if !plan_only {
        if tree.is_none() {
            tree = evidence_tree(world, options, request)?;
        }
        if let Some(tree) = tree {
            tree.set("selection_id", selection_id.clone().into());
            if let Some(confirmed) = &confirmed {
                tree.set("confirms", confirmed.run.clone().into());
            }
            let lines: Vec<String> = context.records.clone();
            let _ = tree.write("selection.ndjson", (lines.join("\n") + "\n").as_bytes());
            let _ = tree.begin();
            options.evidence = Some(tree);
        }
        if let Some(before) = before {
            let root = world.root.clone();
            options.postlude = Some(Postlude(Arc::new(move || {
                guard::verdict(&root, &before).map(|record| (record, Vec::new()))
            })));
        }
    }
    options.cases = Some(Arc::new(context));
    Ok(())
}

/// Makes the evidence tree of a test run, unless the request asks for
/// none: what was asked and of what, written before anything runs.
pub(super) fn evidence_tree(
    world: &World,
    options: &mut Options,
    request: &Request,
) -> Result<Option<Arc<Evidence>>, Exit> {
    let flags = &request.suites;
    let chosen = &flags.select;
    if flags.no_evidence {
        return Ok(None);
    }
    let parent = flags
        .evidence
        .clone()
        .map(|dir| std::path::absolute(&dir).unwrap_or(dir))
        .or_else(|| evidence::default_parent(&options.env));
    let Some(parent) = parent else {
        return Ok(None);
    };
    for run in evidence::unfinished(&parent) {
        options.notes.push(format!(
            "the run {run} under {} never finished: its journal holds what it had done",
            parent.display()
        ));
    }
    let tree = Evidence::create(&parent).map_err(|error| {
        eprintln!(
            "relmap: the evidence tree cannot be made under {}: {error}; pass --evidence DIR or --no-evidence",
            parent.display()
        );
        super::refusal_record(options.json, Cause::SpawnFailed, Exit::Withheld);
        Exit::Withheld
    })?;
    tree.set(
        "request",
        serde_json::json!({
            "verb": request.verb.as_str(),
            "paths": request.paths,
            "only": options.only,
            "with": options.with,
            "cases": chosen.cases,
            "suites": chosen.suites,
            "whole": chosen.whole,
            "tags": chosen.tags,
            "covers": chosen.covers,
            "excludes": chosen.excludes,
            "changed": chosen.changed,
            "paths_from": chosen.paths_from,
        }),
    );
    tree.set("relmap", env!("CARGO_PKG_VERSION").into());
    tree.set(
        "repository",
        world.root.to_string_lossy().into_owned().into(),
    );
    tree.set("map_local", world.decls.map_local.clone().into());
    tree.set("revision", revision(world));
    let _ = tree.begin();
    Ok(Some(Arc::new(tree)))
}

/// The commit the work tree is at and whether it differs from it; null
/// members where git cannot say.
fn revision(world: &World) -> serde_json::Value {
    let git = |args: &[&str]| -> Option<String> {
        let output = crate::git::command(&world.root).args(args).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    serde_json::json!({
        "head": git(&["rev-parse", "HEAD"]),
        "dirty": git(&["status", "--porcelain"]).map(|status| !status.is_empty()),
    })
}
