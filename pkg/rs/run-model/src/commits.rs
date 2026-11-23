//! The commit policy: the message rules (`commits` in the map) and the
//! identities a commit may be authored as (`map.local/`). The caller
//! reads messages and identity from git.

use map_kdl::types::{CommitStyle, CommitTypes};
use map_model::{Finding, Site};
use regex::Regex;

use crate::declared::{Declarations, Layer};

/// The types a conventional subject may start with: Conventional
/// Commits' own, and `changelog`, which the core changelog layer exempts
/// for the commits that only write changelog records.
pub const CONVENTIONAL_TYPES: &[&str] = &[
    "build",
    "changelog",
    "chore",
    "ci",
    "docs",
    "feat",
    "fix",
    "perf",
    "refactor",
    "revert",
    "style",
    "test",
];

/// The subjects git writes itself, which no policy judges, other than
/// its merge messages.
const GIT_SUBJECTS: &[&str] = &["Revert \"", "fixup! ", "squash! ", "amend! "];

/// The merge subjects git and forges write (`Merge branch 'x'`, `Merge
/// pull request #1 from …`, `Merge tag 'v1'`, …); any other `Merge `
/// subject was written by someone and is judged.
const GIT_MERGE: &str =
    r"^Merge (?:(?:remote-tracking )?branch(?:es)? '|commit '|tags? '|pull request #\d+ )";

/// The line `git commit --verbose` cuts the message at.
const SCISSORS: &str = "------------------------ >8 ------------------------";

/// The rules the map declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub conventional: bool,
    pub max_subject: Option<usize>,
    /// Whether a body may follow the subject.
    pub body: bool,
    /// Whether trailer lines may end the message.
    pub trailers: bool,
    /// The commit at or before which no message is checked: anything
    /// git resolves, read again at every check.
    pub floor: Option<String>,
    /// Whether any type of the open form reads as conventional, not
    /// only the known list.
    pub open_types: bool,
}

/// One identity a commit may be authored as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    /// Any of these; any address when empty.
    pub emails: Vec<String>,
}

/// One rule a message breaks.
#[derive(Clone, Debug)]
pub struct Problem {
    pub code: &'static diagnostics::Code,
    pub message: String,
}

/// The policy the committed map declares, if it declares one.
pub fn policy(declared: &Declarations) -> Option<Policy> {
    let mut found = None;
    for (layer, commits) in declared.commits() {
        if layer == Layer::Local {
            continue;
        }
        let value = &commits.value;
        let policy = found.get_or_insert(Policy {
            conventional: false,
            max_subject: None,
            body: true,
            trailers: true,
            floor: None,
            open_types: false,
        });
        if let Some(style) = value.style {
            policy.conventional = style == CommitStyle::Conventional;
        }
        if let Some(max) = value.max_subject {
            policy.max_subject = usize::try_from(max).ok();
        }
        if let Some(body) = value.body {
            policy.body = body;
        }
        if let Some(trailers) = value.trailers {
            policy.trailers = trailers;
        }
        if let Some(floor) = &value.floor {
            policy.floor = Some(floor.clone());
        }
        if let Some(types) = value.types {
            policy.open_types = types == CommitTypes::Open;
        }
    }
    found
}

/// The identities `map.local/` names.
pub fn authors(declared: &Declarations) -> Vec<Author> {
    declared
        .commits()
        .filter(|(layer, _)| *layer == Layer::Local)
        .flat_map(|(_, commits)| commits.value.authors.iter())
        .map(|author| Author {
            name: author.name.as_str().to_owned(),
            emails: author.emails.clone(),
        })
        .collect()
}

/// A message as git commits it: comment lines and everything below the
/// scissors line dropped, trailing blank lines too.
pub fn cleaned(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        if line.starts_with('#') && line.contains(SCISSORS) {
            break;
        }
        if line.starts_with('#') {
            continue;
        }
        lines.push(line.trim_end_matches('\r'));
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    while lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }
    lines.join("\n")
}

/// Whether a paragraph is git trailers: every line `Key: value`.
fn trailer_paragraph(lines: &[&str]) -> bool {
    let trailer = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9-]*: \S").expect("constant pattern");
    !lines.is_empty() && lines.iter().all(|line| trailer.is_match(line))
}

/// What `message` (as git commits it) breaks of `policy`; `commit`
/// names the commit in each problem.
pub fn check(policy: &Policy, commit: &str, message: &str) -> Vec<Problem> {
    let mut found = Vec::new();
    let lines: Vec<&str> = message.lines().collect();
    let subject = lines.first().copied().unwrap_or_default();
    let merge = Regex::new(GIT_MERGE).expect("constant pattern");
    if merge.is_match(subject)
        || GIT_SUBJECTS
            .iter()
            .any(|prefix| subject.starts_with(prefix))
    {
        return found;
    }
    let style = |reason: String| Problem {
        code: &diagnostics::COMMIT_STYLE,
        message: format!("{commit}: the subject {reason}"),
    };
    if subject.trim().is_empty() {
        found.push(style("is empty".to_owned()));
        return found;
    }
    if subject != subject.trim_end() {
        found.push(style("ends in whitespace".to_owned()));
    }
    if policy.conventional {
        // An open policy takes any type of the form its consumers write;
        // the closed one the known list below.
        let form = Regex::new(&format!(
            r"^(?<type>{})(\((?<scope>[^()\s][^()]*)\))?(?<bang>!)?: (?<description>\S.*)$",
            if policy.open_types {
                r"[a-z0-9/@_-]+"
            } else {
                r"[a-z]+"
            }
        ))
        .expect("constant pattern");
        match form.captures(subject) {
            None => found.push(style(
                "does not read TYPE(SCOPE): DESCRIPTION (the scope and a ! before the colon are optional)".to_owned(),
            )),
            Some(parts) => {
                let kind = &parts["type"];
                if !policy.open_types && !CONVENTIONAL_TYPES.contains(&kind) {
                    found.push(style(format!(
                        "starts with {kind}, which is no conventional type ({})",
                        CONVENTIONAL_TYPES.join(", ")
                    )));
                }
            }
        }
        if subject.chars().any(char::is_uppercase) {
            found.push(Problem {
                code: &diagnostics::COMMIT_CASE,
                message: format!("{commit}: the subject is not lowercase"),
            });
        }
        if subject.ends_with('.') {
            found.push(Problem {
                code: &diagnostics::COMMIT_PERIOD,
                message: format!("{commit}: the subject ends in a period"),
            });
        }
    }
    if let Some(max) = policy.max_subject {
        let length = subject.chars().count();
        if length > max {
            found.push(Problem {
                code: &diagnostics::COMMIT_SUBJECT_LENGTH,
                message: format!(
                    "{commit}: the subject is {length} characters long; the policy allows {max}"
                ),
            });
        }
    }
    // The paragraphs after the subject: the last is trailers when every
    // line of it reads Key: value.
    let mut paragraphs: Vec<Vec<&str>> = Vec::new();
    for line in lines.iter().skip(1) {
        if line.trim().is_empty() {
            if paragraphs.last().is_some_and(|last| !last.is_empty()) {
                paragraphs.push(Vec::new());
            }
            continue;
        }
        if paragraphs.is_empty() {
            paragraphs.push(Vec::new());
        }
        if let Some(last) = paragraphs.last_mut() {
            last.push(line);
        }
    }
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    let trailers = paragraphs
        .last()
        .filter(|last| trailer_paragraph(last))
        .cloned();
    if trailers.is_some() {
        paragraphs.pop();
    }
    if !policy.body && !paragraphs.is_empty() {
        found.push(Problem {
            code: &diagnostics::COMMIT_BODY,
            message: format!(
                "{commit}: the message has a body; the policy allows the subject alone"
            ),
        });
    }
    if !policy.trailers
        && let Some(trailers) = trailers
    {
        let keys: Vec<&str> = trailers
            .iter()
            .filter_map(|line| line.split_once(':').map(|(key, _)| key))
            .collect();
        found.push(Problem {
            code: &diagnostics::COMMIT_TRAILERS,
            message: format!(
                "{commit}: the message ends in trailers ({}); the policy allows none",
                keys.join(", ")
            ),
        });
    }
    found
}

/// Whether the identity git would author a commit as (`git var
/// GIT_AUTHOR_IDENT`: `Name <email> time zone`) is one of `authors`;
/// the name and address read from it.
pub fn author_matches(authors: &[Author], ident: &str) -> (bool, String, String) {
    let (name, rest) = ident.split_once('<').unwrap_or((ident, ""));
    let name = name.trim().to_owned();
    let email = rest
        .split_once('>')
        .map_or("", |(email, _)| email)
        .trim()
        .to_owned();
    let matches = authors.iter().any(|author| {
        author.name == name
            && (author.emails.is_empty() || author.emails.iter().any(|held| held == &email))
    });
    (matches, name, email)
}

/// What `vet` says of `commits` blocks: an author belongs to
/// `map.local/`, the rules to the committed map, and one committed
/// document declares them.
pub fn vet(declared: &Declarations) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut committed: Vec<&Site> = Vec::new();
    for (layer, commits) in declared.commits() {
        let value = &commits.value;
        let rules = value.style.is_some()
            || value.max_subject.is_some()
            || value.body.is_some()
            || value.trailers.is_some()
            || value.floor.is_some()
            || value.types.is_some();
        if layer == Layer::Local {
            if rules {
                findings.push(Finding::new(
                    &diagnostics::COMMIT_DECLARATION,
                    "commits in map.local/: the rules a message follows hold for every machine; declare style, max-subject, body, trailers, floor and types in map/".to_owned(),
                    commits.site.clone(),
                ));
            }
            continue;
        }
        if !value.authors.is_empty() {
            findings.push(Finding::new(
                &diagnostics::COMMIT_DECLARATION,
                "commits in map/: an author is the identity of one machine's commits; declare it under map.local/".to_owned(),
                commits.site.clone(),
            ));
        }
        if let Some(first) = committed.first() {
            findings.push(
                Finding::new(
                    &diagnostics::COMMIT_DECLARATION,
                    "commits: the map declares its commit policy more than once; keep one block"
                        .to_owned(),
                    commits.site.clone(),
                )
                .with_earlier((*first).clone()),
            );
        }
        committed.push(&commits.site);
    }
    findings
}
