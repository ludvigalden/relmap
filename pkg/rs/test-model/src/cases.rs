//! Cases and what discovery knows of them: an identity inside its
//! suite, where it is defined, what it depends on, and for the suite as
//! a whole how complete that knowledge is.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::Ref;

/// The longest a case id may be, in bytes.
pub const ID_BYTES: usize = 512;

/// What separates a suite from a case id in a reference: the first
/// `::`, so an id may hold more of them.
pub const SEPARATOR: &str = "::";

/// Why a string is no case id; `None` for one that is. An id is handed
/// to engines as an argument and written one per line, so it holds no
/// control character, does not start with `-`, and carries no
/// whitespace at either end.
pub fn id_fault(id: &str) -> Option<&'static str> {
    if id.is_empty() {
        Some("it is empty")
    } else if id.len() > ID_BYTES {
        Some("it is longer than 512 bytes")
    } else if id.chars().any(char::is_control) {
        Some("it holds a control character")
    } else if id.trim() != id {
        Some("it starts or ends with whitespace")
    } else if id.starts_with('-') {
        Some("it starts with `-`, which an engine would read as an option")
    } else {
        None
    }
}

/// `NS.SUITE::ID` split at its first `::`.
pub fn split_ref(reference: &str) -> Option<(&str, &str)> {
    reference.split_once(SEPARATOR)
}

/// What kind of dependency a relation states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rel {
    /// The case tests the subject: a unit, an input, or a path.
    Exercises,
    /// The case reads the path: test material.
    Uses,
    /// The case is bound to the subject, as its own definition says:
    /// a consumer to the job it takes. It reaches the case as
    /// `exercises` does, and a declared binding must equal the one the
    /// engine derives.
    Binds,
}

impl Rel {
    pub fn as_str(self) -> &'static str {
        match self {
            Rel::Exercises => "exercises",
            Rel::Uses => "uses",
            Rel::Binds => "binds",
        }
    }

    /// The relation a protocol or a record names.
    pub fn parse(text: &str) -> Option<Rel> {
        match text {
            "exercises" => Some(Rel::Exercises),
            "uses" => Some(Rel::Uses),
            "binds" => Some(Rel::Binds),
            _ => None,
        }
    }
}

/// One dependency of a case.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dep {
    pub rel: Rel,
    /// Repository-relative; a `uses` path may be a pattern.
    pub path: String,
    /// Free text an engine gives: what the path is to the case.
    pub role: Option<String>,
    /// What an engine says of the part of the file the case depends
    /// on, as it wrote it: a `uses` dependency only. Equal at the base
    /// and the head, a change of the file does not reach the case
    /// through it; anything else does.
    pub digest: Option<String>,
    /// Who stated it: `static:<enumerator>`, `derived:<engine>` or
    /// `declared:<site>`.
    pub source: String,
}

/// Where a case came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// The repository's own tree.
    #[default]
    Committed,
    /// A work-test directory named at the run.
    Work,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Committed => "committed",
            Origin::Work => "work",
        }
    }
}

/// One case of a suite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Case {
    pub id: String,
    /// The file (or directory) that defines it, repository-relative.
    pub at: String,
    pub line: Option<u32>,
    /// The engine-selectable unit it belongs to, under `select group`.
    pub group: Option<String>,
    pub tags: BTreeSet<String>,
    /// Opaque ids of what the case covers.
    pub covers: BTreeSet<String>,
    pub deps: Vec<Dep>,
    /// Providers, by `NS.NAME`.
    pub requires: BTreeSet<Ref>,
    /// One token per state scope it touches.
    pub state: BTreeMap<String, String>,
    pub origin: Origin,
}

impl Case {
    /// The paths of the relations of one kind, as written.
    pub fn paths(&self, rel: Rel) -> impl Iterator<Item = &str> {
        self.deps
            .iter()
            .filter(move |dep| dep.rel == rel)
            .map(|dep| dep.path.as_str())
    }

    /// Adds a dependency unless the case states it already.
    pub fn depend(&mut self, rel: Rel, path: &str, role: Option<&str>, source: &str) {
        self.depend_digested(rel, path, role, None, source);
    }

    /// Adds a dependency with the digest its engine gave, unless the
    /// case states it already. Two statements of one dependency that
    /// do not give it the same digest leave it none: a digest stands
    /// only where every statement of the dependency agrees on it, so a
    /// declared relation, which names the whole file, outweighs it.
    pub fn depend_digested(
        &mut self,
        rel: Rel,
        path: &str,
        role: Option<&str>,
        digest: Option<&str>,
        source: &str,
    ) {
        if let Some(held) = self
            .deps
            .iter_mut()
            .find(|dep| dep.rel == rel && dep.path == path)
        {
            if held.digest.as_deref() != digest {
                held.digest = None;
            }
            return;
        }
        self.deps.push(Dep {
            rel,
            path: path.to_owned(),
            role: role.map(str::to_owned),
            digest: digest.map(str::to_owned),
            source: source.to_owned(),
        });
    }
}

/// How the cases of a suite are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// relmap enumerated them itself.
    Static,
    /// The engine listed them in this run.
    Engine,
    /// The engine's listing, read back from the cache.
    Cache,
    /// The static ids of a suite whose engine has not listed them: each
    /// case carries the suite's relations and no more.
    Coarse,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Static => "static",
            Source::Engine => "engine",
            Source::Cache => "cache",
            Source::Coarse => "coarse",
        }
    }
}

/// How far the cases' reported dependencies can be relied on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Knowledge {
    /// Every dependency is reported: an in-scope path no case names
    /// affects none.
    Complete,
    /// Some are: an in-scope path no case names may still matter.
    #[default]
    Partial,
    /// None are.
    None,
}

impl Knowledge {
    pub fn as_str(self) -> &'static str {
        match self {
            Knowledge::Complete => "complete",
            Knowledge::Partial => "partial",
            Knowledge::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Knowledge> {
        match text {
            "complete" => Some(Knowledge::Complete),
            "partial" => Some(Knowledge::Partial),
            "none" => Some(Knowledge::None),
            _ => None,
        }
    }
}

/// What went wrong in a discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// The discovery command did not run to a zero exit.
    Failed,
    /// The suite holds no case.
    Empty,
    /// Two cases share one id.
    Duplicate,
    /// The static and the engine id sets differ.
    Disagreement,
    /// The engine's records break the protocol, or an id its form.
    Protocol,
    /// A `cases` pattern of the suite matches no case.
    Unmatched,
    /// A dependency lies outside the suite's declared scope.
    OutsideScope,
    /// A dependency names nothing in the tree.
    Dangling,
    /// A tag, a provider or a state scope nothing declares.
    Undeclared,
    /// A definition site outside the suite's roots, or not in the tree.
    Misplaced,
    /// The engine could not load a file that may hold cases.
    Load,
    /// The bindings the map declares for a case are not the ones its
    /// engine derives.
    Binding,
}

impl Fault {
    /// Whether the fault leaves the whole suite's cases unknown, as
    /// opposed to one case undecided.
    pub fn of_suite(self) -> bool {
        matches!(
            self,
            Fault::Failed
                | Fault::Empty
                | Fault::Duplicate
                | Fault::Disagreement
                | Fault::Protocol
                | Fault::Unmatched
        )
    }

    /// The registered code of the fault.
    pub fn code(self) -> &'static diagnostics::Code {
        match self {
            Fault::Failed => &diagnostics::DISCOVERY_FAILED,
            Fault::Empty => &diagnostics::DISCOVERY_EMPTY,
            Fault::Duplicate => &diagnostics::DISCOVERY_DUPLICATE,
            Fault::Disagreement => &diagnostics::DISCOVERY_DISAGREEMENT,
            Fault::Protocol => &diagnostics::PROTOCOL_VIOLATION,
            Fault::Unmatched => &diagnostics::CASES_UNMATCHED,
            Fault::OutsideScope => &diagnostics::DEP_OUTSIDE_SCOPE,
            Fault::Dangling => &diagnostics::DEP_DANGLING,
            Fault::Undeclared => &diagnostics::NAME_UNDECLARED,
            Fault::Misplaced => &diagnostics::CASE_MISPLACED,
            Fault::Load => &diagnostics::DISCOVERY_LOAD,
            Fault::Binding => &diagnostics::BINDING_DRIFT,
        }
    }

    /// Why a case with this fault is undecided, as a selection says it.
    pub fn why(self) -> &'static str {
        match self {
            Fault::Dangling => "dangling-dependency",
            Fault::Load => "load-problem",
            Fault::OutsideScope => "dep-outside-scope",
            Fault::Undeclared => "name-undeclared",
            Fault::Misplaced => "case-misplaced",
            Fault::Binding => "binding-drift",
            _ => "not-discovered",
        }
    }
}

/// One problem of a discovery.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub fault: Fault,
    /// The case it is about, or the file an engine could not load.
    pub subject: Option<String>,
    pub message: String,
}

/// What discovery knows of one suite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteIndex {
    pub suite: Ref,
    /// `None`: not discovered, the cases are unknown.
    pub source: Option<Source>,
    pub cases: BTreeMap<String, Case>,
    pub knowledge: Knowledge,
    pub problems: Vec<Problem>,
    /// The engine and its version, when it listed the cases.
    pub engine: Option<(String, String)>,
    /// The cache key of an engine listing.
    pub key: Option<String>,
    /// The state scopes the engine reports tokens for.
    pub states: Vec<String>,
    /// The engine honours `{cases.order}`.
    pub ordered: bool,
}

impl SuiteIndex {
    /// The index of a suite nothing is known of yet.
    pub fn unknown(suite: &str) -> SuiteIndex {
        SuiteIndex {
            suite: suite.to_owned(),
            source: None,
            cases: BTreeMap::new(),
            knowledge: Knowledge::None,
            problems: Vec::new(),
            engine: None,
            key: None,
            states: Vec::new(),
            ordered: false,
        }
    }

    /// Whether the suite's cases are known.
    pub fn discovered(&self) -> bool {
        self.source.is_some()
    }

    /// The cases discovery could not decide, each with why: those a
    /// per-case problem names.
    pub fn unresolved(&self) -> BTreeMap<&str, &'static str> {
        self.problems
            .iter()
            .filter(|problem| !problem.fault.of_suite())
            .filter_map(|problem| Some((problem.subject.as_deref()?, problem.fault.why())))
            .collect()
    }

    /// Records a problem; one that leaves the suite's cases unknown
    /// drops what was read.
    pub fn fault(&mut self, fault: Fault, subject: Option<&str>, message: String) {
        self.problems.push(Problem {
            fault,
            subject: subject.map(str::to_owned),
            message,
        });
        if fault.of_suite() {
            self.source = None;
        }
    }

    /// `NS.SUITE::ID` for a case of the suite.
    pub fn reference(&self, id: &str) -> String {
        format!("{}{SEPARATOR}{id}", self.suite)
    }
}
