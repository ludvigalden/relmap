//! The human view, for stderr: one line per task, the skipped actions,
//! the findings grouped by file, and a closing line.

use crate::codes;
use crate::model::Decls;
use crate::record::{Finding, SummaryRecord, TaskRecord};
use crate::status::{Cause, RunState, Skip, SkipReason, TaskStatus};

fn first_line(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or("");
    if line.chars().count() <= limit {
        line.to_string()
    } else {
        format!("{}…", line.chars().take(limit).collect::<String>())
    }
}

/// Why something did not run, on one line: what went wrong is cut at
/// `limit`; what an installer said of it (`; it said: …`) and the
/// commands that would have it (`; hint: …`) never are.
fn cause_line(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or("");
    let (cause, hints) = line.split_at(
        ["; it said: ", "; hint: "]
            .iter()
            .filter_map(|mark| line.find(mark))
            .min()
            .unwrap_or(line.len()),
    );
    format!("{}{hints}", first_line(cause, limit))
}

/// One line for a task: id, form, status, members, findings, tests,
/// seconds and a note.
pub fn task_line(task: &TaskRecord, width: usize) -> String {
    let tests = if task.tests.total() > 0 {
        format!("{}/{}", task.tests.passed, task.tests.total())
    } else {
        String::new()
    };
    let mut notes: Vec<String> = Vec::new();
    if let Some(cause) = &task.cause {
        notes.push(cause.as_str().to_string());
    }
    if let Some(detail) = &task.detail {
        notes.push(first_line(detail, 160));
    }
    if !task.changed.is_empty() {
        notes.push(format!("changed {} file(s)", task.changed.len()));
    }
    if task.partial {
        notes.push("partial: what it said before it was ended".to_string());
    }
    if !task.blocked.is_empty() && task.status != TaskStatus::Skipped {
        notes.push(format!(
            "{} member(s) withheld, {}",
            task.blocked.len(),
            task.blocked[0].by
        ));
    }
    if task.widened && task.status.ran() {
        notes.push("widened, filtered to the request".to_string());
    }
    format!(
        "{:<width$}  {:<5} {:<10} {:>5} {:>5} {:>9} {:>7.1}  {}",
        task.id,
        task.form,
        task.status.as_str(),
        task.members.len(),
        task.findings,
        tests,
        task.seconds,
        notes.join(": "),
    )
    .trim_end()
    .to_string()
}

/// The task table: a header, one line per task, one per skipped action.
/// How many skips of one action, for one reason, the human views list
/// row by row; more are said in one row.
pub const SKIP_ROWS: usize = 3;

/// The rows the human views show for the skips, in their order: one per
/// skip, except that more than [`SKIP_ROWS`] skips of one action for one
/// reason that withholds nothing (the same `config-missing` in each of
/// hundreds of modules) are one row, at the first of them, naming how
/// many groups and the first one's evidence. A prominent skip is always
/// its own row. Each row is the id shown and its note.
pub fn skip_rows(skips: &[Skip]) -> Vec<(String, String)> {
    let note = |skip: &Skip| {
        if skip.evidence.is_empty() {
            skip.reason.as_str().to_string()
        } else {
            format!("{}: {}", skip.reason.as_str(), skip.evidence)
        }
    };
    let same = |left: &Skip, right: &Skip| {
        left.action == right.action && left.reason == right.reason && !left.reason.prominent()
    };
    let mut rows = Vec::new();
    let mut said = vec![false; skips.len()];
    for (at, skip) in skips.iter().enumerate() {
        if said[at] {
            continue;
        }
        let alike: Vec<usize> = (at..skips.len())
            .filter(|other| !said[*other] && same(skip, &skips[*other]))
            .collect();
        if alike.len() > SKIP_ROWS {
            for other in &alike {
                said[*other] = true;
            }
            rows.push((
                skip.action.clone(),
                format!(
                    "{} (and {} more group(s) for the same reason)",
                    note(skip),
                    alike.len() - 1
                ),
            ));
        } else {
            said[at] = true;
            rows.push((skip.id.clone(), note(skip)));
        }
    }
    rows
}

pub fn tasks(tasks: &[TaskRecord], skips: &[Skip]) -> String {
    let width = tasks
        .iter()
        .map(|task| task.id.len())
        .chain(skips.iter().map(|skip| skip.id.len()))
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<width$}  {:<5} {:<10} {:>5} {:>5} {:>9} {:>7}  note\n",
        "task", "form", "status", "n", "find", "tests", "sec"
    );
    for task in tasks {
        out.push_str(&task_line(task, width));
        out.push('\n');
        for row in &task.work {
            let tests = if row.tests.total() > 0 {
                format!(" {}/{}", row.tests.passed, row.tests.total())
            } else {
                String::new()
            };
            let detail = row.detail.as_deref().map_or(String::new(), |detail| {
                format!(": {}", first_line(detail, 160))
            });
            out.push_str(&format!(
                "  work {} {}{tests}{detail}\n",
                row.path,
                row.status.as_str()
            ));
        }
    }
    for (id, note) in skip_rows(skips) {
        out.push_str(&format!(
            "{:<width$}  {:<5} {:<10} {:>5} {:>5} {:>9} {:>7}  {}\n",
            id, "", "skipped", "", "", "", "", note
        ));
    }
    out
}

/// The findings grouped by file, in the order given (the verdict's).
pub fn findings(findings: &[Finding]) -> String {
    let mut out = String::new();
    let mut current: Option<&Option<String>> = None;
    for finding in findings {
        if current != Some(&finding.path) {
            out.push_str(finding.path.as_deref().unwrap_or("(no file)"));
            out.push('\n');
            current = Some(&finding.path);
        }
        let place = match (finding.line, finding.column) {
            (Some(line), Some(column)) => format!("{line}:{column}"),
            (Some(line), None) => line.to_string(),
            _ => "-".to_string(),
        };
        out.push_str(&format!(
            "  {:<7} {:<8} {}  {}{}\n",
            place,
            finding.severity.as_str(),
            finding.rule.as_deref().unwrap_or("-"),
            first_line(&finding.message, 200),
            if finding.fixable { " [fixable]" } else { "" },
        ));
        out.push_str(&detail_lines(finding));
    }
    out
}

/// The most lines of a finding's detail the human view shows.
const DETAIL_LINES: usize = 12;

/// The end of a finding's detail, indented under it: for a failure its
/// parsers read nothing from, the tool's own words; for a failed test,
/// its output. The JSON form and the task's log keep all of it.
fn detail_lines(finding: &Finding) -> String {
    let Some(detail) = finding.detail.as_deref() else {
        return String::new();
    };
    let lines: Vec<&str> = detail
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() || (lines.len() == 1 && lines[0].trim() == finding.message.trim()) {
        return String::new();
    }
    let mut out = String::new();
    let shown = lines.len().min(DETAIL_LINES);
    if lines.len() > shown {
        out.push_str(&format!(
            "          … {} earlier line(s)\n",
            lines.len() - shown
        ));
    }
    for line in &lines[lines.len() - shown..] {
        out.push_str(&format!("          {}\n", first_line(line, 200)));
    }
    out
}

/// The closing line.
pub fn summary(summary: &SummaryRecord) -> String {
    let counts = &summary.counts;
    let mut out = format!(
        "{} task(s): {} error(s), {} warning(s), {} info, {} hint(s)",
        summary.tasks, counts.error, counts.warn, counts.info, counts.hint
    );
    if summary.tests.total() > 0 {
        out.push_str(&format!(
            "; tests {} passed, {} failed, {} skipped",
            summary.tests.passed, summary.tests.failed, summary.tests.skipped
        ));
    }
    out.push_str(&format!("; {}", summary.state.as_str()));
    if let Some(cause) = &summary.cause {
        out.push_str(&format!(" ({})", cause.as_str()));
    }
    out.push_str(&format!("; exit {}", summary.exit));
    if let Some(work) = &summary.work {
        out.push_str("; scope: work");
        if work.boundary == Some(crate::work::Boundary::Unchecked) {
            out.push_str("; work-boundary: unchecked");
        }
    }
    out
}

/// What the error report shows of a failed tool's output under its
/// diagnostic: its first lines, where a tool usually says why, and its
/// last, where it says where it stopped.
fn output_tail(output: &str) -> Vec<String> {
    const HEAD: usize = 2;
    const TAIL: usize = 6;
    let lines: Vec<&str> = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let shown: Vec<&str> = if lines.len() <= HEAD + TAIL {
        lines
    } else {
        let mut shown = lines[..HEAD].to_vec();
        shown.push("…");
        shown.extend_from_slice(&lines[lines.len() - TAIL..]);
        shown
    };
    shown.iter().map(|line| first_line(line, 240)).collect()
}

/// The coded diagnostics of a run: one for each task that failed as a
/// tool or could not be verified, each skip that withholds the verdict,
/// each requested path nothing selects (outside the hook), each file
/// of the request nothing checked (selected by no action, or held under
/// no target by one that selects it) where the map's policy has it
/// withhold the verdict, and a run that planned nothing.
pub fn problems(
    decls: &Decls,
    tasks: &[TaskRecord],
    summary: &SummaryRecord,
    unselected: &[String],
    unchecked: &[crate::plan::Unchecked],
    hook: bool,
) -> String {
    let site = |action: &str, fallback: &str| -> String {
        decls
            .action(action)
            .map(|action| action.site.clone())
            .filter(|site| !site.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    };
    // A task that ran in two passes says a thing once.
    let mut said: Vec<String> = Vec::new();
    for task in tasks {
        for acceptance in &task.acceptances {
            use crate::outcome::AcceptState;
            let at = if acceptance.site.is_empty() {
                site(&task.action, &task.id)
            } else {
                acceptance.site.clone()
            };
            let line = match &acceptance.state {
                AcceptState::Accepted { rules } => diagnostics::render(
                    diagnostics::Level::Info,
                    &diagnostics::FINDING_ACCEPTED,
                    &format!(
                        "{}: accept {} ({}): {}",
                        task.id,
                        acceptance.file,
                        rules.join(", "),
                        acceptance.reason
                    ),
                    &at,
                    None,
                ),
                AcceptState::Stale { actual } => diagnostics::render(
                    diagnostics::Level::Error,
                    &diagnostics::FINDING_ACCEPT_STALE,
                    &format!(
                        "{}: accept {} is stale: it accepts sha256 {}, and the file's is {actual}",
                        task.id, acceptance.file, acceptance.sha256
                    ),
                    &at,
                    None,
                ),
                AcceptState::Unused => diagnostics::render(
                    diagnostics::Level::Warning,
                    &diagnostics::FINDING_ACCEPT_UNUSED,
                    &format!(
                        "{}: accept {} accepts nothing: {} checked the file and found nothing in it; remove the acceptance",
                        task.id, acceptance.file, task.action
                    ),
                    &at,
                    None,
                ),
            };
            if !said.contains(&line) {
                said.push(line);
            }
        }
    }
    let mut say = |code: &diagnostics::Code, message: &str, at: &str, tail: &str| {
        let line = diagnostics::render(diagnostics::Level::Error, code, message, at, None) + tail;
        if !said.contains(&line) {
            said.push(line);
        }
    };
    let mut interrupted = false;
    for task in tasks {
        let withholds = match (&task.status, &task.cause) {
            (TaskStatus::Error | TaskStatus::Unverified, _) => true,
            (TaskStatus::Skipped, Some(Cause::Skip(reason))) => reason.prominent(),
            _ => false,
        };
        let Some(cause) = task.cause.as_ref().filter(|_| withholds) else {
            continue;
        };
        interrupted |= *cause == Cause::Interrupted;
        let detail = task.detail.as_deref().unwrap_or_default();
        if let Some(code) = codes::of_cause(cause, detail) {
            let said = if detail.is_empty() {
                // A tool that could not be had is named, with what
                // installs it, though nothing said more.
                match (
                    cause,
                    decls.action(&task.action).and_then(|a| a.tool.as_ref()),
                ) {
                    (
                        Cause::Skip(
                            SkipReason::ToolMissing
                            | SkipReason::ToolUnusable
                            | SkipReason::ToolPinMismatch,
                        ),
                        Some(tool),
                    ) => format!(
                        "{}: {tool}; `relmap tools doctor {tool}` says why, `relmap tools install {tool}` installs it",
                        cause.as_str()
                    ),
                    _ => cause.as_str().to_string(),
                }
            } else {
                cause_line(detail, 240)
            };
            // The tool's own last words, which say why it failed.
            let tail: String = task
                .output
                .as_deref()
                .map(output_tail)
                .unwrap_or_default()
                .iter()
                .map(|line| format!("\n  | {line}"))
                .collect();
            say(
                code,
                &format!("{}: {said}", task.id),
                &site(&task.action, &task.id),
                &tail,
            );
        }
        // Each further reason a batch cannot vouch for its cases.
        for (cause, detail) in &task.case_errors {
            if task.cause.as_ref() == Some(cause) && task.detail.as_deref() == Some(detail) {
                continue;
            }
            if let Some(code) = codes::of_cause(cause, detail) {
                say(
                    code,
                    &format!("{}: {}", task.id, first_line(detail, 240)),
                    &site(&task.action, &task.id),
                    "",
                );
            }
        }
    }
    for skip in &summary.skipped {
        if let Some(code) = codes::of_skip(&skip.reason, &skip.evidence) {
            say(
                code,
                &format!("{}: {}", skip.id, cause_line(&skip.evidence, 240)),
                &site(&skip.action, &skip.id),
                "",
            );
        }
    }
    if !hook {
        for path in unselected {
            say(
                &diagnostics::NO_TARGETS,
                &format!("no action selects {path}"),
                path,
                "",
            );
        }
    }
    for file in unchecked {
        say(
            &diagnostics::UNCHECKED,
            &format!(
                "{} {}; the map's policy (unchecked withhold) withholds the verdict",
                file.path,
                file.why()
            ),
            &file.path,
            "",
        );
    }
    match &summary.cause {
        Some(Cause::NoTasks) => say(&diagnostics::NO_TASKS, "the run planned no task", "map", ""),
        Some(Cause::Interrupted) if !interrupted => say(
            &diagnostics::INTERRUPTED,
            "the run was interrupted before every task ran",
            "map",
            "",
        ),
        _ => {}
    }
    if summary.state == RunState::Complete {
        for id in &summary.failed_by_exit {
            said.push(format!(
                "note: {id} exited with its findings code, and fails the run though none of its findings reaches the threshold"
            ));
        }
        // Said once, naming the first: a lint over many groups passes
        // by the threshold in each.
        match summary.below_threshold.as_slice() {
            [] => {}
            [id] => said.push(format!(
                "note: {id} exited with its findings code, and every finding it reported lies below the threshold, which passes it"
            )),
            [id, more @ ..] => said.push(format!(
                "note: {id} and {} more task(s) exited with their findings code, and every finding they reported lies below the threshold, which passes them",
                more.len()
            )),
        }
    }
    said.iter().map(|line| format!("{line}\n")).collect()
}

/// One line per batch of a suite, saying what became of its cases, and
/// one per case that did not pass.
pub fn cases(tasks: &[TaskRecord], unrun: &[crate::cases::CaseRecord]) -> String {
    let mut out = String::new();
    for task in tasks {
        let Some(suite) = &task.suite else { continue };
        let counts = task.case_counts;
        out.push_str(&format!(
            "  cases {} of {suite}: {} dispatched, {} passed, {} failed, {} errored, {} skipped, {} not run\n",
            task.id,
            counts.dispatched.max(task.cases.len() as u64),
            counts.passed,
            counts.failed,
            counts.errored,
            counts.skipped,
            counts.not_run
        ));
        for case in &task.cases {
            if case.status == crate::cases::CaseStatus::Passed && case.selected {
                continue;
            }
            let widened = if case.selected { "" } else { " (widened)" };
            let reason = case
                .reason
                .as_deref()
                .map_or(String::new(), |reason| format!(" ({reason})"));
            out.push_str(&format!(
                "    {} {suite}::{}{reason}{widened}\n",
                case.status.as_str(),
                case.case
            ));
        }
    }
    for case in unrun {
        out.push_str(&format!(
            "    {} {}::{} ({})\n",
            case.status.as_str(),
            case.suite,
            case.case,
            case.reason.as_deref().unwrap_or("not-run")
        ));
    }
    out
}

/// The diagnostic of each suite whose selected cases did not run
/// because a skip removed their batch: no task was made for them, or
/// the task made was skipped.
pub fn unrun(tasks: &[TaskRecord], unrun: &[crate::cases::CaseRecord]) -> String {
    let mut by_suite: std::collections::BTreeMap<&str, (usize, &str)> =
        std::collections::BTreeMap::new();
    let skipped = tasks
        .iter()
        .flat_map(|task| &task.cases)
        .filter(|case| case.reason.as_deref() == Some("batch-skipped"));
    // A case no batch could be made for is said by what kept it.
    let unplanned =
        |case: &&crate::cases::CaseRecord| case.reason.as_deref() != Some("partition-impossible");
    for case in unrun.iter().filter(unplanned).chain(skipped) {
        let entry = by_suite
            .entry(case.suite.as_str())
            .or_insert((0, case.detail.as_deref().unwrap_or("its batch was skipped")));
        entry.0 += 1;
    }
    by_suite
        .into_iter()
        .map(|(suite, (count, reason))| {
            diagnostics::render(
                diagnostics::Level::Error,
                &diagnostics::BATCH_SKIPPED,
                &format!("{suite}: {count} selected case(s) did not run: {reason}"),
                suite,
                None,
            ) + "\n"
        })
        .collect()
}
