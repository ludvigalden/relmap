//! Per-version records: per release and releasable member, the changes
//! reaching it with their commits, heads, reason, bump, identity and
//! version file; what CD must do with each latest version; and the
//! version a build presents.

mod ancestry;
mod basis;
pub mod decide;
mod derive;
mod identity;
mod pin;
mod presented;
mod write;

pub use ancestry::{Ancestry, AncestryError, read_ancestry};
pub use basis::{Basis, bump_basis};
pub use derive::{ChangeEntry, Derived, Inputs, Problem, Reason, Record, derive};
pub use pin::{LEGACY_PINS_DIR, PINS_DIR, Pin, Pins};
pub use presented::{
    Base, ChannelError, DEFAULT_CHANNEL, Legs, Marker, Presented, Source, base, channel, marker,
};

/// The record shape's version.
pub const SCHEMA: u32 = 1;

/// The `rebuilt_at_reason` of a record whose changes end in more than
/// one commit, none an ancestor of the others.
pub const DIVERGENT_HEADS: &str = "divergent-heads";
