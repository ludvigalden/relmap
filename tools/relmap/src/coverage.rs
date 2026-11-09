//! `relmap coverage`: every commit since each line's last sealed
//! release that no declared change accounts for. It reads git in a
//! fixed number of batched processes and fails, naming git, without it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::{
    Commit, Exemptions, Fact, GitError, Inputs, MapNames, Merge, Outcome, Probe, Report, Verdict,
    WHOLE_HISTORY,
};
use diagnostics::Level;
use serde_json::{Map, Value, json};

use crate::vet::{self, Mapped};
use crate::{Exit, Indexing};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The unit a path that seeds no component or input belongs to: the
/// repository itself.
const REPOSITORY_UNIT: &str = "@repo";

/// The changelog configuration exemptions and the coverage policy are
/// read from.
const CHANGELOG_CONFIG: &str = "changelog/config.kdl";

/// What to ask, as the command line gives it.
pub(crate) struct Args<'a> {
    pub(crate) root: Option<PathBuf>,
    pub(crate) json: bool,
    pub(crate) indexing: &'a Indexing,
}

/// Run `relmap coverage`. Uncovered commits fail the run under the
/// `error` policy and are reported as warnings under `warn`; a
/// same-commit-code error or an exemption the configuration declares
/// wrongly fails it under any policy.
pub(crate) fn run(args: Args) -> Exit {
    let (root, index, rewrites) = match vet::rewritten(args.root.clone(), args.indexing) {
        Ok(found) => found,
        Err(exit) => return exit,
    };
    let settled = match vet::settled(Some(root.clone())) {
        Ok(settled) => settled,
        Err(exit) => return exit,
    };
    let mapped = match vet::classified(Some(root.clone())) {
        Ok(mapped) => mapped,
        Err(exit) => return exit,
    };
    let (mut report, read) = match assess(&root, &index, &rewrites, &settled, &mapped, None) {
        Ok(assessed) => assessed,
        Err(exit) => return exit,
    };
    if args.indexing.trace {
        for probe in &read.probes {
            eprintln!(
                "trace: coverage git {} names={}",
                probe.command(),
                probe.inputs()
            );
        }
        eprintln!(
            "trace: coverage done candidates={} git-processes={}",
            read.candidates,
            read.probes.len()
        );
    }
    let units_of = |path: &str| units(&mapped, path);
    let claims = |path: &str| mapped.claims(path);
    let scoped: BTreeSet<&str> = report
        .in_scope
        .iter()
        .map(|row| row.commit.as_str())
        .collect();
    let in_scope: Vec<Commit> = read
        .commits
        .iter()
        .filter(|commit| scoped.contains(commit.hash.as_str()))
        .map(copy)
        .collect();
    report.touches_warnings =
        changelog_model::touches_warnings(&report, &in_scope, &index, &|path| {
            map_model::seed(&mapped.model, &mapped.classified, &mapped.graph, path)
        });
    let same_commit =
        changelog_model::same_commit_code(&in_scope, &root, &index, &rewrites, &settled);
    let mut exit = Exit::Clean;
    for found in &same_commit {
        eprintln!(
            "{}",
            diagnostics::render(
                found.level,
                &diagnostics::SAME_COMMIT_CODE,
                &found.message(),
                &found.record,
                None,
            )
        );
        if found.level == Level::Error {
            exit = Exit::Findings;
        }
    }
    for warning in &report.touches_warnings {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Warning,
                &diagnostics::TOUCHES_INCONSISTENT,
                warning,
                CHANGELOG_CHANGES,
                None,
            )
        );
    }
    let level = match report.policy.as_str() {
        "error" => Some(Level::Error),
        "warn" => Some(Level::Warning),
        _ => None,
    };
    if let Some(level) = level {
        for row in report
            .in_scope
            .iter()
            .filter(|row| row.verdict == Verdict::Uncovered)
        {
            eprintln!(
                "{}",
                diagnostics::render(
                    level,
                    &diagnostics::UNCOVERED_COMMIT,
                    &format!(
                        "commit {} ({}) reaches {} but no change references it and no exemption covers it",
                        row.commit,
                        row.subject,
                        row.lines.join(" ")
                    ),
                    CHANGELOG_CHANGES,
                    None,
                )
            );
        }
    }
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&document(&report, &units_of, &claims))
                .unwrap_or_default()
        );
    } else {
        print(&report, &units_of, &claims);
    }
    if report.outcome == Outcome::Fail {
        exit = Exit::Findings;
    }
    exit
}

/// Coverage at HEAD for the repository at `root`: its exemptions
/// settled, its history read in a fixed number of git processes, and
/// its report; with what was read. With a `watermark`, every line's
/// boundary is floored at it, so only the commits after it are read
/// and judged. Every finding that stops the assessment is written to
/// stderr, git's absence among them.
pub(crate) fn assess(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    mapped: &Mapped,
    watermark: Option<&str>,
) -> Result<(Report, HistoryRead), Exit> {
    assess_unread(root, index, rewrites, settled, mapped, watermark).map_err(|stop| match stop {
        Stop::Exit(exit) => exit,
        Stop::Git(error) => {
            git_error(&error);
            Exit::Findings
        }
    })
}

/// Why an assessment stopped: a finding already written to stderr, or
/// a git failure left to the caller to report.
pub(crate) enum Stop {
    Exit(Exit),
    Git(GitError),
}

impl From<Exit> for Stop {
    fn from(exit: Exit) -> Self {
        Self::Exit(exit)
    }
}

/// As [`assess`], but a git failure is returned unreported, so a caller
/// that can do without the history decides what it means.
pub(crate) fn assess_unread(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    mapped: &Mapped,
    watermark: Option<&str>,
) -> Result<(Report, HistoryRead), Stop> {
    let mut lines: Vec<String> = mapped
        .model
        .lines()
        .map(|line| line.name.as_str().to_owned())
        .collect();
    lines.sort();
    let config_path = root.join(CHANGELOG_CONFIG);
    let (exemptions, problems) = Exemptions::new(settled, &config_path, Some(&lines));
    vet::render_problems(root, &problems);
    if !problems.is_empty() {
        return Err(Exit::Findings.into());
    }
    let facts = match release_facts(root) {
        Ok(facts) => facts,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Err(Exit::Findings.into());
        }
    };
    let read = read_history(root, index, rewrites, settled, &facts, &lines, watermark)
        .map_err(Stop::Git)?;
    if let Some(since) = &read.since_unknown {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::UNKNOWN_SINCE_COMMIT,
                &format!(
                    "coverage {{ since \"{since}\" }} names commit {since}, which the repository's history does not hold"
                ),
                CHANGELOG_CONFIG,
                None,
            )
        );
        return Err(Exit::Findings.into());
    }
    let exemptions = exemptions.with_clean_merges(read.clean.clone());
    let ephemeral_lines = crate::affected::ephemeral_lines(mapped, settled);
    let lines_of = |commit: &Commit| -> Vec<String> {
        map_model::lines_reached(
            &mapped.model,
            &mapped.classified,
            &mapped.graph,
            &commit.paths,
            changelog_model::stamps_release(&commit.paths),
            &ephemeral_lines,
        )
    };
    let exempt = |commit: &Commit, reached: &[String]| exemptions.exemption(commit, reached);
    let inputs = Inputs {
        commits: &read.commits,
        lines_of: &lines_of,
        exempt: &exempt,
    };
    let report = changelog_model::report_from(
        &facts,
        &read.resolution,
        settled,
        &lines,
        &inputs,
        watermark,
    );
    Ok((report, read))
}

/// Where an uncovered commit's correction lands: a new change record.
const CHANGELOG_CHANGES: &str = "changelog/changes";

/// What coverage read from git: the resolution, every commit of the
/// walked history (only candidates carry their changes), the clean
/// merges among the candidates, and the processes it ran.
pub(crate) struct HistoryRead {
    pub(crate) resolution: changelog_model::Resolution,
    pub(crate) commits: Vec<Commit>,
    clean: Vec<String>,
    /// A configured floor the walked history does not hold, named so
    /// the run can reject it instead of excluding nothing.
    since_unknown: Option<String>,
    candidates: usize,
    pub(crate) probes: Vec<Probe>,
}

/// Read what coverage needs from git: one resolution round that also
/// walks the history, one `diff-tree` over every commit the scope may
/// hold, and one `merge-tree` over the merges among them.
fn read_history(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    facts: &[Fact],
    lines: &[String],
    watermark: Option<&str>,
) -> Result<HistoryRead, GitError> {
    let (resolution, graph) = changelog_model::resolve_walking(root, index, rewrites)?;
    let mut probes: Vec<Probe> = resolution.probes().to_vec();
    let boundaries = changelog_model::boundaries(facts, &resolution, settled, lines);
    let since_unknown = boundaries
        .since()
        .filter(|since| !graph.iter().any(|(commit, _)| commit == since))
        .map(str::to_owned);
    let candidates =
        changelog_model::candidates_from(&boundaries, lines, &graph, resolution.head(), watermark);
    let wanted: Vec<String> = graph
        .iter()
        .filter(|(commit, _)| candidates.contains(commit))
        .map(|(commit, _)| commit.clone())
        .collect();
    let (changed, probe) = changelog_model::changed(root, &wanted)?;
    probes.extend(probe);
    let commits: Vec<Commit> = graph
        .iter()
        .map(|(hash, parents)| {
            let found = changed.get(hash);
            Commit {
                hash: hash.clone(),
                subject: found.map(|c| c.subject.clone()).unwrap_or_default(),
                date: found.map(|c| c.date.clone()).unwrap_or_default(),
                parents: parents.clone(),
                paths: found.map(|c| c.paths.clone()).unwrap_or_default(),
            }
        })
        .collect();
    let merges: Vec<Merge<'_>> = graph
        .iter()
        .filter_map(|(hash, parents)| match (changed.get(hash), &parents[..]) {
            (Some(found), [first, second]) => Some(Merge {
                hash,
                tree: &found.tree,
                parents: [first, second],
            }),
            _ => None,
        })
        .collect();
    let (clean, probe) = changelog_model::clean_merges(root, &merges)?;
    probes.extend(probe);
    Ok(HistoryRead {
        resolution,
        commits,
        clean,
        since_unknown,
        candidates: wanted.len(),
        probes,
    })
}

/// Every release record's facts, newest first, each document read on
/// its own.
pub(crate) fn release_facts(root: &Path) -> Result<Vec<Fact>, String> {
    let read = |path: &Path| -> Result<Vec<Fact>, String> {
        Ok(vet::one_file(root, path)?
            .iter()
            .map(|record| Fact::of(record, path))
            .collect())
    };
    changelog_model::scan(&root.join("changelog").join("releases"), &read)
}

pub(crate) fn copy(commit: &Commit) -> Commit {
    Commit {
        hash: commit.hash.clone(),
        subject: commit.subject.clone(),
        date: commit.date.clone(),
        parents: commit.parents.clone(),
        paths: commit.paths.clone(),
    }
}

/// The units a path belongs to; the repository itself when it seeds no
/// component or input.
pub(crate) fn units(mapped: &Mapped, path: &str) -> Vec<String> {
    let found = map_model::seed(&mapped.model, &mapped.classified, &mapped.graph, path);
    if found.is_empty() {
        vec![REPOSITORY_UNIT.to_owned()]
    } else {
        found
    }
}

/// The units every path of an uncovered commit belongs to, sorted.
pub(crate) fn units_of_paths(
    paths: &[String],
    units_of: &dyn Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let found: BTreeSet<String> = paths.iter().flat_map(|path| units_of(path)).collect();
    found.into_iter().collect()
}

/// The note telling the reader how the commit becomes covered: author
/// a change record naming the commit and the map's claimed paths as
/// touches. Unclaimed paths are left out: they fail the link check.
fn suggest(commit: &str, paths: &[String], claims: &dyn Fn(&str) -> bool) -> String {
    let claimed: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|path| claims(path))
        .collect();
    if claimed.is_empty() {
        format!("declare commit {commit} in changelog/changes/YYYY/MM/DD/<slug>.kdl")
    } else {
        format!(
            "declare commit {commit} in changelog/changes/YYYY/MM/DD/<slug>.kdl with touches {}",
            claimed.join(" ")
        )
    }
}

fn boundary_json(row: &changelog_model::BoundaryRow) -> Value {
    json!({
        "line": row.line,
        "release": row.release,
        "sealed_at": row.commit,
    })
}

fn document(
    report: &Report,
    units_of: &dyn Fn(&str) -> Vec<String>,
    claims: &dyn Fn(&str) -> bool,
) -> Value {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    document.insert("query".into(), json!("coverage"));
    document.insert("head".into(), json!(report.head));
    let boundaries: Vec<Value> = report
        .boundaries
        .per_line()
        .iter()
        .map(boundary_json)
        .collect();
    document.insert("boundaries".into(), json!(boundaries));
    document.insert(
        "boundary_for_lineless".into(),
        report
            .boundaries
            .for_lineless()
            .map_or(Value::Null, boundary_json),
    );
    if report.whole_history {
        document.insert("scope".into(), json!(WHOLE_HISTORY));
    }
    let in_scope: Vec<Value> = report
        .in_scope
        .iter()
        .map(|row| {
            let mut value = Map::new();
            value.insert("commit".into(), json!(row.commit));
            value.insert("subject".into(), json!(row.subject));
            value.insert("lines".into(), json!(row.lines));
            match &row.verdict {
                Verdict::Referenced { by, via_rewrite } => {
                    value.insert("verdict".into(), json!("referenced"));
                    value.insert("by".into(), json!(by));
                    if !via_rewrite.is_empty() {
                        value.insert("via_rewrite".into(), json!(via_rewrite));
                    }
                }
                Verdict::Exempt { exemption } => {
                    value.insert("verdict".into(), json!("exempt"));
                    value.insert("exemption".into(), json!(exemption));
                }
                _ => {
                    value.insert("verdict".into(), json!("uncovered"));
                }
            }
            Value::Object(value)
        })
        .collect();
    document.insert("in_scope".into(), json!(in_scope));
    let blocks: BTreeMap<&str, &[String]> = report
        .in_scope
        .iter()
        .map(|row| (row.commit.as_str(), row.lines.as_slice()))
        .collect();
    let uncovered: Vec<Value> = report
        .uncovered
        .iter()
        .map(|row| {
            json!({
                "commit": row.commit,
                "subject": row.subject,
                "date": row.date,
                "paths": row.paths,
                "units": units_of_paths(&row.paths, units_of),
                "blocks": blocks.get(row.commit.as_str()).copied().unwrap_or_default(),
                "suggest": suggest(&row.commit, &row.paths, claims),
            })
        })
        .collect();
    document.insert("uncovered".into(), json!(uncovered));
    document.insert("touches_warnings".into(), json!(report.touches_warnings));
    document.insert("verdict".into(), json!(outcome_word(report.outcome)));
    document.insert("policy".into(), json!(report.policy));
    Value::Object(document)
}

fn outcome_word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "pass",
        Outcome::Fail => "fail",
    }
}

/// The text form, one line per fact:
///
/// - `head <commit>`;
/// - `boundary <line> <release> sealed-at <commit>` per bounded line;
/// - `boundary-for-lineless <line> <release> sealed-at <commit>`, or
///   `scope <note>` when no release is sealed;
/// - `commit <commit> <verdict> lines [<line>...] <detail>` per
///   in-scope commit, the detail naming the changes and rewrites, or
///   the exemption;
/// - `uncovered <commit> <date> lines [...] units [...]` then
///   `suggest <note>` per uncovered commit;
/// - `coverage verdict=<pass|fail> policy=<policy> in-scope=<n>
///   uncovered=<n> touches-warnings=<n>`.
fn print(report: &Report, units_of: &dyn Fn(&str) -> Vec<String>, claims: &dyn Fn(&str) -> bool) {
    println!("head {}", report.head);
    for row in report.boundaries.per_line() {
        println!(
            "boundary {} {} sealed-at {}",
            row.line, row.release, row.commit
        );
    }
    match report.boundaries.for_lineless() {
        Some(row) => println!(
            "boundary-for-lineless {} {} sealed-at {}",
            row.line, row.release, row.commit
        ),
        None => println!("scope {WHOLE_HISTORY}"),
    }
    for row in &report.in_scope {
        let detail = match &row.verdict {
            Verdict::Referenced { by, via_rewrite } if via_rewrite.is_empty() => {
                format!("referenced by [{}]", by.join(" "))
            }
            Verdict::Referenced { by, via_rewrite } => format!(
                "referenced by [{}] via [{}]",
                by.join(" "),
                via_rewrite.join(" ")
            ),
            Verdict::Exempt { exemption } => format!("exempt {exemption}"),
            _ => "uncovered".to_owned(),
        };
        println!(
            "commit {} lines [{}] {detail}",
            row.commit,
            row.lines.join(" ")
        );
    }
    for row in &report.uncovered {
        let lines = report
            .in_scope
            .iter()
            .find(|scoped| scoped.commit == row.commit)
            .map(|scoped| scoped.lines.join(" "))
            .unwrap_or_default();
        println!(
            "uncovered {} {} lines [{lines}] units [{}]",
            row.commit,
            row.date,
            units_of_paths(&row.paths, units_of).join(" ")
        );
        println!("suggest {}", suggest(&row.commit, &row.paths, claims));
    }
    println!(
        "coverage verdict={} policy={} in-scope={} uncovered={} touches-warnings={}",
        outcome_word(report.outcome),
        report.policy,
        report.in_scope.len(),
        report.uncovered.len(),
        report.touches_warnings.len()
    );
}

/// Write why the repository could not be asked; it always names git.
pub(crate) fn git_error(error: &GitError) {
    match error {
        GitError::Spawn(error) => {
            eprintln!("relmap: git cannot be run ({error}); coverage needs git");
        }
        GitError::Failed { command, stderr } => {
            eprintln!("relmap: {command} failed: {stderr}; coverage needs git");
        }
        GitError::Output { command, detail } => {
            eprintln!("relmap: git {command} answered unreadably: {detail}");
        }
        _ => eprintln!("relmap: git could not be read; coverage needs git"),
    }
}
