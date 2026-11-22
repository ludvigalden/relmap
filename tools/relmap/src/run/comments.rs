//! The `comments` task of `relmap check`: each mapped file's comment
//! blocks against the limits of its kind. Read-only.

use std::path::Path;

use diagnostics::Level;
use run_model::comments::{Policy, generated, over};
use run_model::glob::under;
use run_model::record::{Finding, TaskRecord};
use run_model::status::TaskStatus;

use super::World;

/// The name of the task, and of the action its findings carry.
pub(crate) const TASK: &str = "comments";

/// The task over the mapped files under `paths` (every one, when
/// empty); `None` when the map declares no comment check. Fixture data
/// and generated files are not read. Every disable in force is said on
/// standard error, on every run.
pub(crate) fn task(world: &World, paths: &[String]) -> Option<(TaskRecord, Vec<Finding>)> {
    let policy = run_model::comments::policy(&world.mapped.declared)?;
    let started = std::time::Instant::now();
    let mut findings = Vec::new();
    let mut read = 0;
    let mut blocks = 0;
    let mut excused = 0;
    for file in world.mapped.index.files() {
        let path = file.path.as_str();
        if file.fixture
            || file.tags.contains("generated")
            || !(paths.is_empty() || paths.iter().any(|asked| under(path, asked)))
        {
            continue;
        }
        let Some(reading) = policy.reading(path) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(world.root.join(path)) else {
            continue;
        };
        if generated(&text) {
            continue;
        }
        read += 1;
        let found = over(
            &text,
            reading.delimiter,
            reading.limits,
            path.ends_with(".rs"),
        );
        blocks += found.len();
        if reading.excused.is_some() {
            excused += found.len();
            continue;
        }
        for block in found {
            let mut finding = Finding::new(TASK, None);
            finding.rule = Some(diagnostics::COMMENT_BLOCK.code().to_owned());
            finding.severity = run_model::model::Severity::Error;
            finding.message = format!(
                "{path}:{}: a {} comment block of {} line(s) and {} character(s) is over its limits ({})",
                block.line,
                reading.kind,
                block.lines,
                block.chars,
                reading.limits.shown()
            );
            finding.path = Some(path.to_owned());
            finding.line = Some(block.line);
            findings.push(finding);
        }
    }
    say_excuses(world, &policy);
    let mut record = super::scan::record_named(TASK);
    record.findings = findings.len() as u64;
    if !findings.is_empty() {
        record.status = TaskStatus::Findings;
    }
    record.failed = !findings.is_empty();
    record.detail = Some(format!(
        "{read} file(s); {blocks} block(s) over their limits, {excused} excused"
    ));
    record.seconds = started.elapsed().as_secs_f64();
    Some((record, findings))
}

/// Every disable in force, with its reason.
fn say_excuses(world: &World, policy: &Policy) {
    for excuse in &policy.excuses {
        let at = crate::paths::shown(&world.root, Path::new(excuse.site.path()));
        let at = match excuse.site.position() {
            Some((line, column)) => format!("{at}:{line}:{column}"),
            None => at,
        };
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Info,
                &diagnostics::COMMENT_EXCUSED,
                &format!(
                    "disable {} {}: {}",
                    excuse.kind,
                    excuse.shown(),
                    excuse.reason
                ),
                &at,
                None,
            )
        );
    }
}
