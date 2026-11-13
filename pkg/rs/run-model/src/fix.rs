//! Fix and generate decisions: what a write form may write, how the
//! writes it made are classified, and drift between two snapshots of a
//! generator's outputs.
//!
//! The declaration says nothing about write scope; it follows from the
//! task. A fixer may write its members: the files its group selects, the
//! files of the directories it was given, the trees of its units. A
//! generator may write its declared outputs and nothing else. Generated
//! outputs are never a fixer's to write.

use std::collections::BTreeMap;

use crate::glob::{GlobSet, parent, under};
use crate::index::Index;
use crate::mapped::FIXTURE_TAG;
use crate::model::{ActionKind, Decls, On, Severity};
use crate::outcome::{Kill, TaskResult};
use crate::plan::{self, Task};
use crate::record::Finding;
use crate::scope::Scope;
use crate::status::{Cause, TaskStatus};

/// What a write a task made amounts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WriteClass {
    /// Inside what the task may write and inside the request.
    InRequest,
    /// Inside what the task may write, outside the request: the fixer
    /// was wider than the request. Put the file back and report it.
    OutsideRequestRestore,
    /// The same, under `--widen`: the write stays.
    OutsideRequestKept,
    /// Outside what the task may write: `fix-escape`, or for a
    /// generator `generate-escape`.
    Escape,
    /// A generated output some generator owns: never a fixer's to write.
    GeneratedOutput,
}

/// What a write task may write, resolved once per task.
pub struct WriteScope<'a> {
    task: &'a Task,
    own_outputs: GlobSet,
    generated: GlobSet,
    generator: bool,
}

impl<'a> WriteScope<'a> {
    pub fn new(decls: &Decls, index: &dyn Index, task: &'a Task) -> WriteScope<'a> {
        let own: Vec<String> = task.outputs.clone();
        let others: Vec<String> = plan::generated_outputs(decls, index)
            .into_iter()
            .filter(|(action, _)| *action != task.action)
            .map(|(_, pattern)| pattern)
            .collect();
        WriteScope {
            task,
            own_outputs: GlobSet::new(&own),
            generated: GlobSet::new(&others),
            generator: task.kind == ActionKind::Generate,
        }
    }

    /// Whether the task may write the path at all.
    pub fn may_write(&self, path: &str) -> bool {
        if self.generator {
            return self.own_outputs.matches(path);
        }
        if self.generated.matches(path) {
            return false;
        }
        match self.task.on {
            On::Files => self
                .task
                .members
                .iter()
                .chain(&self.task.extent)
                .any(|member| member == path),
            On::Dirs => self
                .task
                .members
                .iter()
                .any(|member| member == parent(path)),
            On::Units | On::Workspaces => {
                self.task.members.iter().any(|member| under(path, member))
            }
            On::Repo | On::Commits => true,
        }
    }

    /// The indexed files the task may write: what the executor hashes
    /// before the task and may have to restore. A generator is also
    /// watched over the outputs other generators own, so that it is
    /// caught writing them.
    pub fn watch(&self, index: &dyn Index) -> Vec<String> {
        index
            .files()
            .iter()
            .filter(|file| {
                self.may_write(&file.path) || (self.generator && self.generated.matches(&file.path))
            })
            .map(|file| file.path.clone())
            .collect()
    }

    /// Classifies one observed write.
    pub fn classify(&self, scope: &Scope, path: &str, widen: bool) -> WriteClass {
        if self.generator {
            return if self.own_outputs.matches(path) {
                WriteClass::InRequest
            } else {
                WriteClass::Escape
            };
        }
        if self.generated.matches(path) {
            WriteClass::GeneratedOutput
        } else if !self.may_write(path) {
            WriteClass::Escape
        } else if scope.contains(path) {
            WriteClass::InRequest
        } else if widen {
            WriteClass::OutsideRequestKept
        } else {
            WriteClass::OutsideRequestRestore
        }
    }
}

/// What the executor saw of a write form.
#[derive(Clone, Debug, Default)]
pub struct Written<'a> {
    /// `None`: ended by a signal.
    pub exit: Option<i32>,
    pub kill: Option<Kill>,
    /// Every file whose content differs from before the task, created
    /// and deleted files included.
    pub changed: &'a [String],
    /// The head and tail of the output, for an error report.
    pub excerpt: String,
}

/// The verdict on a write form, and what the executor does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteOutcome {
    pub result: TaskResult,
    /// The writes that stand, for the task record's `changed`.
    pub changed: Vec<String>,
    /// Writes outside the request to put back.
    pub restore: Vec<String>,
    /// Writes the task had no right to make (escapes and generated
    /// outputs); the run fails with them, and the executor may put them
    /// back as well.
    pub escaped: Vec<String>,
}

/// Judges a finished write form: a fix form, or a generator run in
/// place. Its exit must be an `ok` exit; its writes are accounted for by
/// what changed, not by what it printed.
pub fn settle_write(
    decls: &Decls,
    index: &dyn Index,
    scope: &Scope,
    task: &Task,
    widen: bool,
    written: &Written<'_>,
) -> WriteOutcome {
    let write_scope = WriteScope::new(decls, index, task);
    let mut changed = Vec::new();
    let mut restore = Vec::new();
    let mut escaped = Vec::new();
    let mut generated = 0;
    let mut kept_fixtures = 0;
    // Fixture data is kept as it is: what a fixer wrote into it is put
    // back, as what it wrote outside the request is.
    let fixture = |path: &str| {
        task.kind != ActionKind::Generate
            && index
                .file(path)
                .is_some_and(|file| file.tags.iter().any(|tag| tag == FIXTURE_TAG))
    };
    for path in written.changed {
        if fixture(path) {
            kept_fixtures += 1;
            restore.push(path.clone());
            continue;
        }
        match write_scope.classify(scope, path, widen) {
            WriteClass::InRequest | WriteClass::OutsideRequestKept => changed.push(path.clone()),
            WriteClass::OutsideRequestRestore => restore.push(path.clone()),
            WriteClass::Escape => escaped.push(path.clone()),
            WriteClass::GeneratedOutput => {
                generated += 1;
                escaped.push(path.clone());
            }
        }
    }
    let mut result = TaskResult::new(written.excerpt.clone());
    let ok = decls
        .action(&task.action)
        .and_then(|action| action.form(task.form))
        .map(|form| form.ok.clone())
        .unwrap_or_else(|| vec![0]);
    let some = |paths: &[String]| {
        let shown: Vec<&str> = paths.iter().take(4).map(String::as_str).collect();
        format!(
            "{}{}",
            shown.join(", "),
            if paths.len() > 4 { " …" } else { "" }
        )
    };
    if let Some(kill) = &written.kill {
        result.partial = true;
        result = result.fail(
            Cause::Timeout,
            format!(
                "killed after {}s (limit from {})",
                kill.limit_secs, kill.source
            ),
        );
    } else if !escaped.is_empty() {
        let (cause, what) = if task.kind == ActionKind::Generate {
            (Cause::GenerateEscape, "wrote outside its declared outputs")
        } else if generated == escaped.len() {
            (Cause::FixEscape, "wrote generated output(s)")
        } else {
            (Cause::FixEscape, "wrote outside what it was given")
        };
        result = result.fail(cause, format!("{what}: {}", some(&escaped)));
    } else {
        match written.exit {
            None => result = result.fail(Cause::Killed, "ended by a signal".to_string()),
            Some(code) if !ok.contains(&code) => {
                result = result.fail(
                    Cause::WriterFailed,
                    format!("exit {code} is not an ok exit of the write form"),
                );
            }
            Some(_) => {
                result.status = if changed.is_empty() {
                    TaskStatus::Clean
                } else {
                    TaskStatus::Changed
                };
                if !restore.is_empty() {
                    let what = if kept_fixtures == restore.len() {
                        "of fixture data"
                    } else if kept_fixtures == 0 {
                        "outside the request"
                    } else {
                        "outside the request or of fixture data"
                    };
                    result.detail = Some(format!(
                        "restored {} file(s) {what}: {}",
                        restore.len(),
                        some(&restore)
                    ));
                }
            }
        }
    }
    changed.sort();
    restore.sort();
    escaped.sort();
    WriteOutcome {
        result,
        changed,
        restore,
        escaped,
    }
}

/// Compares a generator's outputs before and after it ran: each
/// differing, missing or extra output is a fixable `drift` finding.
/// The snapshots map output paths to their content, or a digest of it.
pub fn drift<D: PartialEq>(
    task: &Task,
    committed: &BTreeMap<String, D>,
    generated: &BTreeMap<String, D>,
) -> Vec<Finding> {
    let mut paths: Vec<&String> = committed.keys().chain(generated.keys()).collect();
    paths.sort();
    paths.dedup();
    let mut out = Vec::new();
    for path in paths {
        let what = match (committed.get(path), generated.get(path)) {
            (Some(before), Some(after)) if before == after => continue,
            (Some(_), Some(_)) => "differs from what the generator writes",
            (Some(_), None) => "is no longer generated",
            (None, _) => "is not committed",
        };
        let mut finding = Finding::new(&task.action, task.tool.as_deref());
        finding.rule = Some("drift".to_string());
        finding.severity = Severity::Error;
        finding.message = format!("generated output {what}");
        finding.path = Some(path.clone());
        finding.fixable = true;
        out.push(finding);
    }
    out
}

/// Folds a drift comparison into the result of the generator's run.
/// `escaped` lists what the run wrote outside its declared outputs.
pub fn settle_drift(
    task: &Task,
    mut result: TaskResult,
    drift: Vec<Finding>,
    escaped: &[String],
) -> TaskResult {
    if !matches!(result.status, TaskStatus::Clean | TaskStatus::Findings) {
        return result;
    }
    if !escaped.is_empty() {
        let shown: Vec<&str> = escaped.iter().take(4).map(String::as_str).collect();
        return result.fail(
            Cause::GenerateEscape,
            format!(
                "{} wrote outside its declared outputs: {}",
                task.action,
                shown.join(", ")
            ),
        );
    }
    result.all_findings.extend(drift.iter().cloned());
    result.findings.extend(drift);
    result.status = if result.findings.is_empty() {
        TaskStatus::Clean
    } else {
        TaskStatus::Findings
    };
    result
}
