//! Record types and their JSON form: one `finding`, `task` and final
//! `summary` object per line, plus the `test` records adapters write.
//! Keys are snake_case in fixed order; absent values are `null`.

use crate::model::{Severity, TestStatus};
use crate::outcome::TaskResult;
use crate::plan::{Mode, Task};
use crate::status::{Cause, RunState, Skip, TaskStatus};

/// One finding.
/// What two findings must share to be one: path, range (line, column,
/// end line, end column), rule, message, and origin.
pub type Identity<'a> = (
    Option<&'a str>,
    [Option<u32>; 4],
    Option<&'a str>,
    &'a str,
    Option<&'a str>,
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub tool: Option<String>,
    pub action: String,
    pub rule: Option<String>,
    pub severity: Severity,
    pub message: String,
    pub detail: Option<String>,
    /// Repository-relative; absent when the tool named no path or one
    /// outside the repository.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub end_line: Option<u32>,
    pub end_column: Option<u32>,
    /// The root of the nearest unit holding the path.
    pub unit: Option<String>,
    pub fixable: bool,
    /// The record means the tool could not analyse what it was given.
    /// Not part of the JSON form: the task's status carries it.
    pub incomplete: bool,
    /// Where a finding that names no place came from, when that tells it
    /// apart from another with the same words: a failed test without a
    /// location is one test of one task. Part of the identity, never
    /// written.
    pub origin: Option<String>,
    /// Read from a task that was killed before it finished: what it
    /// found is all that is known, not all there is. Written only when
    /// set.
    pub partial: bool,
    /// A failed test: kept by a widened task wherever it lies, as the
    /// tests a request runs lie elsewhere. Never written.
    pub test_failure: bool,
}

impl Finding {
    pub fn new(action: &str, tool: Option<&str>) -> Finding {
        Finding {
            tool: tool.map(str::to_string),
            action: action.to_string(),
            rule: None,
            severity: Severity::Error,
            message: String::new(),
            detail: None,
            path: None,
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            unit: None,
            fixable: false,
            incomplete: false,
            origin: None,
            partial: false,
            test_failure: false,
        }
    }

    /// What de-duplication compares: path, range, rule and message, and
    /// for a finding without a path its origin.
    pub fn identity(&self) -> Identity<'_> {
        (
            self.path.as_deref(),
            [self.line, self.column, self.end_line, self.end_column],
            self.rule.as_deref(),
            self.message.as_str(),
            self.origin.as_deref().filter(|_| self.path.is_none()),
        )
    }

    pub fn to_json(&self) -> String {
        let mut out = Object::new("finding");
        out.opt_str("tool", self.tool.as_deref());
        out.str("action", &self.action);
        out.opt_str("rule", self.rule.as_deref());
        out.str("severity", self.severity.as_str());
        out.str("message", &self.message);
        out.opt_str("detail", self.detail.as_deref());
        out.opt_str("path", self.path.as_deref());
        out.opt_num("line", self.line);
        out.opt_num("column", self.column);
        out.opt_num("end_line", self.end_line);
        out.opt_num("end_column", self.end_column);
        out.opt_str("unit", self.unit.as_deref());
        out.bool("fixable", self.fixable);
        if self.partial {
            out.bool("partial", true);
        }
        out.finish()
    }
}

/// One test's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRecord {
    pub name: String,
    pub status: TestStatus,
    /// Where a failure was located, when the output says.
    pub path: Option<String>,
    pub line: Option<u32>,
    /// The column of a located failure: the finding's, not the test
    /// record's.
    pub column: Option<u32>,
    /// A failed test's output.
    pub detail: Option<String>,
}

impl TestRecord {
    pub fn to_json(&self) -> String {
        let mut out = Object::new("test");
        out.str("name", &self.name);
        out.str("status", self.status.as_str());
        out.opt_str("path", self.path.as_deref());
        out.opt_num("line", self.line);
        out.opt_str("detail", self.detail.as_deref());
        out.finish()
    }
}

/// Tests by status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestCounts {
    pub passed: u64,
    pub failed: u64,
    pub skipped: u64,
}

impl TestCounts {
    pub fn of(tests: &[TestRecord]) -> TestCounts {
        let mut counts = TestCounts::default();
        for test in tests {
            match test.status {
                TestStatus::Passed => counts.passed += 1,
                TestStatus::Failed => counts.failed += 1,
                TestStatus::Skipped => counts.skipped += 1,
            }
        }
        counts
    }

    pub fn total(&self) -> u64 {
        self.passed + self.failed + self.skipped
    }

    pub fn add(&mut self, other: TestCounts) {
        self.passed += other.passed;
        self.failed += other.failed;
        self.skipped += other.skipped;
    }

    fn to_json(self) -> String {
        format!(
            "{{\"passed\":{},\"failed\":{},\"skipped\":{}}}",
            self.passed, self.failed, self.skipped
        )
    }
}

/// Findings by severity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub error: u64,
    pub warn: u64,
    pub info: u64,
    pub hint: u64,
}

impl Counts {
    pub fn of(findings: &[Finding]) -> Counts {
        let mut counts = Counts::default();
        for finding in findings {
            match finding.severity {
                Severity::Error => counts.error += 1,
                Severity::Warn => counts.warn += 1,
                Severity::Info => counts.info += 1,
                Severity::Hint => counts.hint += 1,
            }
        }
        counts
    }

    pub fn total(&self) -> u64 {
        self.error + self.warn + self.info + self.hint
    }

    /// Findings at or above a severity.
    pub fn at_least(&self, level: Severity) -> u64 {
        let by_level = [
            (Severity::Error, self.error),
            (Severity::Warn, self.warn),
            (Severity::Info, self.info),
            (Severity::Hint, self.hint),
        ];
        by_level
            .iter()
            .filter(|(severity, _)| *severity >= level)
            .map(|(_, count)| count)
            .sum()
    }

    fn to_json(self) -> String {
        format!(
            "{{\"error\":{},\"warn\":{},\"info\":{},\"hint\":{}}}",
            self.error, self.warn, self.info, self.hint
        )
    }
}

/// Where a task's tool came from and what it read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    /// `store:<key>` or `host:<path>`.
    pub binary: Option<String>,
    /// The tool's probed version.
    pub version: Option<String>,
    /// The configuration file the task resolved; absent: tool defaults.
    pub config: Option<String>,
    /// The files a batch was handed by the tasks it needs, each with
    /// the name it was captured under, its path and the BLAKE3 digest
    /// of its content: what was under test.
    pub binaries: Vec<(String, String, String)>,
}

/// A member withheld from a task, and by what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedMember {
    pub member: String,
    /// `KIND of ORIGIN`: the gating kind and where its finding lies.
    pub by: String,
    /// The highest severity among the reported findings that block
    /// it; `None` when what blocks it is not among the reported
    /// findings (it lies outside the request). Never written.
    pub reported: Option<Severity>,
}

/// One task as reported.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskRecord {
    /// `action@group[#n]`.
    pub id: String,
    pub action: String,
    /// `check`, `fix` or `run`; `probe` for an install probe.
    pub form: String,
    pub status: TaskStatus,
    pub cause: Option<Cause>,
    /// One line of evidence for the cause.
    pub detail: Option<String>,
    pub exit: Option<i32>,
    pub members: Vec<String>,
    pub widened: bool,
    pub blocked: Vec<BlockedMember>,
    /// How many findings the task reports.
    pub findings: u64,
    pub tests: TestCounts,
    /// Files a write form changed.
    pub changed: Vec<String>,
    pub seconds: f64,
    pub argv: Vec<String>,
    pub provenance: Provenance,
    /// The head and tail of what the tool printed, for a task that
    /// ended as a tool error: the one place its own reason shows. The
    /// error report shows it; the JSON record does not carry it, as it
    /// holds whatever paths the tool printed.
    pub output: Option<String>,
    /// The tool's exit, or an outcome rule, said it found something.
    /// Never written: the status and the exit carry it.
    pub failed: bool,
    /// Its findings exit is the threshold's to judge, and none of its
    /// findings reaches it: the exit fails nothing. Never written.
    pub below_threshold: bool,
    /// The task was killed before it finished (its time limit, the
    /// run's interrupt): its findings and tests are what it had said by
    /// then. Written only when set.
    pub partial: bool,
    /// The rows of the work tests the task placed, each written as a
    /// `work` record after the task's own.
    pub work: Vec<crate::work::WorkRow>,
    /// What the task asked of the host and of its providers, and what
    /// it found; `None` for a task that asked nothing.
    pub env: Option<Box<crate::providers::BatchEnv>>,
    /// The suite whose cases the task ran, for a batch.
    pub suite: Option<String>,
    /// One record per case of the batch, each written as a `case`
    /// record after the task's own.
    pub cases: Vec<crate::cases::CaseRecord>,
    pub case_counts: crate::cases::CaseCounts,
    /// How many of the batch's cases the engine said it began.
    pub started: u64,
    /// Every reason the batch cannot vouch for its cases; the first is
    /// the task's cause. The error report says each.
    pub case_errors: Vec<(Cause, String)>,
    /// The standing checks and the environment steps a batch's engine
    /// reported beside its cases.
    pub said: crate::records::Said,
    /// The acceptances of the action's findings the task judged; the
    /// error report says each. Never written.
    pub acceptances: Vec<crate::outcome::Acceptance>,
    /// For a batch claimed exclusive, what ran around it.
    pub alone: Option<Alone>,
    /// For a batch, the key of the work it does across runs.
    pub expect_key: Option<String>,
    /// For a batch, what an earlier run of the same work took.
    pub expected: Option<crate::expect::Expected>,
    /// For a batch, the state of the store caches its tools use.
    pub store: Option<crate::expect::StoreState>,
}

/// What ran around a batch claimed exclusive, from the windows the run
/// measured of every task it started: each from just before its work
/// began to just after it ended, in milliseconds since the pass began.
#[derive(Clone, Debug, PartialEq)]
pub struct Alone {
    pub from_ms: f64,
    pub to_ms: f64,
    /// Of the tasks started before it, the one that ended last, and
    /// when: no later than `from_ms` where nothing ran beside it.
    pub before: Option<(String, f64)>,
    /// The first task started after it, and when: no earlier than
    /// `to_ms` where nothing ran beside it.
    pub after: Option<(String, f64)>,
    /// Every task whose window met its own; empty where it ran alone.
    pub overlapped: Vec<String>,
}

impl Alone {
    fn to_json(&self) -> String {
        let ms = |time: f64| format!("{time:.3}");
        let mut out = Object::bare();
        out.raw("from_ms", &ms(self.from_ms));
        out.raw("to_ms", &ms(self.to_ms));
        match &self.before {
            Some((task, ended)) => {
                let mut before = Object::bare();
                before.str("task", task);
                before.raw("ended_ms", &ms(*ended));
                out.raw("before", &before.finish());
            }
            None => out.raw("before", "null"),
        }
        match &self.after {
            Some((task, started)) => {
                let mut after = Object::bare();
                after.str("task", task);
                after.raw("started_ms", &ms(*started));
                out.raw("after", &after.finish());
            }
            None => out.raw("after", "null"),
        }
        out.raw("overlapped", &strings(&self.overlapped));
        out.finish()
    }
}

impl TaskRecord {
    /// The record of a task as planned: skipped until something says
    /// otherwise. Late-bound argument values print as their placeholders.
    pub fn planned(task: &Task) -> TaskRecord {
        TaskRecord {
            id: task.id.clone(),
            action: task.action.clone(),
            form: if task.mode == Mode::Probe {
                "probe".to_string()
            } else {
                task.form.as_str().to_string()
            },
            status: TaskStatus::Skipped,
            cause: None,
            detail: None,
            exit: None,
            members: task.members.clone(),
            widened: task.widened,
            blocked: Vec::new(),
            findings: 0,
            tests: TestCounts::default(),
            changed: Vec::new(),
            seconds: 0.0,
            argv: task.argv.iter().map(|arg| arg.to_string()).collect(),
            provenance: Provenance {
                binary: None,
                version: None,
                config: task.config.clone(),
                binaries: Vec::new(),
            },
            output: None,
            failed: false,
            below_threshold: false,
            partial: false,
            work: Vec::new(),
            env: None,
            suite: task.batch.as_ref().map(|batch| batch.suite.clone()),
            cases: Vec::new(),
            case_counts: crate::cases::CaseCounts::default(),
            started: 0,
            case_errors: Vec::new(),
            said: crate::records::Said::default(),
            acceptances: Vec::new(),
            alone: None,
            expect_key: crate::expect::key(task),
            expected: task.expected.clone(),
            store: task.store,
        }
    }

    /// Takes over what interpretation made of the task.
    pub fn settle(&mut self, result: &TaskResult) {
        self.status = result.status;
        self.cause = result.cause.clone();
        self.detail = result.detail.clone();
        self.findings = result.findings.len() as u64;
        self.tests = TestCounts::of(&result.tests);
        self.failed = result.failure && result.status == TaskStatus::Findings;
        self.below_threshold = self.failed && result.below_threshold;
        self.partial = result.partial;
        self.acceptances = result.acceptances.clone();
        self.output = (result.status == TaskStatus::Error && !result.excerpt.trim().is_empty())
            .then(|| result.excerpt.trim().to_string());
    }

    pub fn to_json(&self) -> String {
        let mut out = Object::new("task");
        out.str("id", &self.id);
        out.str("action", &self.action);
        out.str("form", &self.form);
        out.str("status", self.status.as_str());
        out.opt_str("cause", self.cause.as_ref().map(Cause::as_str));
        out.opt_str("detail", self.detail.as_deref());
        match self.exit {
            Some(code) => out.raw("exit", &code.to_string()),
            None => out.raw("exit", "null"),
        }
        out.raw("members", &strings(&self.members));
        out.bool("widened", self.widened);
        let blocked: Vec<String> = self
            .blocked
            .iter()
            .map(|entry| {
                let mut object = Object::bare();
                object.str("member", &entry.member);
                object.str("by", &entry.by);
                object.finish()
            })
            .collect();
        out.raw("blocked", &format!("[{}]", blocked.join(",")));
        out.raw("findings", &self.findings.to_string());
        out.raw("tests", &self.tests.to_json());
        out.raw("changed", &strings(&self.changed));
        out.raw("seconds", &format!("{:.3}", self.seconds.max(0.0)));
        out.raw("argv", &strings(&self.argv));
        if self.partial {
            out.bool("partial", true);
        }
        // A batch says whose cases it ran and what became of them.
        if let Some(suite) = &self.suite {
            out.str("suite", suite);
            out.raw("cases", &self.case_counts.to_json());
            if !self.said.envs.is_empty() {
                out.raw("providers", &self.said.providers_json());
            }
            if !self.said.checks.is_empty() {
                out.raw("checks", &self.said.checks_json());
            }
            if let Some(key) = &self.expect_key {
                out.str("expect_key", key);
            }
            out.raw("expected", &crate::expect::json(self.expected.as_ref()));
            if let Some(store) = self.store {
                out.str("store", store.as_str());
            }
        }
        for (key, json) in self.env.iter().flat_map(|env| env.members()) {
            out.raw(key, &json);
        }
        if let Some(alone) = &self.alone {
            out.raw("alone", &alone.to_json());
        }
        let mut provenance = Object::bare();
        provenance.opt_str("binary", self.provenance.binary.as_deref());
        provenance.opt_str("version", self.provenance.version.as_deref());
        provenance.str(
            "config",
            self.provenance.config.as_deref().unwrap_or("tool defaults"),
        );
        if !self.provenance.binaries.is_empty() {
            let binaries: Vec<String> = self
                .provenance
                .binaries
                .iter()
                .map(|(name, path, digest)| {
                    let mut object = Object::bare();
                    object.str("name", name);
                    object.str("path", path);
                    object.str("blake3", digest);
                    object.finish()
                })
                .collect();
            provenance.raw("binaries", &format!("[{}]", binaries.join(",")));
        }
        out.raw("provenance", &provenance.finish());
        out.finish()
    }
}

impl crate::work::WorkRow {
    /// The `work` record of one work test, of the task `task` (`null`
    /// for one no task placed).
    pub fn to_json(&self, task: Option<&str>) -> String {
        let mut out = Object::new("work");
        out.str("path", &self.path);
        out.str("mirror", &self.mirror);
        out.opt_str(
            "placed",
            (!self.placed.is_empty()).then_some(self.placed.as_str()),
        );
        out.opt_str("method", self.method.map(|method| method.as_str()));
        out.opt_str("task", task);
        out.str("status", self.status.as_str());
        out.raw("tests", &self.tests.to_json());
        out.opt_str("detail", self.detail.as_deref());
        out.opt_str("reason", self.reason.map(crate::work::Unrun::as_str));
        out.finish()
    }
}

/// The last record of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRecord {
    pub counts: Counts,
    pub tests: TestCounts,
    /// How many tasks were reported.
    pub tasks: u64,
    pub state: RunState,
    pub cause: Option<Cause>,
    pub exit: u8,
    /// Every action that produced no task, with its reason.
    pub skipped: Vec<Skip>,
    /// The `map.local/` documents the map was read with, sorted; `null`
    /// in JSON when none applied.
    pub map_local: Vec<String>,
    /// The tasks whose exit said they found something while none of
    /// their findings reaches the threshold: they fail the run all the
    /// same. Never written.
    pub failed_by_exit: Vec<String>,
    /// The tasks whose findings exit the threshold passed: each finding
    /// was read and lies below it. Never written.
    pub below_threshold: Vec<String>,
    /// Further members, each a key and its JSON, written after the
    /// others: what a run over suites adds. Empty for any other run.
    pub extra: Vec<(String, String)>,
    /// For a work run: that it was one, and what it was over. Written
    /// for a work run only.
    pub work: Option<crate::work::WorkScope>,
    /// For `check` and `fix`: how many files of the request no action in
    /// effect selects. Written for those verbs only.
    pub unchecked: Option<u64>,
}

impl SummaryRecord {
    pub fn to_json(&self) -> String {
        let mut out = Object::new("summary");
        out.raw("counts", &self.counts.to_json());
        out.raw("tests", &self.tests.to_json());
        out.raw("tasks", &self.tasks.to_string());
        out.str("state", self.state.as_str());
        out.opt_str("cause", self.cause.as_ref().map(Cause::as_str));
        out.raw("exit", &self.exit.to_string());
        let skipped: Vec<String> = self
            .skipped
            .iter()
            .map(|skip| {
                let mut object = Object::bare();
                object.str("id", &skip.id);
                object.str("action", &skip.action);
                object.str("reason", skip.reason.as_str());
                object.str("evidence", &skip.evidence);
                object.finish()
            })
            .collect();
        out.raw("skipped", &format!("[{}]", skipped.join(",")));
        out.raw("map_local", &strings(&self.map_local));
        if let Some(unchecked) = self.unchecked {
            out.raw("unchecked", &unchecked.to_string());
        }
        for (key, json) in &self.extra {
            out.raw(key, json);
        }
        if let Some(work) = &self.work {
            out.text.push(',');
            out.text.push_str(&work.to_json());
        }
        out.finish()
    }
}

fn quote(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

fn strings(values: &[String]) -> String {
    let quoted: Vec<String> = values.iter().map(|value| quote(value)).collect();
    format!("[{}]", quoted.join(","))
}

/// A JSON object written key by key, in the order given.
struct Object {
    text: String,
}

impl Object {
    fn new(kind: &str) -> Object {
        let mut object = Object::bare();
        object.str("type", kind);
        object
    }

    fn bare() -> Object {
        Object {
            text: String::from("{"),
        }
    }

    fn raw(&mut self, key: &str, json: &str) {
        if self.text.len() > 1 {
            self.text.push(',');
        }
        self.text.push_str(&quote(key));
        self.text.push(':');
        self.text.push_str(json);
    }

    fn str(&mut self, key: &str, value: &str) {
        self.raw(key, &quote(value));
    }

    fn opt_str(&mut self, key: &str, value: Option<&str>) {
        match value {
            Some(value) => self.str(key, value),
            None => self.raw(key, "null"),
        }
    }

    fn opt_num(&mut self, key: &str, value: Option<u32>) {
        match value {
            Some(value) => self.raw(key, &value.to_string()),
            None => self.raw(key, "null"),
        }
    }

    fn bool(&mut self, key: &str, value: bool) {
        self.raw(key, if value { "true" } else { "false" });
    }

    fn finish(mut self) -> String {
        self.text.push('}');
        self.text
    }
}
