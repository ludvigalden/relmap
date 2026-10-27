//! A problem the engine finds in a changelog document, under a code of
//! the relmap registry.

use std::path::{Path, PathBuf};

use diagnostics::Code;

/// A document breaking a rule the schema leaves to relmap.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    path: PathBuf,
    code: &'static Code,
    message: String,
}

impl Problem {
    pub(crate) fn new(path: PathBuf, code: &'static Code, message: String) -> Self {
        Self {
            path,
            code,
            message,
        }
    }

    /// The document the problem is in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn code(&self) -> &'static Code {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}
