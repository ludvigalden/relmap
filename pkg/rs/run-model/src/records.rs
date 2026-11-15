//! The records a protocol-speaking engine writes of one batch: JSON
//! lines in the file its action is handed as `{records.file}`, one
//! object per line and nothing else. `case-start` and `case` say what
//! became of each case, `check` what a standing check over the whole
//! batch came to, `env` how the environment the engine runs itself
//! fared, and `end` counts what was handed over and what was reported.
//! Reading never repairs: a line that is no record of the protocol is
//! kept as a violation, and the batch cannot vouch.

use serde_json::Value;

use crate::cases::{CaseStatus, PROTOCOL, Reported, Sub};
use crate::record::{Finding, TestRecord};

/// A standing check of a batch that belongs to no single case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    /// `passed`, `failed`, `errored` or `not-run`.
    pub status: String,
    pub reason: Option<String>,
    /// How many things it ran over.
    pub members: Option<u64>,
    /// The cases that opted out of it, each with the reason.
    pub opt_outs: Vec<(String, String)>,
    pub detail: Option<String>,
}

/// One step of an environment the engine runs inside its invocation.
#[derive(Clone, Debug, PartialEq)]
pub struct Env {
    pub provider: String,
    /// `setup`, `reset` or `teardown`.
    pub phase: String,
    /// The step held.
    pub ok: bool,
    pub seconds: Option<f64>,
    pub detail: Option<String>,
}

impl Eq for Env {}

/// What the engine said beside its case records, kept on the batch's
/// own record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub checks: Vec<Check>,
    pub envs: Vec<Env>,
}

impl Said {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && self.envs.is_empty()
    }

    /// The `providers` member of a batch record: each environment step
    /// the engine reported.
    pub fn providers_json(&self) -> String {
        let steps: Vec<Value> = self
            .envs
            .iter()
            .map(|env| {
                serde_json::json!({
                    "name": env.provider,
                    "phase": env.phase,
                    "status": if env.ok { "ok" } else { "failed" },
                    "seconds": env.seconds,
                    "detail": env.detail,
                })
            })
            .collect();
        Value::Array(steps).to_string()
    }

    /// The `checks` member of a batch record.
    pub fn checks_json(&self) -> String {
        Value::Array(self.checks.iter().map(Check::to_value).collect()).to_string()
    }
}

impl Check {
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "status": self.status,
            "reason": self.reason,
            "members": self.members,
            "opt_outs": self
                .opt_outs
                .iter()
                .map(|(case, reason)| serde_json::json!({ "case": case, "reason": reason }))
                .collect::<Vec<_>>(),
        })
    }
}

/// Everything read from one records file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stream {
    pub cases: Vec<Reported>,
    /// The ids with a `case-start` record.
    pub started: Vec<String>,
    pub said: Said,
    /// What the `end` record counts: the cases handed over and the
    /// terminal records written.
    pub end: Option<(u64, u64)>,
    /// Each thing in the file that breaks the protocol.
    pub violations: Vec<String>,
    /// The `test` records: verdicts of tests that are no case.
    pub tests: Vec<TestRecord>,
    /// The `finding` records, as the engine wrote them.
    pub findings: Vec<Finding>,
    /// How many records were read at all.
    pub records: u64,
    /// How many of them are terminal records of a case, sound or not.
    pub terminal: u64,
}

/// The record types of the case protocol itself: what an adapter of a
/// protocol-speaking suite may write beside `finding` and `test`.
pub const TYPES: [&str; 5] = ["case-start", "case", "check", "env", "end"];

impl Stream {
    /// Adds what a second stream of the same batch says: the records
    /// an adapter printed beside those in the records file.
    pub fn absorb(&mut self, other: Stream) {
        if self.end.is_some() && other.end.is_some() {
            self.violations.push(
                "the records file and the adapter's output each hold an `end` record".to_owned(),
            );
        }
        self.end = self.end.or(other.end);
        self.cases.extend(other.cases);
        self.started.extend(other.started);
        self.said.checks.extend(other.said.checks);
        self.said.envs.extend(other.said.envs);
        self.violations.extend(other.violations);
        self.tests.extend(other.tests);
        self.findings.extend(other.findings);
        self.records += other.records;
        self.terminal += other.terminal;
    }
}

fn text(record: &Value, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_owned)
}

const SUB_STATUSES: [&str; 5] = ["passed", "failed", "errored", "skipped", "not-run"];
const CHECK_STATUSES: [&str; 4] = ["passed", "failed", "errored", "not-run"];

fn case(record: &Value, number: usize) -> Result<Reported, String> {
    let id = text(record, "id").ok_or(format!("record {number} is a case without `id`"))?;
    let status = text(record, "status")
        .and_then(|status| CaseStatus::parse(&status))
        .ok_or(format!(
            "record {number} gives {id} no status of passed, failed, errored or skipped"
        ))?;
    let reason = text(record, "reason");
    if matches!(status, CaseStatus::Skipped | CaseStatus::Errored) && reason.is_none() {
        return Err(format!(
            "record {number} says {id} {} and gives no reason",
            status.as_str()
        ));
    }
    let mut sub = Vec::new();
    for entry in record
        .get("sub")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = text(entry, "name")
            .ok_or(format!("record {number} gives {id} a part without `name`"))?;
        let part = text(entry, "status")
            .filter(|status| SUB_STATUSES.contains(&status.as_str()))
            .ok_or(format!(
                "record {number} gives the part {name} of {id} no status the protocol knows"
            ))?;
        // The case's status is the engine's judgement of all of it: a
        // passed case with a failed part contradicts itself.
        if part == "failed" && status == CaseStatus::Passed {
            return Err(format!(
                "record {number} says {id} passed and its part {name} failed"
            ));
        }
        sub.push(Sub {
            name,
            status: part,
            reason: text(entry, "reason"),
        });
    }
    Ok(Reported {
        id,
        status,
        reason,
        duration_ms: record.get("duration_ms").and_then(Value::as_u64),
        checks: record.get("checks").and_then(Value::as_u64),
        sub,
        detail: text(record, "detail"),
        evidence: record
            .get("evidence")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|path| path.as_str().map(str::to_owned))
            .collect(),
    })
}

fn check(record: &Value, number: usize) -> Result<Check, String> {
    let name = text(record, "name").ok_or(format!("record {number} is a check without `name`"))?;
    let status = text(record, "status")
        .filter(|status| CHECK_STATUSES.contains(&status.as_str()))
        .ok_or(format!(
            "record {number} gives the check {name} no status of passed, failed, errored or not-run"
        ))?;
    let mut opt_outs = Vec::new();
    for entry in record
        .get("opt_outs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(case), Some(reason)) = (text(entry, "case"), text(entry, "reason")) else {
            return Err(format!(
                "record {number} gives the check {name} an opt-out without `case` and `reason`"
            ));
        };
        opt_outs.push((case, reason));
    }
    Ok(Check {
        name,
        status,
        reason: text(record, "reason"),
        members: record.get("members").and_then(Value::as_u64),
        opt_outs,
        detail: text(record, "detail"),
    })
}

fn env(record: &Value, number: usize) -> Result<Env, String> {
    let provider =
        text(record, "provider").ok_or(format!("record {number} is an env without `provider`"))?;
    let phase = text(record, "phase")
        .filter(|phase| ["setup", "reset", "teardown"].contains(&phase.as_str()))
        .ok_or(format!(
            "record {number} gives {provider} no phase of setup, reset or teardown"
        ))?;
    let ok = match text(record, "status").as_deref() {
        Some("ok") => true,
        Some("failed") => false,
        _ => {
            return Err(format!(
                "record {number} gives the {phase} of {provider} no status of ok or failed"
            ));
        }
    };
    Ok(Env {
        provider,
        phase,
        ok,
        seconds: record.get("seconds").and_then(Value::as_f64),
        detail: text(record, "detail").or_else(|| text(record, "log")),
    })
}

fn finding(record: &Value, action: &str, tool: Option<&str>) -> Finding {
    let mut finding = Finding::new(action, tool);
    finding.rule = text(record, "rule");
    finding.message = text(record, "message").unwrap_or_default();
    finding.detail = text(record, "detail");
    if let Some(severity) =
        text(record, "severity").and_then(|severity| crate::model::Severity::parse(&severity))
    {
        finding.severity = severity;
    }
    finding.path = text(record, "path").and_then(|path| crate::glob::normalize(&path));
    let number = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    finding.line = number("line");
    finding.column = number("column");
    finding
}

/// Reads a stream of records. `action` and `tool` are whose findings
/// the `finding` records are. With `plain` unset the `finding` and
/// `test` records are passed over: the stream is an adapter's, and its
/// parser has read them.
pub fn read(content: &str, action: &str, tool: Option<&str>, plain: bool) -> Stream {
    let mut stream = Stream::default();
    let mut number = 0;
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        number += 1;
        let Some(record) = serde_json::from_str::<Value>(line)
            .ok()
            .filter(Value::is_object)
        else {
            stream
                .violations
                .push(format!("record {number} is no JSON object"));
            continue;
        };
        let kind = record.get("type").and_then(Value::as_str);
        if !plain && matches!(kind, Some("finding" | "test")) {
            continue;
        }
        stream.records += 1;
        if stream.end.is_some() {
            stream
                .violations
                .push(format!("record {number} follows the `end` record"));
            continue;
        }
        let read = match kind {
            Some("case-start") => text(&record, "id")
                .map(|id| stream.started.push(id))
                .ok_or(format!("record {number} is a case-start without `id`")),
            Some("case") => {
                stream.terminal += 1;
                case(&record, number).map(|case| stream.cases.push(case))
            }
            Some("check") => check(&record, number).map(|check| stream.said.checks.push(check)),
            Some("env") => env(&record, number).map(|env| stream.said.envs.push(env)),
            Some("end") => {
                let count = |key: &str| record.get(key).and_then(Value::as_u64);
                match (count("dispatched"), count("terminal")) {
                    (Some(dispatched), Some(terminal)) => {
                        stream.end = Some((dispatched, terminal));
                        Ok(())
                    }
                    _ => Err(format!(
                        "record {number} is an end without `dispatched` and `terminal`"
                    )),
                }
            }
            Some("test") => {
                let status = text(&record, "status")
                    .and_then(|status| crate::model::TestStatus::parse(&status));
                match (text(&record, "name"), status) {
                    (Some(name), Some(status)) => {
                        stream.terminal += 1;
                        stream.tests.push(TestRecord {
                            name,
                            status,
                            path: text(&record, "path")
                                .and_then(|path| crate::glob::normalize(&path)),
                            line: record
                                .get("line")
                                .and_then(Value::as_u64)
                                .and_then(|line| u32::try_from(line).ok()),
                            detail: text(&record, "detail"),
                        });
                        Ok(())
                    }
                    _ => Err(format!(
                        "record {number} is a test without a name and a status"
                    )),
                }
            }
            Some("finding") => {
                stream.findings.push(finding(&record, action, tool));
                Ok(())
            }
            Some(other) => Err(format!(
                "record {number} is of the type {other}, which protocol {PROTOCOL} does not know"
            )),
            None => Err(format!("record {number} has no `type`")),
        };
        if let Err(violation) = read {
            stream.violations.push(violation);
        }
    }
    stream
}
