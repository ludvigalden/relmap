//! What a discovery becomes before it is used: the relations the map
//! declares laid over what was found, and every case checked against
//! the suite's scope, the tree and the names the map declares.

use crate::cases::{Fault, Origin, Rel, SuiteIndex};
use crate::enumerate::case_matches;
use crate::model::{Suite, Tests};
use crate::scope::Scope;
use crate::vet::is_glob;

/// What validation asks of the repository.
pub struct World<'a> {
    /// Whether a path names something: a file, a directory, a pattern
    /// with a match, or an input by `input:NAME`.
    pub exists: &'a dyn Fn(&str) -> bool,
    /// Whether a facet declares the tag.
    pub tag: &'a dyn Fn(&str) -> bool,
}

/// Lays the suite's declared relations over the cases found: what every
/// case carries, what each `relate` adds to the cases it matches, and
/// the providers a label's cases need. A `cases` pattern that matches
/// nothing leaves the suite not discovered: a renamed case must not
/// drop out of a label or an exclusion unseen.
pub fn declare(suite: &Suite, index: &mut SuiteIndex) {
    if !index.discovered() {
        return;
    }
    let declared = format!("declared:{}", suite.site);
    let mut unmatched: Vec<(String, String)> = Vec::new();
    for case in index.cases.values_mut() {
        for path in &suite.exercises {
            case.depend(Rel::Exercises, path, None, &declared);
        }
        for path in &suite.uses {
            case.depend(Rel::Uses, path, None, &declared);
        }
        case.requires.extend(suite.requires.iter().cloned());
        case.tags.extend(suite.tags.iter().cloned());
    }
    for relate in &suite.relates {
        let mut matched = false;
        for case in index
            .cases
            .values_mut()
            .filter(|case| case_matches(&relate.cases, &case.id))
        {
            matched = true;
            for path in &relate.exercises {
                case.depend(Rel::Exercises, path, None, &declared);
            }
            for path in &relate.uses {
                case.depend(Rel::Uses, path, None, &declared);
            }
            for path in &relate.binds {
                case.depend(Rel::Binds, path, None, &declared);
            }
            case.requires.extend(relate.requires.iter().cloned());
            case.tags.extend(relate.tags.iter().cloned());
        }
        if !matched {
            unmatched.push(("relate".to_owned(), relate.cases.clone()));
        }
    }
    for label in &suite.labels {
        for pattern in &label.cases {
            let mut matched = false;
            for case in index
                .cases
                .values_mut()
                .filter(|case| case_matches(pattern, &case.id))
            {
                matched = true;
                case.requires.extend(label.requires.iter().cloned());
            }
            if !matched {
                unmatched.push((format!("label {}", label.name), pattern.clone()));
            }
        }
    }
    for exclude in &suite.excludes {
        for pattern in &exclude.cases {
            if !index.cases.keys().any(|id| case_matches(pattern, id)) {
                unmatched.push((format!("exclude \"{}\"", exclude.reason), pattern.clone()));
            }
        }
    }
    for (what, pattern) in unmatched {
        index.fault(
            Fault::Unmatched,
            None,
            format!(
                "{what} of {} names cases \"{pattern}\", which match no case",
                suite.name
            ),
        );
    }
}

/// Checks every case of a discovered suite: its dependencies lie in the
/// suite's scope and name something, its tags, providers and state
/// scopes are declared, and it is defined under a root. A case that
/// fails one is undecided; the others stand.
pub fn validate(
    tests: &Tests,
    suite: &Suite,
    scope: &Scope,
    world: &World<'_>,
    index: &mut SuiteIndex,
) {
    if !index.discovered() {
        return;
    }
    let mut problems: Vec<(Fault, String, String)> = Vec::new();
    for case in index.cases.values() {
        let reference = format!("{}::{}", suite.name, case.id);
        if case.origin == Origin::Committed
            && !suite
                .roots
                .iter()
                .any(|root| run_model::glob::under(&case.at, root))
        {
            problems.push((
                Fault::Misplaced,
                case.id.clone(),
                format!(
                    "{reference} is defined at {}, which lies under no root of the suite",
                    case.at
                ),
            ));
        }
        for dep in &case.deps {
            // What the map itself declares is vetted where it is
            // written; what discovery reports is checked here.
            if dep.source.starts_with("declared:") {
                continue;
            }
            if !scope.holds(&dep.path) {
                problems.push((
                    Fault::OutsideScope,
                    case.id.clone(),
                    format!(
                        "{reference} {} {}, which lies outside the scope of {}; widen the action's inputs or attach",
                        dep.rel.as_str(),
                        dep.path,
                        suite.name
                    ),
                ));
            } else if !(world.exists)(&dep.path) {
                let what = if is_glob(&dep.path) {
                    "which matches nothing in the repository"
                } else {
                    "which names nothing in the repository"
                };
                problems.push((
                    Fault::Dangling,
                    case.id.clone(),
                    format!("{reference} {} {}, {what}", dep.rel.as_str(), dep.path),
                ));
            }
        }
        for tag in &case.tags {
            if !(world.tag)(tag) {
                problems.push((
                    Fault::Undeclared,
                    case.id.clone(),
                    format!("{reference} names tag {tag}, which nothing declares"),
                ));
            }
        }
        for provider in &case.requires {
            if !tests.providers.contains_key(provider) {
                problems.push((
                    Fault::Undeclared,
                    case.id.clone(),
                    format!("{reference} names provider {provider}, which nothing declares"),
                ));
            }
        }
        for scope_name in case.state.keys() {
            let declared = case.requires.iter().any(|provider| {
                tests
                    .provider_chain(provider)
                    .iter()
                    .any(|provider| provider.share(scope_name).is_some())
            });
            if !declared {
                problems.push((
                    Fault::Undeclared,
                    case.id.clone(),
                    format!(
                        "{reference} names state scope {scope_name}, which nothing it requires declares"
                    ),
                ));
            }
        }
    }
    problems.sort();
    problems.dedup();
    for (fault, case, message) in problems {
        index.fault(fault, Some(&case), message);
    }
}

/// Whether the suite's standing exclusions leave none of its cases.
pub fn all_excluded(suite: &Suite, index: &SuiteIndex) -> bool {
    index.discovered()
        && !index.cases.is_empty()
        && index.cases.keys().all(|id| {
            suite
                .excludes
                .iter()
                .flat_map(|exclude| &exclude.cases)
                .any(|pattern| case_matches(pattern, id))
        })
}
