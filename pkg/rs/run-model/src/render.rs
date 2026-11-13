//! The human view, for stderr: one line per task, the skipped actions,
//! the findings grouped by file, and a closing line.

use crate::record::{Finding, SummaryRecord, TaskRecord};
use crate::status::{Skip, TaskStatus};

fn first_line(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or("");
    if line.chars().count() <= limit {
        line.to_string()
    } else {
        format!("{}…", line.chars().take(limit).collect::<String>())
    }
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
    }
    for skip in skips {
        let note = if skip.evidence.is_empty() {
            skip.reason.as_str().to_string()
        } else {
            format!("{}: {}", skip.reason.as_str(), skip.evidence)
        };
        out.push_str(&format!(
            "{:<width$}  {:<5} {:<10} {:>5} {:>5} {:>9} {:>7}  {}\n",
            skip.id, "", "skipped", "", "", "", "", note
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
    out
}
