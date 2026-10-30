//! Per-version records: per release and releasable member, the changes
//! reaching it with their commits, heads, reason, bump, identity and
//! version file; and what CD must do with each latest version.

mod ancestry;
mod basis;
pub mod decide;
mod derive;
mod identity;
mod pin;
mod write;

pub use ancestry::{Ancestry, AncestryError, read_ancestry};
pub use basis::{Basis, bump_basis};
pub use derive::{ChangeEntry, Derived, Inputs, Problem, Reason, Record, derive};
pub use pin::{PINS_DIR, Pin, Pins};

/// The record shape's version.
pub const SCHEMA: u32 = 1;

/// The `rebuilt_at_reason` of a record whose changes end in more than
/// one commit, none an ancestor of the others.
pub const DIVERGENT_HEADS: &str = "divergent-heads";
