//! How long a batch is expected to take, from earlier finished green
//! runs in a store of the same state: the key of the work across runs,
//! the store's state, and the order a run queues its ready tasks in.

use std::cmp::Ordering;
use std::collections::HashMap;

use sha2::{Digest, Sha256};

use crate::plan::Task;

/// Whether the store caches a batch's tools use held anything when its
/// run was planned: a run in an emptied store builds what a warm one
/// finds, so the two take different times for the same work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StoreState {
    /// One of the caches held nothing.
    Cold,
    /// Each of the caches held something.
    Warm,
}

impl StoreState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cold => "cold",
            Self::Warm => "warm",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "cold" => Some(Self::Cold),
            "warm" => Some(Self::Warm),
            _ => None,
        }
    }
}

/// What an expectation is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// The seconds an earlier run's batch of the same work took.
    Work,
    /// A batch of work no run did yet: its cases at the seconds per
    /// case an earlier run's batches of the same suite took.
    Rate,
}

impl Basis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Rate => "rate",
        }
    }
}

/// The seconds a batch is expected to take, the earlier run they are
/// read from, how, and the state of the store that run's batches ran
/// in (`None` for tools of no cache).
#[derive(Clone, Debug, PartialEq)]
pub struct Expected {
    pub seconds: f64,
    /// The run's id, as its evidence tree is named.
    pub run: String,
    pub basis: Basis,
    pub store: Option<StoreState>,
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
/// on the way to an expected batch first, the longest critical path
/// first, then the rest; plan order for no expectation and for ties.
///
/// A task's critical path is its own expected seconds (none for a task
/// with no expectation) and the longest path among the tasks that wait
/// for it: those that need it, and those it gates or is otherwise
/// ordered before (`after`). So a gate, and a build a gated batch
/// needs, rank with the batch behind them: work no gate holds back
/// goes ahead beside the gate, and once the gate opens what it held
/// back takes the slots that come free, longest first, before that
/// work does.
pub fn ranks(tasks: &[Task]) -> Vec<usize> {
    let paths = critical_paths(tasks);
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by(|one, other| {
        match (paths[*one], paths[*other]) {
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

/// Each task's critical path in seconds ([`ranks`]); `None` where
/// neither the task nor anything that waits for it has an expectation.
fn critical_paths(tasks: &[Task]) -> Vec<Option<f64>> {
    let by_id: HashMap<&str, usize> = tasks
        .iter()
        .enumerate()
        .map(|(at, task)| (task.id.as_str(), at))
        .collect();
    // Who waits for each task.
    let mut waiters: Vec<Vec<usize>> = vec![Vec::new(); tasks.len()];
    for (at, task) in tasks.iter().enumerate() {
        for id in task.needs.iter().chain(&task.after) {
            if let Some(dep) = by_id.get(id.as_str())
                && *dep != at
            {
                waiters[*dep].push(at);
            }
        }
    }
    let own: Vec<Option<f64>> = tasks
        .iter()
        .map(|task| task.expected.as_ref().map(|expected| expected.seconds))
        .collect();
    let mut paths = own.clone();
    // Relaxed until nothing grows; a plan's order has no cycle, and the
    // bound keeps a malformed one from looping.
    for _ in 0..=tasks.len() {
        let mut grew = false;
        for at in 0..tasks.len() {
            let behind = waiters[at]
                .iter()
                .filter_map(|waiter| paths[*waiter])
                .fold(None, |most: Option<f64>, path| {
                    Some(most.map_or(path, |most| most.max(path)))
                });
            let Some(behind) = behind else {
                continue;
            };
            let path = own[at].unwrap_or(0.0) + behind;
            if paths[at].is_none_or(|known| path > known) {
                paths[at] = Some(path);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    paths
}

/// An expectation as a record carries it: `{"seconds", "run", "basis",
/// "store"}` (`store` only for tools that keep caches), or `null` where
/// no run did the same work or ran the same suite.
pub fn json(expected: Option<&Expected>) -> String {
    match expected {
        Some(expected) => {
            let mut object = serde_json::json!({
                "seconds": (expected.seconds * 1000.0).round() / 1000.0,
                "run": expected.run,
                "basis": expected.basis.as_str(),
            });
            if let Some(store) = expected.store {
                object["store"] = store.as_str().into();
            }
            object.to_string()
        }
        None => "null".to_owned(),
    }
}
