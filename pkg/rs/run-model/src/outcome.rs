//! From a finished process to a task result. Classification precedes
//! filtering: an unreadable failure, or one wholly outside the request,
//! is never clean.

use std::collections::BTreeMap;

use crate::index::{self, Index};
use crate::model::{Decls, Form, FormName, Format, OutcomeClass, Ref, Severity, Stream};
use crate::parse::{self, ParseCx, ParseError, json, jsonpath};
use crate::plan::{Mode, Task};
use crate::record::{Finding, TestRecord};
use crate::scope::Scope;
use crate::status::{Cause, SkipReason, TaskStatus};

/// A task killed at its time limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kill {
    pub limit_secs: u64,
    /// Where the limit came from: the action, a repository setting, the
    /// engine's default.
    pub source: String,
}

/// What the executor saw of one process.
#[derive(Clone, Debug, Default)]
pub struct Observed<'a> {
    pub stdout: &'a [u8],
    pub stderr: &'a [u8],
    /// `None`: ended by a signal.
    pub exit: Option<i32>,
    pub kill: Option<Kill>,
    /// What each adapter parser's sub-process wrote, by parser name.
    pub adapter: BTreeMap<Ref, Vec<u8>>,
}

/// What interpretation needs beside the task.
pub struct Interpret<'a> {
    pub decls: &'a Decls,
    pub index: &'a dyn Index,
    /// The repository root as absolute paths, every spelling a tool may
    /// print.
    pub roots: &'a [String],
    /// The request, for the filter on widened tasks.
    pub scope: &'a Scope,
    /// The run's threshold, which judges a findings exit by the findings
    /// the parsers read; absent: any finding fails.
    pub fail_on: Option<Severity>,
    /// The run tests the committed tree (no `--work`) of a map that holds
    /// it to no committed test code ([`Decls::no_committed_tests`]).
    pub no_committed_tests: bool,
}

/// How the output is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Findings, tests and a status.
    Verdict,
    /// Only whether the exit says "satisfied".
    Probe,
}

/// What became of one `accept` of the action's findings in a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcceptState {
    /// The file's bytes are the accepted ones: the findings the task
    /// reported there, by rule, are left out of its verdict.
    Accepted { rules: Vec<String> },
    /// The task found something in the file and its bytes are not the
    /// accepted ones: the findings stand. `actual` is the file's digest,
    /// or why it could not be read.
    Stale { actual: String },
    /// The task checked the file and found nothing there.
    Unused,
}

/// One `accept` of the action's findings, judged in one task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Acceptance {
    pub file: String,
    pub sha256: String,
    pub reason: String,
    /// Where the acceptance is written.
    pub site: String,
    pub state: AcceptState,
}

/// What one invocation amounted to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskResult {
    pub status: TaskStatus,
    pub cause: Option<Cause>,
    /// One line of evidence for the cause.
    pub detail: Option<String>,
    /// The findings to report: inside the request, de-duplicated.
    pub findings: Vec<Finding>,
    /// Everything the tool said, before the request filter. Gates read
    /// these: an error outside the request still blocks its member.
    pub all_findings: Vec<Finding>,
    pub tests: Vec<TestRecord>,
    /// Values the form's `capture` nodes took from the output.
    pub captures: Vec<(String, String)>,
    /// How many findings the request filter left out.
    pub outside_request: usize,
    /// The head and tail of the output, for error reports.
    pub excerpt: String,
    /// The task was killed; what was parsed before is kept.
    pub partial: bool,
    /// A probe's answer.
    pub satisfied: Option<bool>,
    /// The exit, or an outcome rule, said "failure": for a prerequisite
    /// this means what it was to produce cannot be relied on, whatever
    /// the findings.
    pub failure: bool,
    /// A findings exit the threshold passes: each finding was read with
    /// its severity, in the request or not, and lies below `fail-on`.
    /// It fails nothing, and still fails a prerequisite. Never set for
    /// the `exit` parser's own finding or a failure nothing was read of.
    pub below_threshold: bool,
    /// The action's acceptances this task judged.
    pub acceptances: Vec<Acceptance>,
}

impl TaskResult {
    /// A clean result with nothing in it; `excerpt` is the head and tail
    /// of the output.
    pub fn new(excerpt: String) -> TaskResult {
        TaskResult {
            status: TaskStatus::Clean,
            cause: None,
            detail: None,
            findings: Vec::new(),
            all_findings: Vec::new(),
            tests: Vec::new(),
            captures: Vec::new(),
            outside_request: 0,
            excerpt,
            partial: false,
            satisfied: None,
            failure: false,
            below_threshold: false,
            acceptances: Vec::new(),
        }
    }

    /// The same result as a tool error with a cause and its evidence.
    pub fn fail(mut self, cause: Cause, detail: String) -> TaskResult {
        self.status = TaskStatus::Error;
        self.cause = Some(cause);
        self.detail = Some(detail);
        self
    }

    /// A result for a task that did not run.
    pub fn skipped(reason: SkipReason, evidence: &str) -> TaskResult {
        let mut result = TaskResult::new(String::new());
        result.status = TaskStatus::Skipped;
        result.cause = Some(Cause::Skip(reason));
        result.detail = Some(evidence.to_string());
        result
    }

    /// A result for a task whose arguments name values nothing provides;
    /// `None` when the task can run as planned.
    pub fn unresolved(task: &Task) -> Option<TaskResult> {
        let first = task.errors.first()?;
        Some(TaskResult::new(String::new()).fail(Cause::UnresolvedPlaceholder, first.to_string()))
    }

    /// A result for a task whose process could not be started.
    pub fn spawn_failed(why: &str) -> TaskResult {
        TaskResult::new(String::new()).fail(Cause::SpawnFailed, why.to_string())
    }
}

/// The head and tail of a process's output, for error reports: stderr
/// when it says anything, else stdout.
pub fn excerpt(out: &str, err: &str) -> String {
    let text = if err.trim().is_empty() {
        out.trim()
    } else {
        err.trim()
    };
    let text = parse::strip_ansi(text);
    let count = text.chars().count();
    if count <= 3000 {
        return text.into_owned();
    }
    let head: String = text.chars().take(1200).collect();
    format!("{head}\n…\n{}", parse::tail(&text, 1500))
}

/// The named values a form's `capture` nodes take from the JSON lines of
/// the stream each reads: its own, else the form's. A capture's `prefix`
/// is written before each key it reads.
pub fn captures(form: &Form, stdout: &str, stderr: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for spec in &form.captures {
        let text = match spec.stream.unwrap_or(form.stream) {
            Stream::Stdout => stdout.to_string(),
            Stream::Stderr => stderr.to_string(),
            Stream::Both => format!("{stdout}\n{stderr}"),
        };
        let records = json::values(&text, crate::model::Framing::Lines).unwrap_or_default();
        for record in &records {
            if !json::passes(record, &spec.wheres) {
                continue;
            }
            let key = jsonpath::texts(record, &spec.key)
                .into_iter()
                .next()
                .map(|key| format!("{}{key}", spec.prefix.as_deref().unwrap_or_default()));
            let value = jsonpath::texts(record, &spec.value).into_iter().next();
            if let (Some(key), Some(value)) = (key, value) {
                out.retain(|(existing, _)| *existing != key);
                out.push((key, value));
            }
        }
    }
    out
}

/// De-duplicates findings on (path, range, rule, message), and origin
/// for those without a path. Of the findings one key gathers, the place
/// of the first is kept with the highest severity any of them has; it is
/// fixable when any is, and incomplete when any is.
pub fn dedup(findings: Vec<Finding>) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::with_capacity(findings.len());
    let mut seen = std::collections::BTreeMap::new();
    for finding in findings {
        let (path, range, rule, message, origin) = finding.identity();
        let key = (
            path.map(str::to_string),
            range,
            rule.map(str::to_string),
            message.to_string(),
            origin.map(str::to_string),
        );
        match seen.get(&key) {
            Some(&at) => {
                let kept: &mut Finding = &mut out[at];
                let fixable = kept.fixable || finding.fixable;
                let incomplete = kept.incomplete || finding.incomplete;
                if finding.severity > kept.severity {
                    *kept = finding;
                }
                kept.fixable = fixable;
                kept.incomplete = incomplete;
            }
            None => {
                seen.insert(key, out.len());
                out.push(finding);
            }
        }
    }
    out
}

enum Class {
    Ok,
    Failure,
    Error(Cause, String),
    Skip(String),
}

fn classify(
    form: &Form,
    observed: &Observed<'_>,
    out: &str,
    err: &str,
) -> Result<Class, ParseError> {
    for rule in &form.outcomes {
        if rule.exit.is_some() && rule.exit != observed.exit {
            continue;
        }
        if let Some(pattern) = &rule.pattern {
            let regex = parse::compile(&format!("(?m){pattern}"))?;
            let text = match rule.stream.unwrap_or(form.stream) {
                Stream::Stdout => out.to_string(),
                Stream::Stderr => err.to_string(),
                Stream::Both => format!("{out}\n{err}"),
            };
            if !regex.is_match(&parse::strip_ansi(&text)) {
                continue;
            }
        }
        let reason = rule.reason.clone();
        return Ok(match rule.class {
            OutcomeClass::Clean | OutcomeClass::Absent => Class::Ok,
            OutcomeClass::Findings => Class::Failure,
            OutcomeClass::Error => Class::Error(
                Cause::OutcomeError,
                reason.unwrap_or_else(|| "the output matches a declared error".to_string()),
            ),
            OutcomeClass::Skip => Class::Skip(reason.unwrap_or_else(|| "skipped".to_string())),
        });
    }
    Ok(match observed.exit {
        None => Class::Error(Cause::Killed, "ended by a signal".to_string()),
        Some(code) if form.ok.contains(&code) => Class::Ok,
        Some(code) if form.findings.contains(&code) => Class::Failure,
        Some(code) => Class::Error(
            Cause::UnexpectedExit,
            format!("exit {code} is neither an ok nor a findings exit"),
        ),
    })
}

/// The placeholder values parsers may use for a task.
pub fn parser_vars(decls: &Decls, index: &dyn Index, task: &Task) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("group.path".to_string(), task.group.clone());
    let kinds = decls
        .action(&task.action)
        .map(crate::plan::id_kinds)
        .unwrap_or_default();
    let id = index::unit_at(index, &task.group)
        .map_or(task.group.clone(), |unit| unit.id_for(&kinds).to_string());
    vars.insert("group.id".to_string(), id);
    for (name, value) in &task.vars {
        vars.insert(format!("var.{name}"), value.clone());
    }
    vars
}

/// Interprets a finished task in the form and reading its mode calls for.
pub fn interpret_task(cx: &Interpret<'_>, task: &Task, observed: &Observed<'_>) -> TaskResult {
    let reading = if task.mode == Mode::Probe {
        Reading::Probe
    } else {
        Reading::Verdict
    };
    interpret(cx, task, task.form, reading, observed)
}

/// Interprets the output of one of a task's forms. An `install` task
/// calls this with [`FormName::Check`] and [`Reading::Probe`] for its
/// probe, and with its own form for the install itself.
pub fn interpret(
    cx: &Interpret<'_>,
    task: &Task,
    form: FormName,
    reading: Reading,
    observed: &Observed<'_>,
) -> TaskResult {
    let out = String::from_utf8_lossy(observed.stdout);
    let err = String::from_utf8_lossy(observed.stderr);
    let mut result = TaskResult::new(excerpt(&out, &err));
    let Some(action) = cx.decls.action(&task.action) else {
        return result.fail(
            Cause::ParserInvalid,
            format!("{} is not declared", task.action),
        );
    };
    let Some(form) = action.form(form) else {
        return result.fail(
            Cause::ParserInvalid,
            format!("{} declares no {} form", task.action, form.as_str()),
        );
    };
    let killed = observed.kill.as_ref().map(|kill| {
        format!(
            "killed after {}s (limit from {})",
            kill.limit_secs, kill.source
        )
    });

    if reading == Reading::Probe {
        if let Some(why) = killed {
            return result.fail(Cause::Timeout, why);
        }
        let satisfied = observed.exit.is_some_and(|code| form.ok.contains(&code));
        result.satisfied = Some(satisfied);
        if !satisfied {
            result.status = TaskStatus::Skipped;
            result.cause = Some(Cause::Skip(SkipReason::NeedsInstall));
            result.detail = Some(not_installed(task));
        }
        return result;
    }

    let class = if killed.is_some() {
        Class::Ok
    } else {
        match classify(form, observed, &out, &err) {
            Ok(class) => class,
            Err(error) => return result.fail(Cause::ParserInvalid, error.to_string()),
        }
    };
    let failure = match class {
        Class::Ok => false,
        Class::Failure => true,
        Class::Skip(reason) => {
            result.status = TaskStatus::Skipped;
            result.detail = Some(format!(
                "declared outcome for exit {}",
                observed
                    .exit
                    .map_or("-".to_string(), |code| code.to_string())
            ));
            result.cause = Some(Cause::Skip(SkipReason::Declared(reason)));
            return result;
        }
        Class::Error(cause, detail) => return settle_error(task, result.fail(cause, detail)),
    };
    result.failure = failure;
    result.captures = captures(form, &out, &err);

    let mut vars = parser_vars(cx.decls, cx.index, task);
    // `{group.root}` is the group's directory, absolute as tools print
    // it; the finding's path is read back from the root.
    if let Some(root) = cx.roots.first() {
        let group = if task.group == "." {
            root.clone()
        } else {
            format!("{}/{}", root.trim_end_matches('/'), task.group)
        };
        vars.insert("group.root".to_string(), group);
    }
    let parse_cx = ParseCx {
        index: cx.index,
        roots: cx.roots,
        cwd: &task.cwd,
        action: &task.action,
        task: &task.id,
        tool: task.tool.as_deref(),
        vars: &vars,
        protocol: task.batch.as_ref().is_some_and(|batch| batch.protocol),
    };
    let mut findings: Vec<Finding> = Vec::new();
    let mut exit_only = true;
    let mut reads_tests = false;
    // A test parser that read no test and no summary, held until the
    // other parsers have read: a failure exit whose error findings say
    // why no test ran (a test build that failed) is their verdict.
    let mut no_test_ran: Option<ParseError> = None;
    for parse_use in &form.parses {
        let Some(parser) = cx.decls.parsers.get(&parse_use.parser) else {
            return settle_error(
                task,
                result.fail(
                    Cause::ParserInvalid,
                    format!("parser {} is not declared", parse_use.parser),
                ),
            );
        };
        exit_only &= parser.format == Format::Exit;
        reads_tests |= parser.reads_tests();
        let text = match parse_use.stream.unwrap_or(form.stream) {
            Stream::Stdout => out.to_string(),
            Stream::Stderr => err.to_string(),
            Stream::Both => format!("{out}\n{err}"),
        };
        let adapter = observed
            .adapter
            .get(&parse_use.parser)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        match parse::run(parser, parse_use, &text, adapter.as_deref(), &parse_cx) {
            Ok(parsed) => {
                findings.extend(parsed.findings);
                result.tests.extend(parsed.tests);
            }
            // What a killed task printed may end anywhere.
            Err(_) if killed.is_some() => {}
            Err(error @ ParseError::NoTestRan(_)) if failure => {
                no_test_ran.get_or_insert(error);
            }
            Err(error) => {
                let cause = match error {
                    ParseError::Unreadable(_) | ParseError::NoTestRan(_) => {
                        Cause::UnparseableOutput
                    }
                    ParseError::CountMismatch { .. } => Cause::TestCountMismatch,
                    ParseError::Declaration(_) => Cause::ParserInvalid,
                };
                return settle_error(task, result.fail(cause, error.to_string()));
            }
        }
    }
    if let Some(error) = no_test_ran
        && !findings
            .iter()
            .any(|finding| finding.severity == crate::model::Severity::Error)
    {
        return settle_error(
            task,
            result.fail(Cause::UnparseableOutput, error.to_string()),
        );
    }
    let mut findings = dedup(findings);
    // Findings of a concern another action serves on the file are not
    // this task's to report; a failure they alone made is none.
    let read = findings.len();
    findings.retain(|finding| {
        !task
            .withheld
            .iter()
            .any(|held| held.covers(finding.path.as_deref(), finding.rule.as_deref()))
    });
    // What the action accepts in a file whose bytes are the accepted
    // ones is no finding of the task's; a failure only they made is
    // none.
    result.acceptances = accept(
        &action.accepts,
        task,
        cx.roots.first().map(String::as_str),
        &mut findings,
        killed.is_some(),
    );
    let failure = failure && !(findings.is_empty() && read > 0);
    result.failure = failure;
    // A findings exit whose every finding the parsers read lies below
    // the threshold fails nothing. Read before the request filter: one
    // outside the request at the threshold keeps the exit's verdict.
    result.below_threshold = failure && below(&findings, cx.fail_on);

    if let Some(why) = killed {
        result.partial = true;
        for finding in &mut findings {
            finding.partial = true;
        }
        result.all_findings = findings.clone();
        result.findings = filter(cx.scope, task, findings).0;
        return settle_error(task, result.fail(Cause::Timeout, why));
    }

    if failure && findings.is_empty() {
        if !exit_only {
            return settle_error(
                task,
                result.fail(
                    Cause::NonzeroNoFindings,
                    "the exit says findings and the parsers read none".to_string(),
                ),
            );
        }
        // The failure itself is the finding; the output tail is its detail.
        let constants = form
            .parses
            .first()
            .map(|parse_use| parse_use.constants.clone())
            .unwrap_or_default();
        let mut finding = Finding::new(&task.action, task.tool.as_deref());
        finding.rule = Some(constants.rule.unwrap_or_else(|| task.action.clone()));
        finding.severity = constants.severity.unwrap_or(crate::model::Severity::Error);
        let exit = observed
            .exit
            .map_or("-".to_string(), |code| code.to_string());
        finding.message = constants
            .message
            .unwrap_or_else(|| format!("{} failed (exit {exit})", task.action));
        finding.detail = Some(parse::tail(&result.excerpt, 4000));
        // Of this task: two tasks of one action that fail alike are two
        // findings, not one.
        finding.origin = Some(task.id.clone());
        findings.push(finding);
    }
    // A test action vouches for what it executed: tests skipped, or
    // findings beside no executed test, are no verdict on the code.
    let executed = result
        .tests
        .iter()
        .filter(|test| test.status != crate::model::TestStatus::Skipped)
        .count();
    if action.kind == crate::model::ActionKind::Test && executed == 0 {
        let skipped = result.tests.len();
        // Under a map that holds the tree to no test code, a test task
        // outside a suite that found no test and reported nothing passes
        // itself by, as a declared "no tests collected" does.
        if cx.no_committed_tests
            && reads_tests
            && skipped == 0
            && findings.is_empty()
            && task.batch.is_none()
            && !cx.decls.suite_actions.contains_key(&task.action)
        {
            result.status = TaskStatus::Skipped;
            result.cause = Some(Cause::Skip(SkipReason::NoCommittedTests));
            result.detail = Some(
                "no test ran, and the map's committed-tests strict holds the tree to no test code"
                    .to_string(),
            );
            return result;
        }
        let mut what = if !reads_tests {
            "the parsers read no test verdict".to_string()
        } else if skipped > 0 {
            format!("no test ran: {skipped} test(s) skipped")
        } else {
            "no test ran".to_string()
        };
        if !findings.is_empty() {
            what.push_str(&format!("; {} finding(s) kept", findings.len()));
        }
        result.all_findings = findings.clone();
        result.findings = filter(cx.scope, task, findings).0;
        return settle_error(task, result.fail(Cause::Vacuous, what));
    }

    let incomplete = findings
        .iter()
        .find(|finding| finding.incomplete)
        .map(|finding| {
            format!(
                "{} at {}; other findings may be missing",
                finding.rule.as_deref().unwrap_or("a record"),
                finding.path.as_deref().unwrap_or("-")
            )
        });
    result.all_findings = findings.clone();
    let (kept, outside) = filter(cx.scope, task, findings);
    result.outside_request = outside.len();
    result.findings = kept;
    if failure && !result.below_threshold && result.findings.is_empty() && !outside.is_empty() {
        // The tool failed on something outside the request: the request
        // was not verified, which is neither clean nor a finding in it.
        let mut places: Vec<String> = outside
            .iter()
            .map(|finding| {
                finding
                    .unit
                    .clone()
                    .or(finding.path.clone())
                    .unwrap_or_default()
            })
            .collect();
        places.sort();
        places.dedup();
        result.status = TaskStatus::Unverified;
        result.cause = Some(Cause::OutsideRequest);
        result.detail = Some(format!(
            "{} finding(s) outside the request, in {}",
            outside.len(),
            places.join(", ")
        ));
        return result;
    }
    if let Some(why) = incomplete {
        return settle_error(task, result.fail(Cause::Incomplete, why));
    }
    result.status = if result.findings.is_empty() {
        TaskStatus::Clean
    } else {
        TaskStatus::Findings
    };
    result
}

/// Judges the action's acceptances against the task's findings: the
/// accepted bytes take a file's findings out, other bytes are stale, a
/// checked file with none is unused; an unchecked file is not judged.
fn accept(
    accepts: &[crate::model::FindingAccept],
    task: &Task,
    root: Option<&str>,
    findings: &mut Vec<Finding>,
    killed: bool,
) -> Vec<Acceptance> {
    use sha2::{Digest, Sha256};
    let mut judged = Vec::new();
    for accept in accepts {
        let named = |finding: &Finding| finding.path.as_deref() == Some(accept.file.as_str());
        let state = if !findings.iter().any(named) {
            if killed || !checks(task, &accept.file) {
                continue;
            }
            AcceptState::Unused
        } else {
            let digest = root
                .ok_or_else(|| "the repository root is not known".to_owned())
                .and_then(|root| {
                    std::fs::read(std::path::Path::new(root).join(&accept.file))
                        .map_err(|error| format!("unreadable ({error})"))
                })
                .map(|bytes| {
                    Sha256::digest(&bytes)
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                });
            match digest {
                Ok(actual) if actual == accept.sha256 => {
                    let mut rules: Vec<String> = findings
                        .iter()
                        .filter(|finding| named(finding))
                        .map(|finding| finding.rule.clone().unwrap_or_else(|| "-".to_owned()))
                        .collect();
                    rules.sort();
                    rules.dedup();
                    findings.retain(|finding| !named(finding));
                    AcceptState::Accepted { rules }
                }
                Ok(actual) | Err(actual) => AcceptState::Stale { actual },
            }
        };
        judged.push(Acceptance {
            file: accept.file.clone(),
            sha256: accept.sha256.clone(),
            reason: accept.reason.clone(),
            site: accept.site.clone(),
            state,
        });
    }
    judged
}

/// Whether a task checked a file: it is one of the members, or lies in
/// one, or the task runs over its whole group.
fn checks(task: &Task, file: &str) -> bool {
    let within = |dir: &str| {
        let dir = dir.trim_end_matches('/');
        dir == "." || dir.is_empty() || file == dir || file.starts_with(&format!("{dir}/"))
    };
    if task.members.is_empty() {
        return within(&task.group);
    }
    task.members.iter().any(|member| within(member))
}

/// Whether findings the parsers read all lie below the threshold; not
/// when none was read or no threshold is set.
pub fn below(findings: &[Finding], fail_on: Option<Severity>) -> bool {
    fail_on.is_some_and(|threshold| {
        !findings.is_empty() && findings.iter().all(|finding| finding.severity < threshold)
    })
}

/// A widened task whose tool failed cannot vouch for the request: it is
/// unverified, with the failure as its cause.
fn settle_error(task: &Task, mut result: TaskResult) -> TaskResult {
    if task.widened && result.status == TaskStatus::Error {
        result.status = TaskStatus::Unverified;
    }
    result
}

/// The request filter: on a widened task, a finding is kept when it has
/// no path, lies inside the request, or lies on something that contains
/// the request (its package, its unit).
fn filter(scope: &Scope, task: &Task, findings: Vec<Finding>) -> (Vec<Finding>, Vec<Finding>) {
    if !task.widened || scope.is_whole() {
        return (findings, Vec::new());
    }
    // A test that fails is the request's whatever file it lies in: a
    // request for a source file runs the tests that exercise it, and
    // they lie elsewhere. What else a test run reports (a warning of the
    // build it compiled) is filtered as any task's.
    findings.into_iter().partition(|finding| {
        finding.test_failure
            || finding
                .path
                .as_deref()
                .is_none_or(|path| scope.touches(path))
    })
}

/// The prerequisite a `prerequisite-failed` skip names, read back from
/// the evidence `prerequisite_cause` wrote (`ID (STATUS[, CAUSE])`);
/// `None` for any other evidence.
pub fn failed_prerequisite(detail: &str) -> Option<&str> {
    let body = detail.strip_suffix(')')?;
    let at = body.rfind(" (")?;
    Some(&body[..at])
}

/// Why an install action's probe that does not hold withholds what
/// needs it, with the command that installs it: `relmap install` of the
/// action over its group.
fn not_installed(task: &Task) -> String {
    let only = if task.group == "." {
        format!("relmap install --only {}", task.action)
    } else {
        format!("relmap install --only {} {}", task.action, task.group)
    };
    format!(
        "{} is not satisfied; run install: its probe does not hold, as after a checkout, \
         rebase or edit that changed what it installs from; `{only}` installs it",
        task.id
    )
}

/// Why a task cannot run because of what it needs: the first of its
/// prerequisites (`needs`, as the planner linked them) that did not
/// deliver. An unsatisfied install probe is `needs-install`; a
/// prerequisite that failed, was skipped or could not be verified is
/// `prerequisite-failed`. `None` when every prerequisite delivered.
pub fn prerequisite_cause(needs: &[(&Task, &TaskResult)]) -> Option<(SkipReason, String)> {
    for (task, result) in needs {
        if task.mode == Mode::Probe {
            if result.satisfied != Some(true) {
                return Some((SkipReason::NeedsInstall, not_installed(task)));
            }
            continue;
        }
        let delivered = result.status.ran() && !result.failure;
        if !delivered {
            let why = result
                .cause
                .as_ref()
                .map_or(String::new(), |cause| format!(", {}", cause.as_str()));
            return Some((
                SkipReason::PrerequisiteFailed,
                format!("{} ({}{why})", task.id, result.status.as_str()),
            ));
        }
    }
    None
}
