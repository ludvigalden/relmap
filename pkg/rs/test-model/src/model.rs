//! The test layer as plain data: suites, providers and the paths the
//! map says need no test. A case is never declared; discovery finds it.

use std::collections::BTreeMap;

/// `NS.NAME`: how a suite, a provider and an action are named.
pub type Ref = String;

/// The finest unit an engine can be told to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unit {
    Case,
    Group,
    Suite,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Case => "case",
            Unit::Group => "group",
            Unit::Suite => "suite",
        }
    }
}

/// What a suite's engine accepts, and how much of it at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Select {
    pub unit: Unit,
    /// The most units one invocation is handed.
    pub max: Option<usize>,
}

impl Default for Select {
    fn default() -> Self {
        Select {
            unit: Unit::Suite,
            max: None,
        }
    }
}

/// One expression of a `lines` enumerator that names a file the open
/// case uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepRule {
    pub pattern: String,
    /// Put before the captured path.
    pub prefix: String,
}

/// How relmap enumerates a suite's cases itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enumerator {
    /// Each directory under a root: the ones holding `marker` when one
    /// is named, at any depth unless `depth` says how many levels below
    /// the root; without a marker, the directories one level below it.
    Dirs {
        marker: Option<String>,
        depth: Option<u32>,
    },
    /// Each file under a root matching a pattern and no exception,
    /// named by its path from the root or by its stem.
    Files {
        patterns: Vec<String>,
        except: Vec<String>,
        id: FileId,
    },
    /// Each line of `file` the case expression matches.
    Lines {
        file: String,
        case: String,
        deps: Vec<DepRule>,
    },
    /// Each file matching a pattern, named by the scalar at its `key`.
    Markers { patterns: Vec<String>, key: String },
}

/// What names a case the files enumerator finds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileId {
    /// The file's path from the root.
    #[default]
    Path,
    /// The file's name up to its last `.`; a name with no `.` past its
    /// first character is kept whole.
    Stem,
}

impl Enumerator {
    pub fn as_str(&self) -> &'static str {
        match self {
            Enumerator::Dirs { .. } => "dirs",
            Enumerator::Files { .. } => "files",
            Enumerator::Lines { .. } => "lines",
            Enumerator::Markers { .. } => "markers",
        }
    }
}

/// The engine's own listing of its cases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineDiscovery {
    /// The command, placeholders unexpanded.
    pub argv: Vec<String>,
    /// The files the listing is a function of.
    pub inputs: Vec<String>,
    pub timeout_secs: Option<u64>,
}

/// Relations a pattern of cases carries by declaration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relate {
    pub cases: String,
    pub exercises: Vec<String>,
    pub uses: Vec<String>,
    pub binds: Vec<String>,
    pub requires: Vec<Ref>,
    pub tags: Vec<String>,
}

/// Cases that run only when their label or they themselves are named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub reason: String,
    pub cases: Vec<String>,
    pub requires: Vec<Ref>,
    pub solo: bool,
}

/// Cases left out of every run, with the reason every verdict repeats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exclusion {
    pub reason: String,
    pub cases: Vec<String>,
}

/// Which other relmap processes a lock keeps out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockScope {
    Run,
    Checkout,
    Host,
}

impl LockScope {
    pub fn as_str(self) -> &'static str {
        match self {
            LockScope::Run => "run",
            LockScope::Checkout => "checkout",
            LockScope::Host => "host",
        }
    }
}

/// What one task of a suite or a provider needs of the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    /// Bytes of memory; `advisory` is recorded and not checked.
    Memory { bytes: u64, advisory: bool },
    Lock {
        key: String,
        scope: LockScope,
        /// A run lock written `count=N`: at most N tasks of the run hold
        /// it at once. `None` for a lock of one holder.
        count: Option<u32>,
    },
    /// No other task of the run runs beside the task: it starts once
    /// none runs, and none starts until it has ended.
    Exclusive,
}

impl Claim {
    /// The claim as a listing shows it.
    pub fn shown(&self) -> String {
        match self {
            Claim::Memory { bytes, advisory } => {
                let size = shown_size(*bytes);
                if *advisory {
                    format!("memory:{size}:advisory")
                } else {
                    format!("memory:{size}")
                }
            }
            Claim::Lock {
                key,
                scope,
                count: None,
            } => format!("lock:{key}:{}", scope.as_str()),
            Claim::Lock {
                key,
                scope,
                count: Some(count),
            } => format!("lock:{key}:{}:count={count}", scope.as_str()),
            Claim::Exclusive => "exclusive".to_owned(),
        }
    }
}

pub use run_model::providers::{parse_size, shown_size};

/// Whether an unreasoned whole-suite run may happen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whole {
    Allow,
    #[default]
    Deny,
}

impl Whole {
    pub fn as_str(self) -> &'static str {
        match self {
            Whole::Allow => "allow",
            Whole::Deny => "deny",
        }
    }
}

/// One suite: the cases an engine holds, bound to the repository-level
/// test action that runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suite {
    /// `NS.NAME`.
    pub name: Ref,
    /// The bound action, `NS.NAME`.
    pub action: Ref,
    pub about: Option<String>,
    /// Where it is declared, as diagnostics show it.
    pub site: String,
    /// Where case definitions live.
    pub roots: Vec<String>,
    pub enumerator: Option<Enumerator>,
    pub engine_discovery: Option<EngineDiscovery>,
    pub select: Select,
    /// The record protocol the engine speaks; `None` reads the action's
    /// declared parsers.
    pub protocol: Option<u32>,
    pub exercises: Vec<String>,
    pub uses: Vec<String>,
    pub requires: Vec<Ref>,
    pub tags: Vec<String>,
    /// Files that belong to the engine beside the action's attach cover.
    pub engine: Vec<String>,
    /// Paths for which the cases' reported relations are complete.
    pub complete: Vec<String>,
    pub relates: Vec<Relate>,
    pub labels: Vec<Label>,
    pub excludes: Vec<Exclusion>,
    pub whole: Whole,
    pub checks_required: bool,
    pub claims: Vec<Claim>,
}

impl Suite {
    /// How the suite's cases are found, as a listing spells it.
    pub fn discovery(&self) -> &'static str {
        match (&self.enumerator, &self.engine_discovery) {
            (Some(_), Some(_)) => "hybrid",
            (Some(_), None) => "static",
            (None, Some(_)) => "engine",
            (None, None) => "none",
        }
    }

    /// Whether the suite's cases are unknown before a run.
    pub fn is_opaque(&self) -> bool {
        self.enumerator.is_none() && self.engine_discovery.is_none()
    }

    /// Every provider a case of the suite may require: the suite's own,
    /// those of its `relate` rules and of its labels.
    pub fn named_providers(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .requires
            .iter()
            .chain(self.relates.iter().flat_map(|relate| &relate.requires))
            .chain(self.labels.iter().flat_map(|label| &label.requires))
            .map(String::as_str)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Who runs a provider's lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    /// Nobody: a probe decides readiness.
    Capability,
    /// The engine, inside its own invocation.
    Environment,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Capability => "capability",
            ProviderKind::Environment => "environment",
        }
    }
}

/// How cases may share a state scope inside one invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Any,
    Same,
    Solo,
}

impl Share {
    pub fn as_str(self) -> &'static str {
        match self {
            Share::Any => "any",
            Share::Same => "same",
            Share::Solo => "solo",
        }
    }
}

/// A read-only command and the exits that mean it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Placeholders unexpanded.
    pub argv: Vec<String>,
    pub ok: Vec<i32>,
}

/// An environment a suite or a case requires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    /// `NS.NAME`.
    pub name: Ref,
    pub kind: ProviderKind,
    pub about: Option<String>,
    pub site: String,
    pub needs: Vec<Ref>,
    /// A change here selects every case requiring the provider.
    pub inputs: Vec<String>,
    /// The platforms it exists on; empty means every platform.
    pub platforms: Vec<String>,
    pub probe: Option<Check>,
    pub precondition: Option<Check>,
    pub clean: Option<Check>,
    pub claims: Vec<Claim>,
    /// State scopes, by name.
    pub states: Vec<(String, Share)>,
}

impl Provider {
    pub fn share(&self, scope: &str) -> Option<Share> {
        self.states
            .iter()
            .find(|(name, _)| name == scope)
            .map(|(_, share)| *share)
    }
}

/// Paths whose change needs no test, with the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Untested {
    pub reason: String,
    pub paths: Vec<String>,
    pub globs: Vec<String>,
    pub site: String,
}

/// The test layer of a map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tests {
    pub suites: BTreeMap<Ref, Suite>,
    pub providers: BTreeMap<Ref, Provider>,
    pub untested: Vec<Untested>,
}

impl Tests {
    /// The suite bound to an action.
    pub fn suite_of(&self, action: &str) -> Option<&Suite> {
        self.suites.values().find(|suite| suite.action == action)
    }

    /// A provider with every provider it needs, nearest first; a cycle
    /// ends where it closes.
    pub fn provider_chain(&self, name: &str) -> Vec<&Provider> {
        let mut out: Vec<&Provider> = Vec::new();
        let mut queue = vec![name.to_owned()];
        while let Some(next) = queue.pop() {
            if out.iter().any(|held| held.name == next) {
                continue;
            }
            if let Some(provider) = self.providers.get(&next) {
                out.push(provider);
                queue.extend(provider.needs.iter().rev().cloned());
            }
        }
        out
    }
}
