//! What each batch of a plan is expected to take, read from the runs
//! kept under the evidence directory: the latest finished green run of
//! this repository whose journal holds a clean batch of the same work.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::Path;

use run_model::expect::{self, Expected};
use run_model::plan::Task;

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

/// Sets each batch's expectation: the seconds of the clean batch of the
/// same work in the latest finished green run of the repository kept
/// under `parent`, and that run. A batch no such run did keeps none.
pub(crate) fn expect(tasks: &mut [Task], parent: Option<&Path>, repo: &Path) {
    let mut wanted: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, task) in tasks.iter().enumerate() {
        if let Some(key) = expect::key(task) {
            wanted.entry(key).or_default().push(at);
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
    let mut read = 0;
    for run in runs {
        if wanted.is_empty() || read == RUNS {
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
            let Some(positions) = wanted.remove(key) else {
                continue;
            };
            for at in positions {
                tasks[at].expected = Some(Expected {
                    seconds,
                    run: run.clone(),
                });
            }
        }
    }
}
