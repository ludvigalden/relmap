//! Selection: from a request or a change to the cases that must run, each
//! with its reason. Sources union; filters and exclusions remove, on
//! record; the undecidable is said, never guessed. It is reach, not proof.

use std::collections::{BTreeMap, BTreeSet};

use run_model::glob::{Glob, GlobSet, under};
use run_model::index::{self, Index};

use crate::cases::{Case, Knowledge, Rel, Source, SuiteIndex};
use crate::enumerate::case_matches;
use crate::model::{Label, Suite, Tests, Whole};
use crate::scope::Scope;
use crate::vet::is_glob;

/// How a changed path changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

impl Change {
    pub fn letter(self) -> &'static str {
        match self {
            Change::Added => "A",
            Change::Modified => "M",
            Change::Deleted => "D",
        }
    }
}

/// One changed path of the request.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seed {
    pub path: String,
    pub change: Change,
    /// The path is a directory: everything below it counts as changed.
    pub dir: bool,
}

/// What a request asks of the suites.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// The changed and the named paths.
    pub seeds: Vec<Seed>,
    /// No source at all: everything under the request's directory.
    pub everything: bool,
    /// `--case NS.SUITE::ID`, as suite and id.
    pub cases: Vec<(String, String)>,
    /// `--suite NS.SUITE`.
    pub suites: Vec<String>,
    /// `--whole "REASON"`.
    pub whole: Option<String>,
    /// `--tag TAG`.
    pub tags: Vec<String>,
    /// `--covers ID`.
    pub covers: Vec<String>,
    /// `--with NAME`: the labels asked for.
    pub with: Vec<String>,
    /// `--exclude NS.SUITE::ID=REASON`, as suite, id and reason.
    pub excludes: Vec<(String, String, String)>,
    /// A path under `map/` changed: the declarations themselves moved.
    pub map_changed: bool,
}

/// Why a case is selected: one reason, with what witnessed it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reason {
    /// `uses`, `exercises`, `defined-at`, `requires`, `engine`,
    /// `base-dependency`, `relation-changed`, `named`, `scope`,
    /// `unscoped` or `work`.
    pub kind: &'static str,
    /// The changed path, or the relation's own path.
    pub path: Option<String>,
    pub change: Option<Change>,
    /// The chain from the changed unit to the exercised one, or the
    /// provider and role that tie the path to the case.
    pub via: Vec<String>,
    /// For a `uses` dependency that carries a digest on either side:
    /// what the base and the head said of it, and why the two did not
    /// hold the case back.
    pub digest: Option<Digests>,
}

/// The digests of one `uses` dependency at the base of the change and
/// at its head, and what their comparison came to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Digests {
    /// As the cases filed under the base give it; `None` where they
    /// give none, or hold no such case.
    pub base: Option<String>,
    /// As the listing of the head gives it.
    pub head: Option<String>,
    /// `changed` (both read, and they differ), `one-sided` (one side
    /// gives none), `unreadable` (one side is no digest), `unfiled`
    /// (no cases are filed under the base, or the case is not among
    /// them), `not-a-file` (the path is a directory), or `added` or
    /// `deleted` (the path is not there on both sides).
    pub verdict: &'static str,
}

/// Whether a digest reads as one: `ALGORITHM:HEX`, the algorithm in
/// lowercase letters and digits with inner `-`, the hex lowercase and at
/// least 32 digits (128 bits), in whole bytes.
pub fn digest_reads(digest: &str) -> bool {
    let Some((algorithm, hex)) = digest.split_once(':') else {
        return false;
    };
    let word = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
    };
    algorithm.split('-').all(word)
        && hex.len() >= 32
        && hex.len() % 2 == 0
        && hex
            .chars()
            .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch))
}

/// What comparing a dependency's digests came to.
enum Compared {
    /// Neither side gives one: the path reaches the case as it always
    /// has.
    Plain,
    /// Both read and are equal: the part of the file the case depends
    /// on did not change, so the path does not reach it.
    Held,
    /// The path reaches the case, and this is why the digests did not
    /// hold it back.
    Reached(Digests),
}

/// Compares the base's and the head's digest of one `uses` of a case,
/// for the seeds that change its path. Only two equal digests that
/// read, of a file every seed modified, hold the case back.
fn compare(
    index: &dyn Index,
    base: Option<&BTreeMap<String, Case>>,
    case: &Case,
    dep: &crate::cases::Dep,
    seeds: &[&Seed],
) -> Compared {
    let filed = base.and_then(|base| base.get(&case.id));
    let then = filed.and_then(|then| {
        then.deps
            .iter()
            .find(|held| held.rel == Rel::Uses && held.path == dep.path)
            .and_then(|held| held.digest.clone())
    });
    let now = dep.digest.clone();
    if then.is_none() && now.is_none() {
        return Compared::Plain;
    }
    let verdict = if filed.is_none() {
        "unfiled"
    } else if index.is_dir(&dep.path) {
        "not-a-file"
    } else if seeds.iter().any(|seed| seed.change == Change::Added) {
        "added"
    } else if seeds.iter().any(|seed| seed.change == Change::Deleted) {
        "deleted"
    } else {
        match (&then, &now) {
            (Some(then), Some(now)) => {
                if !digest_reads(then) || !digest_reads(now) {
                    "unreadable"
                } else if then == now {
                    return Compared::Held;
                } else {
                    "changed"
                }
            }
            _ => "one-sided",
        }
    };
    Compared::Reached(Digests {
        base: then,
        head: now,
        verdict,
    })
}

/// Where a case stands for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Selected(Vec<Reason>),
    Unaffected,
    /// Would be selected, and removed: by `filter`, `label`,
    /// `declaration` or `request`, with the reason said.
    Excluded {
        by: &'static str,
        reason: String,
    },
    /// Cannot be decided.
    Unresolved(&'static str),
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Selected(_) => "selected",
            State::Unaffected => "unaffected",
            State::Excluded { .. } => "excluded",
            State::Unresolved(_) => "unresolved",
        }
    }
}

/// Something of a suite the selection could not decide.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Undecided {
    /// The case, the changed path, or the suite itself.
    pub subject: String,
    /// `scope-only`, `base-unknown`, `topology-changed`,
    /// `dangling-dependency`, `load-problem`, or a per-case fault.
    pub why: &'static str,
    /// The subject is a case of the suite.
    pub case: bool,
    /// What made it moot: `resolved-by-whole-run` where every case
    /// runs, `resolved-by-exclusions` where the suite's own labels and
    /// exclusions leave none to run.
    pub resolved: Option<&'static str>,
}

/// How much of a suite the request runs, and by what right.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WholeRun {
    /// Not every case.
    #[default]
    No,
    /// Every case, each for a reason of its own.
    Reasoned,
    /// Every case, by `--suite`, with the reason given where the suite
    /// asks for one.
    Named(Option<String>),
    /// Every case, because the change hits the suite's scope and no
    /// finer knowledge exists.
    Scope,
    /// Every case, because the request names nothing.
    Unscoped,
}

impl WholeRun {
    pub fn as_str(&self) -> &'static str {
        match self {
            WholeRun::No => "no",
            WholeRun::Reasoned => "reasoned",
            WholeRun::Named(_) => "named",
            WholeRun::Scope => "scope",
            WholeRun::Unscoped => "unscoped",
        }
    }
}

/// The selection of one suite's cases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SuiteSelection {
    pub suite: String,
    pub states: BTreeMap<String, State>,
    pub undecided: Vec<Undecided>,
    pub whole: WholeRun,
    /// An opaque or undiscovered suite the request runs as one batch.
    pub opaque_run: bool,
    /// Remarks: a changed in-scope path no case claims.
    pub notes: Vec<String>,
    /// The cases the base knew and discovery no longer finds.
    pub removed: Vec<String>,
}

impl SuiteSelection {
    pub fn selected(&self) -> BTreeSet<String> {
        self.states
            .iter()
            .filter(|(_, state)| matches!(state, State::Selected(_)))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn count(&self, state: &str) -> usize {
        self.states
            .values()
            .filter(|held| held.as_str() == state)
            .count()
    }

    /// The entries that leave the selection incomplete.
    pub fn open(&self) -> impl Iterator<Item = &Undecided> {
        self.undecided
            .iter()
            .filter(|entry| entry.resolved.is_none())
    }
}

/// How a changed path of the request was accounted for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedClass {
    pub seed: Seed,
    /// `attributed`, `untested` or `unattributed`.
    pub class: &'static str,
    /// The `untested` reason.
    pub reason: Option<String>,
}

/// A request the selection refuses: a usage error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static diagnostics::Code,
    pub message: String,
}

/// What a selection came to.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub suites: Vec<SuiteSelection>,
    pub seeds: Vec<SeedClass>,
    pub refusals: Vec<Refusal>,
}

/// One candidate suite with what is known of it.
pub struct Candidate<'a> {
    pub suite: &'a Suite,
    pub index: &'a SuiteIndex,
    pub scope: &'a Scope,
    /// The suite lies under the directory the request was typed in:
    /// a request that names nothing means it too.
    pub under_request: bool,
    /// The suite's cases as they stood at the base of the change, where
    /// that was recorded.
    pub base: Option<&'a BTreeMap<String, Case>>,
}

/// Whether a case is at the base what it is now: defined at the same
/// place, with the same relations, tags, providers and tokens.
fn unchanged(now: &Case, then: &Case) -> bool {
    let deps = |case: &Case| -> BTreeSet<(Rel, String)> {
        case.deps
            .iter()
            .map(|dep| (dep.rel, dep.path.clone()))
            .collect()
    };
    now.at == then.at
        && now.group == then.group
        && now.tags == then.tags
        && now.covers == then.covers
        && now.requires == then.requires
        && now.state == then.state
        && deps(now) == deps(then)
}

/// From a set of units and inputs to everything that depends on them,
/// each with the chain that reaches it.
pub type Dependents<'a> = dyn Fn(&BTreeSet<String>) -> BTreeMap<String, Vec<String>> + 'a;

/// What the selection reads of the repository.
pub struct Reading<'a> {
    pub tests: &'a Tests,
    pub index: &'a dyn Index,
    /// The units and inputs that depend on the given ones, themselves
    /// included, each with the chain that reaches it: the walk over the
    /// kinds a test follows.
    pub dependents: &'a Dependents<'a>,
    /// Whether a path exists at head.
    pub exists: &'a dyn Fn(&str) -> bool,
    /// A tag with every tag it descends from.
    pub ancestors: &'a dyn Fn(&str) -> BTreeSet<String>,
    /// Whether a facet declares the tag.
    pub tag: &'a dyn Fn(&str) -> bool,
}

/// Whether a relation's path, as written, covers a changed path: the
/// same file, something below a directory, or a match of a pattern. A
/// changed directory stands for everything below it.
fn covers(index: &dyn Index, written: &str, seed: &Seed) -> bool {
    let changed = seed.path.as_str();
    if !is_glob(written) {
        return under(changed, written) || (seed.dir && under(written, changed));
    }
    let glob = Glob::new(written);
    glob.matches(changed)
        || (seed.dir
            && index
                .files()
                .iter()
                .any(|file| under(&file.path, changed) && glob.matches(&file.path)))
}

/// Whether a case is defined at a changed path: the path is its
/// definition file, lies in its definition directory, or is a directory
/// that holds either.
fn defined_at(index: &dyn Index, case: &Case, seed: &Seed) -> bool {
    seed.path == case.at
        || (index.is_dir(&case.at) && under(&seed.path, &case.at))
        || (seed.dir && under(&case.at, &seed.path))
}

/// The units and inputs a path stands for: itself where it is an input
/// or a unit's root, the nearest units of a file, else the nearest unit
/// at or above it.
fn lifted(index: &dyn Index, path: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if index.is_dir(path) {
        out.extend(
            index
                .units()
                .iter()
                .filter(|unit| unit.root != "." && under(&unit.root, path))
                .map(|unit| unit.root.clone()),
        );
    }
    if path.starts_with("input:") {
        out.insert(path.to_owned());
        return out;
    }
    if index::unit_at(index, path).is_some() {
        out.insert(path.to_owned());
        return out;
    }
    if let Some(file) = index.file(path) {
        out.extend(file.units.iter().cloned());
    }
    out.extend(index.inputs_at(path));
    if out.is_empty()
        && let Some(unit) = index
            .units()
            .iter()
            .filter(|unit| unit.root != "." && under(path, &unit.root))
            .max_by_key(|unit| unit.root.len())
    {
        out.insert(unit.root.clone());
    }
    out
}

/// The providers a case requires with every provider those need, each
/// with the `inputs` patterns that make it up.
fn provider_inputs<'a>(tests: &'a Tests, case: &Case) -> Vec<(&'a str, &'a [String])> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for required in &case.requires {
        for provider in tests.provider_chain(required) {
            if seen.insert(provider.name.as_str()) && !provider.inputs.is_empty() {
                out.push((provider.name.as_str(), provider.inputs.as_slice()));
            }
        }
    }
    out
}

struct Work<'a> {
    request: &'a Request,
    reading: &'a Reading<'a>,
    /// Every unit and input the changed paths reach, with its chain.
    reached: BTreeMap<String, Vec<String>>,
    /// The seeds some case or engine reason, or a suite's own handling,
    /// accounted for.
    attributed: BTreeSet<String>,
    /// For a path or pattern as a relation writes it, the seeds it
    /// covers: asked of every case, answered once.
    covered: BTreeMap<String, Vec<usize>>,
    /// For a definition site, the seeds that change it.
    defining: BTreeMap<String, Vec<usize>>,
    /// For a suite, the seeds that change its engine.
    engines: BTreeMap<String, Vec<usize>>,
    /// For a unit or an input, the seeds that change it.
    changing: BTreeMap<String, Vec<usize>>,
    /// For the suite at hand, the seeds a digest held back from a case,
    /// each with how many cases it held back.
    held: BTreeMap<usize, usize>,
}

impl Work<'_> {
    /// The seeds a relation's path, as written, covers.
    fn covered(&mut self, written: &str) -> Vec<usize> {
        if let Some(known) = self.covered.get(written) {
            return known.clone();
        }
        let index = self.reading.index;
        let found: Vec<usize> = self
            .request
            .seeds
            .iter()
            .enumerate()
            .filter(|(_, seed)| covers(index, written, seed))
            .map(|(at, _)| at)
            .collect();
        self.covered.insert(written.to_owned(), found.clone());
        found
    }

    /// The seeds that change the place a case is defined at.
    fn defining(&mut self, case: &Case) -> Vec<usize> {
        if let Some(known) = self.defining.get(&case.at) {
            return known.clone();
        }
        let index = self.reading.index;
        let found: Vec<usize> = self
            .request
            .seeds
            .iter()
            .enumerate()
            .filter(|(_, seed)| defined_at(index, case, seed))
            .map(|(at, _)| at)
            .collect();
        self.defining.insert(case.at.clone(), found.clone());
        found
    }

    /// The seeds that change the engine of a suite.
    fn engine(&mut self, candidate: &Candidate<'_>) -> Vec<usize> {
        if let Some(known) = self.engines.get(&candidate.suite.name) {
            return known.clone();
        }
        let index = self.reading.index;
        let found: Vec<usize> = self
            .request
            .seeds
            .iter()
            .enumerate()
            .filter(|(_, seed)| candidate.scope.engine_touched(index, &seed.path))
            .map(|(at, _)| at)
            .collect();
        self.engines
            .insert(candidate.suite.name.clone(), found.clone());
        found
    }

    /// The reasons the request's seeds give one case.
    fn reasons(&mut self, candidate: &Candidate<'_>, case: &Case) -> Vec<Reason> {
        let request = self.request;
        let reading = self.reading;
        let mut out: Vec<Reason> = Vec::new();
        let hit = |out: &mut Vec<Reason>, at: usize, kind: &'static str, via: Vec<String>| {
            let seed = &request.seeds[at];
            out.push(Reason {
                kind,
                path: Some(seed.path.clone()),
                change: Some(seed.change),
                via,
                digest: None,
            });
        };
        for dep in &case.deps {
            let found = self.covered(&dep.path);
            if found.is_empty() {
                continue;
            }
            let compared = if dep.rel == Rel::Uses {
                let seeds: Vec<&Seed> = found.iter().map(|at| &request.seeds[*at]).collect();
                compare(reading.index, candidate.base, case, dep, &seeds)
            } else {
                Compared::Plain
            };
            let digests = match compared {
                Compared::Held => {
                    // The seed is answered for: the case that uses it
                    // depends on none of what changed.
                    for at in found {
                        self.attributed.insert(request.seeds[at].path.clone());
                        *self.held.entry(at).or_default() += 1;
                    }
                    continue;
                }
                Compared::Plain => None,
                Compared::Reached(digests) => Some(digests),
            };
            for at in found {
                let seed = &request.seeds[at];
                out.push(Reason {
                    kind: dep.rel.as_str(),
                    path: Some(seed.path.clone()),
                    change: Some(seed.change),
                    via: dep.role.iter().cloned().collect(),
                    digest: digests.clone(),
                });
            }
        }
        for at in self.defining(case) {
            hit(&mut out, at, "defined-at", Vec::new());
        }
        for (provider, inputs) in provider_inputs(reading.tests, case) {
            for written in inputs {
                for at in self.covered(written) {
                    hit(&mut out, at, "requires", vec![provider.to_owned()]);
                }
            }
        }
        for at in self.engine(candidate) {
            hit(&mut out, at, "engine", Vec::new());
        }
        // What the changed units reach, through the graph, of what the
        // case exercises or is bound to.
        for rel in [Rel::Exercises, Rel::Binds] {
            let kind = rel.as_str();
            for subject in case.paths(rel) {
                if is_glob(subject) {
                    continue;
                }
                for unit in lifted(reading.index, subject) {
                    if let Some(chain) = self.reached.get(&unit) {
                        // A chain of one is the changed unit itself,
                        // which the path match above has said already;
                        // its `via` is the role the engine gave.
                        let said = out
                            .iter()
                            .any(|reason| reason.kind == kind && reason.change.is_some());
                        if chain.len() > 1 || !said {
                            out.push(Reason {
                                kind,
                                path: Some(subject.to_owned()),
                                change: None,
                                via: chain.clone(),
                                digest: None,
                            });
                        }
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        for reason in &out {
            if let (Some(path), Some(_)) = (&reason.path, reason.change) {
                self.attributed.insert(path.clone());
            }
        }
        // A unit reason attributes every seed that changed that unit.
        for reason in out.iter().filter(|reason| reason.change.is_none()) {
            if let Some(start) = reason.via.first() {
                for at in self.changing.get(start).into_iter().flatten() {
                    self.attributed.insert(request.seeds[*at].path.clone());
                }
            }
        }
        out
    }
}

/// A reason that names no path: the request asked for the case itself,
/// or for everything.
fn bare(kind: &'static str) -> Reason {
    Reason {
        kind,
        path: None,
        change: None,
        via: Vec::new(),
        digest: None,
    }
}

/// Gives every case of the suite the reason, once.
fn all<'a>(
    index: &'a SuiteIndex,
    kind: &'static str,
    reasons: &mut BTreeMap<&'a str, Vec<Reason>>,
) {
    for id in index.cases.keys() {
        let held = reasons.entry(id.as_str()).or_default();
        if !held.iter().any(|reason| reason.kind == kind) {
            held.push(bare(kind));
        }
    }
}

/// The indexed files a changed path stands for inside a suite's
/// material: itself, or what lies below a changed directory.
fn material_files<'a>(index: &'a dyn Index, scope: &Scope, seed: &'a Seed) -> Vec<&'a str> {
    if !seed.dir {
        return vec![seed.path.as_str()];
    }
    let below: Vec<&str> = index
        .files()
        .iter()
        .filter(|file| under(&file.path, &seed.path) && scope.in_material(&file.path))
        .map(|file| file.path.as_str())
        .collect();
    if below.is_empty() {
        vec![seed.path.as_str()]
    } else {
        below
    }
}

/// The labels a request for all of `suite` names: those `with` asks for
/// already and, where the others leave no case to run, those too.
pub fn labels_to_ask<'s>(suite: &'s Suite, index: &SuiteIndex, with: &[String]) -> Vec<&'s str> {
    let holds =
        |patterns: &[String], id: &str| patterns.iter().any(|pattern| case_matches(pattern, id));
    let asked = |label: &Label| with.contains(&label.name);
    // The unasked labels of each case no declaration excludes.
    let unasked: Vec<Vec<&Label>> = index
        .cases
        .keys()
        .filter(|id| {
            !suite
                .excludes
                .iter()
                .any(|exclude| holds(&exclude.cases, id))
        })
        .map(|id| {
            let labels = suite.labels.iter();
            labels
                .filter(|label| !asked(label) && holds(&label.cases, id))
                .collect()
        })
        .collect();
    let needed = unasked.iter().all(|labels| !labels.is_empty());
    suite
        .labels
        .iter()
        .filter(|label| {
            let held = |labels: &Vec<&Label>| labels.iter().any(|held| held.name == label.name);
            asked(label) || (needed && unasked.iter().any(held))
        })
        .map(|label| label.name.as_str())
        .collect()
}

/// The refusal of a suite that does not run whole unasked, of a request
/// with no source whose filters leave it `kept` cases (unknown where
/// its cases are): a filter narrows a source and is none itself.
fn filtered_refusal(request: &Request, name: &str, kept: Option<usize>) -> String {
    let filters: Vec<String> = request
        .tags
        .iter()
        .map(|tag| format!("--tag {tag}"))
        .chain(request.covers.iter().map(|id| format!("--covers {id}")))
        .collect();
    let keeps = match kept {
        Some(1) => "keeps 1 case of it".to_owned(),
        Some(kept) => format!("keeps {kept} cases of it"),
        None => "may keep cases of it, which are not known".to_owned(),
    };
    format!(
        "{name} does not run whole unasked, and {filters} {keeps}: a filter narrows a source and is none itself; name paths, --changed or --case, or ask for the suite with --suite {name} --whole \"REASON\" {filters}",
        filters = filters.join(" "),
    )
}

/// Selects the cases of the candidate suites for a request.
pub fn select<'a>(
    request: &Request,
    candidates: &'a [Candidate<'a>],
    reading: &Reading<'_>,
) -> Selection {
    let mut selection = Selection::default();
    let mut refusals: Vec<Refusal> = Vec::new();
    let mut refuse = |code: &'static diagnostics::Code, message: String| {
        refusals.push(Refusal { code, message });
    };

    // ---- what the request names must exist --------------------------------
    for name in &request.suites {
        if !candidates
            .iter()
            .any(|candidate| &candidate.suite.name == name)
        {
            refuse(
                &diagnostics::SUITE_UNKNOWN,
                format!("no suite is named {name}"),
            );
        }
    }
    for tag in &request.tags {
        if !(reading.tag)(tag) {
            refuse(&diagnostics::TAG_UNKNOWN, format!("no tag is named {tag}"));
        }
    }
    for (suite, id) in request
        .cases
        .iter()
        .map(|(suite, id)| (suite, id))
        .chain(request.excludes.iter().map(|(suite, id, _)| (suite, id)))
    {
        let reference = format!("{suite}::{id}");
        match candidates
            .iter()
            .find(|candidate| &candidate.suite.name == suite)
        {
            None => refuse(
                &diagnostics::CASE_UNKNOWN,
                format!("{reference} names no case: no suite is named {suite}"),
            ),
            Some(candidate) if !candidate.index.discovered() => refuse(
                &diagnostics::CASE_UNKNOWN,
                format!("{reference} names no case: the cases of {suite} are not discovered"),
            ),
            Some(candidate) if !candidate.index.cases.contains_key(id) => refuse(
                &diagnostics::CASE_UNKNOWN,
                format!("{reference} names no case: {suite} holds no case {id}"),
            ),
            Some(_) => {}
        }
    }

    // ---- what the changed paths reach --------------------------------------
    let mut changed_units: BTreeSet<String> = BTreeSet::new();
    let mut changing: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, seed) in request.seeds.iter().enumerate() {
        for unit in lifted(reading.index, &seed.path) {
            changing.entry(unit.clone()).or_default().push(at);
            changed_units.insert(unit);
        }
    }
    let mut work = Work {
        request,
        reading,
        reached: (reading.dependents)(&changed_units),
        attributed: BTreeSet::new(),
        covered: BTreeMap::new(),
        defining: BTreeMap::new(),
        engines: BTreeMap::new(),
        changing,
        held: BTreeMap::new(),
    };
    let filtered = !request.tags.is_empty() || !request.covers.is_empty();

    for candidate in candidates {
        let Candidate {
            suite,
            index,
            scope,
            base,
            ..
        } = candidate;
        let mut out = SuiteSelection {
            suite: suite.name.clone(),
            ..SuiteSelection::default()
        };
        let named_suite = request.suites.contains(&suite.name);
        if named_suite && suite.whole == Whole::Deny && request.whole.is_none() {
            refuse(
                &diagnostics::SUITE_NEEDS_WHOLE_REASON,
                format!(
                    "--suite {name} runs every case of {name}, which the suite allows only with a reason: --suite {name} --whole \"REASON\"",
                    name = suite.name
                ),
            );
        }
        // No source: everything. A filter is no source: a suite that
        // does not run whole unasked is refused where the filters leave
        // it a case to run (judged below), and needs no reason where
        // they leave none.
        let everything = request.everything && candidate.under_request;
        let unasked = everything && suite.whole == Whole::Deny;
        if unasked && !filtered {
            refuse(
                &diagnostics::SUITE_NEEDS_SOURCE,
                format!(
                    "{name} does not run whole unasked: name paths, --changed or --case, or ask for all of it with --suite {name} --whole \"REASON\"",
                    name = suite.name
                ),
            );
        }
        // The seeds that hit what the suite is made of or may read.
        let material: Vec<&Seed> = request
            .seeds
            .iter()
            .filter(|seed| scope.material_touched(reading.index, &seed.path))
            .collect();
        let engine: Vec<&Seed> = request
            .seeds
            .iter()
            .filter(|seed| scope.engine_touched(reading.index, &seed.path))
            .collect();
        for seed in material.iter().chain(&engine) {
            work.attributed.insert(seed.path.clone());
        }

        // ---- a suite whose cases are unknown ---------------------------
        if !index.discovered() {
            // Nobody knows what the filters keep of a suite whose
            // discovery came to nothing, so it is refused as if they
            // kept something; an opaque suite holds no case to keep.
            if unasked && filtered && !suite.is_opaque() {
                refuse(
                    &diagnostics::SUITE_NEEDS_SOURCE,
                    filtered_refusal(request, &suite.name, None),
                );
            }
            let reached = everything || named_suite || !engine.is_empty() || !material.is_empty();
            let unknown = Undecided {
                subject: suite.name.clone(),
                why: if suite.is_opaque() {
                    "opaque"
                } else {
                    "not-discovered"
                },
                case: false,
                resolved: None,
            };
            if !reached {
            } else if filtered && !named_suite {
                // A filter keeps cases by what they carry, and nobody
                // knows these: an opaque suite holds none to keep.
                if !suite.is_opaque() {
                    out.undecided.push(unknown);
                }
            } else if suite.whole == Whole::Allow || named_suite {
                // Selectable only as a whole: one batch of whatever it
                // holds.
                out.opaque_run = true;
                out.whole = if named_suite {
                    WholeRun::Named(request.whole.clone())
                } else if everything {
                    WholeRun::Unscoped
                } else {
                    WholeRun::Scope
                };
            } else if !everything {
                out.undecided.push(unknown);
            }
            selection.suites.push(out);
            continue;
        }

        // ---- sources ----------------------------------------------------
        let undecided_cases = index.unresolved();
        let mut reasons: BTreeMap<&str, Vec<Reason>> = BTreeMap::new();
        work.held.clear();
        for case in index.cases.values() {
            let found = work.reasons(candidate, case);
            if !found.is_empty() {
                reasons.insert(case.id.as_str(), found);
            }
        }
        // A seed a digest held back is claimed by the cases it was held
        // back from: what they depend on of it is known, and unchanged.
        let held: BTreeMap<usize, usize> = std::mem::take(&mut work.held);
        for (at, cases) in &held {
            out.notes.push(format!(
                "digest-held: {} changed, and its digest is unchanged for the {cases} case(s) of {} that use it",
                request.seeds[*at].path, suite.name
            ));
        }
        if named_suite {
            all(index, "named", &mut reasons);
        }
        if everything {
            all(index, "unscoped", &mut reasons);
        }
        for (name, id) in &request.cases {
            if name == &suite.name
                && let Some((id, _)) = index.cases.get_key_value(id)
            {
                let held = reasons.entry(id.as_str()).or_default();
                if !held.iter().any(|reason| reason.kind == "named") {
                    held.push(bare("named"));
                }
            }
        }

        // ---- what the base knew ------------------------------------------
        // A path that is gone is in no relation of the head: the cases
        // that depended on it are known only from the base.
        let gone = |seed: &Seed| seed.change == Change::Deleted && !(reading.exists)(&seed.path);
        if let Some(base) = base {
            for seed in request.seeds.iter().filter(|seed| gone(seed)) {
                for (id, then) in base.iter() {
                    let Some((id, _)) = index.cases.get_key_value(id) else {
                        continue;
                    };
                    if then
                        .deps
                        .iter()
                        .any(|dep| covers(reading.index, &dep.path, seed))
                    {
                        let reason = Reason {
                            kind: "base-dependency",
                            path: Some(seed.path.clone()),
                            change: Some(seed.change),
                            via: Vec::new(),
                            digest: None,
                        };
                        let held = reasons.entry(id.as_str()).or_default();
                        if !held.contains(&reason) {
                            held.push(reason);
                        }
                        work.attributed.insert(seed.path.clone());
                    }
                }
            }
            out.removed = base
                .keys()
                .filter(|id| !index.cases.contains_key(*id))
                .cloned()
                .collect();
        }

        // ---- what the suite alone can say about a changed path ----------
        let coarse = index.source == Some(Source::Coarse);
        let complete = GlobSet::new(&suite.complete);
        let mut scope_only: Vec<&str> = Vec::new();
        // A path that is gone or a changed map, which only a whole-suite
        // run settles: a suite declared `whole allow` runs every case for
        // it, as for a scope-only path, and keeps the entry.
        let mut needs_whole = false;
        // The changed paths some case's own relation names, and where
        // the cases are defined: asked of every seed, gathered once.
        let claims: BTreeSet<&str> = reasons
            .values()
            .flatten()
            .filter(|reason| reason.change.is_some() && reason.kind != "engine")
            .filter_map(|reason| reason.path.as_deref())
            .chain(held.keys().map(|at| request.seeds[*at].path.as_str()))
            .collect();
        let sites: BTreeSet<&str> = index.cases.values().map(|case| case.at.as_str()).collect();
        let site_dirs: Vec<&str> = sites
            .iter()
            .copied()
            .filter(|site| reading.index.is_dir(site))
            .collect();
        for seed in &material {
            let claimed = claims.contains(seed.path.as_str());
            let mut unclaimed = false;
            let mut loose = coarse;
            for path in material_files(reading.index, scope, seed) {
                let defines =
                    sites.contains(path) || site_dirs.iter().any(|site| under(path, site));
                if index.knowledge != Knowledge::Complete && !defines && !complete.matches(path) {
                    loose = true;
                }
                if (index.knowledge == Knowledge::Complete || complete.matches(path))
                    && !defines
                    && !claimed
                {
                    unclaimed = true;
                }
            }
            if loose {
                scope_only.push(seed.path.as_str());
            } else if unclaimed {
                out.notes.push(format!(
                    "unclaimed-in-scope: {} changed and no case of {} names it",
                    seed.path, suite.name
                ));
            }
            // A path that is gone cannot be matched against what
            // depended on it: only knowledge of the base could say.
            if base.is_none() && gone(seed) {
                out.undecided.push(Undecided {
                    subject: seed.path.clone(),
                    why: "base-unknown",
                    case: false,
                    resolved: None,
                });
                needs_whole = true;
            }
        }
        if !scope_only.is_empty() {
            if suite.whole == Whole::Allow {
                all(index, "scope", &mut reasons);
            } else {
                for path in scope_only {
                    out.undecided.push(Undecided {
                        subject: path.to_owned(),
                        why: "scope-only",
                        case: false,
                        resolved: None,
                    });
                }
            }
        }
        if request.map_changed {
            // The suite answers for the map's own change.
            for seed in &request.seeds {
                if under(&seed.path, "map") {
                    work.attributed.insert(seed.path.clone());
                }
            }
            match base {
                // The declarations moved: the cases they describe
                // differently now are the ones the change reaches.
                Some(base) => {
                    for (id, now) in &index.cases {
                        if base.get(id).is_none_or(|then| !unchanged(now, then)) {
                            let held = reasons.entry(id.as_str()).or_default();
                            if !held.iter().any(|reason| reason.kind == "relation-changed") {
                                held.push(bare("relation-changed"));
                            }
                        }
                    }
                }
                None => {
                    out.undecided.push(Undecided {
                        subject: suite.name.clone(),
                        why: "topology-changed",
                        case: false,
                        resolved: None,
                    });
                    needs_whole = true;
                }
            }
        }
        // The whole run below marks the entries settled.
        if needs_whole && suite.whole == Whole::Allow {
            all(index, "scope", &mut reasons);
        }
        // A file the engine could not load may hold cases nobody
        // knows: neither a request that reaches the suite nor a changed
        // map can be decided past it.
        let reached = everything
            || named_suite
            || request.map_changed
            || !material.is_empty()
            || !engine.is_empty()
            || request.cases.iter().any(|(name, _)| name == &suite.name);
        if reached {
            for problem in &index.problems {
                if problem.fault == crate::cases::Fault::Load {
                    out.undecided.push(Undecided {
                        subject: problem.subject.clone().unwrap_or_default(),
                        why: "load-problem",
                        case: false,
                        resolved: None,
                    });
                }
            }
        }

        // ---- filters, labels, exclusions ---------------------------------
        let named_case = |id: &str| {
            request
                .cases
                .iter()
                .any(|(name, case)| name == &suite.name && case == id)
        };
        for case in index.cases.values() {
            let id = case.id.as_str();
            let Some(found) = reasons.remove(id) else {
                out.states.insert(case.id.clone(), State::Unaffected);
                continue;
            };
            let tags: BTreeSet<String> = case
                .tags
                .iter()
                .flat_map(|tag| (reading.ancestors)(tag))
                .collect();
            let state =
                if !request.tags.is_empty() && !request.tags.iter().any(|tag| tags.contains(tag)) {
                    State::Excluded {
                        by: "filter",
                        reason: format!("carries no tag of {}", request.tags.join(", ")),
                    }
                } else if !request.covers.is_empty()
                    && !request.covers.iter().any(|id| case.covers.contains(id))
                {
                    State::Excluded {
                        by: "filter",
                        reason: format!("covers none of {}", request.covers.join(", ")),
                    }
                } else if let Some(label) = suite.labels.iter().find(|label| {
                    !request.with.contains(&label.name)
                        && !named_case(id)
                        && label.cases.iter().any(|pattern| case_matches(pattern, id))
                }) {
                    State::Excluded {
                        by: "label",
                        reason: format!("label {}: {}", label.name, label.reason),
                    }
                } else if let Some(exclude) = suite.excludes.iter().find(|exclude| {
                    exclude
                        .cases
                        .iter()
                        .any(|pattern| case_matches(pattern, id))
                }) {
                    State::Excluded {
                        by: "declaration",
                        reason: exclude.reason.clone(),
                    }
                } else if let Some((_, _, reason)) = request
                    .excludes
                    .iter()
                    .find(|(name, case, _)| name == &suite.name && case == id)
                {
                    State::Excluded {
                        by: "request",
                        reason: reason.clone(),
                    }
                } else if let Some(why) = undecided_cases.get(id) {
                    out.undecided.push(Undecided {
                        subject: case.id.clone(),
                        why,
                        case: true,
                        resolved: None,
                    });
                    // A case that names a path that is gone still runs:
                    // what it names is reported, and the run cannot
                    // vouch until it is fixed.
                    if *why == "dangling-dependency" {
                        State::Selected(found)
                    } else {
                        State::Unresolved(why)
                    }
                } else {
                    State::Selected(found)
                };
            out.states.insert(case.id.clone(), state);
        }

        // ---- a suite that does not run whole unasked, filtered --------
        if unasked && filtered {
            let kept = out
                .states
                .values()
                .filter(|state| matches!(state, State::Selected(_) | State::Unresolved(_)))
                .count();
            if kept > 0 {
                refuse(
                    &diagnostics::SUITE_NEEDS_SOURCE,
                    filtered_refusal(request, &suite.name, Some(kept)),
                );
            }
        }

        // ---- a whole-suite run, and what it settles ----------------------
        // Every case the suite's own declarations leave runnable.
        let runnable = out
            .states
            .values()
            .filter(|state| {
                !matches!(
                    state,
                    State::Excluded {
                        by: "label" | "declaration",
                        ..
                    }
                )
            })
            .count();
        let selected = out.count("selected");
        let settled = if selected > 0 && selected == runnable {
            let every = |test: &dyn Fn(&Reason) -> bool| {
                out.states.values().all(|state| match state {
                    State::Selected(reasons) => reasons.iter().any(test),
                    _ => true,
                })
            };
            out.whole = if named_suite {
                WholeRun::Named(request.whole.clone())
            } else if every(&|reason| reason.kind == "unscoped") {
                WholeRun::Unscoped
            } else if every(&|reason| !matches!(reason.kind, "scope" | "unscoped")) {
                WholeRun::Reasoned
            } else {
                WholeRun::Scope
            };
            Some("resolved-by-whole-run")
        } else if runnable == 0 && !out.states.is_empty() && suite.whole == Whole::Allow {
            // The whole run the suite allows would run nothing of it.
            Some("resolved-by-exclusions")
        } else {
            None
        };
        // What only a finer selection would have needed to know is moot.
        for entry in &mut out.undecided {
            if matches!(
                entry.why,
                "scope-only" | "base-unknown" | "topology-changed"
            ) {
                entry.resolved = settled;
            }
        }
        out.undecided.sort();
        out.undecided.dedup();
        selection.suites.push(out);
    }

    // ---- every seed is accounted for ----------------------------------------
    for seed in &request.seeds {
        let untested = reading.tests.untested.iter().find(|untested| {
            untested.paths.iter().any(|path| under(&seed.path, path))
                || GlobSet::new(
                    &untested
                        .globs
                        .iter()
                        .map(|glob| run_model::convert::file_pattern(glob))
                        .collect::<Vec<_>>(),
                )
                .matches(&seed.path)
        });
        let (class, reason) = if work.attributed.contains(&seed.path) {
            ("attributed", None)
        } else if let Some(untested) = untested {
            ("untested", Some(untested.reason.clone()))
        } else {
            ("unattributed", None)
        };
        selection.seeds.push(SeedClass {
            seed: seed.clone(),
            class,
            reason,
        });
    }
    selection.refusals = refusals;
    selection
}
