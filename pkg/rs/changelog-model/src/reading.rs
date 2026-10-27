//! The whole changelog read as one linked set, so identity and
//! reference checks span every document.

use std::path::Path;
use std::sync::Arc;

use changelog_proc::{
    CheckScope, DiagnosticRecord, ItemKind, Layered, ReadError, ReadOptions, Reading,
};
use kdlith_engine::Definition;

/// Why a whole reading could not be made.
#[derive(Debug)]
#[non_exhaustive]
pub enum ReadingError {
    /// The reader does not conform to the schema.
    Reader(Vec<DiagnosticRecord>),
    /// The documents cannot be read.
    Read(ReadError),
}

/// Read `paths` through the changelog schema `definition` under
/// `options`, the configuration's layers settled and every reference
/// linked under complete scope. The reading carries its own
/// diagnostics and whether it failed.
pub fn read(
    definition: &Definition,
    options: ReadOptions,
    paths: &[&Path],
) -> Result<Reading<ItemKind>, ReadingError> {
    changelog_proc::reader(definition)
        .map_err(ReadingError::Reader)?
        .with_options(options)
        .with_contribution_resolver(Arc::new(Layered))
        .link(CheckScope::Complete)
        .collect(paths)
        .map_err(ReadingError::Read)
}
