//! How long a batch is expected to take, from the latest finished green
//! run that did the same work: the key that names the work across runs,
//! and the order a run queues its ready tasks in, longest first.

use std::cmp::Ordering;

use sha2::{Digest, Sha256};

use crate::plan::Task;

/// The seconds a batch took in an earlier run of the same work, and that
/// run.
#[derive(Clone, Debug, PartialEq)]
pub struct Expected {
    pub seconds: f64,
    /// The run's id, as its evidence tree is named.
    pub run: String,
}

/// The work a batch does, named so that a later run of the same work
/// finds it: its action, its suite and the units handed to its engine,
/// sorted, never its ordinal. `None` for a task of no suite.
pub fn key(task: &Task) -> Option<String> {
    let batch = task.batch.as_ref()?;
    let mut units: Vec<&str> = batch.units.iter().map(String::as_str).collect();
    units.sort_unstable();
    units.dedup();
    let mut hasher = Sha256::new();
    for part in [task.action.as_str(), batch.suite.as_str()]
        .into_iter()
        .chain(units)
    {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(format!("sha256:{digest}"))
}

/// Each task's place in the queue, by its position in the plan: those
/// with an expectation first, longest first, then the rest; plan order
/// for no expectation and for ties.
pub fn ranks(tasks: &[Task]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by(|one, other| {
        let seconds = |at: usize| tasks[at].expected.as_ref().map(|expected| expected.seconds);
        match (seconds(*one), seconds(*other)) {
            (Some(one), Some(other)) => other.total_cmp(&one),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then(one.cmp(other))
    });
    let mut ranks = vec![0; tasks.len()];
    for (rank, at) in order.into_iter().enumerate() {
        ranks[at] = rank;
    }
    ranks
}

/// An expectation as a record carries it: `{"seconds", "run"}`, or
/// `null` where no run did the same work.
pub fn json(expected: Option<&Expected>) -> String {
    match expected {
        Some(expected) => serde_json::json!({
            "seconds": (expected.seconds * 1000.0).round() / 1000.0,
            "run": expected.run,
        })
        .to_string(),
        None => "null".to_owned(),
    }
}
