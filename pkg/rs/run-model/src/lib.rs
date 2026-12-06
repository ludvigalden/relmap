//! The run half of a map as data, and the pure run-engine core:
//! [`Declarations`] and [`vet`] read and check, [`plan`] makes tasks, and
//! [`outcome`], [`gate`] and [`verdict`] judge results. Nothing here
//! spawns a process or knows a tool.

pub mod cases;
pub mod choice;
pub mod codes;
pub mod comments;
pub mod commits;
pub mod committed;
pub mod convert;
mod declared;
pub mod expand;
pub mod expect;
pub mod fix;
pub mod gate;
pub mod gitfiles;
pub mod glob;
pub mod index;
pub mod mapped;
pub mod model;
pub mod op_item;
pub mod outcome;
pub mod owned;
pub mod parse;
pub mod plan;
pub mod policy;
pub mod providers;
pub mod record;
pub mod records;
pub mod render;
pub mod scan;
pub mod scope;
pub mod secret;
pub mod spans;
pub mod status;
pub mod verdict;
mod vet;
pub mod work;
pub mod workcases;

pub use declared::{
    Declarations, Declared, EffectiveAction, EffectiveTool, Layer, State, local_name, namespace_of,
};
pub use vet::{is_range, recipe_version, vet};
