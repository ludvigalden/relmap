//! The whole changelog read as one linked set, so identity and
//! reference checks span every document.

use std::path::Path;
use std::sync::Arc;

use changelog_proc::{
    CheckScope, DiagnosticRecord, ItemKind, Layered, ReadError, ReadOptions, Reading, Source,
};
use kdlith_engine::Definition;

use crate::index::Index;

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

/// Read every document of `index` as [`read`] reads `paths`: a document
/// a lock served is read from the lock's text, every other from its
/// file, each shown under its file's path. With no document served from
/// a lock this is exactly [`read`] over the index's paths.
pub fn read_index(
    definition: &Definition,
    options: ReadOptions,
    index: &Index,
) -> Result<Reading<ItemKind>, ReadingError> {
    let paths = index.paths();
    if !index.served() {
        return read(definition, options, &paths);
    }
    let mut sources = Vec::with_capacity(paths.len());
    for path in &paths {
        let text = match index.held(path) {
            Some(text) => text.to_owned(),
            // A file the reader must report on as it would is read from
            // disk instead, the whole set with it.
            None => match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(_) => return read(definition, options, &paths),
            },
        };
        sources.push(Source::new(path.display().to_string(), text));
    }
    changelog_proc::reader(definition)
        .map_err(ReadingError::Reader)?
        .with_options(options)
        .with_contribution_resolver(Arc::new(Layered))
        .link(CheckScope::Complete)
        .collect_sources(&sources)
        .map_err(ReadingError::Read)
}
