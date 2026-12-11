//! `relmap explain`: the declared changes, edges and commits behind a
//! decision or a version file. Every value is one `decide` or the
//! per-version derivation already holds; explain only renders it.

use std::collections::BTreeSet;

use changelog_kdl::ItemKind;
use diagnostics::Level;
use map_model::Impact;
use release_model::decide::{Decision, Latest, Outcome, Tag};
use release_model::{Basis, Inputs, PINS_DIR, Pins, Record};
use serde_json::{Map, Value, json};

use crate::coverage;
use crate::decide::{self, Evaluated};
use diagnostics::Failure;

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// How a chain joins a unit to the edge that reached it.
const CHAIN: &str = " ← ";

/// What to explain, as the command line gives it.
pub(crate) struct Args {
    /// A line, or with `version` a component.
    pub(crate) target: String,
    pub(crate) version: Option<String>,
    pub(crate) channel: Option<String>,
    pub(crate) branch: Option<String>,
    pub(crate) remote: String,
    pub(crate) assume_covered: Option<String>,
    pub(crate) json: bool,
}

pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    match &args.version {
        Some(version) => version_file(session, &args, version),
        None => line(session, &args),
    }
}

/// Explain each decision `decide` makes for the line.
fn line(session: &Session<'_>, args: &Args) -> Exit {
    let Some(branch) = &args.branch else {
        eprintln!(
            "relmap: explain {} needs --branch: a line's decisions depend on the branch; name a version to explain one version file",
            args.target
        );
        return Exit::Usage;
    };
    // A line the map does not declare is a usage error before the
    // repository is asked anything.
    let mapped = match session.mapped() {
        Ok(mapped) => mapped,
        Err(failure) => return failure.into(),
    };
    if !mapped
        .model
        .lines()
        .any(|declared| declared.name.as_str() == args.target)
    {
        eprintln!("relmap: the map declares no line {}", args.target);
        return Exit::Usage;
    }
    let decide_args = decide::Args {
        branch: branch.clone(),
        remote: args.remote.clone(),
        assume_covered: args.assume_covered.clone(),
        json: args.json,
        explain: None,
    };
    let evaluated = match decide::evaluate(session, &decide_args) {
        Ok(evaluated) => evaluated,
        Err(exit) => return exit,
    };
    let chosen: Vec<&Decision> = evaluated
        .decisions
        .iter()
        .filter(|decision| decision.line == args.target)
        .filter(|decision| {
            args.channel
                .as_ref()
                .is_none_or(|channel| *channel == decision.channel)
        })
        .collect();
    if chosen.is_empty() {
        let channel = args
            .channel
            .as_ref()
            .map(|channel| format!(" on channel {channel}"))
            .unwrap_or_default();
        eprintln!(
            "relmap: line {} publishes nothing{channel} from branch {branch}",
            args.target
        );
        return Exit::Usage;
    }
    let explained: Vec<Explained> = chosen
        .iter()
        .map(|decision| explain(&evaluated, decision, &args.remote))
        .collect();
    if args.json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("explain"));
        document.insert("branch".into(), json!(branch));
        document.insert("head".into(), json!(evaluated.head));
        document.insert("remote".into(), json!(args.remote));
        if let Some(watermark) = &evaluated.watermark {
            document.insert("assumed_covered_at".into(), json!(watermark));
        }
        document.insert("line".into(), json!(args.target));
        document.insert(
            "explanations".into(),
            json!(
                explained
                    .iter()
                    .map(|one| one.json.clone())
                    .collect::<Vec<_>>()
            ),
        );
        if let Err(exit) = vet::print_json(Value::Object(document), Some(evaluated.mapped)) {
            return exit;
        }
    } else {
        for one in &explained {
            for text in &one.text {
                outln!("{text}");
            }
        }
        // The release plan of the line, as decide --explain gives it:
        // a release built at an older commit waits for its green run.
        let document = decide::document(
            branch,
            &evaluated.head,
            &evaluated.channels,
            evaluated.watermark.as_deref(),
            &evaluated.decisions,
        );
        let plan = crate::as_if_merged::plan(&document, &[]);
        let ours: Vec<Value> = plan
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["line"] == args.target.as_str())
            .cloned()
            .collect();
        crate::as_if_merged::print_plan(&Value::Array(ours));
        outln!(
            "explain line={} branch={branch} head={} remote={} decisions={}",
            args.target,
            evaluated.head,
            args.remote,
            explained.len()
        );
    }
    let errors = chosen
        .iter()
        .filter(|decision| decision.outcome.word() == "error")
        .count();
    let exit = if errors > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    };
    decide::cut_short(evaluated.shallow.as_ref(), exit)
}

/// One decision explained, in both forms.
struct Explained {
    json: Value,
    text: Vec<String>,
}

fn explain(evaluated: &Evaluated, decision: &Decision, remote: &str) -> Explained {
    let mut value = Map::new();
    let mut text: Vec<String> = Vec::new();
    let line = decision.line.as_str();
    let channel = decision.channel.as_str();
    value.insert("line".into(), json!(line));
    value.insert("channel".into(), json!(channel));
    value.insert(
        "decision".into(),
        decide::decision_json(decision, &evaluated.head),
    );
    let position = evaluated
        .order
        .iter()
        .position(|named| named == line)
        .map_or(0, |at| at + 1);
    value.insert(
        "delivery".into(),
        json!({ "position": position, "of": evaluated.order.len(), "lines": evaluated.order }),
    );
    let head = match &decision.outcome {
        Outcome::Release(latest) | Outcome::Published { latest, .. } => format!(
            "{} tag {} release-file {}",
            latest.version, latest.tag, latest.release
        ),
        Outcome::None {
            version: Some(version),
            tag: Some(tag),
            ..
        } => format!("{version} tag {tag}"),
        Outcome::None { .. } => "nothing".to_owned(),
        Outcome::Uncovered { .. } => "blocked".to_owned(),
        Outcome::Changed { version, tag, .. }
        | Outcome::Unreleased { version, tag, .. }
        | Outcome::Moved { version, tag, .. }
        | Outcome::Unvetted { version, tag, .. } => format!("{version} tag {tag}"),
    };
    text.push(format!(
        "explain {line} {channel} decision {} {head}",
        decision.outcome.word()
    ));
    text.push(format!(
        "delivery {line} position {position} of {} order [{}]",
        evaluated.order.len(),
        evaluated.order.join(" ")
    ));
    match &decision.outcome {
        Outcome::Release(latest) => {
            let tag = tag_json(evaluated, &latest.tag);
            text.push(format!(
                "tag {} {} on remote {remote}: CD releases {} at release commit {} rebuilt at {}; the tag's message is {}",
                latest.tag,
                tag_word(evaluated, &latest.tag),
                latest.version,
                latest.build_commit.as_deref().unwrap_or(&evaluated.head),
                latest.rebuilt_at.as_deref().unwrap_or("null"),
                latest.identity
            ));
            value.insert("tag".into(), tag);
            release(evaluated, latest, &mut value, &mut text);
        }
        Outcome::Published { latest, pending } => {
            text.push(format!(
                "tag {} published on remote {remote}: {} is released at {}, its release commit, with identity {}; each target should hold it",
                latest.tag,
                latest.version,
                latest.build_commit.as_deref().unwrap_or(&evaluated.head),
                latest.identity
            ));
            if *pending > 0 {
                text.push(format!(
                    "pending {line} {channel}: {pending} changes of line {line} are in no release record after {}",
                    latest.version
                ));
            }
            value.insert("tag".into(), tag_json(evaluated, &latest.tag));
            release(evaluated, latest, &mut value, &mut text);
        }
        Outcome::None {
            version: Some(version),
            tag: Some(tag),
            reason,
            pending,
        } => {
            if *pending > 0 {
                text.push(format!(
                    "none {line} {channel}: {reason}; {pending} changes of line {line} are in no release record after {version}"
                ));
            } else {
                text.push(format!(
                    "tag {tag} {} on remote {remote}: {reason}",
                    tag_word(evaluated, tag)
                ));
            }
            value.insert("tag".into(), tag_json(evaluated, tag));
            versions(evaluated, line, version, &mut value, &mut text);
        }
        Outcome::None { reason, .. } => {
            value.insert("tag".into(), Value::Null);
            no_release(evaluated, line, channel, reason, &mut value, &mut text);
        }
        Outcome::Uncovered { commits, .. } => {
            value.insert("tag".into(), Value::Null);
            blocked(evaluated, line, commits, &mut value, &mut text);
        }
        Outcome::Changed {
            version,
            tag,
            identity,
            published,
        } => {
            text.push(format!(
                "tag {tag} published on remote {remote} with identity {published}, but {version} now derives {identity}: its contents changed after release; cut a new version"
            ));
            value.insert("tag".into(), tag_json(evaluated, tag));
            versions(evaluated, line, version, &mut value, &mut text);
        }
        Outcome::Unreleased {
            version,
            tag,
            build_commit,
            changes,
        } => {
            for (change, named) in changes {
                text.push(format!(
                    "unreleased {line} {channel} {version}: change {change} commits [{}] are in release commit {build_commit}, but {version} neither includes nor defers it",
                    named.join(" ")
                ));
            }
            value.insert("tag".into(), tag_json(evaluated, tag));
            versions(evaluated, line, version, &mut value, &mut text);
        }
        Outcome::Moved {
            version,
            tag,
            expected,
            found,
        } => {
            text.push(format!(
                "tag {tag} on remote {remote} points at {found}, but {version}'s release commit is {expected}: the record changed after the tag was made"
            ));
            value.insert("tag".into(), tag_json(evaluated, tag));
            versions(evaluated, line, version, &mut value, &mut text);
        }
        Outcome::Unvetted {
            version,
            tag,
            findings,
        } => {
            text.push(format!(
                "unvetted {line} {channel} {version}: its records fail vet changelog ({}), so it is not published",
                findings.join(" ")
            ));
            value.insert("tag".into(), tag_json(evaluated, tag));
            versions(evaluated, line, version, &mut value, &mut text);
        }
    }
    Explained {
        json: Value::Object(value),
        text,
    }
}

/// `published` or `absent`, as the remote has the planned tag.
fn tag_word(evaluated: &Evaluated, tag: &str) -> &'static str {
    match evaluated.remote.get(tag) {
        Some(Tag::Published { .. }) => "published",
        _ => "absent",
    }
}

fn tag_json(evaluated: &Evaluated, tag: &str) -> Value {
    match evaluated.remote.get(tag) {
        Some(Tag::Published { identity, commit }) => {
            json!({ "name": tag, "state": "published", "identity": identity, "commit": commit })
        }
        _ => json!({ "name": tag, "state": "absent" }),
    }
}

/// A release: what it publishes where, then each member's version file.
fn release(
    evaluated: &Evaluated,
    latest: &Latest,
    value: &mut Map<String, Value>,
    text: &mut Vec<String>,
) {
    let mut members: Vec<Value> = Vec::new();
    for component in &latest.components {
        let Some(record) = evaluated.records.iter().find(|record| {
            record.component == component.component && record.version == latest.version
        }) else {
            continue;
        };
        let mut explained = record_json(evaluated, record);
        let publish: Vec<Value> = component
            .publish
            .iter()
            .map(|publish| {
                let position = latest
                    .order
                    .iter()
                    .position(|named| *named == publish.artifact)
                    .map_or(0, |at| at + 1);
                text.push(format!(
                    "publish {} {} to [{}] delivery {position} of {}",
                    component.component,
                    publish.artifact,
                    publish.to.join(" "),
                    latest.order.len()
                ));
                for environment in &publish.environments {
                    text.push(format!(
                        "environment {} {} {} {} name {}",
                        component.component,
                        publish.artifact,
                        environment.target,
                        environment.env,
                        environment.name
                    ));
                }
                if let Some(reuse) = &publish.reuse_from {
                    text.push(format!(
                        "reuse {} {} from {} tag {}: rebuilt at the same commit and the artifact embeds no version",
                        component.component, publish.artifact, reuse.version, reuse.tag
                    ));
                }
                json!({
                    "artifact": publish.artifact,
                    "delivery": position,
                    "environments": publish.environments.iter().map(|environment| json!({
                        "target": environment.target,
                        "env": environment.env,
                        "name": environment.name,
                    })).collect::<Vec<_>>(),
                    "reuse_from": publish.reuse_from.as_ref().map(|reuse| json!({
                        "version": reuse.version,
                        "tag": reuse.tag,
                        "record": reuse.record,
                    })),
                })
            })
            .collect();
        explained.insert("publish".into(), json!(publish));
        record_text(evaluated, record, text);
        members.push(Value::Object(explained));
    }
    text.push(format!("order [{}]", latest.order.join(" ")));
    for change in &latest.deferred {
        text.push(format!(
            "pending {change} deferred by {}: carried by no version file of it",
            latest.version
        ));
    }
    value.insert("release".into(), json!(latest.release));
    value.insert("versions".into(), json!(members));
}

/// A version already published or changed: each member's version file.
fn versions(
    evaluated: &Evaluated,
    line: &str,
    version: &str,
    value: &mut Map<String, Value>,
    text: &mut Vec<String>,
) {
    let mut members: Vec<Value> = Vec::new();
    let mut release: Option<&str> = None;
    for record in evaluated
        .records
        .iter()
        .filter(|record| record.line == line && record.version == version)
    {
        release.get_or_insert(record.release.as_str());
        record_text(evaluated, record, text);
        members.push(Value::Object(record_json(evaluated, record)));
    }
    value.insert("release".into(), json!(release));
    value.insert("versions".into(), json!(members));
}

/// A channel no release of the line is on: which releases the line has.
fn no_release(
    evaluated: &Evaluated,
    line: &str,
    channel: &str,
    reason: &str,
    value: &mut Map<String, Value>,
    text: &mut Vec<String>,
) {
    let (ordered, _) = changelog_model::releases(evaluated.index);
    let releases: Vec<Value> = ordered
        .line(line)
        .iter()
        .map(|release| {
            json!({
                "version": release.version(),
                "channel": release.channel(),
                "release": crate::paths::shown(evaluated.root, release.path()),
            })
        })
        .collect();
    let shown: Vec<String> = ordered
        .line(line)
        .iter()
        .map(|release| format!("{} {}", release.version(), release.channel()))
        .collect();
    text.push(format!(
        "none {line} {channel}: {reason}; no release record of line {line} names channel {channel}"
    ));
    text.push(format!("releases {line} [{}]", shown.join(", ")));
    value.insert("releases".into(), json!(releases));
}

/// A line its uncovered commits block: each commit, the units it
/// touches, and the walk that carries each unit to the line.
fn blocked(
    evaluated: &Evaluated,
    line: &str,
    commits: &[String],
    value: &mut Map<String, Value>,
    text: &mut Vec<String>,
) {
    let units_of = |path: &str| coverage::units(evaluated.mapped, path);
    let mut rows: Vec<Value> = Vec::new();
    for commit in commits {
        let Some(row) = evaluated
            .coverage
            .uncovered
            .iter()
            .find(|row| row.commit == *commit)
        else {
            continue;
        };
        let units = coverage::units_of_paths(&row.paths, &units_of);
        let blocks: Vec<String> = evaluated
            .coverage
            .in_scope
            .iter()
            .find(|scoped| scoped.commit == *commit)
            .map(|scoped| scoped.lines.clone())
            .unwrap_or_default();
        text.push(format!(
            "uncovered {commit} {} \"{}\" paths [{}] units [{}] blocks [{}]",
            row.date,
            row.subject,
            row.paths.join(" "),
            units.join(" "),
            blocks.join(" ")
        ));
        let seeds: Vec<(String, Impact)> = units
            .iter()
            .filter(|unit| {
                evaluated
                    .mapped
                    .graph
                    .units()
                    .any(|known| known == unit.as_str())
            })
            .map(|unit| (unit.clone(), Impact::Public))
            .collect();
        let reach = evaluated.mapped.graph.reach(&seeds);
        let mut carried: Vec<Value> = Vec::new();
        for (unit, reached) in &reach.reached {
            if evaluated.mapped.graph.line(unit) != Some(line) {
                continue;
            }
            let chain = chain(&reached.path);
            text.push(format!("carries {commit} to {line}: {chain}"));
            carried.push(json!({ "unit": unit, "path": reached.path, "chain": chain }));
        }
        rows.push(json!({
            "commit": commit,
            "subject": row.subject,
            "date": row.date,
            "paths": row.paths,
            "units": units,
            "blocks": blocks,
            "carried": carried,
        }));
    }
    text.push(format!(
        "blocked {line}: declare a change referencing each uncovered commit, or exempt it"
    ));
    value.insert("uncovered".into(), json!(rows));
}

/// A walk path, last unit first: `member ← edge ← … ← seed`.
fn chain(path: &[String]) -> String {
    path.iter()
        .rev()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(CHAIN)
}

/// The categories of the record's changes and the bump each sets.
fn categories(evaluated: &Evaluated, record: &Record) -> Vec<(String, String, String)> {
    file_categories(evaluated.index, evaluated.settled, record)
}

/// Every declared change, by slug, with its category when it names one.
fn declared_changes(index: &changelog_model::Index) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    for entry in index.entries() {
        for value in entry.values() {
            if let ItemKind::Change(change) = value {
                found.push((
                    change.slug.as_str().to_owned(),
                    change
                        .category
                        .as_ref()
                        .map(|name| name.as_str().to_owned()),
                ));
            }
        }
    }
    found.sort();
    found
}

/// Why the record's bump is what it is.
fn basis(index: &changelog_model::Index, record: &Record) -> Basis {
    release_model::bump_basis(index, &record.line, &record.version).unwrap_or(Basis::First)
}

fn record_json(evaluated: &Evaluated, record: &Record) -> Map<String, Value> {
    record_value(evaluated.index, &categories(evaluated, record), record)
}

fn record_value(
    index: &changelog_model::Index,
    categories: &[(String, String, String)],
    record: &Record,
) -> Map<String, Value> {
    let basis = basis(index, record);
    let mut value = Map::new();
    value.insert("component".into(), json!(record.component));
    value.insert("path".into(), json!(record.path));
    value.insert("version".into(), json!(record.version));
    value.insert("record".into(), json!(record.file()));
    value.insert("identity".into(), json!(record.identity));
    value.insert("reason".into(), json!(record.reason.as_str()));
    value.insert("pinned".into(), json!(record.pinned));
    value.insert(
        "bump".into(),
        json!({
            "bump": record.bump,
            "basis": basis.word(),
            "from": basis.from(),
            "why": basis.describe(&record.line),
            "categories": categories.iter().map(|(change, category, bump)| json!({
                "change": change,
                "category": category,
                "bump": bump,
            })).collect::<Vec<_>>(),
        }),
    );
    value.insert("rebuilt_at".into(), json!(record.rebuilt_at));
    value.insert("rebuilt_at_reason".into(), json!(record.rebuilt_at_reason));
    value.insert("heads".into(), json!(record.heads));
    let changes: Vec<Value> = record
        .changes
        .iter()
        .map(|change| {
            json!({
                "id": change.id,
                "commits": change.commits,
                "via": change.via,
                "chain": chain(&change.via),
            })
        })
        .collect();
    value.insert("changes".into(), json!(changes));
    value.insert("artifacts".into(), json!(record.artifacts));
    value
}

fn record_text(evaluated: &Evaluated, record: &Record, text: &mut Vec<String>) {
    record_lines(
        evaluated.index,
        &categories(evaluated, record),
        record,
        text,
    );
}

fn record_lines(
    index: &changelog_model::Index,
    categories: &[(String, String, String)],
    record: &Record,
    text: &mut Vec<String>,
) {
    let basis = basis(index, record);
    let pinned = if record.pinned { " pinned" } else { "" };
    text.push(format!(
        "version {} {} file {} identity {} reason {}{pinned}",
        record.component,
        record.version,
        record.file(),
        record.identity,
        record.reason.as_str()
    ));
    let set_by: Vec<String> = categories
        .iter()
        .map(|(change, category, bump)| format!("{change} {category}={bump}"))
        .collect();
    text.push(format!(
        "bump {} {} {}: {}; categories [{}]",
        record.component,
        record.version,
        record.bump,
        basis.describe(&record.line),
        set_by.join(", ")
    ));
    let reason = record
        .rebuilt_at_reason
        .map(|reason| format!(" ({reason})"))
        .unwrap_or_default();
    text.push(format!(
        "rebuilt {} {} at {}{reason} heads [{}]",
        record.component,
        record.version,
        record.rebuilt_at.as_deref().unwrap_or("null"),
        record.heads.join(" ")
    ));
    for change in &record.changes {
        text.push(format!(
            "change {} {} commits [{}] via {}",
            record.component,
            change.id,
            change.commits.join(" "),
            chain(&change.via)
        ));
    }
}

/// Explain one version file: the record the derivation gives the
/// component's version, which must be the one written.
fn version_file(session: &Session<'_>, args: &Args, version: &str) -> Exit {
    if args.channel.is_some() || args.branch.is_some() || args.assume_covered.is_some() {
        eprintln!(
            "relmap: explain {} {version} explains one version file; --channel, --branch and --assume-covered explain a line's decisions",
            args.target
        );
        return Exit::Usage;
    }
    let loaded = (|| {
        let (root, index, rewrites) = vet::rewritten(session)?;
        Ok::<_, Failure>((root, index, rewrites, session.settled()?, session.mapped()?))
    })();
    let (root, index, rewrites, settled, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let (resolution, ancestry) = match release_model::read_ancestry(root, index, rewrites) {
        Ok(read) => read,
        Err(error) => {
            eprintln!("relmap: {error}");
            return Exit::Findings;
        }
    };
    let pins = match Pins::read(root) {
        Ok(pins) => pins,
        Err(message) => {
            report(&diagnostics::UNREADABLE_RELEASE_FILE, &message, PINS_DIR);
            return Exit::Findings;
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
        resolution: &resolution,
        ancestry: &ancestry,
        pins: &pins,
        library: &library,
    });
    let known: BTreeSet<&str> = derived
        .records
        .iter()
        .flat_map(|record| [record.component.as_str(), record.path.as_str()])
        .collect();
    if !known.contains(args.target.as_str()) {
        eprintln!(
            "relmap: no version file of {} is derived; name a component key or path with a release",
            args.target
        );
        return Exit::Usage;
    }
    let Some(record) = derived.records.iter().find(|record| {
        (record.component == args.target || record.path == args.target) && record.version == version
    }) else {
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
        eprintln!("relmap: {} has no version file {version}", args.target);
        return Exit::Findings;
    };
    let file = root.join(record.file());
    let rendered = match vet::rendered(record) {
        Ok(rendered) => rendered,
        Err(exit) => return exit,
    };
    match std::fs::read(&file) {
        Ok(bytes) if bytes == rendered.as_bytes() => {}
        Ok(_) => {
            report(
                &diagnostics::STALE_RELEASE_FILE,
                &format!(
                    "version file {} differs from what the changelog derives; run relmap map",
                    record.file()
                ),
                &record.file(),
            );
            return Exit::Findings;
        }
        Err(_) if release_model::superseded(&derived.records).contains(&record.file()) => {}
        Err(_) => {
            report(
                &diagnostics::MISSING_RELEASE_FILE,
                &format!(
                    "version file {} is derived but not written; run relmap map",
                    record.file()
                ),
                &record.file(),
            );
            return Exit::Findings;
        }
    }
    let categories = file_categories(index, settled, record);
    if args.json {
        let mut value = record_value(index, &categories, record);
        value.insert("line".into(), json!(record.line));
        value.insert("channel".into(), json!(record.channel));
        value.insert("release".into(), json!(record.release));
        value.insert("promotes".into(), json!(record.promotes));
        let document = json!({
            "schema": SCHEMA,
            "query": "explain",
            "version_file": Value::Object(value),
        });
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        let mut text = vec![format!(
            "explain {} {} line {} channel {} release-file {}{}",
            record.component,
            record.version,
            record.line,
            record.channel,
            record.release,
            record
                .promotes
                .as_ref()
                .map(|promotes| format!(" promotes {promotes}"))
                .unwrap_or_default()
        )];
        record_lines(index, &categories, record, &mut text);
        text.push(format!(
            "artifacts {} {} [{}]",
            record.component,
            record.version,
            record.artifacts.join(" ")
        ));
        for line in text {
            outln!("{line}");
        }
    }
    Exit::Clean
}

/// The categories of a version file's changes, each with the bump the
/// configuration gives it; a change without one takes the default.
fn file_categories(
    index: &changelog_model::Index,
    settled: &changelog_model::Settled,
    record: &Record,
) -> Vec<(String, String, String)> {
    let default = settled
        .defaults()
        .and_then(|defaults| defaults.category.as_ref())
        .map(|name| name.as_str().to_owned());
    let declared = declared_changes(index);
    record
        .changes
        .iter()
        .filter_map(|change| {
            let category = declared
                .iter()
                .find(|(slug, _)| *slug == change.id)
                .and_then(|(_, category)| category.clone())
                .or_else(|| default.clone())?;
            let bump = settled
                .category(&category)
                .map_or("none", |declared| declared.bump.member())
                .to_owned();
            Some((change.id.clone(), category, bump))
        })
        .collect()
}

fn report(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}
