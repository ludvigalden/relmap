//! What each batch of a plan is expected to take, read from the runs
//! kept under the evidence directory: the same work in a store of the
//! same state, else the suite's seconds per case ([`expect`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::Path;

use run_model::expect::{self, Basis, Expected, StoreState};
use run_model::plan::Task;
use tool_store::Store;

/// How many of the latest finished green runs of the repository are
/// read for expectations at most: older ones are not looked at.
const RUNS: usize = 20;

/// Whether a kept run finished green for the repository at `repo`: its
/// `run.json` names the repository and holds a complete summary that
/// exited 0. A run interrupted, failed, withheld or still going is not.
fn green(dir: &Path, repo: &str) -> bool {
    let Some(document) = fs::read_to_string(dir.join("run.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return false;
    };
    let summary = document.get("summary");
    document.get("repository").and_then(|value| value.as_str()) == Some(repo)
        && summary
            .and_then(|summary| summary.get("state"))
            .and_then(|state| state.as_str())
            == Some("complete")
        && summary
            .and_then(|summary| summary.get("exit"))
            .and_then(serde_json::Value::as_i64)
            == Some(0)
}

/// The state of the store caches a task's tools use, as the run is
/// planned; `None` without a store or for tools of no cache.
fn state(task: &Task, store: Option<&Store>) -> Option<StoreState> {
    let tools: Vec<&str> = task
        .tool
        .iter()
        .chain(&task.tools)
        .map(String::as_str)
        .collect();
    match store?.caches_warm(&tools)? {
        true => Some(StoreState::Warm),
        false => Some(StoreState::Cold),
    }
}

/// The seconds a batch of work took, and the run.
struct Measured {
    seconds: f64,
    run: String,
}

/// The seconds and cases of the batches of one suite in one run.
struct Rate {
    run: String,
    seconds: f64,
    cases: u64,
}

/// Sets each batch's store state, and its expectation: the seconds of
/// the clean batch of the same work in the latest finished green run of
/// the repository kept under `parent` whose store was in the same
/// state; else its cases at the seconds per case of the same suite's
/// clean batches in the latest such run; else the same from a run whose
/// store was in the other state, or that did not say. A batch of a
/// suite no such run ran keeps none.
pub(crate) fn expect(
    tasks: &mut [Task],
    parent: Option<&Path>,
    repo: &Path,
    store: Option<&Store>,
) {
    let mut wanted: BTreeMap<(String, Option<StoreState>), Vec<usize>> = BTreeMap::new();
    for (at, task) in tasks.iter_mut().enumerate() {
        if let Some(key) = expect::key(task) {
            task.store = state(task, store);
            wanted.entry((key, task.store)).or_default().push(at);
        }
    }
    let Some(parent) = parent else {
        return;
    };
    if wanted.is_empty() {
        return;
    }
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    // A run's id begins with its UTC start time: the names sort by it.
    let mut runs: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    runs.sort_unstable_by(|one, other| other.cmp(one));
    let repo = repo.to_string_lossy();
    // By the work and the store's state, the latest measure; by the
    // action, the suite and the store's state, the latest run's rate.
    let mut work: BTreeMap<(String, Option<StoreState>), Measured> = BTreeMap::new();
    let mut rates: BTreeMap<(String, String, Option<StoreState>), Rate> = BTreeMap::new();
    let mut read = 0;
    for run in runs {
        if read == RUNS || wanted.keys().all(|wanted| work.contains_key(wanted)) {
            break;
        }
        let dir = parent.join(&run);
        if !green(&dir, &repo) {
            continue;
        }
        read += 1;
        let Ok(journal) = fs::File::open(dir.join("journal.ndjson")) else {
            continue;
        };
        for line in BufReader::new(journal).lines().map_while(Result::ok) {
            if !line.contains("\"expect_key\"") {
                continue;
            }
            let Ok(record) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let text = |key: &str| record.get(key).and_then(serde_json::Value::as_str);
            if text("type") != Some("task") || text("status") != Some("clean") {
                continue;
            }
            let (Some(key), Some(seconds)) = (
                text("expect_key"),
                record.get("seconds").and_then(serde_json::Value::as_f64),
            ) else {
                continue;
            };
            let state = text("store").and_then(StoreState::parse);
            work.entry((key.to_owned(), state)).or_insert(Measured {
                seconds,
                run: run.clone(),
            });
            let cases = record
                .get("cases")
                .and_then(|cases| cases.get("dispatched"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if let (Some(action), Some(suite)) = (text("action"), text("suite"))
                && cases > 0
            {
                let rate = rates
                    .entry((action.to_owned(), suite.to_owned(), state))
                    .or_insert_with(|| Rate {
                        run: run.clone(),
                        seconds: 0.0,
                        cases: 0,
                    });
                // Only the latest run that ran the suite gives its rate.
                if rate.run == run {
                    rate.seconds += seconds;
                    rate.cases += cases;
                }
            }
        }
    }
    for ((key, state), positions) in wanted {
        for at in positions {
            let task = &tasks[at];
            let cases = task.batch.as_ref().map_or(0, |batch| batch.cases.len()) as u64;
            let suite = task.batch.as_ref().map(|batch| batch.suite.clone());
            let by_work = |state: Option<StoreState>| {
                work.get(&(key.clone(), state)).map(|measured| Expected {
                    seconds: measured.seconds,
                    run: measured.run.clone(),
                    basis: Basis::Work,
                    store: state,
                })
            };
            let by_rate = |state: Option<StoreState>| {
                let rate = rates.get(&(task.action.clone(), suite.clone()?, state))?;
                (cases > 0).then(|| Expected {
                    seconds: rate.seconds / rate.cases as f64 * cases as f64,
                    run: rate.run.clone(),
                    basis: Basis::Rate,
                    store: state,
                })
            };
            let other = match state {
                Some(StoreState::Cold) => Some(Some(StoreState::Warm)),
                Some(StoreState::Warm) => Some(Some(StoreState::Cold)),
                None => None,
            };
            // Runs recorded before batches said their store's state
            // say none: the last resort of a batch that has one.
            let unsaid = state.map(|_| None);
            let expected = by_work(state)
                .or_else(|| by_rate(state))
                .or_else(|| other.and_then(by_work))
                .or_else(|| other.and_then(by_rate))
                .or_else(|| unsaid.and_then(by_work))
                .or_else(|| unsaid.and_then(by_rate));
            tasks[at].expected = expected;
        }
    }
}
