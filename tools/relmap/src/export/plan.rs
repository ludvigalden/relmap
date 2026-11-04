//! Which targets an export writes and what it must read for them:
//! any subset may be named, `index` brings the `ndjson` it indexes,
//! and nothing a selection does not need is read or written.

use std::collections::BTreeSet;
use std::fmt;

/// A target an export can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Ndjson,
    Index,
    Metadata,
}

impl Target {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Ndjson => "ndjson",
            Self::Index => "index",
            Self::Metadata => "metadata",
        }
    }

    /// The file the target writes under the output directory.
    pub(crate) fn file(self) -> &'static str {
        match self {
            Self::Ndjson => "changelog.ndjson",
            Self::Index => "changelog.index.json",
            Self::Metadata => "changelog.metadata.json",
        }
    }
}

/// Why a selection cannot be planned; each is a usage error.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PlanError {
    /// No target named: every target is meant, and the markdown one is
    /// not available yet.
    BareWithoutMarkdown,
    /// The markdown target is named, and is not available yet.
    Markdown,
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
            Self::BareWithoutMarkdown => f.write_str(
                "with no --target, export writes every target, and the markdown target is not available yet; name the targets to write with --target (ndjson, index, metadata)",
            ),
            Self::Markdown => f.write_str(
                "the markdown target is not available yet; the targets are ndjson, index and metadata",
            ),
            Self::Html => f.write_str(
                "html is a future target and cannot be exported yet; the targets are ndjson, index and metadata",
            ),
            Self::Unknown(name) => write!(
                f,
                "{name} is not an export target; the targets are ndjson, index and metadata"
            ),
            Self::Empty => f.write_str("--target names no target"),
            Self::Unselected { option, targets } => {
                let names: Vec<&str> = targets.iter().map(|target| target.name()).collect();
                write!(
                    f,
                    "{option} applies only to the {} target{}, and none is selected",
                    names.join(" and "),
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
pub(crate) const DIRECT_ONLY: (&str, &[Target]) =
    ("--direct-only", &[Target::Ndjson, Target::Index]);

/// Plan the export of the `--target` values as written, each a target
/// or a comma-separated list of them, given the target-specific
/// options set.
pub(crate) fn plan(
    written: &[String],
    options: &[(&'static str, &'static [Target])],
) -> Result<Plan, PlanError> {
    if written.is_empty() {
        return Err(PlanError::BareWithoutMarkdown);
    }
    let mut targets = BTreeSet::new();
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
            "markdown" => return Err(PlanError::Markdown),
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
    let changes = if targets.contains(&Target::Ndjson) {
        Changes::Bodies
    } else {
        Changes::Refs
    };
    Ok(Plan { targets, changes })
}
