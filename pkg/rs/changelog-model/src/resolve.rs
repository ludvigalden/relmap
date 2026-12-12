//! Commit-ref resolution: each ref followed through the rewrite index,
//! then checked in one batched git round. With the coverage reader
//! beside it, the only place the engine runs git, and only for
//! operations that need commit hashes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use changelog_kdl::ItemKind;

use crate::index::{Family, Index};
use crate::rewrites::Rewrites;

/// Where a ref is written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Owner {
    /// A `commit` of the change with this slug.
    Change(String),
    /// The `sealed at` of a release record.
    Seal,
}

impl Owner {
    /// The field the ref is written in.
    pub fn field(&self) -> &'static str {
        match self {
            Owner::Change(_) => "commit",
            Owner::Seal => "sealed-at",
        }
    }
}

/// How a ref came to its commit.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Via {
    /// The ref names a commit of the repository's history itself.
    Direct,
    /// Through the replace pairs of these records, in chain order.
    Replace(Vec<String>),
    /// Through the fallback of this record, after the replace pairs of
    /// the listed records (often none).
    Fallback {
        replaced: Vec<String>,
        record: String,
    },
}

/// Why a ref does not resolve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unresolved {
    /// The repository holds no object of that name.
    Missing,
    /// The object is not a commit.
    NotCommit,
    /// The commit exists but is not an ancestor of HEAD.
    NotAncestor,
}

impl Unresolved {
    pub fn reason(self) -> &'static str {
        match self {
            Unresolved::Missing => "no such commit",
            Unresolved::NotCommit => "not a commit",
            Unresolved::NotAncestor => "not an ancestor of HEAD",
        }
    }
}

/// One ref, as written, and what it resolves to.
#[derive(Clone, Debug)]
pub struct Ref {
    path: PathBuf,
    owner: Owner,
    raw: String,
    /// The name the ref follows to, when the repository holds it as a
    /// commit, ancestor of HEAD or not.
    followed: Option<String>,
    outcome: Result<(String, Via), Unresolved>,
}

impl Ref {
    /// The document the ref is written in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// The hash as the document writes it.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The commit the ref resolves to and how, or why it does not.
    pub fn outcome(&self) -> Result<(&str, &Via), Unresolved> {
        match &self.outcome {
            Ok((commit, via)) => Ok((commit, via)),
            Err(why) => Err(*why),
        }
    }

    /// The name the ref follows to through the replace pairs, when the
    /// repository holds that name as a commit. A commit no ancestor of
    /// HEAD is still named: coverage accepts such a seal as a line's
    /// boundary.
    pub fn followed(&self) -> Option<&str> {
        self.followed.as_deref()
    }
}

/// A commit as the repository reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Commit {
    /// The committer date in UTC, as `YYYY-MM-DDTHH:MM:SSZ`.
    committed: String,
    ancestor: bool,
}

/// What one object name is in the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Object {
    Missing,
    Other,
    Commit(Commit),
}

/// One git process the resolution ran, as the trace reports it.
#[derive(Clone, Debug)]
pub struct Probe {
    command: &'static str,
    inputs: usize,
}

impl Probe {
    pub(crate) fn new(command: &'static str, inputs: usize) -> Self {
        Self { command, inputs }
    }

    /// The git subcommand and its fixed arguments.
    pub fn command(&self) -> &'static str {
        self.command
    }

    /// How many object names it was fed on stdin.
    pub fn inputs(&self) -> usize {
        self.inputs
    }
}

/// Every ref of a changelog, resolved against one repository.
#[derive(Clone, Debug)]
pub struct Resolution {
    head: String,
    refs: Vec<Ref>,
    dates: BTreeMap<String, Option<String>>,
    unresolved_targets: Vec<(String, String, Unresolved)>,
    probes: Vec<Probe>,
}

impl Resolution {
    /// The commit HEAD names.
    pub fn head(&self) -> &str {
        &self.head
    }

    /// Every ref, in path order of its document, then as written.
    pub fn refs(&self) -> &[Ref] {
        &self.refs
    }

    /// The repository's committer date of `hash` in UTC, when it holds
    /// that commit: known for every ref as a record writes it, every
    /// name a ref follows to, every fallback target and every commit a
    /// rewrite record replaces.
    pub fn committed(&self, hash: &str) -> Option<&str> {
        self.dates.get(hash).and_then(Option::as_deref)
    }

    /// Each fallback target that does not resolve: the record, the
    /// target, and why.
    pub fn unresolved_targets(&self) -> &[(String, String, Unresolved)] {
        &self.unresolved_targets
    }

    /// The git processes the resolution ran, in order.
    pub fn probes(&self) -> &[Probe] {
        &self.probes
    }
}

/// Why resolution could not ask the repository.
#[derive(Debug)]
#[non_exhaustive]
pub enum GitError {
    /// git cannot be started.
    Spawn(io::Error),
    /// A git process failed; its command and what it wrote to stderr.
    Failed { command: String, stderr: String },
    /// A git process wrote output that cannot be read.
    Output { command: String, detail: String },
}

/// Resolve every ref of `index` in the repository holding `root`.
///
/// Each ref is followed through the replace pairs first, whether or not
/// the old commit still exists. Every followed ref, every fallback
/// target and every replaced commit is then checked in one round of two
/// git processes: `cat-file --batch` for existence and committer date,
/// and `rev-list --stdin` for ancestry of HEAD. A change ref that still
/// does not resolve takes the fallback covering its change; a release
/// ref never does.
pub fn resolve(root: &Path, index: &Index, rewrites: &Rewrites) -> Result<Resolution, GitError> {
    resolve_in(root, index, rewrites, false).map(|(resolution, _)| resolution)
}

/// Every ref of `index` resolved through the rewrite records alone, as
/// they declare it, with no git: what a reader that must not read the
/// history derives from. Every ref resolves; HEAD is unknown, so
/// [`Resolution::head`] is empty, and no commit is dated.
pub fn resolve_declared(index: &Index, rewrites: &Rewrites) -> Resolution {
    let refs = written(index)
        .into_iter()
        .map(|(path, owner, raw)| {
            let change = match &owner {
                Owner::Change(slug) => Some(slug.as_str()),
                Owner::Seal => None,
            };
            let (commit, via) = rewrites.declared(change, &raw);
            Ref {
                path,
                owner,
                raw,
                followed: Some(commit.clone()),
                outcome: Ok((commit, via)),
            }
        })
        .collect();
    Resolution {
        head: String::new(),
        refs,
        dates: BTreeMap::new(),
        unresolved_targets: Vec::new(),
        probes: Vec::new(),
    }
}

/// [`resolve`], its second process walking the history from HEAD and
/// every named commit instead of only testing ancestry; returns the
/// walked graph too. Still two git processes.
pub fn resolve_walking(
    root: &Path,
    index: &Index,
    rewrites: &Rewrites,
) -> Result<(Resolution, Walked), GitError> {
    resolve_in(root, index, rewrites, true)
        .map(|(resolution, graph)| (resolution, graph.unwrap_or_default()))
}

/// The commit graph a walking round reads: each commit with its
/// parents, oldest first and parents before children.
pub type Walked = Vec<(String, Vec<String>)>;

fn resolve_in(
    root: &Path,
    index: &Index,
    rewrites: &Rewrites,
    walking: bool,
) -> Result<(Resolution, Option<Walked>), GitError> {
    let written = written(index);
    let mut names: BTreeSet<String> = BTreeSet::new();
    for (_, _, raw) in &written {
        // The ref as written dates its record; the name it follows to
        // is the one that must resolve.
        names.insert(raw.clone());
        names.insert(rewrites.follow(raw).0.to_owned());
    }
    for fallback in rewrites.fallbacks() {
        names.insert(rewrites.follow(fallback.to()).0.to_owned());
    }
    for replaced in rewrites.replaced() {
        names.insert(replaced.hash().to_owned());
    }
    let mut probes = Vec::new();
    let (head, objects, walked) = ask(root, &names, walking, &mut probes)?;
    let check = |hash: &str| match objects.get(hash) {
        Some(Object::Commit(commit)) if commit.ancestor => Ok(()),
        Some(Object::Commit(_)) => Err(Unresolved::NotAncestor),
        Some(Object::Other) => Err(Unresolved::NotCommit),
        Some(Object::Missing) | None => Err(Unresolved::Missing),
    };
    let mut unresolved_targets = Vec::new();
    for fallback in rewrites.fallbacks() {
        let (target, _) = rewrites.follow(fallback.to());
        if let Err(why) = check(target) {
            unresolved_targets.push((fallback.record().to_owned(), target.to_owned(), why));
        }
    }
    let refs = written
        .into_iter()
        .map(|(path, owner, raw)| {
            let (followed, records) = rewrites.follow(&raw);
            let replaced: Vec<String> = records.iter().map(|&slug| slug.to_owned()).collect();
            let direct = check(followed).map(|()| {
                let via = if replaced.is_empty() {
                    Via::Direct
                } else {
                    Via::Replace(replaced.clone())
                };
                (followed.to_owned(), via)
            });
            // The repository holds the followed name as a commit even
            // when it is no ancestor of HEAD.
            let mut named = is_commit(&objects, followed).then(|| followed.to_owned());
            let outcome = match (&owner, direct) {
                (Owner::Change(slug), Err(why)) => rewrites
                    .fallbacks_for(slug)
                    .find_map(|fallback| {
                        let (target, _) = rewrites.follow(fallback.to());
                        check(target).ok().map(|()| {
                            named = Some(target.to_owned());
                            (
                                target.to_owned(),
                                Via::Fallback {
                                    replaced: replaced.clone(),
                                    record: fallback.record().to_owned(),
                                },
                            )
                        })
                    })
                    .ok_or(why),
                (_, direct) => direct,
            };
            Ref {
                path,
                owner,
                raw,
                followed: named,
                outcome,
            }
        })
        .collect();
    let dates = objects
        .iter()
        .map(|(name, object)| {
            let date = match object {
                Object::Commit(commit) => Some(commit.committed.clone()),
                _ => None,
            };
            (name.clone(), date)
        })
        .collect();
    Ok((
        Resolution {
            head,
            refs,
            dates,
            unresolved_targets,
            probes,
        },
        walked,
    ))
}

/// Whether `objects` holds `hash` as a commit, ancestor of HEAD or not.
fn is_commit(objects: &BTreeMap<String, Object>, hash: &str) -> bool {
    matches!(objects.get(hash), Some(Object::Commit(_)))
}

/// Every ref the change and release records of `index` write, in path
/// order, then in the order each document writes them.
fn written(index: &Index) -> Vec<(PathBuf, Owner, String)> {
    let mut found = Vec::new();
    for entry in index.entries() {
        if !matches!(entry.family(), Family::Changes | Family::Releases) {
            continue;
        }
        for value in entry.values() {
            match value {
                ItemKind::Change(change) => {
                    for commit in &change.commits {
                        found.push((
                            entry.path().to_path_buf(),
                            Owner::Change(change.slug.as_str().to_owned()),
                            commit.as_str().to_owned(),
                        ));
                    }
                }
                ItemKind::Release(release) => {
                    if let Some(at) = release.sealed.as_ref().and_then(|seal| seal.at.as_ref()) {
                        found.push((
                            entry.path().to_path_buf(),
                            Owner::Seal,
                            at.as_str().to_owned(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// HEAD and what each of `names` is: one `cat-file --batch`, then one
/// `rev-list --stdin` for ancestry of HEAD. When `walking`, the
/// `rev-list` walks the history and ancestry is read off its graph.
fn ask(
    root: &Path,
    names: &BTreeSet<String>,
    walking: bool,
    probes: &mut Vec<Probe>,
) -> Result<Asked, GitError> {
    const CAT_FILE: &str = "cat-file --batch";
    let mut input = String::from("HEAD\n");
    for name in names {
        input.push_str(name);
        input.push('\n');
    }
    probes.push(Probe {
        command: CAT_FILE,
        inputs: names.len() + 1,
    });
    let output = git(root, &["cat-file", "--batch"], input.as_bytes())?;
    let mut answers = batch(&output).map_err(|detail| GitError::Output {
        command: CAT_FILE.to_owned(),
        detail,
    })?;
    if answers.len() != names.len() + 1 {
        return Err(GitError::Output {
            command: CAT_FILE.to_owned(),
            detail: format!("{} answers for {} names", answers.len(), names.len() + 1),
        });
    }
    let (head, head_object) = answers.remove(0);
    if !matches!(head_object, Answer::Commit(_)) {
        return Err(GitError::Failed {
            command: CAT_FILE.to_owned(),
            stderr: "HEAD names no commit".to_owned(),
        });
    }
    let commits: Vec<&str> = names
        .iter()
        .zip(&answers)
        .filter(|(_, (_, answer))| matches!(answer, Answer::Commit(_)))
        .map(|(name, _)| name.as_str())
        .collect();
    let mut outside: BTreeSet<String> = BTreeSet::new();
    let mut walked = None;
    if walking {
        let graph = walk(root, &head, &commits, probes)?;
        let behind = reachable(&graph, &head);
        outside = commits
            .iter()
            .filter(|commit| !behind.contains(**commit))
            .map(|commit| (*commit).to_owned())
            .collect();
        walked = Some(graph);
    } else if !commits.is_empty() {
        const REV_LIST: &str = "rev-list --stdin ^HEAD";
        probes.push(Probe {
            command: REV_LIST,
            inputs: commits.len(),
        });
        let mut input = String::new();
        for commit in &commits {
            input.push_str(commit);
            input.push('\n');
        }
        let listed = git(root, &["rev-list", "--stdin", "^HEAD"], input.as_bytes())?;
        let listed = String::from_utf8(listed).map_err(|_| GitError::Output {
            command: REV_LIST.to_owned(),
            detail: "non-UTF-8 output".to_owned(),
        })?;
        outside = listed.lines().map(str::to_owned).collect();
    }
    let objects = names
        .iter()
        .zip(answers)
        .map(|(name, (_, answer))| {
            let object = match answer {
                Answer::Missing => Object::Missing,
                Answer::Other => Object::Other,
                Answer::Commit(committed) => Object::Commit(Commit {
                    committed,
                    ancestor: !outside.contains(name),
                }),
            };
            (name.clone(), object)
        })
        .collect();
    Ok((head, objects, walked))
}

/// The commit graph reachable from `head` and `commits`, oldest first
/// and parents before children: one `rev-list --stdin --parents`.
fn walk(
    root: &Path,
    head: &str,
    commits: &[&str],
    probes: &mut Vec<Probe>,
) -> Result<Walked, GitError> {
    const WALK: &str = "rev-list --stdin --parents";
    let mut input = format!("{head}\n");
    for commit in commits {
        input.push_str(commit);
        input.push('\n');
    }
    probes.push(Probe {
        command: WALK,
        inputs: commits.len() + 1,
    });
    let listed = git(
        root,
        &[
            "rev-list",
            "--stdin",
            "--parents",
            "--topo-order",
            "--reverse",
        ],
        input.as_bytes(),
    )?;
    let listed = String::from_utf8(listed).map_err(|_| GitError::Output {
        command: WALK.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    Ok(listed
        .lines()
        .filter_map(|line| {
            let mut hashes = line.split(' ').map(str::to_owned);
            let commit = hashes.next().filter(|hash| !hash.is_empty())?;
            Some((commit, hashes.collect()))
        })
        .collect())
}

/// Every commit of `graph` reachable from `from`, `from` included.
pub(crate) fn reachable(graph: &[(String, Vec<String>)], from: &str) -> BTreeSet<String> {
    let parents: BTreeMap<&str, &[String]> = graph
        .iter()
        .map(|(commit, parents)| (commit.as_str(), parents.as_slice()))
        .collect();
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<&str> = vec![from];
    while let Some(hash) = queue.pop() {
        if !found.insert(hash.to_owned()) {
            continue;
        }
        for parent in parents.get(hash).copied().unwrap_or_default() {
            queue.push(parent);
        }
    }
    found
}

/// HEAD, what each name is, and the walked graph when one was walked.
type Asked = (String, BTreeMap<String, Object>, Option<Walked>);

/// One `cat-file --batch` answer.
enum Answer {
    Missing,
    Other,
    /// A commit, with its committer date in UTC.
    Commit(String),
}

/// The answers of a `cat-file --batch` run, in input order: each
/// object's full name (the input itself when it is missing) and what it
/// is.
fn batch(output: &[u8]) -> Result<Vec<(String, Answer)>, String> {
    let mut answers = Vec::new();
    let mut rest = output;
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or("an answer without a header line")?;
        let header = std::str::from_utf8(&rest[..end]).map_err(|_| "a non-UTF-8 header")?;
        rest = &rest[end + 1..];
        let fields: Vec<&str> = header.split(' ').collect();
        match fields[..] {
            [name, "missing"] | [name, "ambiguous"] => {
                answers.push((name.to_owned(), Answer::Missing));
            }
            [name, kind, size] => {
                let size: usize = size
                    .parse()
                    .map_err(|_| format!("a header with size {size:?}"))?;
                if rest.len() < size + 1 {
                    return Err(format!("{name}: the content is cut short"));
                }
                let content = &rest[..size];
                rest = &rest[size + 1..];
                let answer = if kind == "commit" {
                    Answer::Commit(committer_date(content).ok_or_else(|| {
                        format!("{name}: the commit has no readable committer line")
                    })?)
                } else {
                    Answer::Other
                };
                answers.push((name.to_owned(), answer));
            }
            _ => return Err(format!("an unexpected header {header:?}")),
        }
    }
    Ok(answers)
}

/// The UTC committer date of a raw commit object.
fn committer_date(content: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(content).ok()?;
    let line = text
        .lines()
        .take_while(|line| !line.is_empty())
        .find_map(|line| line.strip_prefix("committer "))?;
    let mut fields = line.rsplit(' ');
    let _offset = fields.next()?;
    let epoch: i64 = fields.next()?.parse().ok()?;
    Some(utc(epoch))
}

/// `YYYY-MM-DDTHH:MM:SSZ` for seconds since the epoch.
pub(crate) fn utc(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    // Days to a civil date in the proleptic Gregorian calendar.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// The first commit of `root`'s first-parent history that added each
/// of `paths`, by document path: the commit a correction proposal
/// names. Each path costs one `git log` process.
pub fn adders(
    root: &Path,
    paths: &[PathBuf],
) -> Result<(BTreeMap<PathBuf, String>, Vec<Probe>), GitError> {
    const LOG: &str = "log --diff-filter=A";
    let mut found = BTreeMap::new();
    let mut probes = Vec::new();
    for path in paths {
        let shown = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();
        probes.push(Probe {
            command: LOG,
            inputs: 1,
        });
        let output = git(
            root,
            &[
                "log",
                "--format=%H",
                "-1",
                "--diff-filter=A",
                "--first-parent",
                "--",
                &shown,
            ],
            b"",
        )?;
        if let Some(line) = String::from_utf8_lossy(&output).lines().next() {
            found.insert(path.clone(), line.to_owned());
        }
    }
    Ok((found, probes))
}

/// The newest commit of HEAD's first-parent history that touched each
/// of `paths` (a file or a directory, from `root`), by path; a path no
/// such commit touched is left out. Each path costs one `git log`.
pub fn last_touched(
    root: &Path,
    paths: &[String],
) -> Result<(BTreeMap<String, String>, Vec<Probe>), GitError> {
    const LOG: &str = "log -1 --first-parent";
    let mut found = BTreeMap::new();
    let mut probes = Vec::new();
    for path in paths {
        probes.push(Probe::new(LOG, 1));
        let output = git(
            root,
            &["log", "--format=%H", "-1", "--first-parent", "--", path],
            b"",
        )?;
        if let Some(line) = String::from_utf8_lossy(&output).lines().next() {
            found.insert(path.clone(), line.to_owned());
        }
    }
    Ok((found, probes))
}

/// Where a release record was released, read from HEAD's first-parent
/// history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseCommit {
    /// The release commit: the oldest commit of the newest run of
    /// first-parent commits that touched the record and left its seal
    /// as it stands. A later rewrite that keeps the seal never moves
    /// it; a new seal does.
    pub at: String,
    /// The newest first-parent commit that touched the record, the
    /// release commit relmap took before: a tag made at it, or at an
    /// ancestor whose record is the same, still names the release.
    pub last: String,
}

/// The release commit of each release record of `paths` (a file, or a
/// directory form's directory, from `root`), by path; a path no
/// first-parent commit touched is left out. Each path costs one `git
/// log`, and one `git cat-file --batch` where several commits touched
/// it.
pub fn release_commits(
    root: &Path,
    paths: &[String],
) -> Result<(BTreeMap<String, ReleaseCommit>, Vec<Probe>), GitError> {
    const LOG: &str = "log --first-parent";
    const BATCH: &str = "cat-file --batch";
    let mut found = BTreeMap::new();
    let mut probes = Vec::new();
    for path in paths {
        probes.push(Probe::new(LOG, 1));
        let output = git(
            root,
            &["log", "--format=%H", "--first-parent", "--", path],
            b"",
        )?;
        let touched: Vec<String> = String::from_utf8_lossy(&output)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        let Some(last) = touched.first().cloned() else {
            continue;
        };
        let at = if touched.len() == 1 {
            last.clone()
        } else {
            probes.push(Probe::new(BATCH, touched.len()));
            let file = if path.ends_with(".kdl") {
                path.clone()
            } else {
                format!("{path}/release.kdl")
            };
            let seals = seals_at(root, &touched, &file)?;
            let mut at = last.clone();
            for (commit, seal) in touched.iter().zip(&seals) {
                if seal.is_none() || *seal != seals[0] {
                    break;
                }
                at = commit.clone();
            }
            at
        };
        found.insert(path.clone(), ReleaseCommit { at, last });
    }
    Ok((found, probes))
}

/// The seal of the release record `file` at each of `commits`, in
/// order: `None` where the commit does not hold the file, else its
/// [`seal_of`].
fn seals_at(
    root: &Path,
    commits: &[String],
    file: &str,
) -> Result<Vec<Option<Option<String>>>, GitError> {
    let mut input = String::new();
    for commit in commits {
        input.push_str(&format!("{commit}:./{file}\n"));
    }
    let output = git(root, &["cat-file", "--batch"], input.as_bytes())?;
    let unreadable = |detail: String| GitError::Output {
        command: "cat-file --batch".to_owned(),
        detail,
    };
    let mut seals = Vec::with_capacity(commits.len());
    let mut rest = output.as_slice();
    for commit in commits {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| unreadable(format!("no answer for {commit}:{file}")))?;
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        // `<oid> <type> <size>`, or `<name> missing` and no content.
        let fields: Vec<&str> = header.split(' ').collect();
        let [_, kind, size] = fields.as_slice() else {
            seals.push(None);
            continue;
        };
        let size: usize = size
            .parse()
            .map_err(|_| unreadable(format!("{commit}:{file}: a size {size:?}")))?;
        if rest.len() < size + 1 {
            return Err(unreadable(format!(
                "{commit}:{file}: fewer bytes than {size}"
            )));
        }
        seals.push((*kind == "blob").then(|| seal_of(&String::from_utf8_lossy(&rest[..size]))));
        rest = &rest[size + 1..];
    }
    Ok(seals)
}

/// The seal a release record's text holds, as text: `Some(AT)` for
/// `sealed at=AT`, `Some("")` for a bare `sealed`, `None` for an open
/// record. Read line by line, without parsing the document, so a record
/// of any past commit is read the same.
pub(crate) fn seal_of(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix("sealed") else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with([' ', '\t', '{', ';']) {
            continue;
        }
        let Some((_, value)) = rest.split_once("at=") else {
            return Some(String::new());
        };
        let value = match value.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or_default(),
            None => value
                .split([' ', '\t', ';', '}'])
                .next()
                .unwrap_or_default(),
        };
        return Some(value.to_owned());
    }
    None
}

/// Every commit HEAD reaches that `commit` does not: what landed after
/// it. One `git rev-list`.
pub fn after(root: &Path, commit: &str) -> Result<(BTreeSet<String>, Probe), GitError> {
    const REV_LIST: &str = "rev-list HEAD ^COMMIT";
    let not = format!("^{commit}");
    let output = git(root, &["rev-list", "HEAD", &not], b"")?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: REV_LIST.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let found = text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    Ok((found, Probe::new(REV_LIST, 2)))
}

/// Every merge base of HEAD and `commit`: one `git merge-base --all`.
/// Empty when the two share no history.
pub fn merge_bases(root: &Path, commit: &str) -> Result<(Vec<String>, Probe), GitError> {
    const MERGE_BASE: &str = "merge-base --all";
    let probe = Probe::new(MERGE_BASE, 2);
    match git(root, &["merge-base", "--all", "HEAD", commit], b"") {
        Ok(output) => {
            let text = String::from_utf8(output).map_err(|_| GitError::Output {
                command: MERGE_BASE.to_owned(),
                detail: "non-UTF-8 output".to_owned(),
            })?;
            let mut bases: Vec<String> = text
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            bases.sort();
            Ok((bases, probe))
        }
        // `merge-base` fails without a word when there is no base; any
        // other failure is git's own.
        Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => Ok((Vec::new(), probe)),
        Err(error) => Err(error),
    }
}

/// Run `git -C root ARGS` with `input` on stdin; its stdout.
pub(crate) fn git(root: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("LC_ALL", "C")
        // relmap runs unattended: a remote asking for credentials fails
        // instead of waiting on a prompt.
        .env("GIT_TERMINAL_PROMPT", "0")
        // `-C root` names the repository. A hook in a linked worktree
        // runs with GIT_DIR set, which would make git take `root`
        // itself as the top of the work tree.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(GitError::Spawn)?;
    let mut stdin = child.stdin.take();
    let output = std::thread::scope(|scope| {
        // Fed from its own thread, so a large answer never stalls the
        // write.
        let feeder = scope.spawn(move || match stdin.as_mut() {
            Some(pipe) => pipe.write_all(input),
            None => Ok(()),
        });
        let output = child.wait_with_output();
        let fed = feeder
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the stdin writer panicked")));
        (output, fed)
    });
    let (output, fed) = output;
    let output = output.map_err(GitError::Spawn)?;
    // A git that fails stops reading, so its own report comes before
    // the broken pipe the writer then sees.
    if !output.status.success() {
        return Err(GitError::Failed {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr)
                .trim_end()
                .to_owned(),
        });
    }
    fed.map_err(GitError::Spawn)?;
    Ok(output.stdout)
}
