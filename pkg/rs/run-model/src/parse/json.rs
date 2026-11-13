//! The `json` format: records selected by path, filtered by `where`,
//! mapped field by field; keyed test accumulation for event streams.

use std::collections::BTreeMap;

use serde_json::Value;

use super::jsonpath::{eval, texts};
use super::{ParseCx, ParseError, Parsed, Raw, Shaper, compile, finding, normalize_path, tail};
use crate::glob::join;
use crate::model::{Framing, ParseUse, Parser, TestStatus, Where};
use crate::record::TestRecord;

/// The JSON values in a text, laid out as the framing says.
pub fn values(text: &str, framing: Framing) -> Result<Vec<Value>, ParseError> {
    let mut out = Vec::new();
    match framing {
        Framing::Lines => {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('{')
                    && let Ok(value) = serde_json::from_str::<Value>(line)
                {
                    out.push(value);
                }
            }
        }
        Framing::Stream => {
            let bytes = text.as_bytes();
            let mut at = 0;
            while at < bytes.len() {
                if matches!(bytes[at], b'{' | b'[') {
                    let mut stream =
                        serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>();
                    if let Some(Ok(value)) = stream.next() {
                        at += stream.byte_offset();
                        out.push(value);
                        continue;
                    }
                }
                match text[at..].find('\n') {
                    Some(newline) => at += newline + 1,
                    None => break,
                }
                while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n') {
                    at += 1;
                }
            }
        }
        Framing::Document => {
            let Some(start) = text.find(['{', '[']) else {
                if text.trim().is_empty() {
                    return Ok(out);
                }
                return Err(ParseError::Unreadable(
                    "no JSON document in the output".to_string(),
                ));
            };
            let mut stream =
                serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
            match stream.next() {
                Some(Ok(value)) => {
                    if !text[start + stream.byte_offset()..].trim().is_empty() {
                        return Err(ParseError::Unreadable(
                            "text follows the JSON document in the output".to_string(),
                        ));
                    }
                    out.push(value);
                }
                Some(Err(error)) => {
                    return Err(ParseError::Unreadable(format!(
                        "the output is not JSON: {error}"
                    )));
                }
                None => {}
            }
        }
    }
    Ok(out)
}

/// Whether a record passes every `where`.
pub fn passes(record: &Value, wheres: &[Where]) -> bool {
    wheres.iter().all(|filter| {
        let found = texts(record, &filter.path);
        filter
            .equals
            .as_ref()
            .is_none_or(|wanted| found.iter().any(|value| value == wanted))
            && filter
                .differs
                .as_ref()
                .is_none_or(|unwanted| !found.iter().any(|value| value == unwanted))
            && filter
                .exists
                .is_none_or(|wanted| found.is_empty() != wanted)
    })
}

struct Accumulated {
    name: String,
    status: Option<TestStatus>,
    output: String,
    dir: Option<String>,
}

pub fn parse(
    parser: &Parser,
    parse: &ParseUse,
    text: &str,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    let shaper = Shaper::new(cx);
    let mut records: Vec<Value> = Vec::new();
    for value in values(text, parser.framing)? {
        match &parser.records {
            Some(path) => records.extend(eval(&value, path).into_iter().cloned()),
            None => match value {
                Value::Array(items) if parser.framing == Framing::Document => records.extend(items),
                other => records.push(other),
            },
        }
    }
    let matches: Vec<(regex::Regex, &str, bool)> = parser
        .matches
        .iter()
        .map(|rule| {
            Ok((
                compile(&rule.pattern)?,
                rule.path.as_str(),
                rule.else_record,
            ))
        })
        .collect::<Result<_, ParseError>>()?;
    let mut parsed = Parsed::default();
    let mut order: Vec<Accumulated> = Vec::new();
    let mut by_key: BTreeMap<Vec<String>, usize> = BTreeMap::new();

    for record in &records {
        if !passes(record, &parser.wheres) {
            continue;
        }
        if let Some(spec) = &parser.test {
            let key: Vec<String> = spec
                .key
                .iter()
                .map(|path| texts(record, path).into_iter().next().unwrap_or_default())
                .collect();
            if !key.is_empty() && key.iter().all(|part| !part.is_empty()) {
                let at = *by_key.entry(key.clone()).or_insert_with(|| {
                    order.push(Accumulated {
                        name: key.join("/"),
                        status: None,
                        output: String::new(),
                        dir: None,
                    });
                    order.len() - 1
                });
                let test = &mut order[at];
                if test.dir.is_none()
                    && let Some(dir) = &spec.dir
                    && let Some(value) = texts(record, &dir.path).into_iter().next()
                {
                    test.dir = Some(shaper.affix(value, dir));
                }
                if let Some(spelling) = texts(record, &spec.status).into_iter().next()
                    && let Some((_, status)) = spec.maps.iter().find(|(from, _)| *from == spelling)
                    && test.status != Some(TestStatus::Failed)
                {
                    test.status = Some(*status);
                }
                if let Some(path) = &spec.output {
                    for chunk in texts(record, path) {
                        test.output.push_str(&chunk);
                    }
                }
            }
        }
        if parser.fields.is_empty() && matches.is_empty() {
            continue;
        }
        let mut raw = Raw::default();
        for (field, spec) in &parser.fields {
            if let Some(value) = shaper.shape(&texts(record, &spec.path), spec)? {
                raw.set(*field, &value);
            }
        }
        if matches.is_empty() {
            parsed.findings.push(finding(cx, parser, parse, &raw));
            continue;
        }
        // A pattern over the lines of a text field: one finding per
        // matching line.
        let mut hit = false;
        let mut fallback = false;
        for (regex, path, else_record) in &matches {
            fallback |= *else_record;
            for value in texts(record, path) {
                for line in value.lines() {
                    if let Some(found) = regex.captures(line) {
                        hit = true;
                        let mut located = raw.clone();
                        located.take_groups(regex, &found);
                        parsed.findings.push(finding(cx, parser, parse, &located));
                    }
                }
            }
        }
        if !hit && fallback {
            parsed.findings.push(finding(cx, parser, parse, &raw));
        }
    }

    if let Some(spec) = &parser.test {
        let locate = spec
            .locate
            .as_ref()
            .map(|pattern| compile(&format!("(?m){pattern}")))
            .transpose()?;
        for test in order {
            let Some(status) = test.status else { continue };
            let mut record = TestRecord {
                name: test.name,
                status,
                path: None,
                line: None,
                detail: None,
            };
            if status == TestStatus::Failed {
                record.detail = Some(tail(&test.output, 4000));
                let mut path = test.dir.clone();
                if let Some(regex) = &locate
                    && let Some(found) = regex.captures(&test.output)
                {
                    if let Some(located) = found.name("path").map(|group| group.as_str()) {
                        // Located paths are relative to the test's directory.
                        path = Some(match (&test.dir, located.starts_with('/')) {
                            (Some(dir), false) => join(dir, located),
                            _ => located.to_string(),
                        });
                    }
                    record.line = found
                        .name("line")
                        .and_then(|group| group.as_str().parse().ok());
                }
                record.path = path.and_then(|path| normalize_path(cx, &path));
            }
            parsed.tests.push(record);
        }
    }
    Ok(parsed)
}
