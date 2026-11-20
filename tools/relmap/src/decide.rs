//! `relmap decide`: what CD must do for each line and channel the
//! branch publishes on, in delivery order. Remote tags are read through
//! git and never fetched; anything it cannot read or order fails it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::TagObject;
use diagnostics::Level;
use release_model::decide::{
    Candidate, Inputs as PlanInputs, PUBLISHED_VERSION_CHANGED, Publish, Tag, UNCOVERED_COMMITS,
};
use release_model::{Ancestry, Inputs, PINS_DIR, Pins, Record};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::coverage;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) branch: String,
    pub(crate) remote: String,
    /// A commit an earlier run already judged coverage at.
    pub(crate) assume_covered: Option<String>,
    pub(crate) json: bool,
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
    if args.json {
        if let Err(exit) = vet::print_json(
            document(
                &args.branch,
                &evaluated.head,
                &evaluated.channels,
                evaluated.watermark.as_deref(),
                &evaluated.decisions,
            ),
            Some(evaluated.mapped),
        ) {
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
    });
    for problem in &derived.problems {
        report(
            &diagnostics::UNDERIVABLE_RELEASE,
            &format!(
                "release {} derives no version files: {}",
                problem.release, problem.message
            ),
            &problem.release,
        );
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
    let unreleased = match crate::version::unreleased_by_line(mapped, declared) {
        Ok(unreleased) => unreleased,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Err(Exit::Findings);
        }
    };
    let plan_inputs = PlanInputs {
        branch: &args.branch,
        model: &mapped.model,
        graph: &mapped.graph,
        config: settled,
        index,
        records: &derived.records,
        uncovered: &uncovered,
        unreleased: &unreleased,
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
    let wanted = release_model::decide::tags(&candidates);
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
    }
    let head = read.resolution.head().to_owned();
    let shallow = read.shallow;
    let decisions = release_model::decide::decide(candidates, &remote, &order);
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
    let cited: BTreeSet<(String, String)> = candidates
        .iter()
        .filter_map(|candidate| match &candidate.state {
            release_model::decide::State::Latest(latest) => {
                Some((candidate.line.clone(), latest.version.clone()))
            }
            _ => None,
        })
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
    use release_model::decide::Outcome;
    let mut value = Map::new();
    value.insert("line".into(), json!(decision.line));
    value.insert("channel".into(), json!(decision.channel));
    match &decision.outcome {
        Outcome::Release(latest) => {
            value.insert("decision".into(), json!("release"));
            value.insert("version".into(), json!(latest.version));
            value.insert("tag".into(), json!(latest.tag));
            value.insert("build_commit".into(), json!(head));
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
        Outcome::Uncovered { commits } => {
            value.insert("decision".into(), json!("error"));
            value.insert("error".into(), json!(UNCOVERED_COMMITS));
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
    }
    Value::Object(value)
}

/// One published artifact: where it goes, and only when the map says
/// so, the environments it is bound to and the version to reuse it from.
fn publish_json(publish: &Publish) -> Value {
    let mut value = Map::new();
    value.insert("artifact".into(), json!(publish.artifact));
    value.insert("to".into(), json!(publish.to));
    if !publish.environments.is_empty() {
        let environments: Vec<Value> = publish
            .environments
            .iter()
            .map(|environment| {
                json!({
                    "target": environment.target,
                    "env": environment.env,
                    "name": environment.name,
                })
            })
            .collect();
        value.insert("environments".into(), json!(environments));
    }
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

fn document(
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
    use release_model::decide::Outcome;
    let mut counts = (0usize, 0usize, 0usize);
    for decision in decisions {
        match &decision.outcome {
            Outcome::Release(latest) => {
                counts.0 += 1;
                println!(
                    "decision {} {} release {} tag {} rebuild-at {} release-file {}",
                    decision.line,
                    decision.channel,
                    latest.version,
                    latest.tag,
                    latest.rebuilt_at.as_deref().unwrap_or("null"),
                    latest.release
                );
                for component in &latest.components {
                    for publish in &component.publish {
                        println!(
                            "publish {} {} to [{}]",
                            component.component,
                            publish.artifact,
                            publish.to.join(" ")
                        );
                        for environment in &publish.environments {
                            println!(
                                "environment {} {} {} {} name {}",
                                component.component,
                                publish.artifact,
                                environment.target,
                                environment.env,
                                environment.name
                            );
                        }
                        if let Some(reuse) = &publish.reuse_from {
                            println!(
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
                println!("order [{}]", latest.order.join(" "));
                for change in &latest.deferred {
                    println!("pending {} deferred by {}", change, latest.version);
                }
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
                println!(
                    "decision {} {} none version {version}{tag} reason {reason}{pending}",
                    decision.line, decision.channel
                );
            }
            Outcome::Uncovered { commits } => {
                counts.2 += 1;
                println!(
                    "decision {} {} error {UNCOVERED_COMMITS} commits [{}]",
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
                println!(
                    "decision {} {} error {PUBLISHED_VERSION_CHANGED} version {version} tag {tag} identity {identity} published {published}",
                    decision.line, decision.channel
                );
            }
        }
    }
    let assumed = watermark
        .map(|watermark| format!(" assumed-covered-at={watermark}"))
        .unwrap_or_default();
    println!(
        "decide branch={branch} head={head}{assumed} channels=[{}] decisions={} release={} none={} error={}",
        channels.join(" "),
        decisions.len(),
        counts.0,
        counts.1,
        counts.2
    );
}
