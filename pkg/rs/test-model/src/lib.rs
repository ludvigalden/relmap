//! The test layer of a map: suites bound to test actions, the cases
//! discovery finds in them, the providers they require, and the
//! relations that say what each case depends on. It is a view beside
//! the dependency graph: it reads the map's index and writes to nothing
//! a release decision reads. Nothing here spawns a process.

mod batch;
pub mod cases;
mod discovery;
mod enumerate;
pub mod listing;
pub mod model;
pub mod providers;
mod read;
mod scope;
pub mod select;
mod vet;

pub use batch::{Dispatch, partition};
pub use discovery::{World, all_excluded, declare, validate};
pub use enumerate::{Walked, WorkFound, case_matches, definition_dir, enumerate, enumerate_work};
pub use model::{
    Check, Claim, DepRule, EngineDiscovery, Enumerator, Exclusion, Label, LockScope, Provider,
    ProviderKind, Ref, Relate, Select, Share, Suite, Tests, Unit, Untested, Whole,
};
pub use read::{Shape, ShapeOf, read};
pub use scope::Scope;
pub use vet::{CASE_PLACEHOLDERS, vet};
