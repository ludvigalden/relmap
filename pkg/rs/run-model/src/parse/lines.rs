//! The `lines` format: each line is matched against declared patterns.

use super::{
    ParseCx, ParseError, Parsed, Raw, Shaper, compile, finding, normalize_path, strip_ansi, tail,
};
use crate::model::{LineRule, ParseUse, Parser, TestStatus};
use crate::record::TestRecord;

/// The part of `text` a `lines` parser reads: what comes before the
/// first line one of its `stop` rules matches.
pub fn read_part<'a>(parser: &Parser, text: &'a str) -> Result<&'a str, ParseError> {
    let stops: Vec<regex::Regex> = parser
        .lines
        .iter()
        .filter_map(|rule| match rule {
            LineRule::Stop(pattern) => Some(compile(pattern)),
            _ => None,
        })
        .collect::<Result<_, ParseError>>()?;
    if stops.is_empty() {
        return Ok(text);
    }
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let plain = strip_ansi(line.trim_end_matches('\n').trim_end_matches('\r'));
        if stops.iter().any(|stop| stop.is_match(&plain)) {
            return Ok(&text[..at]);
        }
        at += line.len();
    }
    Ok(text)
}

/// A test's section being read: the test it is of (the latest record
/// of its name, when that one failed), its rule, and its lines.
struct Open {
    record: Option<usize>,
    spec: usize,
    lines: Vec<String>,
}

pub fn parse(
    parser: &Parser,
    parse: &ParseUse,
    text: &str,
    cx: &ParseCx<'_>,
) -> Result<Parsed, ParseError> {
    let shaper = Shaper::new(cx);
    let rules: Vec<(&LineRule, regex::Regex)> = parser
        .lines
        .iter()
        .filter_map(|rule| match rule {
            LineRule::Skip(pattern)
            | LineRule::Header(pattern)
            | LineRule::Match(pattern)
            | LineRule::Amend(pattern) => Some(compile(pattern).map(|regex| (rule, regex))),
            // What follows a stop line is not handed to the parser.
            LineRule::Stop(_) => None,
        })
        .collect::<Result<_, ParseError>>()?;
    let sections: Vec<Option<(regex::Regex, Option<regex::Regex>)>> = parser
        .line_tests
        .iter()
        .map(|test| {
            test.section
                .as_ref()
                .map(|section| {
                    Ok((
                        compile(&section.pattern)?,
                        section.until.as_deref().map(compile).transpose()?,
                    ))
                })
                .transpose()
        })
        .collect::<Result<_, ParseError>>()?;
    let locates: Vec<Option<regex::Regex>> = parser
        .line_tests
        .iter()
        .map(|test| {
            test.locate
                .as_deref()
                .map(|pattern| compile(&format!("(?m){pattern}")))
                .transpose()
        })
        .collect::<Result<_, ParseError>>()?;
    let mut open: Option<Open> = None;
    let testers: Vec<(regex::Regex, &[(String, TestStatus)])> = parser
        .line_tests
        .iter()
        .map(|test| Ok((compile(&test.pattern)?, test.maps.as_slice())))
        .collect::<Result<_, ParseError>>()?;

    // What each finding was built from, and which amend rules it took.
    let mut raws: Vec<(Raw, Vec<usize>)> = Vec::new();
    let mut header = Raw::default();
    let mut parsed = Parsed::default();
    'lines: for line in text.lines() {
        let line = strip_ansi(line.trim_end_matches('\r'));
        let line = line.as_ref();
        // A section ends where the next opens, at its `until` line, or
        // at the end of the output; its lines are the test's output and
        // read by no other rule.
        if let Some(reading) = &mut open {
            let ends = sections[reading.spec]
                .as_ref()
                .is_some_and(|(start, until)| {
                    start.is_match(line) || until.as_ref().is_some_and(|until| until.is_match(line))
                });
            if !ends {
                reading.lines.push(line.to_owned());
                continue 'lines;
            }
            if let Some(done) = open.take() {
                close(done, &mut parsed.tests, &locates, cx);
            }
        }
        if let Some((spec, name)) = sections.iter().enumerate().find_map(|(spec, section)| {
            let (start, _) = section.as_ref()?;
            let name = start.captures(line)?.name("name")?.as_str().to_owned();
            Some((spec, name))
        }) {
            let record = parsed
                .tests
                .iter()
                .rposition(|test| test.name == name)
                .filter(|at| parsed.tests[*at].status == TestStatus::Failed);
            open = Some(Open {
                record,
                spec,
                lines: Vec::new(),
            });
            continue 'lines;
        }
        // The first test rule naming a verdict decides the line: one test
        // at most, and never also a finding. Every matching `count` rule
        // instead adds that many unnamed tests of its status.
        let mut tallied = false;
        for (regex, maps) in &testers {
            let Some(found) = regex.captures(line) else {
                continue;
            };
            let Some(spelling) = found.name("status") else {
                continue;
            };
            let count = found.name("count");
            let name = found.name("name");
            if count.is_none() && name.is_none() {
                continue;
            }
            let status = maps
                .iter()
                .find(|(from, _)| from == spelling.as_str())
                .map(|(_, status)| *status)
                .or_else(|| TestStatus::parse(spelling.as_str()));
            let Some(status) = status else {
                return Err(ParseError::Unreadable(format!(
                    "test status {:?} has no declared meaning",
                    spelling.as_str()
                )));
            };
            if let Some(count) = count {
                let Some(count) = count
                    .as_str()
                    .parse::<u64>()
                    .ok()
                    .filter(|count| *count <= 1_000_000)
                else {
                    return Err(ParseError::Unreadable(format!(
                        "test count {:?} is no number up to a million",
                        count.as_str()
                    )));
                };
                let label = name.map_or_else(
                    || format!("{} test", status.as_str()),
                    |name| name.as_str().to_string(),
                );
                for number in 1..=count {
                    parsed.tests.push(TestRecord {
                        name: format!("{label} {number} of {count} (unnamed)"),
                        status,
                        path: None,
                        line: None,
                        column: None,
                        detail: None,
                    });
                }
                tallied = true;
                continue;
            }
            if tallied {
                continue;
            }
            parsed.tests.push(TestRecord {
                name: name.map_or_else(String::new, |name| name.as_str().to_string()),
                status,
                path: None,
                line: None,
                column: None,
                detail: None,
            });
            continue 'lines;
        }
        if tallied {
            continue 'lines;
        }
        // The rules are tried in the order written; the first that
        // matches decides the line. An amend rule adds to the finding
        // before it, once.
        for (at, (rule, regex)) in rules.iter().enumerate() {
            let Some(found) = regex.captures(line) else {
                continue;
            };
            match rule {
                LineRule::Skip(_) | LineRule::Stop(_) => {}
                LineRule::Header(_) => header.take_groups(regex, &found),
                LineRule::Match(_) => {
                    let mut raw = header.clone();
                    raw.take_groups(regex, &found);
                    raws.push((raw, Vec::new()));
                }
                LineRule::Amend(_) => match raws.last_mut() {
                    Some((raw, taken)) if !taken.contains(&at) => {
                        raw.take_groups(regex, &found);
                        taken.push(at);
                    }
                    _ => continue,
                },
            }
            break;
        }
    }
    if let Some(done) = open.take() {
        close(done, &mut parsed.tests, &locates, cx);
    }
    for (mut raw, _) in raws {
        for (field, spec) in &parser.fields {
            let supplied: Vec<String> = raw.values.get(field).cloned().into_iter().collect();
            match shaper.shape(&supplied, spec)? {
                Some(value) => raw.set(*field, &value),
                None => {
                    raw.values.remove(field);
                }
            }
        }
        parsed.findings.push(finding(cx, parser, parse, &raw));
    }
    Ok(parsed)
}

/// Gives a failed test its section: the output, without the blank lines
/// around it, as its detail, and where `locate` places the failure in
/// it, read from the task's directory.
fn close(
    section: Open,
    tests: &mut [TestRecord],
    locates: &[Option<regex::Regex>],
    cx: &ParseCx<'_>,
) {
    let Some(record) = section.record.and_then(|at| tests.get_mut(at)) else {
        return;
    };
    let output = section.lines.join("\n");
    let output = output.trim_matches('\n');
    if output.trim().is_empty() {
        return;
    }
    record.detail = Some(tail(output, 4000));
    let Some(found) = locates[section.spec]
        .as_ref()
        .and_then(|regex| regex.captures(output))
    else {
        return;
    };
    let Some(path) = found
        .name("path")
        .and_then(|path| normalize_path(cx, path.as_str()))
    else {
        return;
    };
    record.path = Some(path);
    record.line = found
        .name("line")
        .and_then(|line| line.as_str().parse().ok());
    record.column = found
        .name("column")
        .and_then(|column| column.as_str().parse().ok());
}
