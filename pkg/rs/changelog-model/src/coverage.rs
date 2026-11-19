//! The coverage predicate: each release line's sealed boundary, the
//! commits in scope since it, and how every in-scope commit is
//! accounted for.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::config::Settled;
use crate::latest::Fact;
use crate::resolve::{Owner, Resolution, Via};

/// The exemption label a commit that reaches no release line carries.
pub const NO_LINE: &str = "no-line";

/// The scope note of a repository with no sealed release at all.
pub const WHOLE_HISTORY: &str = "whole history: no sealed release in the repository";

/// Whether a commit changing `paths` writes a release record: such a
/// commit stamps the release's version into the line's version files,
/// so those files reach no line through it.
pub fn stamps_release(paths: &[String]) -> bool {
    paths
        .iter()
        .any(|path| path.starts_with("changelog/releases/"))
}

/// One commit as the predicate judges it: facts the caller reads from
/// the repository's history. The engine itself resolves only the
/// declared refs.
pub struct Commit {
    pub hash: String,
    pub subject: String,
    /// The committer date in UTC, `YYYY-MM-DD`.
    pub date: String,
    pub parents: Vec<String>,
    pub paths: Vec<String>,
}

/// One line's boundary: its latest sealed, non-ephemeral release and
/// the commit that release was sealed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundaryRow {
    pub line: String,
    pub release: String,
    pub commit: String,
}

/// The boundaries the predicate works from: one per line that has a
/// sealed release, the newest of them for commits that reach no line,
/// and the configured floor.
#[derive(Clone, Debug, Default)]
pub struct Boundaries {
    per_line: Vec<BoundaryRow>,
    for_lineless: Option<BoundaryRow>,
    since: Option<String>,
}

impl Boundaries {
    /// Each line's boundary, sorted by line name. A line the map
    /// declares with no sealed release has none.
    pub fn per_line(&self) -> &[BoundaryRow] {
        &self.per_line
    }

    /// The newest boundary of any line, by the release walk's date
    /// order: where commits that reach no line are enumerated from.
    pub fn for_lineless(&self) -> Option<&BoundaryRow> {
        self.for_lineless.as_ref()
    }

    /// The configured `coverage since` floor, as written.
    pub fn since(&self) -> Option<&str> {
        self.since.as_deref()
    }

    fn of(&self, line: &str) -> Option<&BoundaryRow> {
        self.per_line.iter().find(|row| row.line == line)
    }
}

/// How one in-scope commit is accounted for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict {
    /// A declared change resolves to the commit, through these
    /// rewrite records where it does.
    Referenced {
        by: Vec<String>,
        via_rewrite: Vec<String>,
    },
    /// No reference is needed: the exemption's label.
    Exempt { exemption: String },
    /// In scope, reached by a line, and accounted for by nothing.
    Uncovered,
}

/// One in-scope commit, with the lines it reaches and its verdict.
#[derive(Clone, Debug)]
pub struct InScope {
    pub commit: String,
    pub subject: String,
    pub lines: Vec<String>,
    pub verdict: Verdict,
}

/// One uncovered commit, with what a correction proposal needs.
#[derive(Clone, Debug)]
pub struct UncoveredRow {
    pub commit: String,
    pub subject: String,
    pub date: String,
    pub paths: Vec<String>,
}

/// Whether the coverage run passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
}

/// The coverage verdict's inputs: every commit of the history the
/// scope may reach, each line it reaches, and its exemption given those
/// lines, when one applies before the no-line rule.
pub struct Inputs<'a> {
    /// Oldest first, parents before children; the in-scope rows keep
    /// this order.
    pub commits: &'a [Commit],
    pub lines_of: &'a dyn Fn(&Commit) -> Vec<String>,
    pub exempt: &'a dyn Fn(&Commit, &[String]) -> Option<String>,
}

/// The coverage report: everything a document or a gate needs.
#[derive(Clone, Debug)]
pub struct Report {
    pub head: String,
    pub boundaries: Boundaries,
    /// Whether the whole history is in scope: no sealed release exists.
    pub whole_history: bool,
    pub in_scope: Vec<InScope>,
    pub uncovered: Vec<UncoveredRow>,
    pub touches_warnings: Vec<String>,
    pub outcome: Outcome,
    pub policy: String,
}

/// Each declared line's boundary, from the release facts of one
/// newest-first scan and the resolution of their seals. A seal that
/// names a commit the repository holds still bounds its line when the
/// commit is no ancestor of HEAD; a seal that names nothing leaves the
/// line unbounded, so the line's whole reachable history is in scope.
pub fn boundaries(
    facts: &[Fact],
    resolution: &Resolution,
    config: &Settled,
    lines: &[String],
) -> Boundaries {
    let mut found: BTreeMap<&str, BoundaryRow> = BTreeMap::new();
    let mut newest: Option<BoundaryRow> = None;
    for fact in facts {
        if fact.sealed_at.is_none()
            || config.ephemeral(&fact.channel)
            || !lines.iter().any(|line| line == &fact.line)
            || found.contains_key(fact.line.as_str())
        {
            continue;
        }
        let Some(commit) = seal_of(resolution, &fact.path) else {
            continue;
        };
        let row = BoundaryRow {
            line: fact.line.clone(),
            release: fact.version.clone(),
            commit,
        };
        newest.get_or_insert(row.clone());
        found.insert(fact.line.as_str(), row);
    }
    Boundaries {
        per_line: lines
            .iter()
            .filter_map(|line| found.get(line.as_str()).cloned())
            .collect(),
        for_lineless: newest,
        since: config
            .coverage()
            .and_then(|coverage| coverage.since.as_ref())
            .map(|since| since.as_str().to_owned()),
    }
}

/// The commits of `graph` (each with its parents) that the scope may
/// hold, whatever they change: reachable from `head`, not behind the
/// `since` floor, and not behind every boundary. Once each line that
/// `lines` declares has a boundary, a commit behind all of them is out
/// of scope whichever lines it reaches, so its changes need not be read.
pub fn candidates(
    boundaries: &Boundaries,
    lines: &[String],
    graph: &[(String, Vec<String>)],
    head: &str,
) -> BTreeSet<String> {
    candidates_from(boundaries, lines, graph, head, &[])
}

/// [`candidates`] with every line's boundary floored at each of
/// `watermarks`: a commit a watermark reaches is out of the question
/// (already judged, or behind the base the question is bounded at), so
/// only the commits no watermark reaches are walked.
pub fn candidates_from(
    boundaries: &Boundaries,
    lines: &[String],
    graph: &[(String, Vec<String>)],
    head: &str,
    watermarks: &[String],
) -> BTreeSet<String> {
    let mut found = reachable_in(graph, head);
    for floor in boundaries
        .since()
        .into_iter()
        .chain(watermarks.iter().map(String::as_str))
    {
        if graph.iter().any(|(commit, _)| commit == floor) {
            for behind in reachable_in(graph, floor) {
                found.remove(&behind);
            }
        }
    }
    let bounded = lines.iter().all(|line| boundaries.of(line).is_some());
    if bounded && !boundaries.per_line.is_empty() {
        let mut behind_all: Option<BTreeSet<String>> = None;
        for row in &boundaries.per_line {
            let behind = reachable_in(graph, &row.commit);
            behind_all = Some(match behind_all {
                None => behind,
                Some(all) => all.intersection(&behind).cloned().collect(),
            });
        }
        for behind in behind_all.unwrap_or_default() {
            found.remove(&behind);
        }
    }
    found
}

fn reachable_in(graph: &[(String, Vec<String>)], from: &str) -> BTreeSet<String> {
    crate::resolve::reachable(graph, from)
}

/// The whole coverage verdict over one repository state.
pub fn report(
    facts: &[Fact],
    resolution: &Resolution,
    config: &Settled,
    lines: &[String],
    inputs: &Inputs<'_>,
) -> Report {
    report_from(facts, resolution, config, lines, inputs, &[])
}

/// [`report`] with every line's boundary floored at each of
/// `watermarks`: a watermark and its ancestors are out of scope, as an
/// earlier run at it already judged them or the question leaves them
/// out.
pub fn report_from(
    facts: &[Fact],
    resolution: &Resolution,
    config: &Settled,
    lines: &[String],
    inputs: &Inputs<'_>,
    watermarks: &[String],
) -> Report {
    let boundaries = boundaries(facts, resolution, config, lines);
    let whole_history = boundaries.per_line.is_empty();
    let commits: BTreeMap<&str, &Commit> = inputs
        .commits
        .iter()
        .map(|commit| (commit.hash.as_str(), commit))
        .collect();
    let from_head = reachable(&commits, resolution.head());
    // A floor the provided history does not contain excludes nothing.
    let floored: BTreeSet<String> = boundaries
        .since()
        .into_iter()
        .chain(watermarks.iter().map(String::as_str))
        .filter_map(|floor| commits.get(floor).copied())
        .flat_map(|floor| ancestors(&commits, floor.hash.as_str()))
        .collect();
    // Each boundary's ancestors, computed once per distinct commit.
    let mut behind: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in boundaries.per_line.iter().chain(&boundaries.for_lineless) {
        behind
            .entry(row.commit.clone())
            .or_insert_with(|| ancestors(&commits, row.commit.as_str()));
    }
    let outside = |commit: &Commit, row: Option<&BoundaryRow>| {
        row.is_none_or(|row| {
            !behind
                .get(&row.commit)
                .is_some_and(|set| set.contains(&commit.hash))
        })
    };
    let referenced = referenced_set(resolution);
    let mut in_scope: Vec<InScope> = Vec::new();
    for commit in inputs.commits {
        if !from_head.contains(&commit.hash) || floored.contains(&commit.hash) {
            continue;
        }
        let mut reached: Vec<String> = (inputs.lines_of)(commit);
        reached.sort();
        reached.dedup();
        let scoped = if reached.is_empty() {
            outside(commit, boundaries.for_lineless())
        } else {
            reached
                .iter()
                .any(|line| outside(commit, boundaries.of(line)))
        };
        if !scoped {
            continue;
        }
        let verdict = match referenced.get(commit.hash.as_str()) {
            Some((by, via)) => Verdict::Referenced {
                by: by.iter().cloned().collect(),
                via_rewrite: via.iter().cloned().collect(),
            },
            None => match (inputs.exempt)(commit, &reached) {
                Some(exemption) => Verdict::Exempt { exemption },
                None if reached.is_empty() => Verdict::Exempt {
                    exemption: NO_LINE.to_owned(),
                },
                None => Verdict::Uncovered,
            },
        };
        in_scope.push(InScope {
            commit: commit.hash.clone(),
            subject: commit.subject.clone(),
            lines: reached,
            verdict,
        });
    }
    let uncovered: Vec<UncoveredRow> = in_scope
        .iter()
        .filter(|row| row.verdict == Verdict::Uncovered)
        .filter_map(|row| {
            commits.get(row.commit.as_str()).map(|commit| UncoveredRow {
                commit: commit.hash.clone(),
                subject: commit.subject.clone(),
                date: commit.date.clone(),
                paths: commit.paths.clone(),
            })
        })
        .collect();
    let policy = config
        .coverage()
        .and_then(|coverage| coverage.policy.as_ref())
        .map_or_else(|| "error".to_owned(), |policy| policy.member().to_owned());
    let outcome = if policy == "error" && !uncovered.is_empty() {
        Outcome::Fail
    } else {
        Outcome::Pass
    };
    Report {
        head: resolution.head().to_owned(),
        boundaries,
        whole_history,
        in_scope,
        uncovered,
        touches_warnings: Vec::new(),
        outcome,
        policy,
    }
}

/// The commit a release document's seal names, as the resolution
/// followed it: the resolved commit, or the followed name when the
/// repository holds it as a commit that is no ancestor of HEAD.
fn seal_of(resolution: &Resolution, path: &Path) -> Option<String> {
    let seal = resolution
        .refs()
        .iter()
        .find(|r| r.owner() == &Owner::Seal && r.path() == path)?;
    match seal.outcome() {
        Ok((commit, _)) => Some(commit.to_owned()),
        Err(_) => seal.followed().map(str::to_owned),
    }
}

/// Each commit the declared changes name, with the changes and the
/// rewrite records their refs resolved through.
fn referenced_set(
    resolution: &Resolution,
) -> BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> {
    let mut found: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    for r in resolution.refs() {
        let Owner::Change(slug) = r.owner() else {
            continue;
        };
        let Ok((commit, via)) = r.outcome() else {
            continue;
        };
        let entry = found.entry(commit.to_owned()).or_default();
        entry.0.insert(slug.to_owned());
        match via {
            Via::Replace(records) => entry
                .1
                .extend(records.iter().map(|record| record.to_owned())),
            Via::Fallback { replaced, record } => {
                entry
                    .1
                    .extend(replaced.iter().map(|record| record.to_owned()));
                entry.1.insert(record.to_owned());
            }
            Via::Direct => {}
        }
    }
    found
}

/// The commits reachable from `head` over the provided parents,
/// `head` included.
fn reachable(commits: &BTreeMap<&str, &Commit>, head: &str) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<&str> = vec![head];
    while let Some(hash) = queue.pop() {
        if !found.insert(hash.to_owned()) {
            continue;
        }
        if let Some(commit) = commits.get(hash) {
            for parent in &commit.parents {
                if commits.contains_key(parent.as_str()) {
                    queue.push(parent);
                }
            }
        }
    }
    found
}

/// `of` and every ancestor of it over the provided parents.
fn ancestors(commits: &BTreeMap<&str, &Commit>, of: &str) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<&str> = vec![of];
    while let Some(hash) = queue.pop() {
        if !found.insert(hash.to_owned()) {
            continue;
        }
        if let Some(commit) = commits.get(hash) {
            for parent in &commit.parents {
                if commits.contains_key(parent.as_str()) {
                    queue.push(parent);
                }
            }
        }
    }
    found
}
