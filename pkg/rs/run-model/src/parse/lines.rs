//! The `lines` format: each line is matched against declared patterns.

use super::{ParseCx, ParseError, Parsed, Raw, Shaper, compile, finding, strip_ansi};
use crate::model::{LineRule, ParseUse, Parser, TestStatus};
use crate::record::TestRecord;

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
        .map(|rule| {
            let (LineRule::Skip(pattern)
            | LineRule::Header(pattern)
            | LineRule::Match(pattern)
            | LineRule::Amend(pattern)) = rule;
            Ok((rule, compile(pattern)?))
        })
        .collect::<Result<_, ParseError>>()?;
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
        // The first test rule that reads a named verdict from the line
        // decides it: a line is one test at most, and a test is no
        // finding. A rule with a `count` group reads a tally instead:
        // the line stands for that many tests of the status, unnamed,
        // and every tally rule that matches the line is read.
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
                LineRule::Skip(_) => {}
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
