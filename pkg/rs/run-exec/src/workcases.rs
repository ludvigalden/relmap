//! Running one batch of work cases: the files its action's template
//! declares rendered into the scratch, the engine handed the batch as
//! any other, and each work file's row read from its cases' records.

use run_model::cases::Reconciled;
use run_model::plan::Task;
use run_model::records::Said;
use run_model::status::Cause;
use run_model::work::WorkRow;

use crate::exec::{Cx, Ran};
use crate::proc::Cancel;
use crate::scratch::TaskDirs;

/// Runs a batch task that holds work files. No rows beside a task that
/// was not started: the caller writes those.
pub(crate) fn run(
    cx: &Cx<'_>,
    task: &Task,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> (Ran, Option<(Reconciled, Said)>, Vec<WorkRow>) {
    if let Some(work) = task.work.as_deref()
        && let Err(detail) = crate::work::rendered(cx, task, work, dirs)
    {
        let refused = crate::work::refused(Cause::WorkPlacement, detail);
        return (refused, None, Vec::new());
    }
    let (ran, batch) = crate::cases::run(cx, task, dirs, cancel);
    let rows = batch
        .as_ref()
        .map(|(reconciled, _)| run_model::workcases::rows(task, &reconciled.cases))
        .unwrap_or_default();
    (ran, batch, rows)
}
