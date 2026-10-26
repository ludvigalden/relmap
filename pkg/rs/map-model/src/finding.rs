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
    pub(crate) fn new(path: String, position: Option<(u32, u32)>) -> Self {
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

/// How much a finding weighs: an error fails the run, a warning is
/// reported and never does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Level {
    Error,
    Warning,
}

/// One finding: the offending declaration's or file's site, and the
/// earlier declaration it conflicts with, when there is one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    site: Site,
    code: &'static str,
    message: String,
    earlier: Option<Site>,
    level: Level,
}

impl Finding {
    pub(crate) fn new(code: &'static str, message: String, site: Site) -> Self {
        Self {
            site,
            code,
            message,
            earlier: None,
            level: Level::Error,
        }
    }

    pub(crate) fn with_earlier(mut self, earlier: Site) -> Self {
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

    /// The stable code of the broken rule.
    pub fn code(&self) -> &'static str {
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
