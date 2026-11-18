//! The two interchange formats the engine reads by name: SARIF and
//! JUnit XML.

use serde_json::Value;

use super::jsonpath::{eval, text as value_text};
use super::{ParseCx, ParseError, Parsed, Raw, finding, normalize_path, tail, xml};
use crate::model::{Field, ParseUse, Parser, TestStatus};
use crate::record::TestRecord;

fn first(value: &Value, path: &str) -> Option<String> {
    eval(value, path).first().map(|found| value_text(found))
}

pub fn sarif(
    parser: &Parser,
    parse: &ParseUse,
    text: &str,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    let mut parsed = Parsed::default();
    if text.trim().is_empty() {
        return Ok(parsed);
    }
    let start = text
        .find('{')
        .ok_or_else(|| ParseError::Unreadable("no SARIF document in the output".to_string()))?;
    let document: Value = serde_json::from_str(text[start..].trim_end())
        .map_err(|error| ParseError::Unreadable(format!("the output is not SARIF: {error}")))?;
    if !document.get("runs").is_some_and(Value::is_array) {
        return Err(ParseError::Unreadable(
            "the SARIF document has no runs".to_string(),
        ));
    }
    for result in eval(&document, "runs[*].results[*]") {
        let mut raw = Raw::default();
        if let Some(rule) = first(result, "ruleId") {
            raw.set(Field::Rule, &rule);
        }
        if let Some(message) = first(result, "message.text") {
            raw.set(Field::Message, &message);
        }
        let level = first(result, "level").unwrap_or_else(|| "warning".to_string());
        raw.set(
            Field::Severity,
            match level.as_str() {
                "error" => "error",
                "note" => "info",
                "none" => "hint",
                _ => "warn",
            },
        );
        let location = eval(result, "locations").first().copied();
        if let Some(location) = location {
            let pairs = [
                (Field::Path, "physicalLocation.artifactLocation.uri"),
                (Field::Line, "physicalLocation.region.startLine"),
                (Field::Column, "physicalLocation.region.startColumn"),
                (Field::EndLine, "physicalLocation.region.endLine"),
                (Field::EndColumn, "physicalLocation.region.endColumn"),
            ];
            for (field, path) in pairs {
                if let Some(value) = first(location, path) {
                    raw.set(field, &value);
                }
            }
        }
        let fixable = !eval(result, "fixes").is_empty();
        raw.set(Field::Fixable, if fixable { "true" } else { "false" });
        parsed.findings.push(finding(cx, parser, parse, &raw));
    }
    Ok(parsed)
}

/// The line of the last `FILE:LINE:` that starts a line of a failure's
/// text, `FILE` written as the case's `file` attribute writes it.
fn failure_line(text: &str, file: &str) -> Option<u32> {
    let prefix = format!("{file}:");
    text.lines()
        .rev()
        .filter_map(|line| line.trim_start().strip_prefix(&prefix))
        .find_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            // `FILE:LINE: …` (pytest) or `FILE:LINE` closing the line
            // (PHPUnit's trace).
            let after = rest[digits.len()..].trim_end();
            (!digits.is_empty() && (after.is_empty() || after.starts_with(':')))
                .then(|| digits.parse().ok())
                .flatten()
        })
}

/// Where a JVM stack trace places a failure of the test class `class`:
/// the first frame `at CLASS.method(FILE:LINE)` of that class (or of a
/// class nested in it), its file the indexed one at the class's
/// package path under the task's directory, else anywhere; `None` when
/// no frame names the class or no single file answers.
fn jvm_frame(detail: &str, class: &str, cx: &ParseCx<'_>) -> Option<(String, u32)> {
    if class.is_empty() {
        return None;
    }
    let outer = |name: &str| name.split('$').next().unwrap_or(name).to_string();
    let wanted = outer(class);
    for line in detail.lines() {
        let Some(frame) = line.trim_start().strip_prefix("at ") else {
            continue;
        };
        let Some(open) = frame.find('(') else {
            continue;
        };
        let Some(method_at) = frame[..open].rfind('.') else {
            continue;
        };
        if outer(&frame[..method_at]) != wanted {
            continue;
        }
        let inside = frame[open + 1..].trim_end_matches(')');
        let Some((file, number)) = inside.rsplit_once(':') else {
            continue;
        };
        let Ok(number) = number.parse::<u32>() else {
            continue;
        };
        let package = wanted.rsplit_once('.').map_or("", |(package, _)| package);
        let suffix = if package.is_empty() {
            file.to_string()
        } else {
            format!("{}/{file}", package.replace('.', "/"))
        };
        let ends = |path: &str| path == suffix || path.ends_with(&format!("/{suffix}"));
        let found: Vec<&str> = cx
            .index
            .files()
            .iter()
            .map(|entry| entry.path.as_str())
            .filter(|path| ends(path))
            .collect();
        let inside_task: Vec<&str> = found
            .iter()
            .copied()
            .filter(|path| crate::glob::under(path, cx.cwd))
            .collect();
        let pick = match (inside_task.as_slice(), found.as_slice()) {
            ([one], _) | ([], [one]) => *one,
            _ => return None,
        };
        return Some((pick.to_string(), number));
    }
    None
}

pub fn junit(
    _parser: &Parser,
    _parse: &ParseUse,
    text: &str,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    let mut parsed = Parsed::default();
    if text.trim().is_empty() {
        return Ok(parsed);
    }
    let start = text
        .find('<')
        .ok_or_else(|| ParseError::Unreadable("no JUnit document in the output".to_string()))?;
    // One report per test class (Surefire, Gradle) comes as several
    // documents one after another: every one is read.
    let roots = xml::parse_all(&text[start..])
        .map_err(|error| ParseError::Unreadable(format!("the output is not XML: {error}")))?;
    let mut cases = Vec::new();
    for root in &roots {
        if !matches!(root.local_name(), "testsuites" | "testsuite") {
            return Err(ParseError::Unreadable(format!(
                "<{}> is not a JUnit report",
                root.name
            )));
        }
        root.descendants("testcase", &mut cases);
    }
    for case in cases {
        let class = case.attribute("classname").unwrap_or("");
        let name = case.attribute("name").unwrap_or("");
        let name = match (class.is_empty(), name.is_empty()) {
            (true, _) => name.to_string(),
            (false, true) => class.to_string(),
            (false, false) => format!("{class}.{name}"),
        };
        let failed = case.child("failure").or_else(|| case.child("error"));
        let mut record = TestRecord {
            name,
            status: TestStatus::Passed,
            path: None,
            line: None,
            detail: None,
        };
        if let Some(failure) = failed {
            record.status = TestStatus::Failed;
            let detail = if failure.text.trim().is_empty() {
                failure.attribute("message").unwrap_or("")
            } else {
                &failure.text
            };
            record.detail = Some(tail(detail, 4000));
            let file = case.attribute("file");
            record.path = file.and_then(|file| normalize_path(cx, file));
            // Where the failure text places it in its own file (pytest's
            // `tests/test_x.py:12: AssertionError`, the last such line
            // being the test's own frame), else the case's line.
            record.line = file
                .and_then(|file| failure_line(detail, file))
                .or_else(|| case.attribute("line").and_then(|line| line.parse().ok()));
            // A JVM report (Surefire, Gradle) names no file: the failure
            // is placed by the stack frame of the case's own class, its
            // source found by its package's path among the indexed files.
            if record.path.is_none()
                && let Some((path, line)) = jvm_frame(detail, class, cx)
            {
                record.path = Some(path);
                record.line = Some(line);
            }
        } else if case.child("skipped").is_some() {
            record.status = TestStatus::Skipped;
        }
        parsed.tests.push(record);
    }
    Ok(parsed)
}
