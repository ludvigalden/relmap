//! The `committed-tests` policy, `tests allow` exceptions and the test
//! names a change adds. Test code is what work tests are found by
//! ([`crate::work::test_names`]). Pure: the caller reads git and the tree.

use std::collections::BTreeSet;

use map_kdl::types::Policy;
use map_model::{Catalog, Finding, Index, Site};

use crate::declared::{Declarations, Layer};
use crate::glob::{Glob, under};
use crate::policy::{Stated, conflicts, stated, written};
use crate::work::{TEST_TAG, WorkSpec};

/// How much of the committed test code `relmap check` refuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// Nothing: the repository does not follow the convention.
    Allow,
    /// What the change being checked adds. The default.
    #[default]
    Changed,
    /// Test code in any tracked file.
    Strict,
}

impl Mode {
    /// The mode as the map spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Allow => "allow",
            Mode::Changed => "changed",
            Mode::Strict => "strict",
        }
    }
}

fn read_mode(policy: &Policy) -> Option<Mode> {
    policy.committed_tests.map(|mode| match mode {
        map_kdl::types::CommittedTests::Allow => Mode::Allow,
        map_kdl::types::CommittedTests::Changed => Mode::Changed,
        map_kdl::types::CommittedTests::Strict => Mode::Strict,
    })
}

/// The committed map's line alone, whatever a local document says.
fn committed_mode(declared: &Declarations) -> (Mode, Option<&Site>) {
    written(declared, read_mode)
        .find(|(layer, _, _)| *layer != Layer::Local)
        .map_or((Mode::default(), None), |(_, mode, site)| {
            (mode, Some(site))
        })
}

/// The `committed-tests` line in effect: the committed map's, or a
/// local document's where that one is stricter. A local line never
/// loosens the rule: an opt-out nobody else can see is not a deliberate
/// one.
pub fn mode(declared: &Declarations) -> Stated<Mode> {
    let (committed, site) = committed_mode(declared);
    let local = stated(declared, read_mode);
    if local.value > committed {
        local
    } else {
        Stated {
            value: committed,
            site: site.cloned(),
        }
    }
}

/// The committed map holds the whole tree to no committed test code
/// (`committed-tests strict`) and makes no exception to it: a test
/// action that runs no suite can find no committed test to run. A
/// local document's line counts for nothing here: what a repository's
/// test run may conclude from the policy is the committed map's to say.
pub fn holds_none(declared: &Declarations) -> bool {
    committed_mode(declared).0 == Mode::Strict && exceptions(declared).is_empty()
}

/// What a `tests allow` line names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// Path patterns: the narrowest form.
    Paths(Vec<String>),
    /// A language (the library that declares the file's class) or a
    /// unit kind.
    Kind(String),
    /// One unit, by its root.
    Unit(String),
}

/// One exception in force: committed test code it covers is left alone,
/// and every `relmap check` lists it.
#[derive(Clone, Debug)]
pub struct Exception {
    pub form: Form,
    pub reason: String,
    pub site: Site,
    globs: Vec<Glob>,
}

impl Exception {
    fn new(form: Form, reason: String, site: Site) -> Exception {
        let globs = match &form {
            Form::Paths(patterns) => patterns.iter().map(|pattern| Glob::new(pattern)).collect(),
            _ => Vec::new(),
        };
        Exception {
            form,
            reason,
            site,
            globs,
        }
    }

    /// The form as a summary names it.
    pub fn form_name(&self) -> &'static str {
        match self.form {
            Form::Paths(_) => "path",
            Form::Kind(_) => "kind",
            Form::Unit(_) => "unit",
        }
    }

    /// What the exception names, as written.
    pub fn target(&self) -> String {
        match &self.form {
            Form::Paths(patterns) => patterns.join(" "),
            Form::Kind(kind) => kind.clone(),
            Form::Unit(unit) => unit.clone(),
        }
    }

    /// Whether the exception covers the file.
    pub fn covers(&self, subject: &Subject<'_>) -> bool {
        match &self.form {
            Form::Paths(patterns) => {
                self.globs.iter().any(|glob| glob.matches(subject.path))
                    || patterns
                        .iter()
                        .any(|plain| !plain.contains(['*', '?', '[']) && under(subject.path, plain))
            }
            Form::Kind(kind) => {
                subject.language == Some(kind.as_str())
                    || subject.units.iter().any(|(held, _)| held == kind)
            }
            Form::Unit(unit) => subject.units.iter().any(|(_, root)| root == unit),
        }
    }
}

/// Why a `tests allow` line cannot be an exception as written.
fn misshapen(allow: &map_kdl::types::TestsAllow) -> Option<&'static str> {
    let forms = usize::from(!allow.globs.is_empty())
        + usize::from(allow.kind.is_some())
        + usize::from(allow.unit.is_some());
    match forms {
        0 => Some("names nothing: write path patterns, kind=KIND or unit=\"PATH\""),
        1 => None,
        _ => Some("names more than one of path patterns, kind= and unit=: write one line for each"),
    }
}

/// The exceptions in force: the well-formed `tests allow` lines of the
/// committed map, in the order read. One under `map.local/` is no
/// exception; `vet map` refuses it.
pub fn exceptions(declared: &Declarations) -> Vec<Exception> {
    declared
        .tests_allow()
        .filter(|(layer, allow)| *layer != Layer::Local && misshapen(&allow.value).is_none())
        .map(|(_, allow)| {
            let value = &allow.value;
            let form = if let Some(kind) = &value.kind {
                Form::Kind(kind.as_str().to_owned())
            } else if let Some(unit) = &value.unit {
                Form::Unit(unit.as_str().to_owned())
            } else {
                Form::Paths(value.globs.clone())
            };
            Exception::new(form, value.reason.as_str().to_owned(), allow.site.clone())
        })
        .collect()
}

/// What the map says of one file the rule looks at.
#[derive(Clone, Debug)]
pub struct Subject<'a> {
    pub path: &'a str,
    pub class: Option<&'a str>,
    /// Whether the class carries the test tag.
    pub tagged: bool,
    /// The library that declares the class.
    pub language: Option<&'a str>,
    /// The nearest unit of each kind at or above the file: kind, root.
    pub units: Vec<(&'a str, &'a str)>,
}

impl<'a> Subject<'a> {
    /// The file at `path` of the index; `None` for a path the map does
    /// not hold (outside every area, excluded, or ignored by git).
    pub fn of(index: &'a Index, catalog: &'a Catalog, path: &'a str) -> Option<Subject<'a>> {
        let file = index.file(path)?;
        let class = file.class.as_deref();
        Some(Subject {
            path,
            class,
            tagged: file.tags.contains(TEST_TAG),
            language: class.and_then(|class| catalog.class_language(class)),
            units: file
                .units
                .iter()
                .map(|(kind, root)| (kind.as_str(), root.as_str()))
                .collect(),
        })
    }

    /// The test names the work blocks of `specs` find in the file's
    /// `text`.
    pub fn names<'s>(
        &self,
        text: &str,
        specs: impl IntoIterator<Item = &'s WorkSpec>,
    ) -> Vec<String> {
        crate::work::test_names(self.class, self.tagged, text, specs)
    }

    /// Whether the file is test code: its class carries the test tag,
    /// or a test name was found in it.
    pub fn is_test_code(&self, names: &[String]) -> bool {
        self.tagged || !names.is_empty()
    }
}

/// What a change does to the test names of a file that existed before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No name the file did not hold before: its tests are earlier ones.
    Earlier,
    /// As many names went as came: taken for renamed tests, since a
    /// rename cannot be told from a swap.
    Renamed(Vec<String>),
    /// The names the change adds.
    Added(Vec<String>),
}

/// Compares the names found in a file's earlier content with those
/// found now.
pub fn judge(before: &[String], now: &[String]) -> Verdict {
    let added: Vec<String> = now
        .iter()
        .filter(|name| !before.contains(name))
        .cloned()
        .collect();
    let removed = before.iter().filter(|name| !now.contains(name)).count();
    if added.is_empty() {
        Verdict::Earlier
    } else if added.len() == removed {
        Verdict::Renamed(added)
    } else {
        Verdict::Added(added)
    }
}

/// Names as a finding lists them: the first few, then how many more.
pub fn listed(names: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut shown = names
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        shown.push_str(&format!(" and {} more", names.len() - SHOWN));
    }
    shown
}

/// The languages in use that the rule cannot see into: a library whose
/// classes claim code of the repository, none of whose classes carries
/// the test tag and none of which a test action's `test-names` reads.
/// The base library is no language: what it classes (scripts, markup)
/// has no tests of its own to look for.
pub fn unchecked<'s>(
    index: &Index,
    catalog: &Catalog,
    specs: impl IntoIterator<Item = &'s WorkSpec>,
) -> Vec<String> {
    const CODE_TAG: &str = "code";
    let named: BTreeSet<&str> = specs
        .into_iter()
        .flat_map(|spec| spec.test_names.iter())
        .filter_map(|names| names.class.as_deref())
        .filter_map(|class| catalog.class_profile(class))
        .collect();
    let tagged: BTreeSet<&str> = catalog
        .class_names()
        .filter(|class| catalog.class_tags(class).contains(TEST_TAG))
        .filter_map(|class| catalog.class_profile(class))
        .collect();
    let mut in_use: BTreeSet<&str> = BTreeSet::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for file in index.files() {
        let Some(class) = file.class.as_deref() else {
            continue;
        };
        if file.fixture || !file.tags.contains(CODE_TAG) || !seen.insert(class) {
            continue;
        }
        if let Some(language) = catalog.class_language(class)
            && !catalog.is_base_profile(language)
        {
            in_use.insert(language);
        }
    }
    in_use
        .into_iter()
        .filter(|language| !named.contains(language) && !tagged.contains(language))
        .map(str::to_owned)
        .collect()
}

/// What the schema cannot say about the policy line and the exceptions:
/// one line per layer, nothing loosened from `map.local/`, one form per
/// exception, and every exception naming something the repository
/// holds.
pub fn vet(declared: &Declarations, catalog: &Catalog, index: &Index) -> Vec<Finding> {
    let mut findings = Vec::new();
    conflicts(
        declared,
        "committed-tests",
        read_mode,
        |mode| mode.as_str(),
        &mut findings,
    );
    let (committed, _) = committed_mode(declared);
    for (layer, local, site) in written(declared, read_mode) {
        if layer == Layer::Local && local < committed {
            findings.push(Finding::new(
                &diagnostics::LOCAL_OVERRIDE,
                format!(
                    "policy committed-tests {} in map.local/ would loosen the rule ({}) on this machine alone; a local line may only tighten it",
                    local.as_str(),
                    committed.as_str()
                ),
                site.clone(),
            ));
        }
    }
    for (layer, allow) in declared.tests_allow() {
        if layer == Layer::Local {
            findings.push(Finding::new(
                &diagnostics::LOCAL_OVERRIDE,
                "tests allow in map.local/ would excuse committed test code on this machine alone; declare it in a committed map document".to_owned(),
                allow.site.clone(),
            ));
            continue;
        }
        if let Some(why) = misshapen(&allow.value) {
            findings.push(Finding::new(
                &diagnostics::TESTS_ALLOW_SHAPE,
                format!("tests allow {why}"),
                allow.site.clone(),
            ));
        }
    }
    for exception in exceptions(declared) {
        let matched = match &exception.form {
            Form::Paths(_) => index.files().any(|file| {
                Subject::of(index, catalog, &file.path)
                    .is_some_and(|subject| exception.covers(&subject))
            }),
            Form::Kind(kind) => {
                let known = catalog.profiles().any(|profile| profile == kind)
                    || catalog.kind_names().any(|name| name == kind);
                if !known {
                    findings.push(Finding::new(
                        &diagnostics::TESTS_ALLOW_SHAPE,
                        format!(
                            "tests allow kind={kind} names no language library and no unit kind"
                        ),
                        exception.site.clone(),
                    ));
                    continue;
                }
                index.files().any(|file| {
                    file.class
                        .as_deref()
                        .and_then(|class| catalog.class_language(class))
                        == Some(kind.as_str())
                        || file.units.contains_key(kind)
                })
            }
            Form::Unit(unit) => index.unit(unit).is_some(),
        };
        if !matched {
            let what = match &exception.form {
                Form::Paths(patterns) => format!(
                    "{} matches no file of the map",
                    patterns
                        .iter()
                        .map(|pattern| format!("\"{pattern}\""))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                Form::Kind(kind) => {
                    format!("kind={kind} matches no file and no unit of the repository")
                }
                Form::Unit(unit) => format!("unit=\"{unit}\" names no unit of the repository"),
            };
            findings.push(Finding::new(
                &diagnostics::TESTS_ALLOW_UNMATCHED,
                format!("tests allow {what}; an exception that excuses nothing is removed"),
                exception.site.clone(),
            ));
        }
    }
    findings
}
