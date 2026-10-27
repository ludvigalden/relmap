//! Commit-ref resolution: each ref followed through the rewrite index,
//! then checked in one batched git round. The only place the engine
//! runs git, and only for operations that need commit hashes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use changelog_proc::ItemKind;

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
    /// that commit; asked for every commit a rewrite record replaces.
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
    let written = written(index);
    let mut names: BTreeSet<String> = BTreeSet::new();
    for (_, _, raw) in &written {
        names.insert(rewrites.follow(raw).0.to_owned());
    }
    for fallback in rewrites.fallbacks() {
        names.insert(rewrites.follow(fallback.to()).0.to_owned());
    }
    for replaced in rewrites.replaced() {
        names.insert(replaced.hash().to_owned());
    }
    let mut probes = Vec::new();
    let (head, objects) = ask(root, &names, &mut probes)?;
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
            let outcome = match (&owner, direct) {
                (Owner::Change(slug), Err(why)) => rewrites
                    .fallbacks_for(slug)
                    .find_map(|fallback| {
                        let (target, _) = rewrites.follow(fallback.to());
                        check(target).ok().map(|()| {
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
                outcome,
            }
        })
        .collect();
    let dates = rewrites
        .replaced()
        .iter()
        .map(|replaced| {
            let date = match objects.get(replaced.hash()) {
                Some(Object::Commit(commit)) => Some(commit.committed.clone()),
                _ => None,
            };
            (replaced.hash().to_owned(), date)
        })
        .collect();
    Ok(Resolution {
        head,
        refs,
        dates,
        unresolved_targets,
        probes,
    })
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
                    if let Some(seal) = &release.sealed {
                        found.push((
                            entry.path().to_path_buf(),
                            Owner::Seal,
                            seal.at.as_str().to_owned(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// HEAD and what each of `names` is: one `cat-file --batch` for HEAD
/// and every name, then one `rev-list --stdin` over the commits found,
/// for ancestry of HEAD.
fn ask(
    root: &Path,
    names: &BTreeSet<String>,
    probes: &mut Vec<Probe>,
) -> Result<(String, BTreeMap<String, Object>), GitError> {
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
    if !commits.is_empty() {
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
    Ok((head, objects))
}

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
fn utc(epoch: i64) -> String {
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

/// Run `git -C root ARGS` with `input` on stdin; its stdout.
fn git(root: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("LC_ALL", "C")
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
