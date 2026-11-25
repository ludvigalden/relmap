//! Parser interpreters: pure functions from output text to findings and
//! test records, driven by declared data.

pub mod adapter;
pub mod json;
pub mod jsonpath;
pub mod lines;
pub mod standards;
pub mod xml;

use std::cell::RefCell;
use std::collections::BTreeMap;

use regex::Regex;

use crate::expand::substitute;
use crate::glob::{join, normalize};
use crate::index::{self, Index};
use crate::model::{Field, FieldSpec, Format, ParseUse, Parser, Severity, TestStatus};
use crate::record::{Finding, TestRecord};

/// What a parser needs to know about the task whose output it reads.
pub struct ParseCx<'a> {
    pub index: &'a dyn Index,
    /// The repository root as absolute paths: every spelling a tool may
    /// print (the path as given, its canonical form).
    pub roots: &'a [String],
    /// The task's working directory, repository-relative.
    pub cwd: &'a str,
    pub action: &'a str,
    /// The task the output is from.
    pub task: &'a str,
    pub tool: Option<&'a str>,
    /// Values for placeholders inside parser fields (`{group.id}`,
    /// `{group.path}`, `{var.NAME}`).
    pub vars: &'a BTreeMap<String, String>,
    /// The output is of a batch whose suite speaks the case protocol:
    /// an adapter may write that protocol's records beside its own.
    pub protocol: bool,
}

/// What one parser read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub findings: Vec<Finding>,
    pub tests: Vec<TestRecord>,
}

/// Why a parser could not read the output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// The output is not what the declared format reads.
    Unreadable(String),
    /// A test parser that declares a total read no verdict and no
    /// summary: the tool ran no test, which is a verdict only where it
    /// says why (a test build that failed) in what another parser reads.
    NoTestRan(String),
    /// The tool's own total differs from the verdicts read.
    CountMismatch { read: u64, reported: u64 },
    /// The declaration cannot be used.
    Declaration(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Unreadable(why) | ParseError::NoTestRan(why) => out.write_str(why),
            ParseError::CountMismatch { read, reported } => {
                write!(
                    out,
                    "the parser read {read} verdict(s), the tool reports {reported}"
                )
            }
            ParseError::Declaration(why) => out.write_str(why),
        }
    }
}

/// Compiles a declared pattern. Group names may be written with hyphens
/// (`end-line`); they are read as underscores.
pub fn compile(pattern: &str) -> Result<Regex, ParseError> {
    let mut source = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(at) = rest.find("(?") {
        let (head, tail) = rest.split_at(at);
        source.push_str(head);
        let name_at = if tail.starts_with("(?P<") {
            4
        } else if tail.starts_with("(?<") && !tail.starts_with("(?<=") && !tail.starts_with("(?<!")
        {
            3
        } else {
            source.push_str("(?");
            rest = &tail[2..];
            continue;
        };
        match tail.find('>') {
            Some(close) => {
                source.push_str("(?<");
                source.push_str(&tail[name_at..close].replace('-', "_"));
                source.push('>');
                rest = &tail[close + 1..];
            }
            None => {
                source.push_str(tail);
                rest = "";
            }
        }
    }
    source.push_str(rest);
    Regex::new(&source).map_err(|error| {
        ParseError::Declaration(format!("pattern {pattern:?} does not compile: {error}"))
    })
}

/// Removes terminal control sequences.
pub fn strip_ansi(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\u{1b}') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' {
            out.push(ch);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            // Parameter and intermediate bytes, then one final byte.
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// A finding path as the tool printed it, made repository-relative from
/// the task's working directory. `None` when it lies outside the
/// repository.
pub fn normalize_path(cx: &ParseCx<'_>, raw: &str) -> Option<String> {
    let raw = raw.strip_prefix("file://").unwrap_or(raw);
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('/') {
        let absolute = format!("/{}", normalize(raw)?);
        let absolute = if absolute == "/." {
            "/".to_string()
        } else {
            absolute
        };
        for root in cx.roots {
            let root = root.trim_end_matches('/');
            if absolute == root {
                return Some(".".to_string());
            }
            if let Some(rest) = absolute.strip_prefix(root)
                && let Some(rest) = rest.strip_prefix('/')
            {
                return Some(rest.to_string());
            }
        }
        return None;
    }
    normalize(&join(cx.cwd, raw))
}

/// The values a parser took from one record, before they become a
/// finding.
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub values: BTreeMap<Field, String>,
}

impl Raw {
    pub fn set(&mut self, field: Field, value: &str) {
        if !value.is_empty() {
            self.values.insert(field, value.to_string());
        }
    }

    /// Lays the named groups of a match over the values.
    pub fn take_groups(&mut self, regex: &Regex, found: &regex::Captures<'_>) {
        for name in regex.capture_names().flatten() {
            if let (Some(field), Some(value)) = (Field::parse(name), found.name(name)) {
                self.set(field, value.as_str());
            }
        }
    }
}

/// Shapes field values the way a [`FieldSpec`] says, with compiled
/// patterns kept for the length of one parse.
pub struct Shaper<'a> {
    pub cx: &'a ParseCx<'a>,
    patterns: RefCell<BTreeMap<String, Regex>>,
}

impl<'a> Shaper<'a> {
    pub fn new(cx: &'a ParseCx<'a>) -> Shaper<'a> {
        Shaper {
            cx,
            patterns: RefCell::new(BTreeMap::new()),
        }
    }

    fn is_match(&self, pattern: &str, value: &str) -> Result<bool, ParseError> {
        let mut patterns = self.patterns.borrow_mut();
        if !patterns.contains_key(pattern) {
            patterns.insert(pattern.to_string(), compile(pattern)?);
        }
        Ok(patterns[pattern].is_match(value))
    }

    /// The field's value given what the output supplied at its place.
    pub fn shape(&self, values: &[String], spec: &FieldSpec) -> Result<Option<String>, ParseError> {
        if let Some(wanted) = &spec.contains {
            return Ok(Some(values.iter().any(|value| value == wanted).to_string()));
        }
        if let Some(wanted) = &spec.equals {
            return Ok(Some((values.first() == Some(wanted)).to_string()));
        }
        if let Some(wanted) = spec.exists {
            return Ok(Some((values.is_empty() != wanted).to_string()));
        }
        let Some(mut value) = values.first().cloned().or_else(|| spec.default.clone()) else {
            return Ok(None);
        };
        if !values.is_empty() && (!spec.maps.is_empty() || !spec.likes.is_empty()) {
            let mut mapped = None;
            for (pattern, to) in &spec.likes {
                if self.is_match(pattern, &value)? {
                    mapped = Some(to.clone());
                    break;
                }
            }
            let mapped = mapped.or_else(|| {
                spec.maps
                    .iter()
                    .find(|(from, _)| *from == value)
                    .map(|(_, to)| to.clone())
            });
            if let Some(mapped) = mapped.or_else(|| spec.default.clone()) {
                value = mapped;
            }
        }
        Ok(Some(self.affix(value, spec)))
    }

    /// Applies `strip-prefix` and `prefix`.
    pub fn affix(&self, mut value: String, spec: &FieldSpec) -> String {
        if let Some(strip) = &spec.strip_prefix {
            let strip = substitute(strip, self.cx.vars);
            let strip = strip.trim_end_matches('/');
            if value == strip {
                value = ".".to_string();
            } else if let Some(rest) = value
                .strip_prefix(strip)
                .and_then(|rest| rest.strip_prefix('/'))
            {
                value = rest.to_string();
            }
        }
        if let Some(prefix) = &spec.prefix {
            value = format!("{}{value}", substitute(prefix, self.cx.vars));
        }
        value
    }
}

fn number(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().or_else(|| {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| *n >= 0.0)
            .map(|n| n as u32)
    })
}

/// Builds a finding from what a record supplied and the declared
/// constants: a supplied value wins over the use's constant, which wins
/// over the parser's.
pub fn finding(cx: &ParseCx<'_>, parser: &Parser, parse: &ParseUse, raw: &Raw) -> Finding {
    build(cx, parser, parse, raw, true)
}

fn build(cx: &ParseCx<'_>, parser: &Parser, parse: &ParseUse, raw: &Raw, rewrite: bool) -> Finding {
    let mut out = Finding::new(cx.action, cx.tool);
    let get = |field: Field| raw.values.get(&field).map(String::as_str);
    let constants = [&parse.constants, &parser.constants];
    out.rule = get(Field::Rule)
        .map(str::to_string)
        .or_else(|| constants.iter().find_map(|c| c.rule.clone()));
    out.message = get(Field::Message)
        .map(str::to_string)
        .or_else(|| constants.iter().find_map(|c| c.message.clone()))
        .unwrap_or_default();
    out.severity = get(Field::Severity)
        .and_then(Severity::parse)
        .or_else(|| constants.iter().find_map(|c| c.severity))
        .unwrap_or(Severity::Error);
    out.detail = get(Field::Detail).map(str::to_string);
    // A declared path is a template the finding's own path is rewritten
    // through; a finding with no path takes it when it names none.
    let template = constants
        .iter()
        .find_map(|c| c.path.as_ref())
        .filter(|_| rewrite);
    let path = match (get(Field::Path), template) {
        (Some(own), Some(template)) => Some(rewrite_path(cx, template, own, "")),
        (Some(own), None) => Some(own.to_string()),
        (None, Some(template)) if !template.contains("{path}") && !template.contains("{dir}") => {
            Some(rewrite_path(cx, template, "", ""))
        }
        (None, _) => None,
    };
    out.path = path.and_then(|path| normalize_path(cx, &path));
    out.line = get(Field::Line).and_then(number);
    out.column = get(Field::Column).and_then(number);
    out.end_line = get(Field::EndLine).and_then(number);
    out.end_column = get(Field::EndColumn).and_then(number);
    out.fixable = match get(Field::Fixable) {
        Some(value) => value == "true",
        None => constants.iter().find_map(|c| c.fixable).unwrap_or(false),
    };
    out.unit = out
        .path
        .as_deref()
        .and_then(|path| index::unit_of(cx.index, path, None))
        .map(|unit| unit.root.clone());
    out.incomplete = parser.incomplete;
    out
}

/// A declared `path=` template with the finding's own values laid in:
/// `{path}` as the tool printed it, `{dir}` its directory, `{name}` the
/// test's name.
fn rewrite_path(cx: &ParseCx<'_>, template: &str, path: &str, name: &str) -> String {
    let mut vars = cx.vars.clone();
    vars.insert("path".to_string(), path.to_string());
    vars.insert("dir".to_string(), crate::glob::parent(path).to_string());
    vars.insert("name".to_string(), name.to_string());
    substitute(template, &vars)
}

/// The finding a failed test becomes.
pub fn test_failure(
    cx: &ParseCx<'_>,
    parser: &Parser,
    parse: &ParseUse,
    test: &TestRecord,
) -> Finding {
    let mut raw = Raw::default();
    raw.set(Field::Rule, "test-failed");
    raw.set(Field::Message, &format!("test failed: {}", test.name));
    if let Some(detail) = &test.detail {
        raw.set(Field::Detail, detail);
    }
    let declared = parse
        .constants
        .path
        .as_ref()
        .or(parser.constants.path.as_ref());
    match (declared, &test.path) {
        (Some(template), _) => {
            let own = test.path.as_deref().unwrap_or_default();
            raw.set(Field::Path, &rewrite_path(cx, template, own, &test.name));
        }
        (None, Some(path)) => raw.set(Field::Path, path),
        (None, None) => {}
    }
    if let Some(line) = test.line {
        raw.set(Field::Line, &line.to_string());
    }
    if let Some(column) = test.column {
        raw.set(Field::Column, &column.to_string());
    }
    let mut out = build(cx, parser, parse, &raw, false);
    out.test_failure = true;
    // The path of a located failure is already repository-relative.
    if declared.is_none() {
        out.path = test.path.clone();
        out.unit = out
            .path
            .as_deref()
            .and_then(|path| index::unit_of(cx.index, path, None))
            .map(|unit| unit.root.clone());
    }
    out
}

/// The last `limit` characters of a text.
pub fn tail(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        text.to_string()
    } else {
        text.chars().skip(count - limit).collect()
    }
}

/// Checks the verdicts read against the tool's own total, when the
/// parser declares where the tool prints it.
fn cross_check(parser: &Parser, text: &str, tests: &[TestRecord]) -> Result<(), ParseError> {
    if parser.totals.is_empty() {
        return Ok(());
    }
    let mut reported: Option<u64> = None;
    for pattern in &parser.totals {
        let regex = compile(pattern)?;
        let names: Vec<&str> = regex.capture_names().flatten().collect();
        for line in text.lines() {
            let line = strip_ansi(line.trim_end_matches('\r'));
            let Some(found) = regex.captures(&line) else {
                continue;
            };
            let group = |name: &str| {
                found
                    .name(name)
                    .and_then(|value| value.as_str().parse::<u64>().ok())
            };
            let total = if names.contains(&"total") {
                group("total").unwrap_or(0)
            } else {
                ["passed", "failed", "skipped"]
                    .iter()
                    .filter_map(|name| group(name))
                    .sum()
            };
            reported = Some(reported.unwrap_or(0) + total);
        }
    }
    match reported {
        None if tests.is_empty() => Err(ParseError::NoTestRan(
            "the tool printed no summary line where its parser declares a total".to_string(),
        )),
        None => Err(ParseError::Unreadable(
            "the tool printed no summary line where its parser declares a total".to_string(),
        )),
        Some(reported) if reported != tests.len() as u64 => Err(ParseError::CountMismatch {
            read: tests.len() as u64,
            reported,
        }),
        Some(_) => Ok(()),
    }
}

/// Reads one stream of output with one declared parser.
///
/// `adapter_output` is what the parser's adapter sub-process wrote, for
/// `format=adapter`; the engine's caller runs it.
pub fn run(
    parser: &Parser,
    parse: &ParseUse,
    text: &str,
    adapter_output: Option<&str>,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    // A lines parser reads what comes before its first stop line, its
    // total too.
    let text = match parser.format {
        Format::Lines => lines::read_part(parser, text)?,
        _ => text,
    };
    let mut parsed = match parser.format {
        Format::Exit => Parsed::default(),
        Format::Lines => lines::parse(parser, parse, text, cx)?,
        Format::Json => json::parse(parser, parse, text, cx)?,
        Format::Sarif => standards::sarif(parser, parse, text, cx)?,
        Format::Junit => standards::junit(parser, parse, text, cx)?,
        Format::Adapter => match adapter_output {
            Some(output) => adapter::read(parser, parse, output, cx)?,
            None => {
                return Err(ParseError::Declaration(format!(
                    "adapter {} produced no output to read",
                    parser.name
                )));
            }
        },
    };
    for (number, test) in parsed.tests.iter().enumerate() {
        if test.status == TestStatus::Failed {
            let mut failure = test_failure(cx, parser, parse, test);
            // A failure without a place is that one test of this task:
            // another task's test of the same name is another failure,
            // as the counts say.
            if failure.path.is_none() {
                failure.origin = Some(format!("{}#{}#{number}", cx.task, parser.name));
            }
            parsed.findings.push(failure);
        }
    }
    cross_check(parser, text, &parsed.tests)?;
    Ok(parsed)
}
