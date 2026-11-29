//! An engine's listing of its cases: a JSON-lines stream of `hello`,
//! `case` and `problem` records and a counting `end`, and the index it
//! yields. Fresh or cached, the text is checked the same way.

use std::collections::{BTreeMap, BTreeSet};

use run_model::cases::PROTOCOL;
use run_model::glob::GlobSet;
use serde_json::Value;

use crate::cases::{Case, Fault, Knowledge, Origin, Rel, Source, SuiteIndex, id_fault};
use crate::enumerate::case_matches;
use crate::model::{Suite, Unit};
use crate::read::provider_ref;

/// The placeholders a discovery command's arguments may name: the
/// repository root, relmap's own executable, and a directory of the
/// command's own that is removed when it ends.
pub const PLACEHOLDERS: &[&str] = &["repo", "relmap", "scratch"];

/// A value a discovery command takes from an action that ran before
/// it: `{capture.ACTION.KEY}`, where the suite's action needs ACTION.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Captured {
    /// The placeholder as written, without its braces.
    pub placeholder: String,
    /// The action, by `NS.NAME`.
    pub action: String,
    pub key: String,
}

/// What the placeholder `capture.…` of a discovery command names among
/// `needs`, the actions the suite's action `action` needs: the action
/// by its whole name, the longest first, else by its name within a
/// namespace, that of `action` first. `None` where it names none of
/// them, or no key. An action the suite's action does not need is not
/// run for a listing, so its captures are never there to take.
pub fn captured(placeholder: &str, action: &str, needs: &[String]) -> Option<Captured> {
    let rest = placeholder.strip_prefix("capture.")?;
    let found = |need: &String, key: &str| {
        (!key.is_empty()).then(|| Captured {
            placeholder: placeholder.to_owned(),
            action: need.clone(),
            key: key.to_owned(),
        })
    };
    let mut whole: Vec<&String> = needs.iter().collect();
    whole.sort_by_key(|need| std::cmp::Reverse(need.len()));
    for need in whole {
        if let Some(key) = rest
            .strip_prefix(need.as_str())
            .and_then(|key| key.strip_prefix('.'))
        {
            return found(need, key);
        }
    }
    let (local, key) = rest.split_once('.')?;
    let own = format!("{}.{local}", run_model::namespace_of(action));
    let need = needs.iter().find(|need| **need == own).or_else(|| {
        needs
            .iter()
            .find(|need| run_model::local_name(need) == local)
    })?;
    found(need, key)
}

/// Every capture the command `argv` of a discovery names, in the order
/// written, each once; a placeholder [`captured`] does not resolve is
/// left out, as vetting refuses it.
pub fn captures(argv: &[String], action: &str, needs: &[String]) -> Vec<Captured> {
    let mut out: Vec<Captured> = Vec::new();
    for token in argv.iter().flat_map(|arg| run_model::expand::tokenize(arg)) {
        if let run_model::expand::Token::Name(name) = token
            && let Some(found) = captured(&name, action, needs)
            && !out.contains(&found)
        {
            out.push(found);
        }
    }
    out
}

/// The variable that tells a discovery command which versions of the
/// protocol relmap reads.
pub const PROTOCOLS_VARIABLE: &str = "RELMAP_CASES_PROTOCOLS";

/// The most ids a disagreement names on each side.
const NAMED: usize = 20;

/// One listing of a suite's cases, as its engine printed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub engine: String,
    pub engine_version: String,
    pub knowledge: Knowledge,
    /// The state scopes the engine reports tokens for.
    pub states: Vec<String>,
    /// The engine honours an order asked of it.
    pub ordered: bool,
    /// Sorted by id.
    pub cases: Vec<Case>,
    /// The files the engine could not load, each with what it said;
    /// sorted.
    pub loads: Vec<(String, String)>,
    /// What the engine remarked below an error; sorted.
    pub remarks: Vec<String>,
}

struct Reader<'a> {
    suite: &'a Suite,
    number: usize,
}

impl Reader<'_> {
    fn bad(&self, why: &str) -> (Fault, String) {
        (
            Fault::Protocol,
            format!(
                "discovery of {}: record {} {why}",
                self.suite.name, self.number
            ),
        )
    }

    fn text(&self, record: &Value, key: &str, of: &str) -> Result<String, (Fault, String)> {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| self.bad(&format!("is a {of} without `{key}`")))
    }

    fn texts(&self, record: &Value, key: &str) -> Result<Vec<String>, (Fault, String)> {
        match record.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_owned).ok_or_else(|| {
                        self.bad(&format!("holds a `{key}` entry that is no string"))
                    })
                })
                .collect(),
            Some(_) => Err(self.bad(&format!("holds a `{key}` that is no list"))),
        }
    }

    /// A path the engine names, from the repository's root.
    fn path(&self, written: &str, what: &str) -> Result<String, (Fault, String)> {
        if let Some(input) = written.strip_prefix("input:") {
            return Ok(format!("input:{input}"));
        }
        if written.starts_with('/') {
            return Err(self.bad(&format!(
                "names the {what} {written}, which is no path from the repository's root"
            )));
        }
        run_model::glob::normalize(written).ok_or_else(|| {
            self.bad(&format!(
                "names the {what} {written}, which lies outside the repository"
            ))
        })
    }

    /// The digest a dependency carries, as written; a value that is no
    /// string is kept in its JSON spelling, which never reads as one.
    /// Only a `uses` of one file takes a digest.
    fn digest(
        &self,
        id: &str,
        rel: Rel,
        path: &str,
        written: Option<&Value>,
    ) -> Result<Option<String>, (Fault, String)> {
        let digest = match written {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
        };
        if rel != Rel::Uses {
            return Err(self.bad(&format!(
                "gives the case {id} a digest on its {} {path}; only a `uses` dependency takes one",
                rel.as_str()
            )));
        }
        if path.starts_with("input:") || crate::vet::is_glob(path) {
            return Err(self.bad(&format!(
                "gives the case {id} a digest on uses {path}, which is no single file"
            )));
        }
        Ok(Some(digest))
    }

    fn case(&self, record: &Value) -> Result<Case, (Fault, String)> {
        let id = self.text(record, "id", "case")?;
        if let Some(fault) = id_fault(&id) {
            return Err(self.bad(&format!("names {id:?}, which is no case id: {fault}")));
        }
        let at = record
            .get("at")
            .and_then(|at| at.get("path"))
            .and_then(Value::as_str)
            .ok_or_else(|| self.bad(&format!("gives the case {id} no `at.path`")))?;
        let mut case = Case {
            at: self.path(at, "definition")?,
            line: record
                .get("at")
                .and_then(|at| at.get("line"))
                .and_then(Value::as_u64)
                .and_then(|line| u32::try_from(line).ok()),
            group: record
                .get("group")
                .and_then(Value::as_str)
                .map(str::to_owned),
            tags: self.texts(record, "tags")?.into_iter().collect(),
            covers: self.texts(record, "covers")?.into_iter().collect(),
            origin: Origin::Committed,
            ..Case::default()
        };
        if self.suite.select.unit == Unit::Group {
            match &case.group {
                None => {
                    return Err(self.bad(&format!(
                        "gives the case {id} no `group`, and the suite selects by group"
                    )));
                }
                Some(group) => {
                    if let Some(fault) = id_fault(group) {
                        return Err(self.bad(&format!(
                            "names the group {group:?}, which cannot be handed to the engine: {fault}"
                        )));
                    }
                }
            }
        }
        let namespace = run_model::namespace_of(&self.suite.name);
        for provider in self.texts(record, "requires")? {
            case.requires.insert(provider_ref(namespace, &provider));
        }
        let source = "derived:".to_owned();
        match record.get("deps") {
            None | Some(Value::Null) => {}
            Some(Value::Array(deps)) => {
                for dep in deps {
                    let Some(rel) = dep.get("rel").and_then(Value::as_str).and_then(Rel::parse)
                    else {
                        return Err(self.bad(&format!(
                            "gives the case {id} a dependency whose `rel` is none of exercises, uses and binds"
                        )));
                    };
                    let path = dep.get("path").and_then(Value::as_str).ok_or_else(|| {
                        self.bad(&format!("gives the case {id} a dependency without `path`"))
                    })?;
                    let path = self.path(path, "dependency")?;
                    let role = dep.get("role").and_then(Value::as_str);
                    let digest = self.digest(&id, rel, &path, dep.get("digest"))?;
                    case.depend_digested(rel, &path, role, digest.as_deref(), &source);
                }
            }
            Some(_) => {
                return Err(self.bad(&format!("gives the case {id} `deps` that are no list")));
            }
        }
        match record.get("state") {
            None | Some(Value::Null) => {}
            Some(Value::Object(tokens)) => {
                for (scope, token) in tokens {
                    let Some(token) = token.as_str() else {
                        return Err(self.bad(&format!(
                            "gives the case {id} a token of {scope} that is no string"
                        )));
                    };
                    case.state.insert(scope.clone(), token.to_owned());
                }
            }
            Some(_) => {
                return Err(self.bad(&format!("gives the case {id} a `state` that is no object")));
            }
        }
        case.id = id;
        Ok(case)
    }
}

/// Reads a discovery stream. The first thing wrong with it is the
/// answer: a stream that breaks the protocol anywhere is trusted
/// nowhere.
pub fn read(suite: &Suite, text: &str) -> Result<Listing, (Fault, String)> {
    let mut reader = Reader { suite, number: 0 };
    let mut hello: Option<Listing> = None;
    let mut cases: BTreeMap<String, Case> = BTreeMap::new();
    let mut twice: BTreeSet<String> = BTreeSet::new();
    let mut problems = 0u64;
    let mut read = 0u64;
    let mut ended = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        reader.number += 1;
        let record: Value = serde_json::from_str(line)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| reader.bad("is no JSON object"))?;
        if ended {
            return Err(reader.bad("follows the `end` record"));
        }
        let kind = record.get("type").and_then(Value::as_str);
        let Some(listing) = hello.as_mut() else {
            if kind != Some("hello") {
                return Err(reader.bad("is not the `hello` a discovery starts with"));
            }
            match record.get("protocol").and_then(Value::as_u64) {
                Some(version) if version == u64::from(PROTOCOL) => {}
                Some(version) => {
                    return Err(reader.bad(&format!(
                        "speaks protocol {version}; this relmap reads protocol {PROTOCOL}"
                    )));
                }
                None => return Err(reader.bad("is a hello without `protocol`")),
            }
            let select = reader.text(&record, "select", "hello")?;
            if select != suite.select.unit.as_str() {
                return Err(reader.bad(&format!(
                    "says the engine selects by {select}, and {} declares select {}",
                    suite.name,
                    suite.select.unit.as_str()
                )));
            }
            let deps = reader.text(&record, "deps", "hello")?;
            let knowledge = Knowledge::parse(&deps).ok_or_else(|| {
                reader.bad(&format!(
                    "says deps {deps}; it is complete, partial or none"
                ))
            })?;
            hello = Some(Listing {
                engine: reader.text(&record, "engine", "hello")?,
                engine_version: reader.text(&record, "engine_version", "hello")?,
                knowledge,
                states: reader.texts(&record, "states")?,
                ordered: record.get("order").and_then(Value::as_bool) == Some(true),
                cases: Vec::new(),
                loads: Vec::new(),
                remarks: Vec::new(),
            });
            continue;
        };
        match kind {
            Some("case") => {
                read += 1;
                let case = reader.case(&record)?;
                if let Some(earlier) = cases.get(&case.id) {
                    twice.insert(format!("{} ({}, {})", case.id, earlier.at, case.at));
                } else {
                    cases.insert(case.id.clone(), case);
                }
            }
            Some("problem") => {
                problems += 1;
                let severity = reader.text(&record, "severity", "problem")?;
                let message = reader.text(&record, "message", "problem")?;
                let at = record
                    .get("at")
                    .and_then(|at| at.get("path"))
                    .and_then(Value::as_str)
                    .map(|path| reader.path(path, "problem site"))
                    .transpose()?;
                let coded = match record.get("code").and_then(Value::as_str) {
                    Some(code) => format!("{code}: {message}"),
                    None => message,
                };
                match severity.as_str() {
                    "error" => listing
                        .loads
                        .push((at.unwrap_or_else(|| "-".to_owned()), coded)),
                    "warning" | "info" => listing.remarks.push(match at {
                        Some(at) => format!("{at}: {coded}"),
                        None => coded,
                    }),
                    other => {
                        return Err(reader.bad(&format!(
                            "is a problem of severity {other}; it is error, warning or info"
                        )));
                    }
                }
            }
            Some("end") => {
                let count = |key: &str| record.get(key).and_then(Value::as_u64);
                let (Some(said_cases), Some(said_problems)) = (count("cases"), count("problems"))
                else {
                    return Err(reader.bad("is an end without `cases` and `problems`"));
                };
                if said_cases != read || said_problems != problems {
                    return Err(reader.bad(&format!(
                        "counts {said_cases} case(s) and {said_problems} problem(s), and the stream holds {read} and {problems}"
                    )));
                }
                ended = true;
            }
            Some("hello") => return Err(reader.bad("is a second `hello`")),
            Some(other) => {
                return Err(reader.bad(&format!(
                    "is of the type {other}, which protocol {PROTOCOL} does not know"
                )));
            }
            None => return Err(reader.bad("has no `type`")),
        }
    }
    let Some(mut listing) = hello else {
        return Err((
            Fault::Protocol,
            format!("discovery of {} printed no record", suite.name),
        ));
    };
    if !ended {
        return Err((
            Fault::Protocol,
            format!(
                "discovery of {} ended without an `end` record: the stream may be cut short",
                suite.name
            ),
        ));
    }
    if !twice.is_empty() {
        return Err((
            Fault::Duplicate,
            format!(
                "discovery of {} lists a case more than once: {}",
                suite.name,
                twice.into_iter().collect::<Vec<_>>().join("; ")
            ),
        ));
    }
    if cases.is_empty() && listing.loads.is_empty() {
        return Err((
            Fault::Empty,
            format!("discovery of {} found no case", suite.name),
        ));
    }
    // A relation says who derived it.
    let source = format!("derived:{}", listing.engine);
    listing.cases = cases
        .into_values()
        .map(|mut case| {
            for dep in &mut case.deps {
                dep.source.clone_from(&source);
            }
            case
        })
        .collect();
    listing.loads.sort();
    listing.remarks.sort();
    Ok(listing)
}

/// The first ids of a set, as a disagreement names them.
fn named(ids: &[&str]) -> String {
    let mut shown: Vec<&str> = ids.iter().take(NAMED).copied().collect();
    if ids.len() > NAMED {
        shown.push("…");
    }
    shown.join(", ")
}

/// The index a listing comes to. `statics` is what relmap enumerated
/// itself, for a suite that declares both: the two must hold the same
/// ids, and what the enumerator read of a case is kept beside what the
/// engine says. A case defined in a file the discovery does not name as
/// an input would outlive a change of that file in the cache, so it
/// leaves the suite not discovered.
pub fn index(
    suite: &Suite,
    listing: &Listing,
    statics: Option<&SuiteIndex>,
    source: Source,
    key: &str,
) -> SuiteIndex {
    let mut index = SuiteIndex {
        suite: suite.name.clone(),
        source: Some(source),
        cases: listing
            .cases
            .iter()
            .map(|case| (case.id.clone(), case.clone()))
            .collect(),
        knowledge: listing.knowledge,
        problems: Vec::new(),
        engine: Some((listing.engine.clone(), listing.engine_version.clone())),
        key: Some(key.to_owned()),
        states: listing.states.clone(),
        ordered: listing.ordered,
    };
    let inputs = GlobSet::new(
        suite
            .engine_discovery
            .as_ref()
            .map_or(&[][..], |discovery| discovery.inputs.as_slice()),
    );
    let outside: Vec<String> = listing
        .cases
        .iter()
        .filter(|case| !inputs.matches(&case.at))
        .map(|case| format!("{} at {}", case.id, case.at))
        .collect();
    if !outside.is_empty() {
        index.fault(
            Fault::Protocol,
            None,
            format!(
                "discovery of {} lists cases defined in files its `inputs` do not name, so a change there would not be seen: {}",
                suite.name,
                named(&outside.iter().map(String::as_str).collect::<Vec<_>>())
            ),
        );
    }
    // A digest is compared between two listings: one the cache kept
    // past a change of its file would compare the file as it was.
    let undigestible: Vec<String> = listing
        .cases
        .iter()
        .flat_map(|case| {
            case.deps
                .iter()
                .filter(|dep| dep.digest.is_some() && !inputs.matches(&dep.path))
                .map(move |dep| format!("{} uses {}", case.id, dep.path))
        })
        .collect();
    if !undigestible.is_empty() {
        index.fault(
            Fault::Protocol,
            None,
            format!(
                "discovery of {} gives digests of files its `inputs` do not name, so a change there would not be seen: {}",
                suite.name,
                named(&undigestible.iter().map(String::as_str).collect::<Vec<_>>())
            ),
        );
    }
    if let Some(statics) = statics {
        let failed: Vec<_> = statics
            .problems
            .iter()
            .filter(|problem| problem.fault.of_suite())
            .cloned()
            .collect();
        if !failed.is_empty() {
            for problem in failed {
                index.fault(problem.fault, problem.subject.as_deref(), problem.message);
            }
        } else {
            let only_static: Vec<&str> = statics
                .cases
                .keys()
                .filter(|id| !index.cases.contains_key(*id))
                .map(String::as_str)
                .collect();
            let only_engine: Vec<&str> = index
                .cases
                .keys()
                .filter(|id| !statics.cases.contains_key(*id))
                .map(String::as_str)
                .collect();
            if !only_static.is_empty() || !only_engine.is_empty() {
                let side = |ids: &[&str]| {
                    if ids.is_empty() {
                        "none".to_owned()
                    } else {
                        named(ids)
                    }
                };
                let message = format!(
                    "the static enumerator of {} finds {} case(s) and its engine lists {}; only static: {}; only engine: {}",
                    suite.name,
                    statics.cases.len(),
                    index.cases.len(),
                    side(&only_static),
                    side(&only_engine)
                );
                index.fault(Fault::Disagreement, None, message);
            }
            for (id, found) in &statics.cases {
                if let Some(case) = index.cases.get_mut(id) {
                    for dep in &found.deps {
                        case.depend(dep.rel, &dep.path, dep.role.as_deref(), &dep.source);
                    }
                }
            }
        }
    }
    for (path, message) in &listing.loads {
        index.fault(
            Fault::Load,
            Some(path),
            format!(
                "the engine of {} could not load {path}: {message}",
                suite.name
            ),
        );
    }
    bindings(suite, &mut index);
    index
}

/// Holds what the suite's `relate` rules bind each case they match to
/// against what the engine derives, before the declared relations are
/// laid over the cases: where the two differ, the case is undecided.
fn bindings(suite: &Suite, index: &mut SuiteIndex) {
    let Some((engine, _)) = index.engine.clone() else {
        return;
    };
    if !index.discovered() {
        return;
    }
    let mut problems = Vec::new();
    for case in index.cases.values() {
        let rules: Vec<_> = suite
            .relates
            .iter()
            .filter(|relate| !relate.binds.is_empty() && case_matches(&relate.cases, &case.id))
            .collect();
        if rules.is_empty() {
            continue;
        }
        let declared: BTreeSet<&str> = rules
            .iter()
            .flat_map(|relate| &relate.binds)
            .map(String::as_str)
            .collect();
        let derived: BTreeSet<&str> = case
            .deps
            .iter()
            .filter(|dep| dep.rel == Rel::Binds && dep.source.starts_with("derived:"))
            .map(|dep| dep.path.as_str())
            .collect();
        if declared == derived {
            continue;
        }
        let shown = |paths: &BTreeSet<&str>| {
            if paths.is_empty() {
                "no binding".to_owned()
            } else {
                paths.iter().copied().collect::<Vec<_>>().join(", ")
            }
        };
        let site = rules
            .iter()
            .map(|relate| format!("relate \"{}\"", relate.cases))
            .collect::<Vec<_>>()
            .join(", ");
        problems.push((
            case.id.clone(),
            format!(
                "{} is bound by {site} of {} to {}, and {engine} derives {} from its definition at {}",
                index.reference(&case.id),
                suite.name,
                shown(&declared),
                shown(&derived),
                case.at
            ),
        ));
    }
    for (id, message) in problems {
        index.fault(Fault::Binding, Some(&id), message);
    }
}

/// What a discovery says of a relation the map declares.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Drift {
    pub code: &'static diagnostics::Code,
    pub message: String,
}

/// Compares the relations the suite's `relate` rules declare with what
/// the engine reports for the cases they match, before the declared
/// ones are laid over them. One the engine reports for every such case
/// is redundant. One it does not report, where it says it reports every
/// dependency, is drift: the engine misses a derivation, or the
/// declaration is stale.
pub fn drift(suite: &Suite, index: &SuiteIndex) -> Vec<Drift> {
    let Some((engine, _)) = &index.engine else {
        return Vec::new();
    };
    if !index.discovered() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for relate in &suite.relates {
        let matched: Vec<&Case> = index
            .cases
            .values()
            .filter(|case| case_matches(&relate.cases, &case.id))
            .collect();
        if matched.is_empty() {
            continue;
        }
        let declared = relate
            .exercises
            .iter()
            .map(|path| (Rel::Exercises, path))
            .chain(relate.uses.iter().map(|path| (Rel::Uses, path)));
        for (rel, path) in declared {
            let silent = matched.iter().find(|case| {
                !case.deps.iter().any(|dep| {
                    dep.rel == rel && &dep.path == path && dep.source.starts_with("derived:")
                })
            });
            match silent {
                None => out.push(Drift {
                    code: &diagnostics::RELATION_REDUNDANT,
                    message: format!(
                        "relate \"{}\" of {} declares {} \"{path}\", which {engine} reports itself for every case it matches",
                        relate.cases,
                        suite.name,
                        rel.as_str()
                    ),
                }),
                Some(case) if index.knowledge == Knowledge::Complete => out.push(Drift {
                    code: &diagnostics::RELATION_DRIFT,
                    message: format!(
                        "relate \"{}\" of {} declares {} \"{path}\", and {engine}, which reports every dependency, does not report it for {} (defined at {})",
                        relate.cases,
                        suite.name,
                        rel.as_str(),
                        case.id,
                        case.at
                    ),
                }),
                Some(_) => {}
            }
        }
    }
    out.sort();
    out
}

/// The unit of the engine a case belongs to under `select group`: its
/// group, or itself where nothing gave it one.
pub fn group_of(case: &Case) -> &str {
    case.group.as_deref().unwrap_or(&case.id)
}

/// Why the suite's labels and exclusions cannot be honoured by an
/// engine that is handed groups: each label or exclusion that takes
/// some cases of a group and leaves others. Running the group would put
/// back what the declaration removed; leaving it out would drop what
/// it kept.
pub fn split_groups(suite: &Suite, index: &SuiteIndex) -> Vec<String> {
    if suite.select.unit != Unit::Group || !index.discovered() {
        return Vec::new();
    }
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for case in index.cases.values() {
        groups.entry(group_of(case)).or_default().push(&case.id);
    }
    let removals = suite
        .labels
        .iter()
        .map(|label| (format!("label {}", label.name), &label.cases))
        .chain(
            suite
                .excludes
                .iter()
                .map(|exclude| (format!("exclude \"{}\"", exclude.reason), &exclude.cases)),
        );
    let mut out = Vec::new();
    for (what, patterns) in removals {
        for (group, members) in &groups {
            let taken: Vec<&str> = members
                .iter()
                .filter(|id| patterns.iter().any(|pattern| case_matches(pattern, id)))
                .copied()
                .collect();
            if !taken.is_empty() && taken.len() < members.len() {
                out.push(format!(
                    "{what} of {} takes {} of the {} cases of group {group} ({}); the engine is handed whole groups",
                    suite.name,
                    taken.len(),
                    members.len(),
                    taken.join(", ")
                ));
            }
        }
    }
    out
}
