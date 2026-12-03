//! How long a batch is expected to take, from earlier finished green
//! runs in a store of the same state: the key of the work across runs,
//! the store's state, and the order a run queues its ready tasks in.

use std::cmp::Ordering;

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
