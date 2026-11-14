//! A model-level finding: a rule the map schema cannot express,
//! reported at the declaration or file that breaks it.

/// Where a declaration was written: its document as the reading showed
/// it, and its 1-based line and column when known.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    path: String,
    position: Option<(u32, u32)>,
}

impl Site {
    /// A site in the document at `path`, at a 1-based line and column
    /// when known.
    pub fn new(path: String, position: Option<(u32, u32)>) -> Self {
        Self { path, position }
    }

    /// The document the declaration was read from.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The 1-based line and column of the declaration, when known.
    pub fn position(&self) -> Option<(u32, u32)> {
        self.position
    }
}

use diagnostics::Code;
pub use diagnostics::Level;

/// One finding: the offending declaration's or file's site, and the
/// earlier declaration it conflicts with, when there is one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    site: Site,
    code: &'static Code,
    message: String,
    earlier: Option<Site>,
    level: Level,
}

impl Finding {
    /// A finding of `code` at `site`, at the code's own level.
    pub fn new(code: &'static Code, message: String, site: Site) -> Self {
        Self {
            site,
            code,
            message,
            earlier: None,
            level: code.level(),
        }
    }

    /// The finding with the earlier declaration it conflicts with.
    pub fn with_earlier(mut self, earlier: Site) -> Self {
        self.earlier = Some(earlier);
        self
    }

    pub(crate) fn with_level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    /// Whether the finding fails the run.
    pub fn level(&self) -> Level {
        self.level
    }

    /// The registered code of the broken rule.
    pub fn code(&self) -> &'static Code {
        self.code
    }

    /// What is wrong, naming the offending values.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Where the offending declaration was written.
    pub fn site(&self) -> &Site {
        &self.site
    }

    /// The earlier declaration this one conflicts with.
    pub fn earlier(&self) -> Option<&Site> {
        self.earlier.as_ref()
    }
}
