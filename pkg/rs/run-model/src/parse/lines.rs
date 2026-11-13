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
    let mut skips = Vec::new();
    let mut headers = Vec::new();
    let mut matchers = Vec::new();
    let mut amenders = Vec::new();
    for rule in &parser.lines {
        match rule {
            LineRule::Skip(pattern) => skips.push(compile(pattern)?),
            LineRule::Header(pattern) => headers.push(compile(pattern)?),
            LineRule::Match(pattern) => matchers.push(compile(pattern)?),
            LineRule::Amend(pattern) => amenders.push(compile(pattern)?),
        }
    }
    let testers: Vec<(regex::Regex, &[(String, TestStatus)])> = parser
        .line_tests
        .iter()
        .map(|test| Ok((compile(&test.pattern)?, test.maps.as_slice())))
        .collect::<Result<_, ParseError>>()?;

    // What each finding was built from, and which amend rules it took.
    let mut raws: Vec<(Raw, Vec<usize>)> = Vec::new();
    let mut header = Raw::default();
    let mut parsed = Parsed::default();
    for line in text.lines() {
        let line = strip_ansi(line.trim_end_matches('\r'));
        let line = line.as_ref();
        if skips.iter().any(|regex| regex.is_match(line)) {
            continue;
        }
        for (regex, maps) in &testers {
            let Some(found) = regex.captures(line) else {
                continue;
            };
            let (Some(name), Some(spelling)) = (found.name("name"), found.name("status")) else {
                continue;
            };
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
            parsed.tests.push(TestRecord {
                name: name.as_str().to_string(),
                status,
                path: None,
                line: None,
                detail: None,
            });
        }
        if let Some((regex, found)) = headers
            .iter()
            .find_map(|regex| regex.captures(line).map(|found| (regex, found)))
        {
            header.take_groups(regex, &found);
            continue;
        }
        if let Some((regex, found)) = matchers
            .iter()
            .find_map(|regex| regex.captures(line).map(|found| (regex, found)))
        {
            let mut raw = header.clone();
            raw.take_groups(regex, &found);
            raws.push((raw, Vec::new()));
            continue;
        }
        // A continuation line adds fields to the finding before it; each
        // amend rule applies to a finding once.
        if let Some((raw, taken)) = raws.last_mut() {
            for (at, regex) in amenders.iter().enumerate() {
                if taken.contains(&at) {
                    continue;
                }
                if let Some(found) = regex.captures(line) {
                    raw.take_groups(regex, &found);
                    taken.push(at);
                    break;
                }
            }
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
