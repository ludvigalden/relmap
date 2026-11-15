//! What a suite-bound action is handed and what it hands back: the
//! batch of cases one invocation of the engine is given, the record of
//! each case, and the reconciliation of the two. The suites themselves,
//! the discovery of their cases and the selection belong to the test
//! layer; nothing here reads a declaration.
//!
//! Reconciliation never repairs: a case reported twice keeps neither
//! record, a case the engine was not handed is not adopted, and a case
//! it was handed and did not report is given a record that says so.

use std::collections::BTreeMap;

use crate::model::{Ref, TestStatus};
use crate::record::TestRecord;
use crate::status::Cause;

/// The placeholders a suite-bound action's arguments may name:
/// `{cases}` is one argument per unit handed over, `{cases.file}` the
/// selection file in the task's scratch, `{records.file}` the file a
/// protocol-speaking engine writes its records to, and `{cases.order}`
/// the order asked of an engine that honours one.
pub const PLACEHOLDERS: &[&str] = &["cases", "cases.file", "records.file", "cases.order"];

/// The selection file's name in a task's scratch directory.
pub const CASES_FILE: &str = "cases.in";

/// The records file's name in a task's scratch directory.
pub const RECORDS_FILE: &str = "records.out";

/// The version of the case protocol this relmap speaks.
pub const PROTOCOL: u32 = 1;

/// One case of a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchCase {
    pub id: String,
    /// The selection asked for it; `false` for a case the engine runs
    /// only because it cannot be handed less.
    pub selected: bool,
    /// `committed` or `work`.
    pub origin: &'static str,
}

/// One invocation of a suite's engine: the cases it is to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// The suite, `NS.NAME`.
    pub suite: Ref,
    /// What tells the batch from the suite's others in its task id; `.`
    /// where the suite's cases need no keeping apart.
    pub key: String,
    /// What `{cases}` hands the engine: case ids, group keys, or
    /// nothing for an engine that runs only the whole suite.
    pub units: Vec<String>,
    /// Every case the invocation is to run, sorted by id. Empty for a
    /// suite whose cases are unknown before the run.
    pub cases: Vec<BatchCase>,
    /// The suite has no discovery: what it holds is known only from
    /// what the engine reports.
    pub opaque: bool,
    /// The engine writes the case protocol's records.
    pub protocol: bool,
    /// A passed case must report an executed check.
    pub checks_required: bool,
    /// `sorted` or `reverse`, for an engine that honours an order.
    pub order: Option<String>,
    /// The digest of the selection the batch is part of.
    pub selection: String,
    /// The providers the batch's cases require, `NS.NAME`.
    pub requires: Vec<Ref>,
    /// What the batch needs of the host before it may start: those
    /// providers' checks, and the memory and locks it claims.
    pub needs: crate::providers::Needs,
}

impl Batch {
    /// The lines of the selection file: a header, then one per unit.
    pub fn selection_file(&self, task: &str) -> String {
        let mut out = String::new();
        let header = serde_json::json!({
            "type": "select",
            "protocol": PROTOCOL,
            "suite": self.suite,
            "batch": task,
            "units": self.units.len(),
            "selection": self.selection,
        });
        out.push_str(&header.to_string());
        out.push('\n');
        for unit in &self.units {
            out.push_str(&serde_json::json!({ "id": unit }).to_string());
            out.push('\n');
        }
        out
    }
}

/// What one suite-bound action is to run: its batches, in plan order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SuiteRun {
    pub suite: Ref,
    pub batches: Vec<Batch>,
}

/// What became of one case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CaseStatus {
    Passed,
    /// The case observed a defect in what it tests.
    Failed,
    /// The case could not be judged.
    Errored,
    /// The engine chose not to run it.
    Skipped,
    /// No record exists; relmap wrote this one.
    NotRun,
}

impl CaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseStatus::Passed => "passed",
            CaseStatus::Failed => "failed",
            CaseStatus::Errored => "errored",
            CaseStatus::Skipped => "skipped",
            CaseStatus::NotRun => "not-run",
        }
    }

    pub fn parse(text: &str) -> Option<CaseStatus> {
        match text {
            "passed" => Some(CaseStatus::Passed),
            "failed" => Some(CaseStatus::Failed),
            "errored" => Some(CaseStatus::Errored),
            "skipped" => Some(CaseStatus::Skipped),
            _ => None,
        }
    }

    /// Whether the case ran to a verdict of its own.
    pub fn executed(self) -> bool {
        matches!(self, CaseStatus::Passed | CaseStatus::Failed)
    }
}

/// A named part of a case: a step, an arm, a parameter instance the
/// engine cannot select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sub {
    pub name: String,
    pub status: String,
    pub reason: Option<String>,
}

/// One case as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseRecord {
    pub suite: Ref,
    pub case: String,
    /// The task that ran it; none for a case no task was started for.
    pub batch: Option<String>,
    pub selected: bool,
    pub status: CaseStatus,
    /// Why it was skipped, errored or not run.
    pub reason: Option<String>,
    pub duration_ms: Option<u64>,
    /// How many checks it executed, when the engine says.
    pub checks: Option<u64>,
    pub sub: Vec<Sub>,
    pub origin: &'static str,
    /// relmap wrote the record: the engine gave none.
    pub synthesised: bool,
    pub detail: Option<String>,
    /// Paths of what the engine kept for the case.
    pub evidence: Vec<String>,
}

impl CaseRecord {
    /// The record relmap writes for a case with none of its own.
    pub fn not_run(suite: &str, case: &BatchCase, batch: Option<&str>, reason: &str) -> CaseRecord {
        CaseRecord {
            suite: suite.to_owned(),
            case: case.id.clone(),
            batch: batch.map(str::to_owned),
            selected: case.selected,
            status: CaseStatus::NotRun,
            reason: Some(reason.to_owned()),
            duration_ms: None,
            checks: None,
            sub: Vec::new(),
            origin: case.origin,
            synthesised: true,
            detail: None,
            evidence: Vec::new(),
        }
    }

    pub fn to_json(&self) -> String {
        let mut out = serde_json::Map::new();
        let text = |value: &str| serde_json::Value::String(value.to_owned());
        let opt = |value: &Option<String>| value.as_deref().map_or(serde_json::Value::Null, text);
        out.insert("type".into(), text("case"));
        out.insert("suite".into(), text(&self.suite));
        out.insert("case".into(), text(&self.case));
        out.insert("batch".into(), opt(&self.batch));
        out.insert("selected".into(), self.selected.into());
        out.insert("status".into(), text(self.status.as_str()));
        out.insert("reason".into(), opt(&self.reason));
        out.insert(
            "duration_ms".into(),
            self.duration_ms.map_or(serde_json::Value::Null, Into::into),
        );
        out.insert(
            "checks".into(),
            self.checks.map_or(serde_json::Value::Null, Into::into),
        );
        if !self.sub.is_empty() {
            let sub: Vec<serde_json::Value> = self
                .sub
                .iter()
                .map(|sub| {
                    let mut entry = serde_json::Map::new();
                    entry.insert("name".into(), text(&sub.name));
                    entry.insert("status".into(), text(&sub.status));
                    if sub.reason.is_some() {
                        entry.insert("reason".into(), opt(&sub.reason));
                    }
                    serde_json::Value::Object(entry)
                })
                .collect();
            out.insert("sub".into(), sub.into());
        }
        out.insert("origin".into(), text(self.origin));
        out.insert("synthesised".into(), self.synthesised.into());
        if self.detail.is_some() {
            out.insert("detail".into(), opt(&self.detail));
        }
        if !self.evidence.is_empty() {
            out.insert("evidence".into(), self.evidence.clone().into());
        }
        serde_json::Value::Object(out).to_string()
    }
}

/// How many cases of each status a batch, a suite or a run holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaseCounts {
    pub dispatched: u64,
    pub widened: u64,
    pub passed: u64,
    pub failed: u64,
    pub errored: u64,
    pub skipped: u64,
    pub not_run: u64,
}

impl CaseCounts {
    pub fn count(&mut self, record: &CaseRecord) {
        match record.status {
            CaseStatus::Passed => self.passed += 1,
            CaseStatus::Failed => self.failed += 1,
            CaseStatus::Errored => self.errored += 1,
            CaseStatus::Skipped => self.skipped += 1,
            CaseStatus::NotRun => self.not_run += 1,
        }
    }

    pub fn add(&mut self, other: CaseCounts) {
        self.dispatched += other.dispatched;
        self.widened += other.widened;
        self.passed += other.passed;
        self.failed += other.failed;
        self.errored += other.errored;
        self.skipped += other.skipped;
        self.not_run += other.not_run;
    }

    /// The engine's own terminal records: every case but those relmap
    /// wrote a record for.
    pub fn completed(&self) -> u64 {
        self.passed + self.failed + self.errored + self.skipped
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"dispatched\":{},\"widened\":{},\"passed\":{},\"failed\":{},\"errored\":{},\"skipped\":{},\"not_run\":{}}}",
            self.dispatched,
            self.widened,
            self.passed,
            self.failed,
            self.errored,
            self.skipped,
            self.not_run
        )
    }
}

/// How the batch's process ended, as far as reconciliation asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It ran to an exit its form lists.
    Normal,
    /// It was killed at its limit or by the run's interrupt.
    Cut,
    /// An exit its form does not list, a signal, or output that cannot
    /// be read: what the task's own rules call a tool error.
    Broken,
}

/// One record an engine wrote of a case: a parser's test verdict, or a
/// `case` record of the protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reported {
    pub id: String,
    pub status: CaseStatus,
    pub reason: Option<String>,
    pub duration_ms: Option<u64>,
    pub checks: Option<u64>,
    pub sub: Vec<Sub>,
    pub detail: Option<String>,
    pub evidence: Vec<String>,
}

impl Reported {
    /// A parser's verdict of one test, read as the case of that name.
    pub fn of_test(test: &TestRecord) -> Reported {
        Reported {
            id: test.name.clone(),
            status: match test.status {
                TestStatus::Passed => CaseStatus::Passed,
                TestStatus::Failed => CaseStatus::Failed,
                TestStatus::Skipped => CaseStatus::Skipped,
            },
            reason: None,
            duration_ms: None,
            checks: None,
            sub: Vec::new(),
            detail: test.detail.clone(),
            evidence: Vec::new(),
        }
    }
}

/// What reconciling one batch came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// One record per case of the batch and per case the engine
    /// reported beside them, sorted by id.
    pub cases: Vec<CaseRecord>,
    /// Each reason the batch cannot vouch for its cases, with the line
    /// that says which case.
    pub errors: Vec<(Cause, String)>,
    pub counts: CaseCounts,
    /// The ids the engine began (`case-start`), where it says.
    pub started: u64,
    /// The standing checks that failed, each as the line that says so:
    /// findings of the batch, whatever its cases came to.
    pub check_failures: Vec<String>,
}

/// What the engine said beside its case records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    /// The ids with a `case-start` record.
    pub started: Vec<String>,
    /// An environment setup the engine reported failed, with its
    /// detail.
    pub setup_failed: Option<String>,
    /// The engine reported a setup at all.
    pub setup_seen: bool,
    /// What in the engine's records breaks the protocol.
    pub violations: Vec<String>,
    /// What the `end` record counts: handed over, and reported.
    pub end: Option<(u64, u64)>,
    /// How many terminal records the engine wrote, sound or not.
    pub terminal: u64,
    /// The standing checks and environment steps the engine reported.
    pub said: crate::records::Said,
    /// The engine ended with a failing exit and no record at all: it
    /// refused what it was handed.
    pub rejected: Option<String>,
}

impl Beside {
    /// What a records file says beside its case records.
    pub fn of(stream: &crate::records::Stream) -> Beside {
        let setup = |env: &&crate::records::Env| env.phase == "setup";
        Beside {
            started: stream.started.clone(),
            setup_failed: stream
                .said
                .envs
                .iter()
                .filter(setup)
                .find(|env| !env.ok)
                .map(|env| match &env.detail {
                    Some(detail) => format!("the setup of {} failed: {detail}", env.provider),
                    None => format!("the setup of {} failed", env.provider),
                }),
            setup_seen: stream.said.envs.iter().any(|env| setup(&env)),
            violations: stream.violations.clone(),
            end: stream.end,
            terminal: stream.terminal,
            said: stream.said.clone(),
            rejected: None,
        }
    }
}

/// Compares what a batch was handed with what its engine reported.
///
/// `task` is the batch's task id. For an opaque suite there is nothing
/// to compare against: the reported cases stand as they are, and only a
/// skipped one is refused.
pub fn reconcile(
    batch: &Batch,
    task: &str,
    reported: &[Reported],
    beside: &Beside,
    ending: Ending,
) -> Reconciled {
    let mut out = Reconciled::default();
    // What the records themselves get wrong comes before what the
    // cases came to: a stream that breaks the protocol is trusted for
    // neither.
    let mut spoken: Vec<(Cause, String)> = Vec::new();
    if let Some(why) = &beside.rejected {
        spoken.push((Cause::SelectionRejected, why.clone()));
    }
    if batch.protocol {
        for violation in &beside.violations {
            spoken.push((Cause::ProtocolViolation, violation.clone()));
        }
        let handed = batch.cases.len() as u64;
        match beside.end {
            Some((dispatched, terminal))
                if (!batch.opaque && dispatched != handed) || terminal != beside.terminal =>
            {
                let of = if batch.opaque {
                    String::new()
                } else {
                    format!("the batch was handed {handed}; ")
                };
                spoken.push((
                    Cause::ProtocolViolation,
                    format!(
                        "the end record counts {dispatched} dispatched and {terminal} terminal; {of}the records hold {} terminal",
                        beside.terminal
                    ),
                ));
            }
            Some(_) => {}
            None if ending == Ending::Normal && beside.rejected.is_none() => spoken.push((
                Cause::ProtocolViolation,
                "the records hold no `end` record: they may be cut short".to_owned(),
            )),
            None => {}
        }
        for check in &beside.said.checks {
            let reason = check
                .reason
                .as_deref()
                .or(check.detail.as_deref())
                .map_or(String::new(), |reason| format!(": {reason}"));
            match check.status.as_str() {
                "failed" => out
                    .check_failures
                    .push(format!("the check {} failed{reason}", check.name)),
                "errored" | "not-run" => spoken.push((
                    Cause::CheckNotRun,
                    format!(
                        "the check {} did not run ({}){reason}",
                        check.name, check.status
                    ),
                )),
                _ => {}
            }
        }
        for env in beside.said.envs.iter().filter(|env| !env.ok) {
            let detail = env
                .detail
                .as_deref()
                .map_or(String::new(), |detail| format!(": {detail}"));
            match env.phase.as_str() {
                "teardown" => spoken.push((
                    Cause::TeardownFailed,
                    format!("the teardown of {} failed{detail}", env.provider),
                )),
                "reset" => spoken.push((
                    Cause::ProviderFailed,
                    format!("the reset of {} failed{detail}", env.provider),
                )),
                _ => {}
            }
        }
    }
    let mut by_id: BTreeMap<&str, Vec<&Reported>> = BTreeMap::new();
    for record in reported {
        by_id.entry(record.id.as_str()).or_default().push(record);
    }
    let record_of = |case: &BatchCase, reported: &Reported| CaseRecord {
        suite: batch.suite.clone(),
        case: case.id.clone(),
        batch: Some(task.to_owned()),
        selected: case.selected,
        status: reported.status,
        reason: reported.reason.clone(),
        duration_ms: reported.duration_ms,
        checks: reported.checks,
        sub: reported.sub.clone(),
        origin: case.origin,
        synthesised: false,
        detail: reported.detail.clone(),
        evidence: reported.evidence.clone(),
    };
    let judge = |out: &mut Reconciled, record: &CaseRecord| match record.status {
        CaseStatus::Skipped => out.errors.push((
            Cause::CaseSkipped,
            match &record.reason {
                Some(reason) => format!("the engine skipped {}: {reason}", record.case),
                None => format!("the engine skipped {}", record.case),
            },
        )),
        CaseStatus::Errored => out.errors.push((
            Cause::CaseErrored,
            format!(
                "{} could not be judged: {}",
                record.case,
                record.reason.as_deref().unwrap_or("no reason given")
            ),
        )),
        CaseStatus::Passed if batch.checks_required && record.checks.unwrap_or(0) == 0 => {
            out.errors.push((
                Cause::CaseVacuous,
                format!("{} passed with no check executed", record.case),
            ));
        }
        _ => {}
    };
    if batch.opaque {
        for (id, records) in &by_id {
            if records.len() > 1 {
                out.errors.push((
                    Cause::CaseDuplicate,
                    format!("the engine reported {id} {} times", records.len()),
                ));
                continue;
            }
            let case = BatchCase {
                id: (*id).to_owned(),
                selected: true,
                origin: "committed",
            };
            let record = record_of(&case, records[0]);
            judge(&mut out, &record);
            out.cases.push(record);
        }
    } else {
        out.counts.dispatched = batch.cases.len() as u64;
        out.counts.widened = batch.cases.iter().filter(|case| !case.selected).count() as u64;
        out.started = batch
            .cases
            .iter()
            .filter(|case| beside.started.contains(&case.id))
            .count() as u64;
        let handed: BTreeMap<&str, &BatchCase> = batch
            .cases
            .iter()
            .map(|case| (case.id.as_str(), case))
            .collect();
        for id in by_id.keys() {
            if !handed.contains_key(id) {
                out.errors.push((
                    Cause::CaseUnexpected,
                    format!("the engine reported {id}, which it was not handed"),
                ));
            }
        }
        // An environment that never came up ran nothing: the cases are
        // its casualties, not each a missing record of its own.
        let provider_failed = beside.setup_failed.is_some()
            || (batch.protocol
                && !beside.setup_seen
                && beside.started.is_empty()
                && reported.is_empty()
                && batch
                    .needs
                    .providers
                    .iter()
                    .any(|provider| provider.kind == "environment")
                && ending == Ending::Normal);
        for case in &batch.cases {
            match by_id.get(case.id.as_str()).map(Vec::as_slice) {
                Some([one]) => {
                    let record = record_of(case, one);
                    judge(&mut out, &record);
                    out.cases.push(record);
                }
                Some(many) if !many.is_empty() => {
                    out.errors.push((
                        Cause::CaseDuplicate,
                        format!("the engine reported {} {} times", case.id, many.len()),
                    ));
                    out.cases.push(CaseRecord::not_run(
                        &batch.suite,
                        case,
                        Some(task),
                        "case-duplicate",
                    ));
                }
                _ => {
                    let began = beside.started.contains(&case.id);
                    let reason = if provider_failed {
                        "provider-failed"
                    } else if beside.rejected.is_some() {
                        "batch-error"
                    } else {
                        match ending {
                            Ending::Cut if began => "interrupted",
                            Ending::Cut => "not-started",
                            Ending::Broken => "batch-error",
                            Ending::Normal => "no-terminal-record",
                        }
                    };
                    if reason == "no-terminal-record" {
                        out.errors.push((
                            Cause::CaseMissing,
                            format!("{} was handed to the engine and has no record", case.id),
                        ));
                    }
                    out.cases
                        .push(CaseRecord::not_run(&batch.suite, case, Some(task), reason));
                }
            }
        }
        if provider_failed {
            out.errors.insert(
                0,
                (
                    Cause::ProviderFailed,
                    beside.setup_failed.clone().unwrap_or_else(|| {
                        "the engine reported no environment setup and began no case".to_owned()
                    }),
                ),
            );
        }
    }
    out.errors.splice(0..0, spoken);
    out.cases.sort_by(|left, right| left.case.cmp(&right.case));
    for record in &out.cases {
        out.counts.count(record);
    }
    out
}

/// The records of a batch whose task did not run: each case with the
/// reason that kept it from running. A selected case that did not run
/// is never passed over in silence, whatever kept its batch back.
pub fn unrun(batch: &Batch, task: &str, cause: Option<&Cause>) -> Vec<CaseRecord> {
    use crate::status::SkipReason;
    let (reason, detail): (&str, Option<String>) = match cause {
        Some(Cause::Skip(SkipReason::PrerequisiteFailed | SkipReason::NeedsInstall)) => {
            ("prerequisite-failed", None)
        }
        Some(Cause::Skip(
            reason @ (SkipReason::ProviderUnavailable
            | SkipReason::PreconditionUnsupported
            | SkipReason::ResourceUnavailable
            | SkipReason::ResourceBusy),
        )) => (reason.as_str(), None),
        Some(Cause::PartitionImpossible) => ("partition-impossible", None),
        Some(Cause::Interrupted) => ("not-started", None),
        Some(Cause::Skip(reason)) => ("batch-skipped", Some(reason.as_str().to_owned())),
        Some(_) | None => ("batch-error", None),
    };
    batch
        .cases
        .iter()
        .map(|case| {
            let mut record = CaseRecord::not_run(&batch.suite, case, Some(task), reason);
            record.detail = detail.clone();
            record
        })
        .collect()
}
