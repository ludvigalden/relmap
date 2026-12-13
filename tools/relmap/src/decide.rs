//! `relmap decide`: what CD must do for each line and channel the
//! branch publishes on, in delivery order. Remote tags are read through
//! git and never fetched; anything it cannot read or order fails it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::TagObject;
use diagnostics::Level;
use release_model::decide::{
    Candidate, Inputs as PlanInputs, Latest, Outcome, PUBLISHED_VERSION_CHANGED, Publish,
    RELEASE_RECORDS_FAIL, TAG_MOVED, Tag, UNCOVERED_COMMITS, UNRELEASED_CODE,
};
use release_model::{Ancestry, Inputs, PINS_DIR, Pins, Record};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::coverage;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 3;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) branch: String,
    pub(crate) remote: String,
    /// A commit an earlier run already judged coverage at.
    pub(crate) assume_covered: Option<String>,
    pub(crate) json: bool,
    /// `--explain`: the release plan after the decisions, with the
    /// commits `--green` names as gated.
    pub(crate) explain: Option<Vec<String>>,
}

/// Everything one decide run read and judged, for a renderer.
pub(crate) struct Evaluated<'s> {
    pub(crate) root: &'s PathBuf,
    pub(crate) index: &'s changelog_model::Index,
    pub(crate) settled: &'s changelog_model::Settled,
    pub(crate) mapped: &'s vet::Mapped,
    /// Every derived per-version record.
    pub(crate) records: Vec<Record>,
    /// Coverage at HEAD, as the gate judged it.
    pub(crate) coverage: changelog_model::Report,
    /// The decisions, in delivery order.
    pub(crate) decisions: Vec<release_model::decide::Decision>,
    /// The planned tags the remote publishes, by name; a planned tag
    /// not named is absent.
    pub(crate) remote: BTreeMap<String, Tag>,
    /// Every line in delivery order.
    pub(crate) order: Vec<String>,
    pub(crate) head: String,
    pub(crate) channels: Vec<String>,
    pub(crate) watermark: Option<String>,
    /// The shallow checkout the coverage walk ran into, when its scope
    /// reaches the cut: the decisions rest on a history seen in part.
    pub(crate) shallow: Option<crate::git::Shallow>,
}

/// Run `relmap decide`. Decisions that hold an error exit 1; a run
/// that could not decide at all prints no decision and exits 3, since
/// it cannot vouch for what the branch must publish.
pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let evaluated = match evaluate(session, &args) {
        Ok(evaluated) => evaluated,
        Err(Exit::Usage) => return Exit::Usage,
        Err(_) => return Exit::Withheld,
    };
    let mut doc = document(
        &args.branch,
        &evaluated.head,
        &evaluated.channels,
        evaluated.watermark.as_deref(),
        &evaluated.decisions,
    );
    let plan = args
        .explain
        .as_ref()
        .map(|green| crate::as_if_merged::plan(&doc, green));
    if args.json {
        if let Some(plan) = &plan {
            doc["plan"] = plan.clone();
        }
        if let Err(exit) = vet::print_json(doc, Some(evaluated.mapped)) {
            return exit;
        }
    } else {
        print(
            &args.branch,
            &evaluated.head,
            &evaluated.channels,
            evaluated.watermark.as_deref(),
            &evaluated.decisions,
        );
        if let Some(plan) = &plan {
            crate::as_if_merged::print_plan(plan);
        }
    }
    let errors = evaluated
        .decisions
        .iter()
        .filter(|decision| decision.outcome.word() == "error")
        .count();
    let exit = if errors > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    };
    cut_short(evaluated.shallow.as_ref(), exit)
}

/// The exit of a run whose coverage walk ran into the cut of a shallow
/// checkout: the closing line, and exit 3 where nothing else failed,
/// since commits behind the cut were never judged.
pub(crate) fn cut_short(shallow: Option<&crate::git::Shallow>, exit: Exit) -> Exit {
    match shallow {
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

/// Run every step of a decision up to its rendering: the remote's tags,
/// the coverage gate, the derivation, the plan, the freshness check and
/// the judgement. Every finding that stops it is written to stderr.
pub(crate) fn evaluate<'s>(session: &'s Session<'_>, args: &Args) -> Result<Evaluated<'s>, Exit> {
    if args.remote.is_empty()
        || args.remote.starts_with('-')
        || args.remote.contains(|byte: char| byte.is_whitespace())
    {
        eprintln!(
            "relmap: --remote names a remote or a URL, not {:?}",
            args.remote
        );
        return Err(Exit::Usage);
    }
    let (root, index, rewrites) = vet::rewritten(session)?;
    // The remote is asked first: git's absence and an unknown or
    // unreachable remote fail before any history is walked.
    let (listed, probe) = match changelog_model::remote_tags(root, &args.remote) {
        Ok(found) => found,
        Err(error) => {
            remote_error(&error, &args.remote);
            return Err(Exit::Findings);
        }
    };
    // The watermark must name a commit before any history is walked.
    let watermark = match &args.assume_covered {
        None => None,
        Some(name) => Some(watermark_of(root, name)?),
    };
    let settled = session.settled()?;
    let mapped = session.mapped()?;
    let (assessed, read) =
        coverage::assess(root, index, rewrites, settled, mapped, watermark.as_slice())?;
    if let (Some(name), Some(commit)) = (&args.assume_covered, &watermark)
        && !behind_head(&read.commits, read.resolution.head(), commit)
    {
        report(
            &diagnostics::WATERMARK_NOT_ANCESTOR,
            &format!(
                "--assume-covered {name} names commit {commit}, which is no ancestor of HEAD; coverage cannot be assumed at it"
            ),
            name,
        );
        return Err(Exit::Findings);
    }
    let order = match release_model::decide::line_order(&mapped.model, &mapped.graph) {
        Ok(order) => order,
        Err(cycle) => {
            report(
                &diagnostics::DELIVERY_CYCLE,
                &format!(
                    "the lines cannot be delivered in order: {}",
                    cycle.describe()
                ),
                "map",
            );
            return Err(Exit::Findings);
        }
    };
    let ancestry = Ancestry::new(
        read.commits
            .iter()
            .map(|commit| (commit.hash.clone(), commit.parents.clone()))
            .collect(),
    );
    let pins = match Pins::read(root) {
        Ok(pins) => pins,
        Err(message) => {
            report(&diagnostics::UNREADABLE_RELEASE_FILE, &message, PINS_DIR);
            return Err(Exit::Findings);
        }
    };
    let library = crate::library::evidence();
    let derived = release_model::derive(&Inputs {
        root,
        model: &mapped.model,
        classified: &mapped.classified,
        identities: &mapped.identities,
        graph: &mapped.graph,
        index,
        config: settled,
        resolution: &read.resolution,
        ancestry: &ancestry,
        pins: &pins,
        library: &library,
    });
    for problem in &derived.problems {
        crate::vet::derive_problem(problem);
    }
    if !derived.problems.is_empty() {
        return Err(Exit::Findings);
    }
    let uncovered: Vec<(String, Vec<String>)> = assessed
        .in_scope
        .iter()
        .filter(|row| row.verdict == changelog_model::Verdict::Uncovered)
        .map(|row| (row.commit.clone(), row.lines.clone()))
        .collect();
    let declared = session.declared()?;
    let (needs, unreleased) = match crate::version::needs_by_line(mapped, declared) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Err(Exit::Findings);
        }
    };
    let mut change_commits: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for found in read.resolution.refs() {
        if let (changelog_model::Owner::Change(change), Ok((commit, _))) =
            (found.owner(), found.outcome())
        {
            let commits = change_commits.entry(change.clone()).or_default();
            if !commits.iter().any(|known| known == commit) {
                commits.push(commit.to_owned());
            }
        }
    }
    let published: BTreeSet<String> = listed.keys().cloned().collect();
    let plan_inputs = PlanInputs {
        branch: &args.branch,
        model: &mapped.model,
        graph: &mapped.graph,
        identities: &mapped.identities,
        config: settled,
        index,
        records: &derived.records,
        uncovered: &uncovered,
        unreleased: &unreleased,
        needs: &needs,
        change_commits: &change_commits,
        published: &published,
    };
    let candidates = match release_model::decide::plan(&plan_inputs) {
        Ok(candidates) => candidates,
        Err(problems) => {
            for problem in problems {
                report(
                    &diagnostics::UNDERIVABLE_RELEASE,
                    &format!(
                        "release {} {} cannot be decided: {}",
                        problem.line, problem.version, problem.message
                    ),
                    PINS_DIR,
                );
            }
            return Err(Exit::Findings);
        }
    };
    // A decision cites the identity of a version file, so the written
    // files must be what the changelog derives.
    fresh(root, &candidates, &derived.records)?;
    let (history, history_probes) = match Released::read(
        root,
        read.resolution.head(),
        &release_model::decide::release_records(&candidates),
        &release_model::decide::to_publish(&candidates),
    ) {
        Ok(found) => found,
        Err(error) => {
            coverage::git_error(&error);
            return Err(Exit::Findings);
        }
    };
    // A release commit at the cut of a shallow checkout may be where the
    // cut makes the record look touched, not where it was.
    let mut shallow = read.shallow;
    if shallow.is_none() && !history.commits.is_empty() {
        shallow = crate::git::shallow(root)
            .filter(|cut| history.commits.values().any(|commit| cut.cuts(commit)));
    }
    let wanted = release_model::decide::tags(&candidates);
    published_unchanged(root, mapped, &derived.records, &listed, &wanted)?;
    let mut remote: BTreeMap<String, Tag> = BTreeMap::new();
    let mut unannotated: Vec<String> = Vec::new();
    let mut annotated: Vec<String> = Vec::new();
    for name in &wanted {
        let Some(found) = listed.get(name) else {
            continue;
        };
        match &found.peeled {
            // A lightweight tag carries no annotation to compare.
            None => unannotated.push(name.clone()),
            Some(_) => annotated.push(found.object.clone()),
        }
    }
    annotated.sort();
    annotated.dedup();
    let (objects, tag_probe) = match changelog_model::tag_objects(root, &annotated) {
        Ok(found) => found,
        Err(error) => {
            remote_error(&error, &args.remote);
            return Err(Exit::Findings);
        }
    };
    let mut missing: Vec<String> = Vec::new();
    for name in &wanted {
        let Some(found) = listed.get(name) else {
            continue;
        };
        if found.peeled.is_none() {
            continue;
        }
        match objects.get(&found.object) {
            Some(TagObject::Annotated { message }) => {
                let identity = message
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or_default();
                remote.insert(
                    name.clone(),
                    Tag::Published {
                        identity: identity.to_owned(),
                        commit: found.peeled.clone().unwrap_or_default(),
                    },
                );
            }
            Some(TagObject::Other) => unannotated.push(name.clone()),
            Some(TagObject::Missing) | None => missing.push(name.clone()),
        }
    }
    if !missing.is_empty() {
        for name in &missing {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::TAG_OBJECT_MISSING,
                    &format!(
                        "the repository does not hold the object of tag {name} ({}); run git fetch --tags {} first: relmap reads tags and never fetches",
                        listed[name].object, args.remote
                    ),
                    PINS_DIR,
                    None,
                )
            );
        }
        return Err(Exit::Findings);
    }
    if !unannotated.is_empty() {
        for name in &unannotated {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::TAG_NOT_ANNOTATED,
                    &format!(
                        "tag {name} of remote {} carries no identity to compare",
                        args.remote
                    ),
                    PINS_DIR,
                    None,
                )
            );
        }
        return Err(Exit::Findings);
    }
    if session.indexing().trace {
        for history in &read.probes {
            eprintln!(
                "trace: decide coverage git {} names={}",
                history.command(),
                history.inputs()
            );
        }
        eprintln!(
            "trace: decide git {} names={}",
            probe.command(),
            probe.inputs()
        );
        if let Some(tag_probe) = tag_probe {
            eprintln!(
                "trace: decide git {} names={}",
                tag_probe.command(),
                tag_probe.inputs()
            );
        }
        for touch in &history_probes {
            eprintln!(
                "trace: decide git {} names={}",
                touch.command(),
                touch.inputs()
            );
        }
    }
    let head = read.resolution.head().to_owned();
    let mut decisions = release_model::decide::decide(candidates, &remote, &history, &order);
    unvetted(
        root,
        index,
        &vet::unpinned_findings(root, index, rewrites, settled, mapped),
        &derived.records,
        &mut decisions,
    );
    head_equivalence(root, mapped, settled, &head, &mut decisions);
    let channels = release_model::decide::channels(settled, &args.branch);
    Ok(Evaluated {
        root,
        index,
        settled,
        mapped,
        records: derived.records,
        coverage: assessed,
        decisions,
        remote,
        order,
        head,
        channels,
        watermark,
        shallow,
    })
}

/// Whether HEAD builds what each older release commit does: it is an
/// ancestor of HEAD and no path differing between them reaches the
/// line (as coverage judges, version files included). Git unable to
/// say gives no.
fn head_equivalence(
    root: &Path,
    mapped: &vet::Mapped,
    settled: &changelog_model::Settled,
    head: &str,
    decisions: &mut [release_model::decide::Decision],
) {
    let ephemeral = crate::affected::ephemeral_lines(mapped, settled);
    let git = |args: &[&str]| {
        crate::git::command(root)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|done| done.status.success())
    };
    let mut changed: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
    for decision in decisions.iter_mut() {
        let line = decision.line.clone();
        let Outcome::Release(latest) = &mut decision.outcome else {
            continue;
        };
        let Some(build) = latest.build_commit.clone().filter(|build| build != head) else {
            continue;
        };
        let paths = changed
            .entry(build.clone())
            .or_insert_with(|| {
                git(&["merge-base", "--is-ancestor", &build, head])?;
                let done = git(&[
                    "diff",
                    "--name-only",
                    "--no-renames",
                    "-z",
                    &build,
                    head,
                    "--",
                ])?;
                Some(
                    String::from_utf8_lossy(&done.stdout)
                        .split('\0')
                        .filter(|path| !path.is_empty())
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .clone();
        latest.head_equivalent = Some(paths.is_some_and(|paths| {
            !map_model::lines_reached(
                &mapped.model,
                &mapped.classified,
                &mapped.graph,
                &paths,
                false,
                &ephemeral,
            )
            .contains(&line)
        }));
    }
}

/// Fail where the tag of a pinned release, but a line's current one,
/// carries an identity none of its files holds: files and records were
/// edited after publication. A tag object not held is not read.
fn published_unchanged(
    root: &Path,
    mapped: &vet::Mapped,
    records: &[Record],
    listed: &BTreeMap<String, changelog_model::RemoteTag>,
    current: &[String],
) -> Result<(), Exit> {
    let mut held: BTreeMap<String, (String, BTreeSet<&str>)> = BTreeMap::new();
    for record in records.iter().filter(|record| record.pinned) {
        let Some(line) = mapped
            .model
            .lines()
            .find(|line| line.name.as_str() == record.line)
        else {
            continue;
        };
        let tag = release_model::decide::tag_name(line, &record.version);
        if current.contains(&tag) {
            continue;
        }
        held.entry(tag)
            .or_insert_with(|| (record.version.clone(), BTreeSet::new()))
            .1
            .insert(record.identity.as_str());
    }
    let objects: Vec<String> = held
        .keys()
        .filter_map(|tag| listed.get(tag))
        .filter(|found| found.peeled.is_some())
        .map(|found| found.object.clone())
        .collect();
    let Ok((messages, _)) = changelog_model::tag_objects(root, &objects) else {
        return Ok(());
    };
    let mut changed = false;
    for (tag, (version, identities)) in &held {
        let Some(found) = listed.get(tag) else {
            continue;
        };
        let Some(TagObject::Annotated { message }) = messages.get(&found.object) else {
            continue;
        };
        let identity = message
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        // A tag made before tags carried an identity names nothing to
        // compare.
        if !identity.starts_with("blake3:") {
            continue;
        }
        if !identities.contains(identity) {
            report(
                &diagnostics::PUBLISHED_VERSION_CHANGED,
                &format!(
                    "tag {tag} carries identity {identity}, which no version file of {version} holds: the published release changed"
                ),
                PINS_DIR,
            );
            changed = true;
        }
    }
    if changed { Err(Exit::Findings) } else { Ok(()) }
}

/// Turn each release to publish whose records (its record, notes and
/// changes) fail `vet changelog` with nothing pinned into an error:
/// every published release was vetted as at its seal.
fn unvetted(
    root: &Path,
    index: &changelog_model::Index,
    found: &[changelog_model::Problem],
    records: &[Record],
    decisions: &mut [release_model::decide::Decision],
) {
    if found.is_empty() {
        return;
    }
    let mut changes: BTreeMap<&str, &Path> = BTreeMap::new();
    let mut includes: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for entry in index.entries() {
        for value in entry.values() {
            match value {
                changelog_kdl::ItemKind::Change(change) => {
                    changes.insert(change.slug.as_str(), entry.path());
                }
                changelog_kdl::ItemKind::Release(release) => {
                    includes.insert(
                        (release.line.as_str(), release.version.as_str()),
                        release.includes.iter().map(|slug| slug.written()).collect(),
                    );
                }
                _ => {}
            }
        }
    }
    for decision in decisions.iter_mut() {
        let Outcome::Release(latest) = &decision.outcome else {
            continue;
        };
        let record = root.join(&latest.release);
        // A release in directory form keeps its notes beside its record.
        let dir = (record.file_name() == Some(std::ffi::OsStr::new("release.kdl")))
            .then(|| record.parent())
            .flatten();
        let mut carried: BTreeSet<&str> = includes
            .get(&(decision.line.as_str(), latest.version.as_str()))
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        carried.extend(
            records
                .iter()
                .filter(|held| held.line == decision.line && held.version == latest.version)
                .flat_map(|held| held.changes.iter().map(|change| change.id.as_str())),
        );
        let paths: BTreeSet<&Path> = carried
            .iter()
            .filter_map(|slug| changes.get(slug).copied())
            .collect();
        let mut codes: Vec<String> = found
            .iter()
            .filter(|problem| {
                let at = problem.path();
                at == record || dir.is_some_and(|dir| at.starts_with(dir)) || paths.contains(at)
            })
            .map(|problem| problem.code().code().to_owned())
            .collect();
        codes.sort();
        codes.dedup();
        if codes.is_empty() {
            continue;
        }
        for problem in found {
            let at = problem.path();
            if at == record || dir.is_some_and(|dir| at.starts_with(dir)) || paths.contains(at) {
                vet::render_problems(root, std::slice::from_ref(problem));
            }
        }
        report(
            &diagnostics::RELEASE_RECORDS_FAIL,
            &format!(
                "release {} {} is not published: its records fail vet changelog ({})",
                decision.line,
                latest.version,
                codes.join(" ")
            ),
            &latest.release,
        );
        decision.outcome = Outcome::Unvetted {
            version: latest.version.clone(),
            tag: latest.tag.clone(),
            findings: codes,
        };
    }
}

/// The branch's history as decide asks it: each cited release
/// record's release commit, and what landed after each.
struct Released {
    /// The repository root, for what is asked of a commit later.
    root: std::path::PathBuf,
    /// The release commit of each record, by its path from the root.
    commits: BTreeMap<String, String>,
    /// The newest first-parent commit that touched each record, by its
    /// path from the root.
    last: BTreeMap<String, String>,
    /// The commits HEAD reaches that each release commit does not.
    after: BTreeMap<String, BTreeSet<String>>,
}

impl Released {
    /// The release commit of each of `releases` (a `git log` each) and,
    /// where a `publish` one is not HEAD, a `git rev-list` of what came
    /// after. A directory-form record's notes are part of it.
    fn read(
        root: &Path,
        head: &str,
        releases: &[String],
        publish: &[String],
    ) -> Result<(Self, Vec<changelog_model::Probe>), changelog_model::GitError> {
        let paths: Vec<String> = releases.iter().map(|release| written(release)).collect();
        let (found, mut probes) = changelog_model::release_commits(root, &paths)?;
        let mut commits = BTreeMap::new();
        let mut last = BTreeMap::new();
        for release in releases {
            if let Some(found) = found.get(&written(release)) {
                commits.insert(release.clone(), found.at.clone());
                last.insert(release.clone(), found.last.clone());
            }
        }
        let mut after = BTreeMap::new();
        for commit in publish.iter().filter_map(|release| commits.get(release)) {
            if commit == head || after.contains_key(commit) {
                continue;
            }
            let (found, probe) = changelog_model::after(root, commit)?;
            probes.push(probe);
            after.insert(commit.clone(), found);
        }
        Ok((
            Self {
                root: root.to_path_buf(),
                commits,
                last,
                after,
            },
            probes,
        ))
    }
}

/// The path a release record's release commit must touch: its directory
/// in the directory form, else the file.
pub(crate) fn written(release: &str) -> String {
    release
        .strip_suffix("/release.kdl")
        .unwrap_or(release)
        .to_owned()
}

impl release_model::decide::History for Released {
    fn release_commit(&self, release: &str) -> Option<&str> {
        self.commits.get(release).map(String::as_str)
    }

    fn last_written(&self, release: &str) -> Option<&str> {
        self.last.get(release).map(String::as_str)
    }

    fn reaches(&self, at: &str, commit: &str) -> bool {
        self.after
            .get(at)
            .is_none_or(|after| !after.contains(commit))
    }

    fn unchanged_between(&self, release: &str, tagged: &str, at: &str) -> bool {
        unchanged_between(&self.root, release, tagged, at)
    }
}

/// Whether a tag at `tagged` names the release made at `at`: a release
/// record (its path from the root) is the same at both (the git object
/// of its file, or of its directory in the directory form), and either
/// `tagged` is an ancestor of `at`, or `tagged` is a descendant of `at`
/// that brought the record in on its own first-parent line (its first
/// parent holds another record, or none). The second is a release
/// sealed on a branch and tagged at the merge that brought it in, read
/// from a history whose first parents run through that branch, such as
/// the branch itself or one made from it.
pub(crate) fn unchanged_between(root: &Path, release: &str, tagged: &str, at: &str) -> bool {
    let quiet = |args: &[&str]| {
        crate::git::command(root)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|done| done.status.success())
    };
    let path = written(release);
    let object = |commit: &str| {
        quiet(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{commit}:{path}"),
        ])
        .map(|done| String::from_utf8_lossy(&done.stdout).trim().to_owned())
        .filter(|object| !object.is_empty())
    };
    let Some(object_at_tag) = object(tagged).filter(|found| object(at).as_ref() == Some(found))
    else {
        return false;
    };
    if quiet(&["merge-base", "--is-ancestor", tagged, at]).is_some() {
        return true;
    }
    quiet(&["merge-base", "--is-ancestor", at, tagged]).is_some()
        && object(&format!("{tagged}^1")) != Some(object_at_tag)
}

/// Why the remote's tags could not be read; it always names the
/// remote or git.
fn remote_error(error: &changelog_model::GitError, remote: &str) {
    match error {
        changelog_model::GitError::Spawn(error) => eprintln!(
            "relmap: git cannot be run ({error}); decide needs git to read the tags of {remote}"
        ),
        changelog_model::GitError::Failed { command, stderr } => eprintln!(
            "relmap: cannot read the tags of remote {remote}: {command} failed: {stderr}; decide reads tags through git and never fetches"
        ),
        changelog_model::GitError::Output { command, detail } => {
            eprintln!("relmap: git {command} answered unreadably: {detail}");
        }
        _ => eprintln!("relmap: remote {remote} could not be read; decide needs git"),
    }
}

/// The commit `name` stands for, failing closed when it names none.
fn watermark_of(root: &Path, name: &str) -> Result<String, Exit> {
    if name.is_empty() || name.starts_with('-') {
        eprintln!("relmap: --assume-covered names a commit, not {name:?}");
        return Err(Exit::Usage);
    }
    match changelog_model::commit_named(root, name) {
        Ok((Some(commit), _)) => Ok(commit),
        Ok((None, _)) => {
            report(
                &diagnostics::UNKNOWN_WATERMARK,
                &format!(
                    "--assume-covered {name} names no commit of the repository; coverage cannot be assumed at it"
                ),
                name,
            );
            Err(Exit::Findings)
        }
        Err(error) => {
            match error {
                changelog_model::GitError::Spawn(error) => eprintln!(
                    "relmap: git cannot be run ({error}); decide needs git to read --assume-covered {name}"
                ),
                changelog_model::GitError::Failed { command, stderr } => {
                    eprintln!("relmap: {command} failed: {stderr}; decide needs git");
                }
                changelog_model::GitError::Output { command, detail } => {
                    eprintln!("relmap: git {command} answered unreadably: {detail}");
                }
                _ => eprintln!("relmap: git could not be read; decide needs git"),
            }
            Err(Exit::Findings)
        }
    }
}

/// Whether `commit` is HEAD or one of its ancestors in the walked
/// history.
fn behind_head(commits: &[changelog_model::Commit], head: &str, commit: &str) -> bool {
    let parents: BTreeMap<&str, &[String]> = commits
        .iter()
        .map(|walked| (walked.hash.as_str(), walked.parents.as_slice()))
        .collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut queue: Vec<&str> = vec![head];
    while let Some(at) = queue.pop() {
        if at == commit {
            return true;
        }
        if seen.insert(at) {
            queue.extend(
                parents
                    .get(at)
                    .copied()
                    .unwrap_or_default()
                    .iter()
                    .map(String::as_str),
            );
        }
    }
    false
}

/// Fail naming every version file a decision cites that is missing or
/// stale.
fn fresh(root: &Path, candidates: &[Candidate], records: &[Record]) -> Result<(), Exit> {
    let cited: BTreeSet<(String, String)> = release_model::decide::cited(candidates)
        .into_iter()
        .map(|(line, latest)| (line, latest.version.clone()))
        .collect();
    let mut findings = 0usize;
    for record in records {
        if !cited.contains(&(record.line.clone(), record.version.clone())) {
            continue;
        }
        let file = root.join(record.file());
        let rendered = vet::rendered(record)?;
        let problem = match std::fs::read(&file) {
            Ok(bytes) if bytes == rendered.as_bytes() => None,
            Ok(_) => Some((
                &diagnostics::STALE_RELEASE_FILE,
                format!(
                    "version file {} differs from what the changelog derives",
                    record.file()
                ),
            )),
            Err(_) => Some((
                &diagnostics::MISSING_RELEASE_FILE,
                format!("version file {} is derived but not written", record.file()),
            )),
        };
        if let Some((code, message)) = problem {
            report(code, &format!("{message}; run relmap map"), &record.file());
            findings += 1;
        }
    }
    if findings > 0 {
        Err(Exit::Findings)
    } else {
        Ok(())
    }
}

fn report(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}

pub(crate) fn decision_json(decision: &release_model::decide::Decision, head: &str) -> Value {
    let mut value = Map::new();
    value.insert("line".into(), json!(decision.line));
    value.insert("channel".into(), json!(decision.channel));
    match &decision.outcome {
        Outcome::Release(latest) => {
            value.insert("decision".into(), json!("release"));
            release_json(&mut value, latest, head);
        }
        Outcome::Published { latest, pending } => {
            value.insert("decision".into(), json!("published"));
            release_json(&mut value, latest, head);
            if *pending > 0 {
                value.insert("pending".into(), json!(pending));
            }
        }
        Outcome::None {
            version,
            tag,
            reason,
            pending,
        } => {
            value.insert("decision".into(), json!("none"));
            value.insert("version".into(), json!(version));
            if let Some(tag) = tag {
                value.insert("tag".into(), json!(tag));
            }
            value.insert("reason".into(), json!(reason));
            if *pending > 0 {
                value.insert("pending".into(), json!(pending));
            }
        }
        Outcome::Uncovered {
            version,
            tag,
            commits,
        } => {
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(UNCOVERED_COMMITS));
            if let Some(version) = version {
                value.insert("version".into(), json!(version));
            }
            if let Some(tag) = tag {
                value.insert("tag".into(), json!(tag));
            }
            value.insert("commits".into(), json!(commits));
        }
        Outcome::Changed {
            version,
            tag,
            identity,
            published,
        } => {
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(PUBLISHED_VERSION_CHANGED));
            value.insert("version".into(), json!(version));
            value.insert("tag".into(), json!(tag));
            value.insert("identity".into(), json!(identity));
            value.insert("published".into(), json!(published));
        }
        Outcome::Unreleased {
            version,
            tag,
            build_commit,
            changes,
        } => {
            let commits: BTreeSet<&String> =
                changes.iter().flat_map(|(_, commits)| commits).collect();
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(UNRELEASED_CODE));
            value.insert("version".into(), json!(version));
            value.insert("tag".into(), json!(tag));
            value.insert("build_commit".into(), json!(build_commit));
            value.insert("at_head".into(), json!(build_commit == head));
            value.insert("commits".into(), json!(commits));
            let changes: Vec<Value> = changes
                .iter()
                .map(|(change, commits)| json!({ "change": change, "commits": commits }))
                .collect();
            value.insert("changes".into(), json!(changes));
        }
        Outcome::Moved {
            version,
            tag,
            expected,
            found,
        } => {
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(TAG_MOVED));
            value.insert("version".into(), json!(version));
            value.insert("tag".into(), json!(tag));
            value.insert("expected".into(), json!(expected));
            value.insert("found".into(), json!(found));
        }
        Outcome::Unvetted {
            version,
            tag,
            findings,
        } => {
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(RELEASE_RECORDS_FAIL));
            value.insert("version".into(), json!(version));
            value.insert("tag".into(), json!(tag));
            value.insert("findings".into(), json!(findings));
        }
    }
    Value::Object(value)
}

/// What a release and a published decision both carry: the version,
/// its tag and release commit, and what each component publishes where.
fn release_json(value: &mut Map<String, Value>, latest: &Latest, head: &str) {
    value.insert("version".into(), json!(latest.version));
    value.insert("tag".into(), json!(latest.tag));
    value.insert("identity".into(), json!(latest.identity));
    value.insert("tag_message".into(), json!(latest.identity));
    let build = latest.build_commit.as_deref().unwrap_or(head);
    value.insert("build_commit".into(), json!(build));
    value.insert("at_head".into(), json!(build == head));
    if let Some(equivalent) = latest.head_equivalent {
        value.insert("head_equivalent".into(), json!(equivalent));
    }
    let components: Vec<Value> = latest
        .components
        .iter()
        .map(|component| {
            json!({
                "component": component.component,
                "record": component.record,
                "identity": component.identity,
                "publish": component.publish.iter().map(publish_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    value.insert("components".into(), json!(components));
    value.insert("order".into(), json!(latest.order));
    let pending: Vec<Value> = latest
        .deferred
        .iter()
        .map(|change| {
            json!({
                "change": change,
                "reason": format!("deferred by {}", latest.version),
            })
        })
        .collect();
    value.insert("pending_not_blocking".into(), json!(pending));
    value.insert("release".into(), json!(latest.release));
    value.insert("coverage".into(), json!("pass"));
    value.insert("rebuilt_at".into(), json!(latest.rebuilt_at));
}

/// One published artifact: the package it publishes as, its files, each
/// target with its settings, and, when the map says so, the version to
/// reuse it from.
fn publish_json(publish: &Publish) -> Value {
    let mut value = Map::new();
    value.insert("artifact".into(), json!(publish.artifact));
    value.insert("to".into(), json!(publish.to));
    value.insert("kind".into(), json!(publish.kind));
    value.insert("package".into(), json!(publish.package));
    value.insert("checksum".into(), json!(publish.checksum));
    value.insert("version_embedded".into(), json!(publish.version_embedded));
    let files: Vec<Value> = publish
        .files
        .iter()
        .map(|file| json!({ "platform": file.platform, "name": file.name }))
        .collect();
    value.insert("files".into(), json!(files));
    let targets: Vec<Value> = publish
        .targets
        .iter()
        .map(|target| {
            let environments: Vec<Value> = target
                .environments
                .iter()
                .map(|environment| {
                    let mut bound = Map::new();
                    bound.insert("env".into(), json!(environment.env));
                    bound.insert("name".into(), json!(environment.name));
                    if let Some(route) = &environment.route {
                        bound.insert("route".into(), json!(route));
                    }
                    if let Some(main) = &environment.main {
                        bound.insert("main".into(), json!(main));
                    }
                    Value::Object(bound)
                })
                .collect();
            let mut entry = Map::new();
            entry.insert("name".into(), json!(target.name));
            entry.insert("kind".into(), json!(target.kind));
            entry.insert("repo".into(), json!(target.repo));
            entry.insert("access".into(), json!(target.access));
            entry.insert("registry".into(), json!(target.registry));
            entry.insert("repository".into(), json!(target.repository));
            entry.insert("url".into(), json!(target.url));
            entry.insert("formula".into(), json!(target.formula));
            entry.insert("channel_tags".into(), json!(target.channel_tags));
            entry.insert("environments".into(), json!(environments));
            if let Some(objects) = &target.objects {
                let objects: Vec<Value> = objects
                    .iter()
                    .map(|object| json!({ "file": object.file, "key": object.key }))
                    .collect();
                entry.insert("objects".into(), json!(objects));
            }
            Value::Object(entry)
        })
        .collect();
    value.insert("targets".into(), json!(targets));
    if let Some(reuse) = &publish.reuse_from {
        value.insert(
            "reuse_from".into(),
            json!({
                "version": reuse.version,
                "tag": reuse.tag,
                "record": reuse.record,
            }),
        );
    }
    Value::Object(value)
}

pub(crate) fn document(
    branch: &str,
    head: &str,
    channels: &[String],
    watermark: Option<&str>,
    decisions: &[release_model::decide::Decision],
) -> Value {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    document.insert("query".into(), json!("decide"));
    document.insert("branch".into(), json!(branch));
    document.insert("head".into(), json!(head));
    document.insert("channels".into(), json!(channels));
    if let Some(watermark) = watermark {
        document.insert("assumed_covered_at".into(), json!(watermark));
    }
    document.insert(
        "decisions".into(),
        json!(
            decisions
                .iter()
                .map(|decision| decision_json(decision, head))
                .collect::<Vec<_>>()
        ),
    );
    Value::Object(document)
}

/// The text form: one line per decision, then a summary.
fn print(
    branch: &str,
    head: &str,
    channels: &[String],
    watermark: Option<&str>,
    decisions: &[release_model::decide::Decision],
) {
    let mut counts = (0usize, 0usize, 0usize, 0usize);
    for decision in decisions {
        match &decision.outcome {
            Outcome::Release(latest) => {
                counts.0 += 1;
                print_release(decision, "release", latest, head, 0);
            }
            Outcome::Published { latest, pending } => {
                counts.3 += 1;
                print_release(decision, "published", latest, head, *pending);
            }
            Outcome::None {
                version,
                tag,
                reason,
                pending,
            } => {
                counts.1 += 1;
                let version = version.as_deref().unwrap_or("null");
                let tag = tag
                    .as_deref()
                    .map(|tag| format!(" tag {tag}"))
                    .unwrap_or_default();
                let pending = if *pending > 0 {
                    format!(" pending {pending}")
                } else {
                    String::new()
                };
                outln!(
                    "decision {} {} none version {version}{tag} reason {reason}{pending}",
                    decision.line,
                    decision.channel
                );
            }
            Outcome::Uncovered {
                version,
                tag,
                commits,
            } => {
                counts.2 += 1;
                let version = match (version, tag) {
                    (Some(version), Some(tag)) => format!(" version {version} tag {tag}"),
                    _ => String::new(),
                };
                outln!(
                    "decision {} {} error {UNCOVERED_COMMITS}{version} commits [{}]",
                    decision.line,
                    decision.channel,
                    commits.join(" ")
                );
            }
            Outcome::Changed {
                version,
                tag,
                identity,
                published,
            } => {
                counts.2 += 1;
                outln!(
                    "decision {} {} error {PUBLISHED_VERSION_CHANGED} version {version} tag {tag} identity {identity} published {published}",
                    decision.line,
                    decision.channel
                );
            }
            Outcome::Unreleased {
                version,
                tag,
                build_commit,
                changes,
            } => {
                counts.2 += 1;
                let changes: Vec<String> = changes
                    .iter()
                    .map(|(change, commits)| format!("{change}@{}", commits.join(",")))
                    .collect();
                outln!(
                    "decision {} {} error {UNRELEASED_CODE} version {version} tag {tag} build-commit {build_commit} changes [{}]",
                    decision.line,
                    decision.channel,
                    changes.join(" ")
                );
            }
            Outcome::Moved {
                version,
                tag,
                expected,
                found,
            } => {
                counts.2 += 1;
                outln!(
                    "decision {} {} error {TAG_MOVED} version {version} tag {tag} expected {expected} found {found}",
                    decision.line,
                    decision.channel
                );
            }
            Outcome::Unvetted {
                version,
                tag,
                findings,
            } => {
                counts.2 += 1;
                outln!(
                    "decision {} {} error {RELEASE_RECORDS_FAIL} version {version} tag {tag} findings [{}]",
                    decision.line,
                    decision.channel,
                    findings.join(" ")
                );
            }
        }
    }
    let assumed = watermark
        .map(|watermark| format!(" assumed-covered-at={watermark}"))
        .unwrap_or_default();
    outln!(
        "decide branch={branch} head={head}{assumed} channels=[{}] decisions={} release={} published={} none={} error={}",
        channels.join(" "),
        decisions.len(),
        counts.0,
        counts.3,
        counts.1,
        counts.2
    );
}

/// The lines of a release or a published decision: the decision, the
/// tag's message, then each artifact's targets, files, environments and
/// reuse, the order and the deferred changes.
fn print_release(
    decision: &release_model::decide::Decision,
    word: &str,
    latest: &Latest,
    head: &str,
    pending: usize,
) {
    let build = latest.build_commit.as_deref().unwrap_or(head);
    let at = if build == head {
        " at-head"
    } else if latest.head_equivalent == Some(true) {
        " head-equivalent"
    } else {
        ""
    };
    let pending = if pending > 0 {
        format!(" pending {pending}")
    } else {
        String::new()
    };
    outln!(
        "decision {} {} {word} {} tag {} rebuild-at {} release-file {} build-commit {build}{at}{pending}",
        decision.line,
        decision.channel,
        latest.version,
        latest.tag,
        latest.rebuilt_at.as_deref().unwrap_or("null"),
        latest.release
    );
    outln!("tag-message {} {}", latest.tag, latest.identity);
    for component in &latest.components {
        for publish in &component.publish {
            outln!(
                "publish {} {} to [{}]",
                component.component,
                publish.artifact,
                publish.to.join(" ")
            );
            for target in &publish.targets {
                outln!(
                    "target {} {} {}",
                    component.component,
                    publish.artifact,
                    target_text(target)
                );
                for object in target.objects.iter().flatten() {
                    outln!(
                        "object {} {} {} {} key {}",
                        component.component,
                        publish.artifact,
                        target.name,
                        object.file,
                        object.key
                    );
                }
            }
            for file in &publish.files {
                outln!(
                    "file {} {} {} {}",
                    component.component,
                    publish.artifact,
                    file.platform.as_deref().unwrap_or("-"),
                    file.name
                );
            }
            for environment in &publish.environments {
                outln!(
                    "environment {} {} {} {} name {}",
                    component.component,
                    publish.artifact,
                    environment.target,
                    environment.env,
                    environment.name
                );
            }
            if let Some(reuse) = &publish.reuse_from {
                outln!(
                    "reuse {} {} from {} tag {} record {}",
                    component.component,
                    publish.artifact,
                    reuse.version,
                    reuse.tag,
                    reuse.record
                );
            }
        }
    }
    outln!("order [{}]", latest.order.join(" "));
    for change in &latest.deferred {
        outln!("pending {} deferred by {}", change, latest.version);
    }
}

/// `NAME kind KIND`, then each setting the target has, as `KEY VALUE`,
/// and its channel's tags as `channel-tags [TAG...]`.
fn target_text(target: &release_model::decide::To) -> String {
    let mut text = format!("{} kind {}", target.name, target.kind);
    let settings = [
        ("repo", &target.repo),
        ("access", &target.access),
        ("registry", &target.registry),
        ("repository", &target.repository),
        ("url", &target.url),
        ("formula", &target.formula),
    ];
    for (key, value) in settings {
        if let Some(value) = value {
            text.push_str(&format!(" {key} {value}"));
        }
    }
    if !target.channel_tags.is_empty() {
        text.push_str(&format!(
            " channel-tags [{}]",
            target.channel_tags.join(" ")
        ));
    }
    text
}
