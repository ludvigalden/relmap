//! The lines of the map's `policy` blocks the run verbs and the hooks
//! read. A line may be written once among the committed documents and
//! once under `map.local/`; the local one stands on that machine.

use map_kdl::types::Policy;
use map_model::{Finding, Site};

use crate::declared::{Declarations, Layer};

/// What the pre-commit hook's check duty runs of the tests the staged
/// paths select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HookTests {
    /// No test: the checks alone. The default, written or not.
    #[default]
    Never,
    /// The test actions the staged paths select, after the checks.
    Staged,
}

impl HookTests {
    /// The mode as the map spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            HookTests::Never => "never",
            HookTests::Staged => "staged",
        }
    }
}

/// What files of a `check` request no action in effect selects do to
/// its verdict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unchecked {
    /// They are counted and noted, and change nothing. The default:
    /// the absence of the line.
    #[default]
    Report,
    /// They withhold the verdict, each named.
    Withhold,
}

/// One policy line in effect: its value and where it is written, or
/// nowhere when the default stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated<T> {
    pub value: T,
    pub site: Option<Site>,
}

/// Each place a line is written, by layer, in the order read.
pub(crate) fn written<'a, T>(
    declared: &'a Declarations,
    read: impl Fn(&Policy) -> Option<T> + 'a,
) -> impl Iterator<Item = (Layer, T, &'a Site)> + 'a {
    declared
        .policies()
        .filter_map(move |(layer, policy)| Some((layer, read(&policy.value)?, &policy.site)))
}

/// The line in effect: the one of the highest layer, a local document's
/// over the committed map's; the first written within a layer.
pub(crate) fn stated<T: Default>(
    declared: &Declarations,
    read: impl Fn(&Policy) -> Option<T>,
) -> Stated<T> {
    let mut found: Option<(Layer, T, &Site)> = None;
    for (layer, value, site) in written(declared, read) {
        if found.as_ref().is_none_or(|(held, _, _)| layer > *held) {
            found = Some((layer, value, site));
        }
    }
    match found {
        Some((_, value, site)) => Stated {
            value,
            site: Some(site.clone()),
        },
        None => Stated {
            value: T::default(),
            site: None,
        },
    }
}

/// A line written twice in one layer with different values: nothing
/// says which of the two documents is meant.
pub(crate) fn conflicts<T: PartialEq>(
    declared: &Declarations,
    line: &str,
    read: impl Fn(&Policy) -> Option<T>,
    spelled: impl Fn(&T) -> &'static str,
    findings: &mut Vec<Finding>,
) {
    let mut first: Vec<(Layer, T, &Site)> = Vec::new();
    for (layer, value, site) in written(declared, read) {
        match first.iter().find(|(held, _, _)| *held == layer) {
            Some((_, earlier, at)) if *earlier != value => findings.push(
                Finding::new(
                    &diagnostics::POLICY_CONFLICT,
                    format!(
                        "policy {line} is written as {} here and as {} in another document of the same layer; keep one",
                        spelled(&value),
                        spelled(earlier)
                    ),
                    site.clone(),
                )
                .with_earlier((*at).clone()),
            ),
            Some(_) => {}
            None => first.push((layer, value, site)),
        }
    }
}

fn read_hook_tests(policy: &Policy) -> Option<HookTests> {
    policy.hook_tests.map(|mode| match mode {
        map_kdl::types::HookTests::Never => HookTests::Never,
        map_kdl::types::HookTests::Staged => HookTests::Staged,
    })
}

/// The `hook-tests` line in effect.
pub fn hook_tests(declared: &Declarations) -> Stated<HookTests> {
    stated(declared, read_hook_tests)
}

fn read_unchecked(policy: &Policy) -> Option<Unchecked> {
    policy.unchecked.map(|mode| match mode {
        map_kdl::types::Unchecked::Withhold => Unchecked::Withhold,
    })
}

/// The `unchecked` line in effect. Its one value only tightens the
/// check, so a line under `map.local/` stands like any other.
pub fn unchecked(declared: &Declarations) -> Stated<Unchecked> {
    stated(declared, read_unchecked)
}

/// What the schema cannot say about the policy lines.
pub fn vet(declared: &Declarations) -> Vec<Finding> {
    let mut findings = Vec::new();
    conflicts(
        declared,
        "hook-tests",
        read_hook_tests,
        |mode| mode.as_str(),
        &mut findings,
    );
    findings
}
