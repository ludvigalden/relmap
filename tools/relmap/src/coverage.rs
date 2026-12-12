//! `relmap coverage`: every commit since each line's last sealed
//! release, or of `BASE..HEAD` with `--base`, that no declared change
//! accounts for. It reads git in a
//! fixed number of batched processes and fails, naming git, without it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use changelog_model::{
    Commit, EXEMPT_COMMIT, Exemptions, Fact, GitError, Inputs, MapNames, Merge, Outcome, Probe,
    Report, Settled, Verdict, WHOLE_HISTORY,
};
use diagnostics::Level;
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::git::{self, Shallow};
use crate::session::Session;
use crate::vet::{self, Mapped};
use diagnostics::Failure;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// The changelog configuration exemptions and the coverage policy are
/// read from.
const CHANGELOG_CONFIG: &str = "changelog/config.kdl";

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) json: bool,
    /// Judge only the commits of `BASE..HEAD`.
    pub(crate) base: Option<String>,
}

/// The base a question is bounded at: the revision as given, and every
/// merge base of HEAD and it, which are the floors of the walk. The
/// walk only knows commits HEAD reaches, so a base that moved ahead of
/// the branch bounds nothing itself; with every merge base as a floor
/// the scope is the set git calls `BASE..HEAD`.
pub(crate) struct Base {
    pub(crate) name: String,
    pub(crate) commits: Vec<String>,
}

impl Base {
    /// The `base` member of a JSON document.
    pub(crate) fn json(&self) -> Value {
        json!({ "ref": self.name, "commits": self.commits })
    }

    /// The `base <REF> at <commit>...` line.
    pub(crate) fn line(&self) -> String {
        format!("base {} at {}", self.name, self.commits.join(" "))
    }
}

/// The base `name` stands for in the repository at `root`. A name that
/// is no commit, or shares no history with HEAD, is `RELMAP-COV010`;
/// in a shallow checkout the missing history is said instead, and the
/// run cannot vouch for anything (exit 3).
pub(crate) fn base_of(root: &Path, name: &str) -> Result<Base, Exit> {
    let unknown = |what: &str| {
        if let Some(shallow) = git::shallow(root) {
            eprintln!("relmap: --base {name} {what} in this checkout, which is shallow");
            shallow.say();
            return Exit::Withheld;
        }
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::UNKNOWN_BASE,
                &format!("--base {name} {what}; coverage cannot be bounded at it"),
                name,
                None,
            )
        );
        Exit::Findings
    };
    if name.is_empty() || name.starts_with('-') {
        eprintln!("relmap: --base names a revision, not {name:?}");
        return Err(Exit::Usage);
    }
    let failed = |error: &GitError| {
        git_error(error);
        Exit::Findings
    };
    let commit = match changelog_model::commit_named(root, name) {
        Ok((Some(commit), _)) => commit,
        Ok((None, _)) => return Err(unknown("names no commit of the repository")),
        Err(error) => return Err(failed(&error)),
    };
    match changelog_model::merge_bases(root, &commit) {
        Ok((commits, _)) if commits.is_empty() => Err(unknown("shares no history with HEAD")),
        Ok((commits, _)) => Ok(Base {
            name: name.to_owned(),
            commits,
        }),
        Err(error) => Err(failed(&error)),
    }
}

/// The exemption label of a commit a shallow checkout cuts at: its
/// parents are not in the checkout, so what it changed cannot be read.
pub(crate) const SHALLOW_CUT: &str = "shallow-cut";

/// Run `relmap coverage`. With a base, only the commits no merge base
/// of HEAD and it reaches are judged. Uncovered commits fail the run under the
/// `error` policy and are reported as warnings under `warn`; a
/// same-commit-code error or an exemption the configuration declares
/// wrongly fails it under any policy.
pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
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
    let (index, rewrites) = (&changelog.index, &changelog.rewrites);
    let base = match args.base.as_deref().map(|name| base_of(root, name)) {
        Some(Ok(base)) => Some(base),
        Some(Err(exit)) => return exit,
        None => None,
    };
    let floors = base.as_ref().map_or(&[][..], |base| &base.commits[..]);
    let (mut report, read) = match assess(root, index, rewrites, settled, mapped, floors) {
        Ok(assessed) => assessed,
        Err(exit) => return exit,
    };
    if session.indexing().trace {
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
    let units_of = |path: &str| units(mapped, path);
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
        changelog_model::touches_warnings(&report, &in_scope, index, &|path| {
            map_model::seed(&mapped.model, &mapped.classified, &mapped.graph, path)
        });
    let same_commit = changelog_model::same_commit_code(&in_scope, root, index, rewrites, settled);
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
    say_exempt_commits(&report, settled);
    let shallow = read.shallow.as_ref();
    if args.json {
        let mut document = document(&report, settled, base.as_ref(), &units_of, &claims);
        if let (Some(shallow), Value::Object(members)) = (shallow, &mut document) {
            members.insert("shallow".into(), json!({ "commits": shallow.commits() }));
        }
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        print(&report, base.as_ref(), &units_of, &claims);
    }
    if report.outcome == Outcome::Fail {
        exit = Exit::Findings;
    }
    // A scope that runs into the cut of a shallow checkout was judged
    // in part: what was found stands, and a pass vouches for nothing.
    if let Some(shallow) = shallow {
        shallow.say();
        if exit == Exit::Clean {
            exit = Exit::Withheld;
        }
    }
    exit
}

/// Coverage at HEAD for the repository at `root`: its exemptions
/// settled, its history read in a fixed number of git processes, and
/// its report; with what was read. Every line's boundary is floored at
/// each of `watermarks`, so only the commits none of them reaches are
/// read and judged. Every finding that stops the assessment is written to
/// stderr, git's absence among them.
pub(crate) fn assess(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    mapped: &Mapped,
    watermarks: &[String],
) -> Result<(Report, HistoryRead), Exit> {
    assess_unread(root, index, rewrites, settled, mapped, watermarks).map_err(|stop| match stop {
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
    watermarks: &[String],
) -> Result<(Report, HistoryRead), Stop> {
    assess_scoped(root, index, rewrites, settled, mapped, false, watermarks)
}

/// The coverage verdict over the whole history HEAD reaches, as if no
/// release were sealed: every commit is judged, whatever boundary a
/// line has. A migration compares it before and after.
pub(crate) fn assess_whole(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    mapped: &Mapped,
) -> Result<Report, Exit> {
    assess_scoped(root, index, rewrites, settled, mapped, true, &[])
        .map(|(report, _)| report)
        .map_err(|stop| match stop {
            Stop::Exit(exit) => exit,
            Stop::Git(error) => {
                git_error(&error);
                Exit::Findings
            }
        })
}

/// [`assess_unread`], bounded by the sealed releases' boundaries, or
/// over the `whole` history.
fn assess_scoped(
    root: &Path,
    index: &changelog_model::Index,
    rewrites: &changelog_model::Rewrites,
    settled: &changelog_model::Settled,
    mapped: &Mapped,
    whole: bool,
    watermarks: &[String],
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
    let facts = if whole {
        Vec::new()
    } else {
        match release_facts(root) {
            Ok(facts) => facts,
            Err(message) => {
                eprintln!("relmap: {message}");
                return Err(Exit::Findings.into());
            }
        }
    };
    let read = read_history(root, index, rewrites, settled, &facts, &lines, watermarks)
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
    let unknown: Vec<&str> = exemptions
        .commits()
        .map(|(hash, _)| hash)
        .filter(|hash| !read.commits.iter().any(|commit| commit.hash == *hash))
        .collect();
    for hash in &unknown {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::UNKNOWN_EXEMPT_COMMIT,
                &format!(
                    "exempt-commit \"{hash}\" names commit {hash}, which the repository's history does not hold"
                ),
                CHANGELOG_CONFIG,
                None,
            )
        );
    }
    if !unknown.is_empty() {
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
    let exempt = |commit: &Commit, reached: &[String]| {
        if read
            .shallow
            .as_ref()
            .is_some_and(|shallow| shallow.cuts(&commit.hash))
        {
            return Some(SHALLOW_CUT.to_owned());
        }
        exemptions.exemption(commit, reached)
    };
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
        watermarks,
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
    /// The shallow checkout the walk ran into: `Some` when the commits
    /// the scope may hold include one the checkout cuts at, so commits
    /// behind it were never judged.
    pub(crate) shallow: Option<Shallow>,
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
    watermarks: &[String],
) -> Result<HistoryRead, GitError> {
    let (resolution, graph) = changelog_model::resolve_walking(root, index, rewrites)?;
    let mut probes: Vec<Probe> = resolution.probes().to_vec();
    let boundaries = changelog_model::boundaries(facts, &resolution, settled, lines);
    let since_unknown = boundaries
        .since()
        .filter(|since| !graph.iter().any(|(commit, _)| commit == since))
        .map(str::to_owned);
    let candidates =
        changelog_model::candidates_from(&boundaries, lines, &graph, resolution.head(), watermarks);
    // The shallow probe, asked only when the walk reached a commit with
    // no parent: a root of the history, or where a shallow checkout
    // cuts it. A scope that holds such a cut was judged in part.
    let ends: Vec<&String> = graph
        .iter()
        .filter(|(commit, parents)| parents.is_empty() && candidates.contains(commit))
        .map(|(commit, _)| commit)
        .collect();
    let shallow = if ends.is_empty() {
        None
    } else {
        git::shallow(root).filter(|shallow| ends.iter().any(|end| shallow.cuts(end)))
    };
    let cut = |commit: &str| shallow.as_ref().is_some_and(|shallow| shallow.cuts(commit));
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
            // What a commit at the cut changed cannot be read: against
            // no parent, its whole tree would read as its change.
            let found = changed.get(hash).filter(|_| !cut(hash));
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
        shallow,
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
        vec![map_model::REPOSITORY_UNIT.to_owned()]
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

/// How the commit becomes covered: a change record naming it, touching
/// the claimed paths (unclaimed ones fail the link check), filed under
/// its UTC day or its newest commit's, or one `relmap changes draft`
/// writes.
fn suggest(
    commit: &str,
    date: &str,
    paths: &[String],
    claims: &dyn Fn(&str) -> bool,
    base: Option<&Base>,
) -> String {
    let claimed: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|path| claims(path))
        .collect();
    let touches = if claimed.is_empty() {
        String::new()
    } else {
        format!(" with touches {}", claimed.join(" "))
    };
    format!(
        "declare commit {commit} in changelog/changes/{}/<slug>.kdl{touches}, or draft it: relmap changes draft --base {}",
        date.replace('-', "/"),
        base.map_or("REF", |base| base.name.as_str())
    )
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
    settled: &Settled,
    base: Option<&Base>,
    units_of: &dyn Fn(&str) -> Vec<String>,
    claims: &dyn Fn(&str) -> bool,
) -> Value {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    document.insert("query".into(), json!("coverage"));
    document.insert("head".into(), json!(report.head));
    if let Some(base) = base {
        document.insert("base".into(), base.json());
    }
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
                    if let Some(reason) = exempt_reason(settled, row) {
                        value.insert("reason".into(), json!(reason));
                    }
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
                "suggest": suggest(&row.commit, &row.date, &row.paths, claims, base),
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

/// The text form, one fact a line: `head`, `base`, a `boundary` per
/// bounded line (or `scope`), a `commit` line per in-scope commit, an
/// `uncovered` and `suggest` pair per uncovered one, and a closing
/// `coverage verdict=…` summary.
fn print(
    report: &Report,
    base: Option<&Base>,
    units_of: &dyn Fn(&str) -> Vec<String>,
    claims: &dyn Fn(&str) -> bool,
) {
    outln!("head {}", report.head);
    if let Some(base) = base {
        outln!("{}", base.line());
    }
    for row in report.boundaries.per_line() {
        outln!(
            "boundary {} {} sealed-at {}",
            row.line,
            row.release,
            row.commit
        );
    }
    match report.boundaries.for_lineless() {
        Some(row) => outln!(
            "boundary-for-lineless {} {} sealed-at {}",
            row.line,
            row.release,
            row.commit
        ),
        None => outln!("scope {WHOLE_HISTORY}"),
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
        outln!(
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
        outln!(
            "uncovered {} {} lines [{lines}] units [{}]",
            row.commit,
            row.date,
            units_of_paths(&row.paths, units_of).join(" ")
        );
        outln!(
            "suggest {}",
            suggest(&row.commit, &row.date, &row.paths, claims, base)
        );
    }
    outln!(
        "coverage verdict={} policy={} in-scope={} uncovered={} touches-warnings={}",
        outcome_word(report.outcome),
        report.policy,
        report.in_scope.len(),
        report.uncovered.len(),
        report.touches_warnings.len()
    );
}

/// The reason the configuration gives for a commit it exempts by hash,
/// when `row` is exempt that way.
fn exempt_reason<'a>(settled: &'a Settled, row: &changelog_model::InScope) -> Option<&'a str> {
    match &row.verdict {
        Verdict::Exempt { exemption } if exemption == EXEMPT_COMMIT => settled
            .config()
            .exempt_commits
            .iter()
            .find(|(hash, _)| hash.as_str() == row.commit)
            .map(|(_, exemption)| exemption.reason.as_str()),
        _ => None,
    }
}

/// Say every exemption by hash the run applies, with its reason, and
/// warn of one whose commit a change references as well: it excuses
/// nothing. A commit outside the scope is not judged, so its exemption
/// is not said.
fn say_exempt_commits(report: &Report, settled: &Settled) {
    for row in &report.in_scope {
        if let Some(reason) = exempt_reason(settled, row) {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Info,
                    &diagnostics::EXEMPT_COMMIT_APPLIED,
                    &format!(
                        "commit {} ({}) is exempt by hash: {reason}",
                        row.commit, row.subject
                    ),
                    CHANGELOG_CONFIG,
                    None,
                )
            );
        }
        if let Verdict::Referenced { by, .. } = &row.verdict
            && settled
                .config()
                .exempt_commits
                .keys()
                .any(|hash| hash.as_str() == row.commit)
        {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Warning,
                    &diagnostics::EXEMPT_COMMIT_REDUNDANT,
                    &format!(
                        "exempt-commit \"{}\" excuses nothing: change {} references the commit",
                        row.commit,
                        by.join(" ")
                    ),
                    CHANGELOG_CONFIG,
                    None,
                )
            );
        }
    }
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
