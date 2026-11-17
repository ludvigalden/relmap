//! Tasks the same invocation already finished: a prerequisite run before
//! a listing is taken as it stands by the run that follows, not rerun,
//! and reported where that run would report it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use run_model::model::Ref;
use run_model::plan::Task;

use crate::exec::Finished;

/// The tasks one run finished and the values they captured, for the
/// next run of the invocation.
pub struct Earlier {
    /// Whether the run in progress adds what it finishes.
    open: AtomicBool,
    tasks: Mutex<Vec<(Task, Finished)>>,
    captures: Mutex<BTreeMap<(Ref, String), String>>,
}

impl std::fmt::Debug for Earlier {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Earlier")
    }
}

/// Whether two tasks are one invocation: the same form of the same
/// action over the same members with the same arguments. Why each is
/// in its plan is no part of it.
fn same(one: &Task, other: &Task) -> bool {
    one.id == other.id
        && one.action == other.action
        && one.form == other.form
        && one.mode == other.mode
        && one.members == other.members
        && one.argv == other.argv
}

impl Earlier {
    /// Nothing yet: the next run it is given to fills it.
    pub fn collecting() -> Earlier {
        Earlier {
            open: AtomicBool::new(true),
            tasks: Mutex::new(Vec::new()),
            captures: Mutex::new(BTreeMap::new()),
        }
    }

    /// Ends the filling: a run it is given to from here on only takes.
    pub fn close(&self) {
        self.open.store(false, Ordering::SeqCst);
    }

    /// The values the finished tasks captured, by action and key.
    pub fn captures(&self) -> BTreeMap<(Ref, String), String> {
        self.captures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A closed copy holding the given finished tasks: a run it is
    /// given to takes each of them once instead of running it.
    pub(crate) fn closed(tasks: Vec<(Task, Finished)>) -> Earlier {
        Earlier {
            open: AtomicBool::new(false),
            tasks: Mutex::new(tasks),
            captures: Mutex::new(BTreeMap::new()),
        }
    }

    /// Every finished task kept so far, as it ended.
    pub(crate) fn finished(&self) -> Vec<(Task, Finished)> {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(task, finished)| {
                (
                    task.clone(),
                    Finished {
                        record: finished.record.clone(),
                        result: finished.result.clone(),
                        discarded: false,
                    },
                )
            })
            .collect()
    }

    pub(crate) fn keep(&self, task: &Task, finished: &Finished) {
        if !self.open.load(Ordering::SeqCst) {
            return;
        }
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((
                task.clone(),
                Finished {
                    record: finished.record.clone(),
                    result: finished.result.clone(),
                    discarded: false,
                },
            ));
    }

    pub(crate) fn keep_captures(&self, captures: &Mutex<BTreeMap<(Ref, String), String>>) {
        if !self.open.load(Ordering::SeqCst) {
            return;
        }
        *self.captures.lock().unwrap_or_else(PoisonError::into_inner) = captures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
    }

    /// The finished task that is `task`, once: it is not run again.
    pub(crate) fn take(&self, task: &Task) -> Option<Finished> {
        if self.open.load(Ordering::SeqCst) {
            return None;
        }
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        let at = tasks.iter().position(|(kept, _)| same(kept, task))?;
        Some(tasks.remove(at).1)
    }
}
