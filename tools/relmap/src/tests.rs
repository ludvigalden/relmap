//! The test layer in the command layer: what discovery knows of each
//! suite without running anything, and `relmap list cases`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use map_model::{Catalog, Finding, Model, Tree};
use run_model::Declarations;
use run_model::glob::GlobSet;
use run_model::mapped::MapIndex;
use run_model::model::Decls;
use test_model::cases::{Source, SuiteIndex};
use test_model::{Scope, Suite, Tests, World};

use crate::Exit;
use crate::vet::{self, Mapped};

/// What the static side of discovery reads of one repository.
pub(crate) struct Statics<'a> {
    pub(crate) root: &'a Path,
    pub(crate) model: &'a Model,
    pub(crate) catalog: &'a Catalog,
    pub(crate) index: &'a map_model::Index,
    pub(crate) tests: &'a Tests,
    pub(crate) decls: &'a Decls,
}

impl Statics<'_> {
    /// The files under the suite's roots, as the walk of a root finds
    /// them: also inside what the map excludes.
    fn walked(&self, suite: &Suite) -> BTreeSet<String> {
        Tree::walk_roots(self.root, self.model, &suite.roots)
            .map(|tree| tree.files().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// Whether a dependency names something: an input, a pattern with a
    /// match among the indexed files or the files under the suite's
    /// roots, or a file or directory on disk.
    fn exists(&self, walked: &BTreeSet<String>, path: &str) -> bool {
        if let Some(input) = path.strip_prefix("input:") {
            return self.index.input(input).is_some();
        }
        if path.contains(['*', '?', '[']) {
            let pattern = GlobSet::new(&[path]);
            return self.index.files().any(|file| pattern.matches(&file.path))
                || walked.iter().any(|file| pattern.matches(file));
        }
        std::fs::symlink_metadata(self.root.join(path)).is_ok()
    }

    /// What is known of one suite with nothing run: its statically
    /// enumerated cases with the declared relations laid over them and
    /// every case checked; `coarse` where an engine would say more; not
    /// discovered where only an engine can say anything.
    pub(crate) fn index(&self, suite: &Suite) -> SuiteIndex {
        let walked = self.walked(suite);
        let read = |path: &str| std::fs::read_to_string(self.root.join(path)).ok();
        let mut index = test_model::enumerate(
            suite,
            &test_model::Walked {
                files: &walked,
                read: &read,
            },
        );
        if index.discovered() && suite.engine_discovery.is_some() {
            index.source = Some(Source::Coarse);
        }
        test_model::declare(suite, &mut index);
        let map_index = MapIndex::new(self.index, self.root);
        let scope = Scope::of(self.decls, &map_index, suite);
        let exists = |path: &str| self.exists(&walked, path);
        let tag = |name: &str| self.catalog.has_tag(name);
        test_model::validate(
            self.tests,
            suite,
            &scope,
            &World {
                exists: &exists,
                tag: &tag,
            },
            &mut index,
        );
        index
    }
}

/// What `vet map` finds in the cases relmap can enumerate itself: every
/// problem of a static discovery, and a suite whose exclusions leave it
/// nothing.
pub(crate) fn vet_findings(declared: &Declarations, statics: &Statics<'_>) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (name, suite) in &statics.tests.suites {
        if suite.enumerator.is_none() {
            continue;
        }
        let Some(site) = declared.suite(name).map(|suite| suite.site.clone()) else {
            continue;
        };
        let index = statics.index(suite);
        for problem in &index.problems {
            findings.push(Finding::new(
                problem.fault.code(),
                problem.message.clone(),
                site.clone(),
            ));
        }
        if test_model::all_excluded(suite, &index) {
            findings.push(Finding::new(
                &diagnostics::SUITE_ALL_EXCLUDED,
                format!(
                    "suite {name} excludes every case it holds; a suite that can never run proves nothing"
                ),
                site,
            ));
        }
    }
    findings
}

/// The static side of a mapped repository.
pub(crate) fn statics<'a>(mapped: &'a Mapped, root: &'a Path, decls: &'a Decls) -> Statics<'a> {
    Statics {
        root,
        model: &mapped.model,
        catalog: &mapped.catalog,
        index: &mapped.index,
        tests: &mapped.tests,
        decls,
    }
}

/// `relmap list cases [NS.SUITE]…`: one line per case relmap knows
/// without running anything, `suite NS.SUITE not-discovered` for a
/// suite only its engine can list, and every problem of a static
/// discovery on stderr.
pub(crate) fn list_cases(root: Option<PathBuf>, named: &[String]) -> Exit {
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    let mapped = match vet::classified(Some(root.clone())) {
        Ok(mapped) => mapped,
        Err(exit) => return exit,
    };
    let Ok(root) = root.canonicalize() else {
        return Exit::Usage;
    };
    let mut usage = false;
    for name in named {
        if !mapped.tests.suites.contains_key(name) {
            eprintln!(
                "{}",
                diagnostics::render(
                    diagnostics::Level::Error,
                    &diagnostics::SUITE_UNKNOWN,
                    &format!("no suite is named {name}"),
                    "the request",
                    None,
                )
            );
            usage = true;
        }
    }
    if usage {
        return Exit::Usage;
    }
    let decls = run_model::convert::decls(&mapped.declared);
    let statics = statics(&mapped, &root, &decls);
    let mut exit = Exit::Clean;
    for (name, suite) in &mapped.tests.suites {
        if !named.is_empty() && !named.contains(name) {
            continue;
        }
        let index = statics.index(suite);
        for problem in &index.problems {
            eprintln!(
                "{}",
                diagnostics::render(
                    diagnostics::Level::Error,
                    problem.fault.code(),
                    &problem.message,
                    &suite.site,
                    None,
                )
            );
            exit = Exit::Findings;
        }
        let Some(source) = index.source else {
            println!("suite {name} not-discovered");
            continue;
        };
        let unresolved = index.unresolved();
        for case in index.cases.values() {
            let paths = |rel| -> Vec<&str> {
                let mut paths: Vec<&str> = case.paths(rel).collect();
                paths.sort_unstable();
                paths
            };
            let tags: Vec<&str> = case.tags.iter().map(String::as_str).collect();
            let state = match unresolved.get(case.id.as_str()) {
                Some(why) => format!(" unresolved {why}"),
                None => String::new(),
            };
            println!(
                "case {} at {} source {} exercises [{}] uses [{}] tags [{}]{state}",
                index.reference(&case.id),
                case.at,
                source.as_str(),
                paths(test_model::cases::Rel::Exercises).join(" "),
                paths(test_model::cases::Rel::Uses).join(" "),
                tags.join(" "),
            );
        }
    }
    exit
}
