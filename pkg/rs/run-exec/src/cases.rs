//! Running one batch of a suite: the selection file written, the engine
//! run, what it reported compared with what it was handed, and what it
//! printed kept in the evidence tree.

use run_model::cases::{self, Beside, Ending, Reconciled, Reported};
use run_model::outcome::Reading;
use run_model::plan::Task;
use run_model::record::TaskRecord;
use run_model::status::{Cause, TaskStatus};

use crate::evidence::Evidence;
use crate::exec::{self, Cx, How, Ran};
use crate::proc::Cancel;
use crate::scratch::TaskDirs;

/// How a batch's process ended, as its task's own rules read it.
fn ending(ran: &Ran) -> Ending {
    match (&ran.result.status, &ran.result.cause) {
        _ if ran.result.partial => Ending::Cut,
        (_, Some(Cause::Timeout | Cause::Interrupted)) => Ending::Cut,
        (
            TaskStatus::Error,
            Some(
                Cause::UnexpectedExit
                | Cause::Killed
                | Cause::UnparseableOutput
                | Cause::TestCountMismatch
                | Cause::OutcomeError
                | Cause::ParserInvalid
                | Cause::OutputTruncated
                | Cause::SpawnFailed,
            ),
        ) => Ending::Broken,
        _ => Ending::Normal,
    }
}

/// Runs a batch task: hands the engine its cases, reads what it
/// reported, and reconciles the two. `None` beside a task that was not
/// started or that an outcome rule skipped: its cases did not run.
pub(crate) fn run(
    cx: &Cx<'_>,
    task: &Task,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> (Ran, Option<Reconciled>) {
    let Some(batch) = task.batch.as_deref() else {
        return (
            Ran::refused(run_model::outcome::TaskResult::spawn_failed(
                "the task is no batch",
            )),
            None,
        );
    };
    let selection = batch.selection_file(&task.id);
    if let Err(error) = std::fs::write(dirs.scratch.join(cases::CASES_FILE), &selection) {
        return (
            Ran::refused(run_model::outcome::TaskResult::spawn_failed(&format!(
                "the selection file cannot be written: {error}"
            ))),
            None,
        );
    }
    let mut ran = exec::run_form(
        cx,
        task,
        &task.argv,
        How {
            form: task.form,
            reading: Reading::Verdict,
            place: (cx.repo.as_path(), cx.roots.as_slice()),
            stem: "run",
        },
        dirs,
        cancel,
    );
    if let Some(evidence) = cx.evidence {
        let dir = Evidence::task_dir(&task.id);
        let mut failed = evidence
            .write(&format!("{dir}/cases.in"), selection.as_bytes())
            .is_err();
        if let Some((stdout, stderr)) = ran.streams.take() {
            failed |= evidence.write(&format!("{dir}/stdout"), &stdout).is_err();
            failed |= evidence.write(&format!("{dir}/stderr"), &stderr).is_err();
        }
        if failed {
            cx.note(format!(
                "the evidence of {} could not be written under {}",
                task.id,
                evidence.root().display()
            ));
        }
    }
    if !ran.started || ran.result.status == TaskStatus::Skipped {
        return (ran, None);
    }
    let reported: Vec<Reported> = ran.result.tests.iter().map(Reported::of_test).collect();
    let reconciled = cases::reconcile(batch, &task.id, &reported, &Beside::default(), ending(&ran));
    // Any reason the batch cannot vouch for its cases makes the task a
    // tool error; one its own rules found already stands first.
    if let Some((cause, detail)) = reconciled.errors.first()
        && ran.result.status != TaskStatus::Error
    {
        let mut result =
            run_model::outcome::TaskResult::new(std::mem::take(&mut ran.result.excerpt))
                .fail(cause.clone(), detail.clone());
        result.findings = std::mem::take(&mut ran.result.findings);
        result.all_findings = std::mem::take(&mut ran.result.all_findings);
        result.tests = std::mem::take(&mut ran.result.tests);
        result.captures = std::mem::take(&mut ran.result.captures);
        result.partial = ran.result.partial;
        result.failure = ran.result.failure;
        ran.result = result;
    }
    (ran, Some(reconciled))
}

/// The files a batch was handed through the captures of the tasks it
/// needs, each with the BLAKE3 digest of its content: a later reader
/// can tell which build the cases ran against.
pub(crate) fn binaries(cx: &Cx<'_>, task: &Task) -> Vec<(String, String, String)> {
    use run_model::expand::Late;
    let captures = cx
        .captures
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out = Vec::new();
    for late in task.lates() {
        let Late::Capture { action, key } = late else {
            continue;
        };
        let Some(path) = captures.get(&(action.clone(), key.clone())) else {
            continue;
        };
        let on_disk = cx.repo.join(path);
        if !on_disk.is_file() {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&on_disk) {
            out.push((
                key,
                path.clone(),
                format!("blake3:{}", blake3::hash(&bytes).to_hex()),
            ));
        }
    }
    out
}

/// Gives a batch task that did not run the records of its cases: each
/// selected and not run, with what kept it.
pub(crate) fn unrun(task: &Task, record: &mut TaskRecord) {
    let Some(batch) = task.batch.as_deref() else {
        return;
    };
    if !record.cases.is_empty() || batch.opaque {
        return;
    }
    record.cases = cases::unrun(batch, &task.id, record.cause.as_ref());
    record.case_counts = cases::CaseCounts::default();
    for case in &record.cases {
        record.case_counts.count(case);
    }
}
