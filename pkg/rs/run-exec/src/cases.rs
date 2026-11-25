//! Running one batch of a suite: the selection file written, the engine
//! run, what it reported compared with what it was handed, and what it
//! printed kept in the evidence tree.

use run_model::cases::{self, Beside, CaseStatus, Ending, Reconciled, Reported};
use run_model::outcome::{Reading, TaskResult};
use run_model::plan::Task;
use run_model::record::{Finding, TaskRecord, TestRecord};
use run_model::records::{self, Said, Stream};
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

/// A finding relmap writes for a batch: one that names no file, told
/// from its like by what it is about.
fn finding(task: &Task, rule: &str, message: String, about: &str) -> Finding {
    let mut finding = Finding::new(&task.action, task.tool.as_deref());
    finding.rule = Some(rule.to_owned());
    finding.message = message;
    finding.origin = Some(format!("{}#{rule}#{about}", task.id));
    finding
}

/// The result of a protocol batch, from its records rather than its
/// output: first a reason it cannot vouch, then nothing executed or an
/// unexplained failing exit; a failed case or check is a finding.
fn settle(
    task: &Task,
    suite: &str,
    ran: &mut Ran,
    stream: Stream,
    reconciled: &Reconciled,
    (rejected, parsed, unparsed): (bool, &[String], bool),
    fail_on: Option<run_model::model::Severity>,
) {
    // What ended the process abnormally stands: the records read so
    // far are evidence, not a verdict.
    let stands = ran.result.status == TaskStatus::Error
        && !rejected
        && !matches!(
            ran.result.cause,
            Some(Cause::Vacuous | Cause::NonzeroNoFindings)
        );
    if stands {
        return;
    }
    let before = std::mem::replace(&mut ran.result, TaskResult::new(String::new()));
    let mut result = TaskResult::new(before.excerpt);
    result.captures = before.captures;
    result.partial = before.partial;
    result.failure = before.failure;
    // What the parsers read counts; the `exit` parser's own finding does not.
    let read = unparsed || before.findings.is_empty() || before.below_threshold;
    // With no parser on the form, the only finding there can be is the
    // one made of a failing exit: here the records say what the exit
    // means, and an exit they do not explain is no finding.
    if !unparsed {
        result.findings = before.findings;
    }
    result.findings.extend(stream.findings);
    for case in &reconciled.cases {
        let status = match case.status {
            CaseStatus::Passed => run_model::model::TestStatus::Passed,
            CaseStatus::Failed => run_model::model::TestStatus::Failed,
            CaseStatus::Skipped => run_model::model::TestStatus::Skipped,
            CaseStatus::Errored | CaseStatus::NotRun => continue,
        };
        result.tests.push(TestRecord {
            name: case.case.clone(),
            status,
            path: None,
            line: None,
            column: None,
            detail: case.detail.clone(),
        });
        // A failure a parser read as a test has its finding already.
        if case.status == CaseStatus::Failed && !parsed.contains(&case.case) {
            let mut failed = finding(
                task,
                "case-failed",
                format!("{suite}::{} failed", case.case),
                &case.case,
            );
            failed.detail = case.detail.clone();
            result.findings.push(failed);
        }
    }
    for line in &reconciled.check_failures {
        result
            .findings
            .push(finding(task, "check-failed", line.clone(), line));
    }
    result.all_findings = result.findings.clone();
    // The threshold judges a findings exit by the records as by the
    // parsers.
    result.below_threshold =
        result.failure && read && run_model::outcome::below(&result.findings, fail_on);
    let executed = reconciled.counts.passed + reconciled.counts.failed;
    ran.result = if let Some((cause, detail)) = reconciled.errors.first() {
        result.fail(cause.clone(), detail.clone())
    } else if executed == 0 {
        result.fail(Cause::Vacuous, "no case ran".to_owned())
    } else if result.failure && result.findings.is_empty() {
        result.fail(
            Cause::NonzeroNoFindings,
            "the exit says findings and no record does".to_owned(),
        )
    } else {
        result.status = if result.findings.is_empty() {
            TaskStatus::Clean
        } else {
            TaskStatus::Findings
        };
        result
    };
}

/// Runs a batch task: hands the engine its cases, reads what it
/// reported, and reconciles the two. `None` beside a task that was not
/// started or that an outcome rule skipped: its cases did not run.
pub(crate) fn run(
    cx: &Cx<'_>,
    task: &Task,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> (Ran, Option<(Reconciled, Said)>) {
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
    // A protocol-speaking engine writes its records to a file of its
    // own: nothing it prints is read for them. What it writes there is
    // masked as its output is, before anything reads or keeps it.
    let written = batch.protocol.then(|| {
        std::fs::read(dirs.scratch.join(cases::RECORDS_FILE))
            .map(|bytes| cx.vault.redactor().text(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default()
    });
    if let Some(evidence) = cx.evidence {
        let dir = Evidence::task_dir(&task.id);
        let mut failed = evidence
            .write(&format!("{dir}/cases.in"), selection.as_bytes())
            .is_err();
        if let Some(written) = &written {
            failed |= evidence
                .write(&format!("{dir}/records"), written.as_bytes())
                .is_err();
        }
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
    if let Some(written) = written {
        let mut stream = records::read(&written, &task.action, task.tool.as_deref(), true);
        // An adapter may write the same records to its output: its
        // parser read the findings and tests among them.
        let piped = String::from_utf8_lossy(&ran.adapter).into_owned();
        stream.absorb(records::read(
            &piped,
            &task.action,
            task.tool.as_deref(),
            false,
        ));
        let parsed: Vec<String> = ran
            .result
            .tests
            .iter()
            .map(|test| test.name.clone())
            .collect();
        let mut reported = stream.cases.clone();
        reported.extend(stream.tests.iter().map(Reported::of_test));
        reported.extend(ran.result.tests.iter().map(Reported::of_test));
        let mut beside = Beside::of(&stream);
        beside.terminal += parsed.len() as u64;
        // An engine handed something it does not know refuses all of
        // it: a failing exit, and not one record. Where an adapter was
        // to write the records and did not answer, the silence is the
        // adapter's and says nothing of the engine.
        let failing = ran.result.failure
            || matches!(
                ran.result.cause,
                Some(Cause::UnexpectedExit | Cause::NonzeroNoFindings)
            );
        let unread = ran.result.cause == Some(Cause::ParserInvalid);
        if !batch.units.is_empty()
            && stream.records == 0
            && failing
            && !unread
            && !ran.result.partial
        {
            beside.rejected = Some(format!(
                "the engine ended with exit {} and wrote no record: it refused what it was handed, or failed before it began",
                ran.exit.map_or("-".to_owned(), |code| code.to_string())
            ));
        }
        let rejected = beside.rejected.is_some();
        let unparsed = cx
            .decls
            .action(&task.action)
            .and_then(|action| action.form(task.form))
            .is_none_or(|form| form.parses.is_empty());
        let reconciled = cases::reconcile(batch, &task.id, &reported, &beside, ending(&ran));
        let said = stream.said.clone();
        settle(
            task,
            &batch.suite,
            &mut ran,
            stream,
            &reconciled,
            (rejected, &parsed, unparsed),
            cx.fail_on(),
        );
        return (ran, Some((reconciled, said)));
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
    (ran, Some((reconciled, Said::default())))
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
