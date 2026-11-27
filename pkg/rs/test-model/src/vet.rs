//! Test-layer rules beyond the schema: one test action per suite, known
//! providers and tags, `select` within what the engine can do, and no
//! change to a committed suite from `map.local/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use map_kdl::types::{ActionKind, ScopeLevel};
use map_model::{Catalog, Finding, Index, Site};
use run_model::{Declarations, Layer, namespace_of};

use crate::model::{Share, Suite, Tests, Unit};
use crate::read::{Shape, ShapeOf};

/// The placeholders through which a suite-bound action is handed its
/// cases.
pub const CASE_PLACEHOLDERS: &[&str] = &["cases", "cases.file"];

/// Whether an argument names the placeholder `name` on its own or
/// inside other text.
fn names(argument: &str, name: &str) -> bool {
    argument.contains(&format!("{{{name}}}"))
}

struct Vet<'a> {
    declared: &'a Declarations,
    catalog: &'a Catalog,
    index: &'a Index,
    root: &'a Path,
    tests: &'a Tests,
    findings: Vec<Finding>,
}

/// Whether a pattern holds a wildcard: a path that does is matched
/// against the tree, one that does not names one file or directory.
pub(crate) fn is_glob(pattern: &str) -> bool {
    pattern.contains(['*', '?', '['])
}

impl Vet<'_> {
    fn report(&mut self, code: &'static diagnostics::Code, message: String, site: &Site) {
        self.findings
            .push(Finding::new(code, message, site.clone()));
    }

    fn shapes(&mut self, shapes: &[Shape]) {
        for shape in shapes {
            let code = match shape.of {
                ShapeOf::Suite => &diagnostics::SUITE_SHAPE,
                ShapeOf::Provider => &diagnostics::TEST_PROVIDER_SHAPE,
                ShapeOf::DiscoverInputs => &diagnostics::DISCOVER_INPUTS_EMPTY,
                ShapeOf::DiscoverPlaceholder => &diagnostics::DISCOVER_PLACEHOLDER,
                ShapeOf::Exclusive => &diagnostics::EXCLUSIVE_SHAPE,
            };
            self.report(code, shape.message.clone(), &shape.site);
        }
    }

    /// Nothing of the test layer is declared under `map.local/`.
    fn layers(&mut self) {
        let declared = self.declared;
        for (name, layer, suite) in declared.suites() {
            if layer == Layer::Local {
                self.report(
                    &diagnostics::LOCAL_SUITE,
                    format!(
                        "suite {name} is declared in map.local/; the test layer is the same on every machine, so it belongs to a committed map document"
                    ),
                    &suite.site,
                );
            }
        }
        for (name, layer, provider) in declared.providers() {
            if layer == Layer::Local {
                self.report(
                    &diagnostics::LOCAL_SUITE,
                    format!(
                        "provider {name} is declared in map.local/; the test layer is the same on every machine, so it belongs to a committed map document"
                    ),
                    &provider.site,
                );
            }
        }
        for (layer, untested) in declared.untested() {
            if layer == Layer::Local {
                self.report(
                    &diagnostics::LOCAL_OVERRIDE,
                    "untested in map.local/ would excuse changed paths on this machine alone; declare it in a committed map document".to_owned(),
                    &untested.site,
                );
            }
        }
    }

    /// The binding of each suite to its action.
    fn bindings(&mut self) {
        let declared = self.declared;
        let mut bound: BTreeMap<&str, (&str, &Site)> = BTreeMap::new();
        for (name, _, suite) in declared.suites() {
            let action = suite.value.action.as_str();
            let site = &suite.site;
            if let Some((first, earlier)) = bound.get(action) {
                self.findings.push(
                    Finding::new(
                        &diagnostics::SUITE_ACTION_SHARED,
                        format!(
                            "suites {first} and {name} both bind {action}; an action is bound by at most one suite"
                        ),
                        site.clone(),
                    )
                    .with_earlier((*earlier).clone()),
                );
            } else {
                bound.insert(action, (name, site));
            }
            let Some(effective) = declared.action(action) else {
                self.report(
                    &diagnostics::SUITE_ACTION_MISSING,
                    format!("suite {name} binds {action}, which no document declares"),
                    site,
                );
                continue;
            };
            let kind = effective.action.kind;
            if kind != ActionKind::Test {
                self.report(
                    &diagnostics::SUITE_ACTION_NOT_TEST,
                    format!(
                        "suite {name} binds {action}, an action of kind {}; a suite binds a test action",
                        kind.member()
                    ),
                    site,
                );
                continue;
            }
            let level = effective.action.on.level;
            if level != ScopeLevel::Repo {
                self.report(
                    &diagnostics::SUITE_ACTION_NOT_REPO,
                    format!(
                        "suite {name} binds {action}, which runs on {}; a suite binds an action on repo, whose findings are never filtered to a request",
                        level.member()
                    ),
                    site,
                );
                continue;
            }
            let Some(read) = self.tests.suites.get(name) else {
                continue;
            };
            let argv: Vec<&str> = effective
                .action
                .run
                .iter()
                .chain(&effective.action.check)
                .flat_map(|form| {
                    std::iter::once(form.program.as_str())
                        .chain(form.args.iter().map(|arg| arg.as_str()))
                })
                .chain(effective.action.args.iter().flat_map(|group| {
                    group
                        .args
                        .iter()
                        .map(|arg| arg.as_str())
                        .collect::<Vec<_>>()
                }))
                .collect();
            let hands = argv.iter().any(|argument| {
                CASE_PLACEHOLDERS
                    .iter()
                    .any(|placeholder| names(argument, placeholder))
            });
            match read.select.unit {
                Unit::Case | Unit::Group if !hands => self.report(
                    &diagnostics::SUITE_SELECT_WITHOUT_PLACEHOLDER,
                    format!(
                        "suite {name} selects by {}, and the run form of {action} names neither {{cases}} nor {{cases.file}}",
                        read.select.unit.as_str()
                    ),
                    site,
                ),
                Unit::Suite if hands => self.report(
                    &diagnostics::SUITE_SHAPE,
                    format!(
                        "suite {name} selects by suite, which hands its engine nothing, and {action} names {{cases}} or {{cases.file}}; say select case or select group, or drop the placeholder"
                    ),
                    site,
                ),
                _ => {}
            }
        }
    }

    /// Every provider and tag a suite names is declared.
    fn names(&mut self) {
        let declared = self.declared;
        for (name, _, suite) in declared.suites() {
            let Some(read) = self.tests.suites.get(name) else {
                continue;
            };
            let site = &suite.site;
            for provider in read.named_providers() {
                if !self.tests.providers.contains_key(provider) {
                    self.report(
                        &diagnostics::PROVIDER_UNDECLARED,
                        format!(
                            "suite {name} names provider {provider}, which no document declares"
                        ),
                        site,
                    );
                }
            }
            let tags: BTreeSet<&str> = read
                .tags
                .iter()
                .chain(read.relates.iter().flat_map(|relate| &relate.tags))
                .map(String::as_str)
                .collect();
            for tag in tags {
                if !self.catalog.has_tag(tag) {
                    self.report(
                        &diagnostics::TAG_UNDECLARED,
                        format!("suite {name} names tag {tag}, which no facet declares"),
                        site,
                    );
                }
            }
        }
        for (name, _, provider) in declared.providers() {
            let Some(read) = self.tests.providers.get(name) else {
                continue;
            };
            for need in &read.needs {
                if !self.tests.providers.contains_key(need) {
                    self.report(
                        &diagnostics::PROVIDER_UNDECLARED,
                        format!(
                            "provider {name} names provider {need}, which no document declares"
                        ),
                        &provider.site,
                    );
                }
            }
        }
    }

    /// Whether a declared relation's path names something: an input by
    /// `input:NAME`, or a file or directory of the repository.
    fn exists(&self, path: &str) -> bool {
        match path.strip_prefix("input:") {
            Some(input) => self.index.input(input).is_some(),
            None => {
                self.index.unit(path).is_some()
                    || self.index.file(path).is_some()
                    || self.root.join(path).exists()
            }
        }
    }

    /// A relation a declaration writes without a wildcard names a path
    /// that exists: a mistyped unit would otherwise select nothing, in
    /// silence.
    fn relations(&mut self) {
        let declared = self.declared;
        for (name, _, suite) in declared.suites() {
            let Some(read) = self.tests.suites.get(name) else {
                continue;
            };
            let mut written: Vec<(&str, &str)> = Vec::new();
            let exercises = read
                .exercises
                .iter()
                .chain(read.relates.iter().flat_map(|relate| &relate.exercises));
            written.extend(exercises.map(|path| ("exercises", path.as_str())));
            let uses = read
                .uses
                .iter()
                .chain(read.relates.iter().flat_map(|relate| &relate.uses));
            written.extend(uses.map(|path| ("uses", path.as_str())));
            let binds = read.relates.iter().flat_map(|relate| &relate.binds);
            written.extend(binds.map(|path| ("binds", path.as_str())));
            written.extend(read.roots.iter().map(|path| ("root", path.as_str())));
            written.sort_unstable();
            written.dedup();
            for (relation, path) in written {
                if !is_glob(path) && !self.exists(path) {
                    self.report(
                        &diagnostics::RELATION_DANGLING,
                        format!(
                            "suite {name} declares {relation} \"{path}\", which names no file, directory or input of the repository"
                        ),
                        &suite.site,
                    );
                }
            }
        }
    }

    /// The `needs` of providers order them without a circle.
    fn cycles(&mut self) {
        let declared = self.declared;
        let mut reported: BTreeSet<Vec<String>> = BTreeSet::new();
        for (name, _, provider) in declared.providers() {
            let mut chain: Vec<String> = vec![name.to_owned()];
            if let Some(cycle) = self.cycle_from(&mut chain) {
                // One circle is reported once, at its first member.
                let mut members = cycle.clone();
                members.pop();
                members.sort();
                if cycle.first().map(String::as_str) == Some(name) && reported.insert(members) {
                    self.report(
                        &diagnostics::PROVIDER_CYCLE,
                        format!(
                            "providers need one another in a circle: {}",
                            cycle.join(" -> ")
                        ),
                        &provider.site,
                    );
                }
            }
        }
    }

    /// The circle a walk along `needs` from the end of `chain` closes at
    /// the chain's first member, if any.
    fn cycle_from(&self, chain: &mut Vec<String>) -> Option<Vec<String>> {
        let last = chain.last()?.clone();
        let provider = self.tests.providers.get(&last)?;
        for need in &provider.needs {
            if chain.first() == Some(need) {
                let mut cycle = chain.clone();
                cycle.push(need.clone());
                return Some(cycle);
            }
            if chain.contains(need) {
                continue;
            }
            chain.push(need.clone());
            if let Some(cycle) = self.cycle_from(chain) {
                return Some(cycle);
            }
            chain.pop();
        }
        None
    }

    /// What a suite that cannot be handed single cases must not ask.
    fn partitions(&mut self) {
        let declared = self.declared;
        for (name, _, suite) in declared.suites() {
            let Some(read) = self.tests.suites.get(name) else {
                continue;
            };
            if read.select.unit != Unit::Suite {
                continue;
            }
            for (what, need) in self.whole_only(read) {
                self.report(
                    &diagnostics::PARTITION_IMPOSSIBLE,
                    format!(
                        "suite {name} selects by suite, and {what} needs {need}; an engine that runs only the whole suite cannot honour it"
                    ),
                    &suite.site,
                );
            }
        }
    }

    /// The declarations of a suite that need its cases told apart.
    fn whole_only(&self, suite: &Suite) -> Vec<(String, &'static str)> {
        let mut out = Vec::new();
        for label in &suite.labels {
            out.push((
                format!("label {}", label.name),
                if label.solo {
                    "its cases run alone and left out of other runs"
                } else {
                    "its cases left out of other runs"
                },
            ));
        }
        for exclude in &suite.excludes {
            out.push((
                format!("exclude \"{}\"", exclude.reason),
                "its cases left out of every run",
            ));
        }
        for relate in &suite.relates {
            if !relate.requires.is_empty() {
                out.push((
                    format!("relate \"{}\"", relate.cases),
                    "cases with their own providers kept apart",
                ));
            }
        }
        for required in &suite.requires {
            for provider in self.tests.provider_chain(required) {
                for (scope, share) in &provider.states {
                    if *share != Share::Any {
                        out.push((
                            format!(
                                "state {scope} share={} of provider {}",
                                share.as_str(),
                                provider.name
                            ),
                            "cases with different tokens kept apart",
                        ));
                    }
                }
            }
        }
        out
    }

    /// An action's memory claim reads as one: a run that cannot tell
    /// what a task needs must not start it as if it needed nothing.
    fn memory(&mut self) {
        let declared = self.declared;
        for (name, action) in declared.actions() {
            if let Err(why) = run_model::providers::Memory::written(&action.value.memory, name) {
                self.report(
                    &diagnostics::MEMORY_SHAPE,
                    format!("action {name} declares {why}"),
                    &action.site,
                );
            }
        }
    }

    /// No local document changes a suite-bound action.
    fn overrides(&mut self) {
        let declared = self.declared;
        let bound: BTreeMap<&str, &str> = declared
            .suites()
            .map(|(name, _, suite)| (suite.value.action.as_str(), name))
            .collect();
        for (layer, configure) in declared.configures() {
            if layer != Layer::Local {
                continue;
            }
            let target = configure.value.target.as_str();
            for (action, suite) in &bound {
                if target == *action || target == namespace_of(action) {
                    self.report(
                        &diagnostics::LOCAL_OVERRIDE,
                        format!(
                            "configure {target} in map.local/ changes {action}, which suite {suite} binds; a committed suite runs the same on every machine"
                        ),
                        &configure.site,
                    );
                }
            }
        }
        for switch in declared.local_switches() {
            let target = switch.value.as_str();
            if let Some(suite) = bound.get(target) {
                self.report(
                    &diagnostics::LOCAL_OVERRIDE,
                    format!(
                        "a switch of {target} in map.local/ changes whether suite {suite} runs; a committed suite runs the same on every machine"
                    ),
                    &switch.site,
                );
            }
        }
    }
}

/// Every finding of the test layer's declarations: `tests` as read from
/// `declared`, with the `shapes` its reading reported, against the tags
/// of `catalog` and the files of `index` and of the tree under `root`.
pub fn vet(
    declared: &Declarations,
    catalog: &Catalog,
    index: &Index,
    root: &Path,
    tests: &Tests,
    shapes: &[Shape],
) -> Vec<Finding> {
    let mut vet = Vet {
        declared,
        catalog,
        index,
        root,
        tests,
        findings: Vec::new(),
    };
    vet.shapes(shapes);
    vet.layers();
    vet.bindings();
    vet.names();
    vet.relations();
    vet.cycles();
    vet.partitions();
    vet.memory();
    vet.overrides();
    vet.findings
}
