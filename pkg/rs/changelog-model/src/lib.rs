//! The changelog engine: dated families indexed in parallel, release
//! and rewrite indexes, refs resolved through rewrites, the settled
//! configuration, coverage and exemptions, links, hook git calls, and
//! remote tags read without fetching.

mod config;
mod consistency;
mod coverage;
mod declared;
mod exempt;
mod facts;
mod history;
mod index;
mod introduced;
mod latest;
mod links;
mod locks;
mod placement;
mod problem;
mod range;
mod reading;
mod releases;
mod remote;
mod resolve;
mod rewrites;
mod version;
mod walk;
mod worktree;

pub use config::{Setting, Settled, settle};
pub use consistency::{SameCommit, same_commit_code, same_commit_staged, touches_warnings};
pub use coverage::{
    Boundaries, BoundaryRow, Commit, InScope, Inputs, NO_LINE, Outcome, Report, UncoveredRow,
    Verdict, WHOLE_HISTORY, boundaries, candidates, candidates_from, report, report_from,
    stamps_release,
};
pub use declared::{ConfigProblem, Declared, declared};
pub use exempt::{CLEAN_MERGE, EXEMPT_COMMIT, Exemptions, clean_merge};
pub use facts::ChangeFacts;
pub use history::{Changed, Merge, changed, clean_merges, tree_blobs, tree_files, tree_text};
pub use index::{Entry, Families, Family, Identity, Index, IndexError, Phase, index, index_locked};
pub use introduced::{Introduction, introduction};
pub use latest::{Fact, Target, Walk, scan, walk};
pub use links::{
    Anchor, Declares, Disposition, FrozenLimits, History, MapNames, Pinned, Reference,
    ReferenceKind, SealedRule, limits, links, resolves,
};
pub use locks::{LockUse, Passed};
pub use placement::{Misfiled, calendar_day, dated, misfiled, placement};
pub use problem::Problem;
pub use reading::{ReadingError, read, read_index};
pub use releases::{Carry, Release, Releases, releases, releases_with};
pub use remote::{RemoteTag, TagObject, remote_tags, tag_objects};
pub use resolve::{
    GitError, Owner, Probe, Ref, ReleaseCommit, Resolution, Unresolved, Via, Walked, adders, after,
    last_touched, merge_bases, release_commits, resolve, resolve_declared, resolve_walking,
};
pub use rewrites::{
    Fallback, MAX_CHAIN, Replaced, Replacement, Rewrites, covers, rewrites, rewrites_with, unused,
};
pub use version::{Bump, Version, next_on};
pub use walk::documents;
pub use worktree::{Staged, commit_named, committer_dates, hooks_dir, repository, stage, staged};
