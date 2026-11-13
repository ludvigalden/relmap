//! The record form an adapter writes: JSON lines, each a `finding` or a
//! `test` record as [`crate::record`] serialises them.
//!
//! A finding record carries `rule`, `severity`, `message`, `detail`,
//! `path`, `line`, `column`, `end_line`, `end_column` and `fixable`; a
//! test record carries `name`, `status` (`passed`, `failed`, `skipped`)
//! and optionally `path`, `line` and `detail`. Absent and `null` fields
//! are the same. The engine fills `tool`, `action` and `unit` itself, and
//! derives the finding for a failed test; an adapter does not write one.

use serde_json::Value;

use super::jsonpath::text as value_text;
use super::{ParseCx, ParseError, Parsed, Raw, finding, normalize_path};
use crate::model::{Field, ParseUse, Parser, Severity, TestStatus};
use crate::record::TestRecord;

pub fn read(
    parser: &Parser,
    parse: &ParseUse,
    output: &str,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    let mut parsed = Parsed::default();
    for (number, line) in output.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let bad =
            |why: &str| ParseError::Unreadable(format!("adapter record {} {why}", number + 1));
        let record: Value = serde_json::from_str(line).map_err(|_| bad("is not JSON"))?;
        let field = |name: &str| {
            record
                .get(name)
                .filter(|value| !value.is_null())
                .map(value_text)
        };
        match field("type").as_deref() {
            Some("finding") => {
                let mut raw = Raw::default();
                for name in Field::ALL {
                    if let Some(value) = field(name.as_str()) {
                        raw.set(name, &value);
                    }
                }
                if let Some(severity) = raw.values.get(&Field::Severity)
                    && Severity::parse(severity).is_none()
                {
                    return Err(bad("has an unknown severity"));
                }
                parsed.findings.push(finding(cx, parser, parse, &raw));
            }
            Some("test") => {
                let name = field("name").ok_or_else(|| bad("is a test without a name"))?;
                let status = field("status")
                    .and_then(|status| TestStatus::parse(&status))
                    .ok_or_else(|| bad("has no test status"))?;
                parsed.tests.push(TestRecord {
                    name,
                    status,
                    path: field("path").and_then(|path| normalize_path(cx, &path)),
                    line: field("line").and_then(|line| line.parse().ok()),
                    detail: field("detail"),
                });
            }
            _ => return Err(bad("is neither a finding nor a test")),
        }
    }
    Ok(parsed)
}
