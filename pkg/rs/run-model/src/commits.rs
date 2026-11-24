//! The commit policy: a message's rules and trailers, and who may
//! author and commit. Rules are the committed map's; identity lists
//! and trailer values stand in either layer, a local one judging only
//! the commit being made.

use map_kdl::types::{CommitAuthor, CommitStyle, Commits};
use map_model::{Finding, Site};
use regex::Regex;

use crate::declared::{Declarations, Declared, Layer};

/// The types a conventional subject may start with unless the map
/// names its own: Conventional Commits' own, and `changelog`, which the
/// core changelog layer exempts for the commits that only write
/// changelog records.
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

/// The conventional subject: a type, an optional scope, an optional `!`,
/// a colon and the description. `{type}` is the type's form: a
/// lowercase word for the closed list, `OPEN_TYPE` under `types open`.
const CONVENTIONAL: &str =
    r"^(?<type>{type})(\((?<scope>[^()\s][^()]*)\))?(?<bang>!)?: (?<description>\S.*)$";

/// A type of the closed list: a lowercase word, which is also what a
/// type the map names must be.
const TYPE_WORD: &str = r"[a-z][a-z0-9-]*";

/// The form of a type under `types open`, where any type its consumers
/// write reads as conventional.
const OPEN_TYPE: &str = r"[a-z0-9/@_-]+";

/// The one word `types` takes, alone, for the open set of types.
pub const OPEN: &str = "open";

/// One line of a trailer paragraph: a key, `: ` and the value.
const TRAILER_LINE: &str = r"^(?<key>[A-Za-z0-9][A-Za-z0-9-]*|BREAKING CHANGE): (?<value>\S.*)$";

/// Which commits a reading of the policy is for: the history, which
/// the committed map alone judges, or the commit this machine is
/// making, which `map.local/` judges too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    History,
    Commit,
}

impl Reach {
    fn holds(self, layer: Layer) -> bool {
        layer != Layer::Local || self == Reach::Commit
    }
}

/// A form of the subject the map declares, with what it says in words.
#[derive(Clone, Debug)]
pub struct Form {
    pub pattern: String,
    pub about: Option<String>,
    regex: Regex,
}

impl Form {
    fn shown(&self) -> String {
        match &self.about {
            Some(about) => format!("/{}/ ({about})", self.pattern),
            None => format!("/{}/", self.pattern),
        }
    }
}

/// The values a trailer may hold, where the message holds one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrailerValues {
    pub key: String,
    pub values: Vec<String>,
    /// Declared under `map.local/`.
    pub local: bool,
}

/// The rules the map declares.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    pub conventional: bool,
    /// The types a conventional subject may start with.
    pub types: Vec<String>,
    /// Whether any type of the open form reads as conventional, not
    /// only those of `types` (`types open`).
    pub open_types: bool,
    /// The scopes a conventional subject may name; any when empty.
    pub scopes: Vec<String>,
    pub subjects: Vec<Form>,
    pub refusals: Vec<Form>,
    pub max_subject: Option<usize>,
    /// Whether a body may follow the subject.
    pub body: bool,
    /// Whether trailer lines may end the message.
    pub trailers: bool,
    pub required: Vec<String>,
    pub forbidden: Vec<String>,
    pub values: Vec<TrailerValues>,
    /// The commit at or before which no message is checked: anything
    /// git resolves, read again at every check.
    pub floor: Option<String>,
}

/// Who a list of identities is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Author,
    Committer,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::Author => "authored",
            Role::Committer => "committed",
        }
    }

    fn code(self) -> &'static diagnostics::Code {
        match self {
            Role::Author => &diagnostics::COMMIT_AUTHOR,
            Role::Committer => &diagnostics::COMMIT_COMMITTER,
        }
    }

    fn declared(self, commits: &Commits) -> &[CommitAuthor] {
        match self {
            Role::Author => &commits.authors,
            Role::Committer => &commits.committers,
        }
    }
}

/// One identity a commit may be authored or committed as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Any name when none.
    pub name: Option<String>,
    /// Any of these, compared without regard to case; any address when
    /// empty.
    pub emails: Vec<String>,
    /// Declared under `map.local/`.
    pub local: bool,
    /// The full hash of the last commit the identity names (`until`):
    /// it names that commit and the commits it reaches, and no other,
    /// the commit being made never.
    pub until: Option<String>,
}

impl Identity {
    fn names(&self, name: &str, email: &str) -> bool {
        self.name.as_ref().is_none_or(|held| held == name)
            && (self.emails.is_empty()
                || self
                    .emails
                    .iter()
                    .any(|held| held.eq_ignore_ascii_case(email)))
    }

    /// The identity by its name and addresses, without its bound.
    pub fn who(&self) -> String {
        let name = self.name.as_deref().unwrap_or("any name");
        match self.emails.as_slice() {
            [] => name.to_owned(),
            emails => format!("{name} <{}>", emails.join("|")),
        }
    }

    /// The identity as a message names it, with its bound.
    pub fn shown(&self) -> String {
        match &self.until {
            Some(until) => format!("{} until {}", self.who(), &until[..until.len().min(12)]),
            None => self.who(),
        }
    }
}

/// What the commit being made is within: no bound, as it is no commit
/// a bound reaches.
pub fn unbounded(_: &str) -> bool {
    false
}

/// Whether `until` is what a bound must be: a commit's full hash, 40
/// lowercase hexadecimal digits, which no move of a ref changes.
pub fn full_hash(until: &str) -> bool {
    until.len() == 40
        && until
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// One rule a message or an identity breaks.
#[derive(Clone, Debug)]
pub struct Problem {
    pub code: &'static diagnostics::Code,
    pub message: String,
}

/// Whether a `commits` block declares any of the rules a message
/// follows, which only the committed map may.
fn rules(value: &Commits) -> bool {
    value.style.is_some()
        || !value.types.is_empty()
        || !value.scopes.is_empty()
        || !value.subjects.is_empty()
        || !value.refusals.is_empty()
        || value.max_subject.is_some()
        || value.body.is_some()
        || value.trailers.is_some()
        || !value.required_trailers.is_empty()
        || !value.forbidden_trailers.is_empty()
        || value.floor.is_some()
}

fn forms(declared: &[map_kdl::types::CommitSubject]) -> Vec<Form> {
    declared
        .iter()
        .filter_map(|form| {
            let pattern = form.regex.as_str().to_owned();
            Some(Form {
                regex: Regex::new(&pattern).ok()?,
                pattern,
                about: form.about.as_ref().map(|about| about.as_str().to_owned()),
            })
        })
        .collect()
}

/// The policy in effect for `reach`, if the map declares one: the
/// committed map's rules, and the trailer values of the layers `reach`
/// reads. A form that does not compile is left out: `vet map` refuses
/// it.
pub fn policy(declared: &Declarations, reach: Reach) -> Option<Policy> {
    let mut found: Option<Policy> = None;
    for (layer, commits) in declared.commits() {
        if !reach.holds(layer) {
            continue;
        }
        let value = &commits.value;
        if layer == Layer::Local && value.trailer_values.is_empty() {
            continue;
        }
        let policy = found.get_or_insert_with(|| Policy {
            types: CONVENTIONAL_TYPES.iter().map(|&t| t.to_owned()).collect(),
            body: true,
            trailers: true,
            ..Policy::default()
        });
        for trailer in &value.trailer_values {
            policy.values.push(TrailerValues {
                key: trailer.key.as_str().to_owned(),
                values: trailer
                    .values
                    .iter()
                    .map(|value| value.as_str().to_owned())
                    .collect(),
                local: layer == Layer::Local,
            });
        }
        if layer == Layer::Local {
            continue;
        }
        if let Some(style) = value.style {
            policy.conventional = style == CommitStyle::Conventional;
        }
        if value.types.iter().map(String::as_str).eq([OPEN]) {
            policy.open_types = true;
        } else if !value.types.is_empty() {
            policy.types = value.types.clone();
        }
        policy.scopes.extend(value.scopes.iter().cloned());
        policy.subjects.extend(forms(&value.subjects));
        policy.refusals.extend(forms(&value.refusals));
        if let Some(max) = value.max_subject {
            policy.max_subject = usize::try_from(max).ok();
        }
        if let Some(body) = value.body {
            policy.body = body;
        }
        if let Some(trailers) = value.trailers {
            policy.trailers = trailers;
        }
        policy.required.extend(
            value
                .required_trailers
                .iter()
                .map(|k| k.as_str().to_owned()),
        );
        policy.forbidden.extend(
            value
                .forbidden_trailers
                .iter()
                .map(|k| k.as_str().to_owned()),
        );
        if let Some(floor) = &value.floor {
            policy.floor = Some(floor.clone());
        }
    }
    found
}

/// The identities the layers `reach` reads name for `role`, each list
/// with its layer.
pub fn identities(declared: &Declarations, role: Role, reach: Reach) -> Vec<Identity> {
    declared
        .commits()
        .filter(|(layer, _)| reach.holds(*layer))
        .flat_map(|(layer, commits)| {
            role.declared(&commits.value)
                .iter()
                .map(move |identity| Identity {
                    name: identity.name.as_ref().map(|name| name.as_str().to_owned()),
                    emails: identity.emails.clone(),
                    local: layer == Layer::Local,
                    until: identity.until.clone(),
                })
        })
        .collect()
}

/// The name and address of an identity as git writes it: `Name <email>`,
/// with the time and zone `git var` adds after it, if any.
pub fn parse_ident(ident: &str) -> (String, String) {
    let (name, rest) = ident.split_once('<').unwrap_or((ident, ""));
    let email = rest.split_once('>').map_or("", |(email, _)| email);
    (name.trim().to_owned(), email.trim().to_owned())
}

/// What the identity lists of `role` say of `ident` (`Name <email>`, or
/// empty when git can tell none): every list in effect, the committed
/// one and this machine's, must name it. A bounded identity names it
/// only where `within` holds for its bound: the commit judged is the
/// bound or one it reaches, never the commit being made (which passes
/// [`unbounded`]). A list of bounded identities alone stays in effect
/// and names nothing past its bounds. Each problem with whether the
/// list that does not name it is this machine's; `commit` names the
/// commit in the problem.
pub fn identity_problems(
    identities: &[Identity],
    role: Role,
    commit: &str,
    ident: &str,
    within: &dyn Fn(&str) -> bool,
) -> Vec<(bool, Problem)> {
    let (name, email) = parse_ident(ident);
    let mut found = Vec::new();
    for local in [false, true] {
        let list: Vec<&Identity> = identities.iter().filter(|i| i.local == local).collect();
        if list.is_empty()
            || list.iter().any(|identity| {
                identity.names(&name, &email) && identity.until.as_deref().is_none_or(within)
            })
        {
            continue;
        }
        let identity = if ident.trim().is_empty() {
            "no identity git can tell".to_owned()
        } else {
            format!("{name} <{email}>")
        };
        let expected: Vec<String> = list.iter().map(|identity| identity.shown()).collect();
        found.push((
            local,
            Problem {
                code: role.code(),
                message: format!(
                    "{commit} {} as {identity}, which the {} commits block does not name ({})",
                    role.word(),
                    if local { "local" } else { "committed" },
                    expected.join(", ")
                ),
            },
        ));
    }
    found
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

/// What the bytes of a message file say before it is read as text: one
/// that is not UTF-8, or that holds a carriage return ending no line,
/// is refused. The text, when it is UTF-8.
pub fn text(commit: &str, bytes: &[u8]) -> (Option<String>, Vec<Problem>) {
    let Ok(raw) = std::str::from_utf8(bytes) else {
        return (
            None,
            vec![Problem {
                code: &diagnostics::COMMIT_TEXT,
                message: format!("{commit}: the message is not UTF-8"),
            }],
        );
    };
    let mut found = Vec::new();
    if raw.replace("\r\n", "\n").contains('\r') {
        found.push(Problem {
            code: &diagnostics::COMMIT_TEXT,
            message: format!("{commit}: the message holds a carriage return that ends no line"),
        });
    }
    (Some(raw.to_owned()), found)
}

/// One trailer of the final paragraph: its key as written and its
/// value, continuation lines joined.
struct Trailer<'a> {
    key: &'a str,
    value: String,
}

/// The trailers of a paragraph, when it is a trailer paragraph: every
/// line `Key: value`, or a continuation (indented) of the one before.
fn trailer_paragraph<'a>(lines: &[&'a str]) -> Option<Vec<Trailer<'a>>> {
    let form = Regex::new(TRAILER_LINE).expect("constant pattern");
    let mut found: Vec<Trailer<'a>> = Vec::new();
    for line in lines {
        if line.starts_with([' ', '\t']) {
            let last = found.last_mut()?;
            last.value.push(' ');
            last.value.push_str(line.trim());
            continue;
        }
        let parts = form.captures(line)?;
        let key = parts.name("key").map_or("", |key| key.as_str());
        found.push(Trailer {
            key,
            value: parts["value"].trim_end().to_owned(),
        });
    }
    (!found.is_empty()).then_some(found)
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
        // the closed one a lowercase word of the list.
        let form = Regex::new(&CONVENTIONAL.replace(
            "{type}",
            if policy.open_types {
                OPEN_TYPE
            } else {
                TYPE_WORD
            },
        ))
        .expect("constant pattern");
        match form.captures(subject) {
            None => found.push(style(
                "does not read TYPE(SCOPE): DESCRIPTION (the scope and a ! before the colon are optional)".to_owned(),
            )),
            Some(parts) => {
                let kind = &parts["type"];
                if !policy.open_types && !policy.types.iter().any(|held| held == kind) {
                    let default = policy.types.iter().map(String::as_str).eq(CONVENTIONAL_TYPES.iter().copied());
                    found.push(style(format!(
                        "starts with {kind}, which is no {} type ({})",
                        if default { "conventional" } else { "declared" },
                        policy.types.join(", ")
                    )));
                }
                if let Some(scope) = parts.name("scope")
                    && !policy.scopes.is_empty()
                {
                    for part in scope.as_str().split(',').map(str::trim) {
                        if !policy.scopes.iter().any(|held| held == part) {
                            found.push(style(format!(
                                "names the scope {part}, which is no declared scope ({})",
                                policy.scopes.join(", ")
                            )));
                        }
                    }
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
    for form in &policy.subjects {
        if !form.regex.is_match(subject) {
            found.push(style(format!("does not match {}", form.shown())));
        }
    }
    for form in &policy.refusals {
        if let Some(matched) = form.regex.find(subject) {
            found.push(style(format!(
                "matches {} at \"{}\", which the policy refuses",
                form.shown(),
                matched.as_str()
            )));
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
    // line of it reads Key: value, or continues the line before.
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
    let trailers = paragraphs.last().and_then(|last| trailer_paragraph(last));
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
    let trailers = trailers.unwrap_or_default();
    if !policy.trailers && !trailers.is_empty() {
        let keys: Vec<&str> = trailers.iter().map(|trailer| trailer.key).collect();
        found.push(Problem {
            code: &diagnostics::COMMIT_TRAILERS,
            message: format!(
                "{commit}: the message ends in trailers ({}); the policy allows none",
                keys.join(", ")
            ),
        });
    }
    let trailer = |reason: String| Problem {
        code: &diagnostics::COMMIT_TRAILER,
        message: format!("{commit}: the message {reason}"),
    };
    let holds = |key: &str| -> Vec<&Trailer<'_>> {
        trailers
            .iter()
            .filter(|trailer| trailer.key.eq_ignore_ascii_case(key))
            .collect()
    };
    for key in &policy.required {
        if holds(key).is_empty() {
            found.push(trailer(format!(
                "lacks the trailer {key}, which the policy requires"
            )));
        }
    }
    for key in &policy.forbidden {
        if !holds(key).is_empty() {
            found.push(trailer(format!(
                "holds the trailer {key}, which the policy forbids"
            )));
        }
    }
    let mut keys: Vec<&str> = Vec::new();
    for named in &policy.values {
        if !keys.iter().any(|key| key.eq_ignore_ascii_case(&named.key)) {
            keys.push(&named.key);
        }
    }
    for key in keys {
        // Every list of values the layers name for the key: a held
        // trailer must be one of each.
        for local in [false, true] {
            let allowed: Vec<&str> = policy
                .values
                .iter()
                .filter(|named| named.local == local && named.key.eq_ignore_ascii_case(key))
                .flat_map(|named| named.values.iter().map(String::as_str))
                .collect();
            if allowed.is_empty() {
                continue;
            }
            for held in holds(key) {
                if !allowed.contains(&held.value.as_str()) {
                    found.push(trailer(format!(
                        "ends in the trailer {}: {}, whose value is none the {} commits block names for it ({})",
                        held.key,
                        held.value,
                        if local { "local" } else { "committed" },
                        allowed.join(", ")
                    )));
                }
            }
        }
    }
    found
}

/// What `vet` says of `commits` blocks: the rules belong to the
/// committed map, one committed document declares them, every form
/// compiles, and the rules can hold together.
pub fn vet(declared: &Declarations) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut committed: Vec<&Site> = Vec::new();
    for (layer, commits) in declared.commits() {
        let value = &commits.value;
        let say = |findings: &mut Vec<Finding>, why: String| {
            findings.push(Finding::new(
                &diagnostics::COMMIT_DECLARATION,
                why,
                commits.site.clone(),
            ));
        };
        for identity in value.authors.iter().chain(value.committers.iter()) {
            if identity.name.is_none() && identity.emails.is_empty() {
                say(
                    &mut findings,
                    "commits: an author or committer with neither a name nor an email names every identity; name one, or drop the line".to_owned(),
                );
            }
            let Some(until) = &identity.until else {
                continue;
            };
            if layer == Layer::Local {
                say(
                    &mut findings,
                    format!(
                        "commits in map.local/: until=\"{until}\" bounds an identity over the history, which only the committed map judges; declare the bounded identity in map/"
                    ),
                );
            } else if !full_hash(until) {
                say(
                    &mut findings,
                    format!(
                        "commits: until=\"{until}\" is no full commit hash; a bound is the 40 lowercase hexadecimal digits of the last commit the identity names, which no move of a ref changes"
                    ),
                );
            }
        }
        if layer != Layer::Local {
            for (word, list) in [("author", &value.authors), ("committer", &value.committers)] {
                if !list.is_empty() && list.iter().all(|identity| identity.until.is_some()) {
                    say(
                        &mut findings,
                        format!(
                            "commits: every {word} is bounded by until, so no new commit can be {}; name the {word} new commits are made as beside the bounded ones",
                            if word == "author" {
                                "authored"
                            } else {
                                "committed"
                            }
                        ),
                    );
                }
            }
        }
        for trailer in &value.trailer_values {
            if trailer.values.is_empty() {
                say(
                    &mut findings,
                    format!(
                        "commits: trailer \"{}\" names no value; give it value lines",
                        trailer.key.as_str()
                    ),
                );
            }
        }
        if layer == Layer::Local {
            if rules(value) {
                say(&mut findings, "commits in map.local/: the rules a message follows hold for every machine; declare style, types, scopes, subject, refuse-subject, max-subject, body, trailers, require-trailer, forbid-trailer and floor in map/".to_owned());
            }
            continue;
        }
        vet_rules(commits, &mut findings);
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

/// What the committed block's rules cannot be: forms that do not
/// compile, types and scopes without the conventional style, types the
/// form cannot read, and trailers both required and forbidden, or
/// required where none may end the message.
fn vet_rules(commits: &Declared<Commits>, findings: &mut Vec<Finding>) {
    let value = &commits.value;
    let mut say = |why: String| {
        findings.push(Finding::new(
            &diagnostics::COMMIT_DECLARATION,
            why,
            commits.site.clone(),
        ));
    };
    for form in value.subjects.iter().chain(value.refusals.iter()) {
        if let Err(error) = Regex::new(form.regex.as_str()) {
            // The parser's own report ends in the one line that says
            // what is wrong.
            let error = error.to_string();
            let why = error
                .lines()
                .last()
                .unwrap_or_default()
                .trim_start_matches("error: ");
            say(format!(
                "commits: /{}/ is no regular expression: {why}",
                form.regex.as_str()
            ));
        }
    }
    let conventional = value.style == Some(CommitStyle::Conventional);
    if !conventional && (!value.types.is_empty() || !value.scopes.is_empty()) {
        say("commits: types and scopes are those of the conventional style; add style conventional, or declare the repository's own form with subject".to_owned());
    }
    if value.types.len() > 1 && value.types.iter().any(|kind| kind == OPEN) {
        say(
            "commits: types open stands alone: it takes any type, so no list goes with it"
                .to_owned(),
        );
    }
    let word = Regex::new(&format!("^{TYPE_WORD}$")).expect("constant pattern");
    for kind in &value.types {
        if !word.is_match(kind) {
            say(format!(
                "commits: type \"{kind}\" is no lowercase word (a letter, then letters, digits or hyphens), which is what a conventional subject's type reads as"
            ));
        }
    }
    for key in &value.required_trailers {
        if value
            .forbidden_trailers
            .iter()
            .any(|other| other.as_str().eq_ignore_ascii_case(key.as_str()))
        {
            say(format!(
                "commits: trailer {} is both required and forbidden",
                key.as_str()
            ));
        }
    }
    if value.trailers == Some(false) && !value.required_trailers.is_empty() {
        say("commits: trailers #false allows no trailer, so none can be required".to_owned());
    }
}
