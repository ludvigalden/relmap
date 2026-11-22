//! Coverage exemptions: the subject patterns the configuration
//! declares, their negations and `unless` guards, the commits it
//! exempts by hash, and the clean-merge exemption. A commit whose own
//! conventional header carries the breaking marker is never exempt by
//! subject; one named by hash is exempt as named.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_kdl::types::Guard;

use crate::config::Settled;
use crate::coverage::Commit;
use crate::problem::Problem;

/// The exemption label of a merge whose tree is the clean merge of its
/// parents.
pub const CLEAN_MERGE: &str = "clean-merge";

/// The exemption label of a commit the configuration exempts by hash.
pub const EXEMPT_COMMIT: &str = "exempt-commit";

/// The scope wildcard a subject prefix may hold once.
const ANY_SCOPE: &str = "(*)";

/// One subject pattern as the configuration settles it.
#[derive(Clone, Debug)]
struct Pattern {
    name: String,
    /// The prefix before the scope wildcard, and the rest after it when
    /// the prefix holds one.
    head: String,
    tail: Option<String>,
    /// For a scoped `type: ` prefix: the type, matched as `type(scope): `.
    scoped_type: Option<String>,
    negate: bool,
    guard: Option<Guard>,
}

impl Pattern {
    fn matches(&self, subject: &str) -> bool {
        let literal = match &self.tail {
            None => subject.starts_with(&self.head),
            Some(tail) => subject
                .strip_prefix(&self.head)
                .and_then(|rest| rest.split_once(')'))
                .is_some_and(|(scope, rest)| {
                    valid_scope(scope) && format!("){rest}").starts_with(tail.as_str())
                }),
        };
        literal
            || self.scoped_type.as_ref().is_some_and(|kind| {
                subject
                    .strip_prefix(kind.as_str())
                    .and_then(|rest| rest.strip_prefix('('))
                    .and_then(|rest| rest.split_once(')'))
                    .is_some_and(|(scope, rest)| valid_scope(scope) && rest.starts_with(": "))
            })
    }

    /// Whether the guard holds for a commit reaching `lines` and
    /// changing `paths`.
    fn guarded(&self, lines: &[String], paths: &[String]) -> bool {
        self.guard.as_ref().is_some_and(|guard| {
            guard
                .lines
                .iter()
                .any(|want| lines.iter().any(|line| wildcard(want, line)))
                || guard
                    .paths
                    .iter()
                    .any(|want| paths.iter().any(|path| path_matches(want, path)))
        })
    }
}

/// The exemption set of one configuration: every enabled subject
/// pattern, in name order, and the merges known to be clean.
#[derive(Clone, Debug, Default)]
pub struct Exemptions {
    patterns: Vec<Pattern>,
    /// Each commit exempted by hash, with the reason given for it.
    commits: BTreeMap<String, String>,
    clean_merges: BTreeSet<String>,
}

impl Exemptions {
    /// The exemptions `config` declares, and every problem with them,
    /// sited at `at` (the configuration document). A pattern with a
    /// problem is left out. Guard lines are checked against `lines`
    /// when the map's lines are known.
    pub fn new(config: &Settled, at: &Path, lines: Option<&[String]>) -> (Self, Vec<Problem>) {
        let mut patterns = Vec::new();
        let mut problems = Vec::new();
        for (name, exemption) in &config.config().exemptions {
            if exemption.enabled == Some(false) {
                continue;
            }
            let subject = exemption.subject.as_str();
            let mut problem = |code, message: String| {
                problems.push(Problem::new(PathBuf::from(at), code, message));
            };
            if breaking(subject) {
                problem(
                    &diagnostics::EXEMPTION_BREAKING,
                    format!(
                        "exemption {name} subject \"{subject}\" carries the breaking marker, which is never exempt"
                    ),
                );
                continue;
            }
            let negate = exemption.negate == Some(true);
            if let Some(guard) = &exemption.unless {
                if negate {
                    problem(
                        &diagnostics::NEGATED_GUARD,
                        format!(
                            "exemption {name} is negated and guarded; a negated exemption takes no unless guard"
                        ),
                    );
                    continue;
                }
                if guard.lines.is_empty() && guard.paths.is_empty() {
                    problem(
                        &diagnostics::EMPTY_GUARD,
                        format!(
                            "exemption {name} has an unless guard that names no line and no path"
                        ),
                    );
                    continue;
                }
                if let Some(known) = lines {
                    let unknown: Vec<&String> = guard
                        .lines
                        .iter()
                        .filter(|want| !known.iter().any(|line| wildcard(want, line)))
                        .collect();
                    if !unknown.is_empty() {
                        for line in unknown {
                            problem(
                                &diagnostics::UNKNOWN_GUARD_LINE,
                                format!(
                                    "exemption {name} guards line {line}, which the map does not declare"
                                ),
                            );
                        }
                        continue;
                    }
                }
            }
            match parsed(subject, exemption.scoped == Some(true)) {
                Ok((head, tail, scoped_type)) => patterns.push(Pattern {
                    name: name.clone(),
                    head,
                    tail,
                    scoped_type,
                    negate,
                    guard: exemption.unless.clone(),
                }),
                Err(reason) => problem(
                    &diagnostics::EXEMPTION_SUBJECT,
                    format!("exemption {name} subject \"{subject}\": {reason}"),
                ),
            }
        }
        let commits = config
            .config()
            .exempt_commits
            .iter()
            .map(|(hash, exemption)| {
                (
                    hash.as_str().to_owned(),
                    exemption.reason.as_str().to_owned(),
                )
            })
            .collect();
        (
            Self {
                patterns,
                commits,
                clean_merges: BTreeSet::new(),
            },
            problems,
        )
    }

    /// Every commit exempted by hash, in hash order, with its reason.
    pub fn commits(&self) -> impl Iterator<Item = (&str, &str)> {
        self.commits
            .iter()
            .map(|(hash, reason)| (hash.as_str(), reason.as_str()))
    }

    /// The same exemptions, with `merges` known to be clean merges:
    /// commits whose tree equals the clean merge of their parents.
    pub fn with_clean_merges(mut self, merges: impl IntoIterator<Item = String>) -> Self {
        self.clean_merges.extend(merges);
        self
    }

    /// The label of the exemption `commit` falls under, given the lines
    /// it reaches; `None` when it needs a reference. An exemption by
    /// hash comes first, so no subject pattern takes it away. A matching negated
    /// pattern keeps the commit from every subject exemption; a guarded
    /// pattern does not exempt a commit its guard holds for.
    pub fn exemption(&self, commit: &Commit, lines: &[String]) -> Option<String> {
        if self.commits.contains_key(&commit.hash) {
            return Some(EXEMPT_COMMIT.to_owned());
        }
        if let Some(label) = self.by_subject(commit, lines) {
            return Some(label);
        }
        (commit.parents.len() == 2 && self.clean_merges.contains(&commit.hash))
            .then(|| CLEAN_MERGE.to_owned())
    }

    fn by_subject(&self, commit: &Commit, lines: &[String]) -> Option<String> {
        let subject = commit.subject.as_str();
        if breaking(subject) {
            return None;
        }
        let matching = || self.patterns.iter().filter(|p| p.matches(subject));
        if matching().any(|pattern| pattern.negate) {
            return None;
        }
        matching()
            .find(|pattern| !pattern.guarded(lines, &commit.paths))
            .map(|pattern| pattern.name.clone())
    }
}

/// Whether `merge_tree`, the tree `git merge-tree --write-tree` writes
/// for a merge's parents (`None` when the merge conflicts), is the
/// merge's own `tree`.
pub fn clean_merge(tree: &str, merge_tree: Option<&str>) -> bool {
    merge_tree.is_some_and(|merged| merged == tree)
}

/// Whether `subject` opens with a conventional header carrying the
/// breaking marker: `type!: ` or `type(scope)!: `.
fn breaking(subject: &str) -> bool {
    let Some((header, _)) = subject.split_once(": ") else {
        return false;
    };
    let Some(header) = header.strip_suffix('!') else {
        return false;
    };
    let kind = match header.split_once('(') {
        Some((kind, scope)) => match scope.strip_suffix(')') {
            Some(scope) if valid_scope(scope) => kind,
            _ => return false,
        },
        None => header,
    };
    !kind.is_empty()
        && kind
            .chars()
            .all(|c| !c.is_whitespace() && !"():!".contains(c))
}

/// A scope is non-empty and holds no parenthesis.
fn valid_scope(scope: &str) -> bool {
    !scope.is_empty() && !scope.contains(['(', ')'])
}

/// The matcher of one subject prefix: the head before the scope
/// wildcard, the rest after it (from its closing parenthesis on), and
/// the type a scoped `type: ` prefix also accepts as `type(scope): `.
fn parsed(
    subject: &str,
    scoped: bool,
) -> Result<(String, Option<String>, Option<String>), &'static str> {
    if subject.is_empty() {
        return Err("the subject prefix is empty");
    }
    let wildcards = subject.matches(ANY_SCOPE).count();
    if wildcards > 1 {
        return Err("the scope wildcard (*) may appear once");
    }
    if subject.replace(ANY_SCOPE, "").contains('*') {
        return Err("* may appear only as the scope wildcard (*)");
    }
    let (head, tail) = match subject.split_once(ANY_SCOPE) {
        Some((head, rest)) => {
            if head.is_empty() {
                return Err("the scope wildcard (*) must follow a type");
            }
            (format!("{head}("), Some(format!("){rest}")))
        }
        None => (subject.to_owned(), None),
    };
    let scoped_type = if scoped {
        if tail.is_some() {
            return Err("a prefix holding the scope wildcard is scoped already");
        }
        let Some(kind) = subject.strip_suffix(": ") else {
            return Err("a scoped prefix has the form \"type: \"");
        };
        if kind.is_empty() || kind.contains(|c: char| c.is_whitespace() || "():!".contains(c)) {
            return Err("a scoped prefix has the form \"type: \"");
        }
        Some(kind.to_owned())
    } else {
        None
    };
    Ok((head, tail, scoped_type))
}

/// Whether `name` matches `pattern`, where `*` stands for any run of
/// characters.
fn wildcard(pattern: &str, name: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else {
        return pattern == name;
    };
    let Some(mut tail) = name.strip_prefix(head) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or_default();
    for part in parts {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.len() >= last.len() && tail.ends_with(last)
}

/// Whether the repository path `path` matches `pattern`: segment by
/// segment, `**` spanning any number of segments and `*` any run of
/// characters within one. A pattern without wildcards also matches
/// every path below it.
pub(crate) fn path_matches(pattern: &str, path: &str) -> bool {
    if !pattern.contains('*') {
        return path == pattern
            || path
                .strip_prefix(pattern.trim_end_matches('/'))
                .is_some_and(|rest| rest.starts_with('/'));
    }
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    segments(&pattern, &path)
}

fn segments(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| segments(rest, &path[skip..])),
        Some((first, rest)) => path
            .split_first()
            .is_some_and(|(segment, others)| wildcard(first, segment) && segments(rest, others)),
    }
}
