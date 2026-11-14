//! The run half of a map, as data, and the pure core of the run engine.
//!
//! [`Declarations`] holds the tools, parsers and actions the map and the
//! libraries it imports declare, which of them are in effect, and what
//! each is once every `configure` is laid over it; [`vet`] checks them.
//! [`convert`] turns them into the plain structs of [`model`], and
//! [`mapped`] shows the map's index through the [`index::Index`] trait.
//!
//! From there on nothing knows how a declaration was written down: the
//! core turns request paths into a scope ([`scope`]) and a verb plus
//! scope into a plan of tasks with expanded argv ([`plan`]), interprets
//! a finished task's output bytes into findings and test records
//! ([`parse`], [`outcome`]), decides what gates withhold ([`gate`]) and
//! what a write form may write ([`fix`]), and derives the verdict of a
//! run and its records ([`verdict`], [`record`], [`render`]).
//!
//! Nothing here spawns a process or knows a tool.

pub mod choice;
pub mod codes;
pub mod commits;
pub mod convert;
mod declared;
pub mod expand;
pub mod fix;
pub mod gate;
pub mod gitfiles;
pub mod glob;
pub mod index;
pub mod mapped;
pub mod model;
pub mod outcome;
pub mod owned;
pub mod parse;
pub mod plan;
pub mod record;
pub mod render;
pub mod scope;
pub mod secret;
pub mod status;
pub mod verdict;
mod vet;
pub mod work;

pub use declared::{
    Declarations, Declared, EffectiveAction, EffectiveTool, Layer, State, local_name, namespace_of,
};
pub use vet::vet;
