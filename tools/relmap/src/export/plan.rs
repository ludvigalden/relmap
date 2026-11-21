//! Which targets an export writes and what it must read for them:
//! any subset may be named, none named means every changelog target,
//! `index` brings the `ndjson` it indexes, and nothing a selection does
//! not need is read or written.

use std::collections::BTreeSet;
use std::fmt;

/// A target an export can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Ndjson,
    Index,
    Metadata,
    Markdown,
    Graph,
    Delivery,
}

/// Every changelog target, as a bare export writes them.
const ALL: [Target; 4] = [
    Target::Ndjson,
    Target::Index,
    Target::Metadata,
    Target::Markdown,
];

/// The target names as messages list them.
const NAMES: &str = "ndjson, index, metadata, markdown, graph and delivery";

impl Target {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ndjson => "ndjson",
            Self::Index => "index",
            Self::Metadata => "metadata",
            Self::Markdown => "markdown",
            Self::Graph => "graph",
            Self::Delivery => "delivery",
        }
    }

    /// The file the target writes under the output directory.
    pub(crate) fn file(self) -> &'static str {
        match self {
            Self::Ndjson => "changelog.ndjson",
            Self::Index => "changelog.index.json",
            Self::Metadata => "changelog.metadata.json",
            Self::Markdown => "CHANGELOG.md",
            Self::Graph => "graph.json",
            Self::Delivery => "delivery.json",
        }
    }

    /// Whether the target is a document of the map and the release
    /// records rather than of the changelog's text.
    pub(crate) fn document(self) -> bool {
        matches!(self, Self::Graph | Self::Delivery)
    }
}

/// Why a selection cannot be planned; each is a usage error.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PlanError {
    /// The html target is named: a future target.
    Html,
    Unknown(String),
    Empty,
    /// An option given for targets none of which is selected.
    Unselected {
        option: &'static str,
        targets: &'static [Target],
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Html => write!(
                f,
                "html is a future target and cannot be exported yet; the targets are {NAMES}"
            ),
            Self::Unknown(name) => {
                write!(f, "{name} is not an export target; the targets are {NAMES}")
            }
            Self::Empty => f.write_str("--target names no target"),
            Self::Unselected { option, targets } => {
                let names: Vec<&str> = targets.iter().map(|target| target.name()).collect();
                let listed = match names.split_last() {
                    Some((last, [])) => (*last).to_owned(),
                    Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
                    None => String::new(),
                };
                write!(
                    f,
                    "{option} applies only to the {listed} target{}, and none is selected",
                    if names.len() == 1 { "" } else { "s" }
                )
            }
        }
    }
}

/// How much of each change document a plan reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Changes {
    /// Every change decoded whole: summary, detail and the rest.
    Bodies,
    /// Only each change's identity, commit refs and touched paths.
    Refs,
}

impl Changes {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Bodies => "bodies",
            Self::Refs => "refs",
        }
    }
}

/// What an export writes and reads.
#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) targets: BTreeSet<Target>,
    pub(crate) changes: Changes,
}

/// The options that apply to some targets only, with the targets each
/// applies to.
pub(crate) const INCLUDE_PENDING: (&str, &[Target]) =
    ("--include-pending", &[Target::Ndjson, Target::Index]);
pub(crate) const DIRECT_ONLY: (&str, &[Target]) = (
    "--direct-only",
    &[Target::Ndjson, Target::Index, Target::Markdown],
);
pub(crate) const TREE: (&str, &[Target]) = ("--tree", &[Target::Markdown]);

/// Plan the export of the `--target` values as written, each a target
/// or a comma-separated list of them, given the target-specific
/// options set. No value written means every changelog target.
pub(crate) fn plan(
    written: &[String],
    options: &[(&'static str, &'static [Target])],
) -> Result<Plan, PlanError> {
    let mut targets = BTreeSet::new();
    if written.is_empty() {
        targets.extend(ALL);
    }
    for name in written.iter().flat_map(|value| value.split(',')) {
        let name = name.trim();
        match name {
            "" => {}
            "ndjson" => {
                targets.insert(Target::Ndjson);
            }
            "index" => {
                targets.insert(Target::Index);
                targets.insert(Target::Ndjson);
            }
            "metadata" => {
                targets.insert(Target::Metadata);
            }
            "markdown" => {
                targets.insert(Target::Markdown);
            }
            "graph" => {
                targets.insert(Target::Graph);
            }
            "delivery" => {
                targets.insert(Target::Delivery);
            }
            "html" => return Err(PlanError::Html),
            other => return Err(PlanError::Unknown(other.to_owned())),
        }
    }
    if targets.is_empty() {
        return Err(PlanError::Empty);
    }
    for &(option, applies) in options {
        if !applies.iter().any(|target| targets.contains(target)) {
            return Err(PlanError::Unselected {
                option,
                targets: applies,
            });
        }
    }
    let changes = if targets.contains(&Target::Ndjson) || targets.contains(&Target::Markdown) {
        Changes::Bodies
    } else {
        Changes::Refs
    };
    Ok(Plan { targets, changes })
}
