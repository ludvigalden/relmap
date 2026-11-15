//! The test layer of a map: suites, their cases, providers and the
//! relations of each case. A view beside the dependency graph that no
//! release decision reads. Nothing here spawns a process.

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
