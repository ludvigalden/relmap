//! The run half of a map, as data: the tools, parsers and actions the
//! map and the libraries it imports declare, which of them are in
//! effect, and what each is once every `configure` is laid over it.
//! Nothing here spawns a process or reads a tool's output.

mod declared;
mod vet;

pub use declared::{
    Declarations, Declared, EffectiveAction, EffectiveTool, Layer, State, local_name, namespace_of,
};
pub use vet::vet;
