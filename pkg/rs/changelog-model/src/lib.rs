//! The changelog engine: the dated families indexed in parallel, the
//! release and rewrite indexes, refs resolved through the rewrites,
//! the settled configuration, the coverage predicate and its
//! exemptions, and the links.

mod config;
mod consistency;
mod coverage;
mod declared;
mod exempt;
mod history;
mod index;
mod latest;
mod links;
mod problem;
mod reading;
mod releases;
mod resolve;
mod rewrites;
mod version;
mod walk;

pub use config::{Setting, Settled, settle};
pub use consistency::{SameCommit, same_commit_code, touches_warnings};
pub use coverage::{
    Boundaries, BoundaryRow, Commit, InScope, Inputs, NO_LINE, Outcome, Report, UncoveredRow,
    Verdict, WHOLE_HISTORY, boundaries, candidates, report, stamps_release,
};
pub use declared::{ConfigProblem, Declared, declared};
pub use exempt::{CLEAN_MERGE, Exemptions, clean_merge};
pub use history::{Changed, Merge, changed, clean_merges};
pub use index::{Entry, Families, Family, Identity, Index, IndexError, Phase, index};
pub use latest::{Fact, Target, Walk, scan, walk};
pub use links::{MapNames, limits, links};
pub use problem::Problem;
pub use reading::{ReadingError, read};
pub use releases::{Release, Releases, releases};
pub use resolve::{
    GitError, Owner, Probe, Ref, Resolution, Unresolved, Via, Walked, adders, resolve,
    resolve_walking,
};
pub use rewrites::{Fallback, MAX_CHAIN, Replaced, Replacement, Rewrites, rewrites, unused};
pub use version::{Bump, Version, next_on};
pub use walk::documents;
