//! Per-version records of each release and member; what CD must do
//! with each latest version; the version a build presents; and what
//! each line has released on each channel.

mod ancestry;
mod basis;
pub mod commitment;
pub mod decide;
pub mod deploy;
mod derive;
mod desired;
mod identity;
mod pin;
mod presented;
mod state;
mod write;

pub use ancestry::{Ancestry, AncestryError, read_ancestry};
pub use basis::{Basis, bump_basis};
pub use derive::{ChangeEntry, Derived, Inputs, Problem, Reason, Record, derive};
pub use desired::{Delivery, Desired, DesiredInputs, artifact_build, desired, desired_with_yanked};
pub use pin::{LEGACY_PINS_DIR, PINS_DIR, Pin, Pins, VersionFile, file_of, files as version_files};
pub use presented::{
    Base, ChannelError, DEFAULT_CHANNEL, Legs, Marker, Presented, Source, base, channel, marker,
};
pub use state::{ReleaseState, owned_by, walk_current};

/// The record shape's version.
pub const SCHEMA: u32 = 1;

/// The `rebuilt_at_reason` of a record whose changes end in more than
/// one commit, none an ancestor of the others.
pub const DIVERGENT_HEADS: &str = "divergent-heads";
