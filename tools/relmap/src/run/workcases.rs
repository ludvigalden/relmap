//! The work cases of a work run: what each suite's static enumerator
//! finds in the mirrored tree of every work-test directory named, the
//! refusal of a case that would pass for another, and the batches the
//! cases come to. Found afresh on every work run, before planning, from
//! the directories alone: nothing here is cached, and no committed run
//! reads any of it.

use std::collections::{BTreeMap, BTreeSet};

use run_exec::{CasesContext, SuiteContext};
use run_model::cases::SuiteRun;
use run_model::glob::{join, parent, under};
use run_model::model::{ActionKind, Ref};
use run_model::work::{PlaceMethod, Unrun, WorkFile, WorkIndex};
use run_model::workcases::{CaseSite, ORIGIN, WorkCases};
use test_model::cases::{Case, Knowledge, Source, SuiteIndex};
use test_model::{Dispatch, Enumerator, Suite, Unit, Walked};

use super::World;
use crate::discovery::{self, Cache};

/// What a work run's directories hold for the map's suites.
#[derive(Default)]
pub(crate) struct Found {
    pub(crate) cases: WorkCases,
    /// The batches of each suite-bound action that takes work cases.
    pub(crate) suites: BTreeMap<Ref, SuiteRun>,
    /// What the run reports of its cases; `None` where no suite of the
    /// map takes work cases.
    pub(crate) context: Option<CasesContext>,
}

/// One work case found: where it is defined, as a refusal names it,
/// and the work-test directory it lies in.
struct Held {
    case: Case,
    site: String,
    dir: String,
}

/// Whether the suite's action is a test action whose work block hands
/// work files to the engine where they lie.
fn has_block(world: &World, suite: &Suite) -> bool {
    world
        .decls
        .actions
        .get(&suite.action)
        .is_some_and(|resolved| {
            resolved.action.kind == ActionKind::Test
                && resolved.action.work.as_ref().is_some_and(|spec| {
                    spec.places
                        .iter()
                        .any(|rule| rule.method == PlaceMethod::Template)
                })
        })
}

/// Whether a mirrored path lies where the suite's cases are defined: in
/// the directory of a `lines` manifest, else under a root.
fn defines(suite: &Suite, mirror: &str) -> bool {
    match &suite.enumerator {
        Some(Enumerator::Lines { file, .. }) => parent(mirror) == parent(file),
        _ => suite
            .roots
            .iter()
            .any(|root| under(mirror, root) && mirror != root),
    }
}

/// One suite's work cases in one work-test directory, as definition
/// sites, and the files that should hold a case and hold none.
fn sites(
    suite: &Suite,
    dir: &str,
    files: &[&WorkFile],
    left: Option<&(Unrun, String)>,
    out: &mut WorkCases,
) -> Vec<Case> {
    let by_mirror: BTreeMap<&str, &WorkFile> = files
        .iter()
        .map(|file| (file.mirror.as_str(), *file))
        .collect();
    let mirrors: BTreeSet<String> = by_mirror
        .keys()
        .map(|mirror| (*mirror).to_owned())
        .collect();
    let read = |mirror: &str| by_mirror.get(mirror).map(|file| file.text.clone());
    let found = test_model::enumerate_work(
        suite,
        &Walked {
            files: &mirrors,
            read: &read,
        },
    );
    let mut by_site: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for case in &found.cases {
        by_site
            .entry(case.at.as_str())
            .or_default()
            .push(case.id.clone());
    }
    let mut held: BTreeSet<&str> = BTreeSet::new();
    for (at, ids) in by_site {
        let (path, parts): (String, Vec<String>) = match by_mirror.get(at) {
            Some(file) => (file.path.clone(), vec![file.path.clone()]),
            // A directory-shaped case: every file of the directory is
            // part of it.
            None => (
                join(dir, at),
                files
                    .iter()
                    .filter(|file| under(&file.mirror, at))
                    .map(|file| file.path.clone())
                    .collect(),
            ),
        };
        for file in files {
            if parts.contains(&file.path) {
                held.insert(file.mirror.as_str());
            }
        }
        out.sites.push(CaseSite {
            path,
            mirror: at.to_owned(),
            dir: dir.to_owned(),
            suite: suite.name.clone(),
            action: suite.action.clone(),
            ids,
            files: parts,
            left: left.cloned(),
        });
    }
    // Only a suite that takes work cases refuses a file for holding
    // none: where it takes none, the file is whatever else it is.
    if left.is_none() {
        let unread: BTreeMap<&str, &str> = found
            .unread
            .iter()
            .map(|(mirror, why)| (mirror.as_str(), why.as_str()))
            .collect();
        for file in files {
            if held.contains(file.mirror.as_str()) || !defines(suite, &file.mirror) {
                continue;
            }
            let detail = match unread.get(file.mirror.as_str()) {
                Some(why) => format!("no case of {} is read from it: {why}", suite.name),
                None => format!(
                    "it mirrors {}, where the cases of {} are defined, and the suite's discovery finds no case in it",
                    file.mirror, suite.name
                ),
            };
            out.strays
                .entry(file.path.clone())
                .or_insert((Unrun::NotACase, detail));
        }
    }
    found.cases
}

fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// Finds the work cases of the run's directories. The error is the
/// refusal of the run, one line per collision: a work case with the id
/// of a committed case of its suite, or of another work case of the
/// run, would be credited with a record that is not its own.
pub(crate) fn discover(
    world: &World,
    index: &WorkIndex,
    only: &[String],
) -> Result<Found, Vec<String>> {
    let mut found = Found::default();
    let tests = &world.mapped.tests;
    if tests.suites.is_empty() {
        return Ok(found);
    }
    let statics = crate::tests::statics(&world.mapped, &world.root, &world.decls);
    let cache = Cache::of(&world.root, &std::env::vars().collect());
    let mut collisions: Vec<String> = Vec::new();
    // Each case with where it is defined and the directory it lies in.
    let mut taken: Vec<(&Suite, BTreeMap<String, Held>)> = Vec::new();
    for suite in tests.suites.values() {
        if !world.decls.actions.contains_key(&suite.action) {
            continue;
        }
        let block = has_block(world, suite);
        // The engine must be handed the work cases and nothing else.
        let by_case = suite.select.unit == Unit::Case;
        let takes = block && by_case && suite.enumerator.is_some();
        found.cases.taken |= takes;
        if suite.enumerator.is_none() {
            // Only its engine lists its cases, and the engine is not
            // asked about work files: a file where they are defined is
            // said to be left, never passed over.
            if block && suite.engine_discovery.is_some() {
                for file in index
                    .files
                    .iter()
                    .filter(|file| defines(suite, &file.mirror))
                {
                    found.cases.strays.entry(file.path.clone()).or_insert((
                        Unrun::SuiteTakesNone,
                        format!(
                            "it mirrors {}, where the cases of {} are defined, and only the suite's engine lists them: work cases are found by a static enumerator",
                            file.mirror, suite.name
                        ),
                    ));
                }
            }
            continue;
        }
        let left = if !block {
            Some((
                Unrun::NoWorkBlock,
                format!(
                    "it is a case of {}, whose action {} has no work block that takes cases",
                    suite.name, suite.action
                ),
            ))
        } else if !by_case {
            Some((
                Unrun::SuiteTakesNone,
                format!(
                    "it is a case of {}, which selects by {}: its engine cannot be handed work cases alone",
                    suite.name,
                    suite.select.unit.as_str()
                ),
            ))
        } else {
            None
        };
        let mut cases: BTreeMap<String, Held> = BTreeMap::new();
        for dir in &index.dirs {
            let files: Vec<&WorkFile> = index
                .files
                .iter()
                .filter(|file| file.dir == dir.dir)
                .collect();
            for case in sites(suite, &dir.dir, &files, left.as_ref(), &mut found.cases) {
                let site = match case.line {
                    Some(line) => format!("{}:{line}", join(&dir.dir, &case.at)),
                    None => join(&dir.dir, &case.at),
                };
                if !takes {
                    continue;
                }
                if let Some(Held { site: first, .. }) = cases.get(&case.id) {
                    collisions.push(format!(
                        "{first} and {site} both define the work case {}; within a run a case id belongs to one work case",
                        format_args!("{}::{}", suite.name, case.id)
                    ));
                    continue;
                }
                cases.insert(
                    case.id.clone(),
                    Held {
                        case,
                        site,
                        dir: dir.dir.clone(),
                    },
                );
            }
        }
        // A suite whose action `--only` leaves out is no part of the
        // run: its files have their rows, and it has no batch.
        let asked = only.is_empty() || only.contains(&suite.action);
        if !takes || cases.is_empty() {
            if takes && asked {
                taken.push((suite, cases));
            }
            continue;
        }
        // The committed cases as they are known with nothing run.
        let committed = discovery::known(&statics, &cache, suite).index;
        for (id, Held { site, .. }) in &cases {
            if let Some(held) = committed.cases.get(id) {
                collisions.push(format!(
                    "{site} defines the work case {}, which is the id of the committed case at {}; a record of one could pass for the other: give the work case an id of its own",
                    committed.reference(id),
                    held.at
                ));
            }
        }
        if asked {
            taken.push((suite, cases));
        }
    }
    if !collisions.is_empty() {
        return Err(collisions);
    }
    if !found.cases.taken {
        return Ok(found);
    }

    // ---- the selection: every work case found, and nothing else --------
    let mut digest = blake3::Hasher::new();
    for (suite, cases) in &taken {
        digest.update(
            serde_json::json!([suite.name, ORIGIN, cases.keys().collect::<Vec<_>>()])
                .to_string()
                .as_bytes(),
        );
        digest.update(b"\n");
    }
    let selection_id = format!("blake3:{}", digest.finalize().to_hex());
    let mut context = CasesContext::default();
    let mut total = 0;
    for (suite, cases) in taken {
        let count = cases.len();
        total += count;
        context.explain.push(format!(
            "suite {}  discovered {count} (work)  selected {count}  unaffected 0  excluded 0  unresolved 0",
            suite.name
        ));
        // The cases of each work-test directory are a batch of their
        // own: what a batch is handed beside its cases is of one
        // directory, so no case reads another directory's files.
        let mut by_dir: BTreeMap<String, SuiteIndex> = BTreeMap::new();
        for (
            id,
            Held {
                mut case,
                site,
                dir,
            },
        ) in cases
        {
            context.explain.push(format!("  selected {id}"));
            context.explain.push(format!("    work {site}"));
            context.records.push(
                serde_json::json!({
                    "type": "selection",
                    "suite": suite.name,
                    "case": id,
                    "state": "selected",
                    "origin": ORIGIN,
                    "reasons": [{ "kind": "work", "path": site, "change": null, "via": [] }],
                })
                .to_string(),
            );
            // What the suite says every case of it needs holds for a
            // work case as for any other.
            case.requires.extend(suite.requires.iter().cloned());
            for relate in &suite.relates {
                if test_model::case_matches(&relate.cases, &id) {
                    case.requires.extend(relate.requires.iter().cloned());
                }
            }
            let work = by_dir.entry(dir).or_insert_with(|| {
                let mut work = SuiteIndex::unknown(&suite.name);
                work.source = Some(Source::Static);
                work.knowledge = Knowledge::Partial;
                work
            });
            work.cases.insert(id, case);
        }
        let mut batches = Vec::new();
        for dir in &index.dirs {
            let Some(work) = by_dir.get(&dir.dir) else {
                continue;
            };
            let selected: BTreeSet<String> = work.cases.keys().cloned().collect();
            batches.extend(test_model::partition(&Dispatch {
                tests,
                suite,
                index: work,
                selected: &selected,
                byte_limit: super::byte_limit(),
                selection: &selection_id,
                order: None,
                whole_unknown: false,
                solo: false,
            }));
        }
        found.suites.insert(
            suite.action.clone(),
            SuiteRun {
                suite: suite.name.clone(),
                batches,
            },
        );
        context.suites.push(SuiteContext {
            suite: suite.name.clone(),
            action: suite.action.clone(),
            record: vec![
                (
                    "discovery".to_owned(),
                    serde_json::json!({
                        "mode": suite.discovery(),
                        "source": ORIGIN,
                        "key": null,
                        "engine": null,
                        "engine_version": null,
                        "deps": Knowledge::Partial.as_str(),
                    })
                    .to_string(),
                ),
                ("whole".to_owned(), quoted("no")),
            ],
            discovered: count as u64,
            selected: count as u64,
            unaffected: 0,
            excluded: 0,
            unresolved: 0,
            opaque: false,
        });
    }
    context
        .summary
        .push(("selection_id".to_owned(), quoted(&selection_id)));
    context.summary.push((
        "selection".to_owned(),
        serde_json::json!({
            "complete": true,
            "selected": total,
            "unresolved": [],
            "unattributed": [],
            "removed": [],
        })
        .to_string(),
    ));
    context
        .summary
        .push(("exclusions".to_owned(), "[]".to_owned()));
    context
        .summary
        .push(("whole_suites".to_owned(), "[]".to_owned()));
    found.context = Some(context);
    Ok(found)
}
