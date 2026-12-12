//! `relmap changes derive`: drop the `commit` lines of change records
//! whose pull request merge accounts for them, taking besides only
//! commits coverage exempts. `--write` refuses unless coverage, the
//! identities and decide are unchanged.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_kdl::ItemKind;
use changelog_model::{
    Commit, Exemptions, Family, Introduction, Merge, Owner, Report, Verdict, Via,
};
use diagnostics::Failure;
use serde_json::{Value, json};

use crate::Exit;
use crate::paths;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// Where version files are written, from the root.
const VERSIONS: &str = "changelog/versions";

/// What `changes derive` was asked.
pub(crate) struct Args {
    pub(crate) write: bool,
    pub(crate) json: bool,
    /// Only the records at or under these paths; every record when
    /// empty.
    pub(crate) paths: Vec<PathBuf>,
    /// The branch and remote `decide` is compared on.
    pub(crate) branch: String,
    pub(crate) remote: String,
}

/// One commit a migrated record would take besides those it names, and
/// the exemption coverage gives it.
struct Added {
    commit: String,
    subject: String,
    exemption: String,
}

/// What becomes of one change record.
enum Fate {
    /// It names no commit already.
    Hashless,
    /// Its `commit` lines can go: the commits it names, those it would
    /// take, and the exempt ones among the latter it does not name.
    Migrate {
        named: Vec<String>,
        derived: Vec<String>,
        added: Vec<Added>,
    },
    /// It keeps its lines, for this first reason.
    Skip(String),
}

/// One change record file and what becomes of it.
struct Record {
    path: PathBuf,
    slugs: Vec<String>,
    fate: Fate,
}

/// A commit a candidate would take but does not name, as read from git.
struct Extra {
    parents: Vec<String>,
}

/// Run `relmap changes derive`: list each change record that would
/// lose its `commit` lines and each that keeps them, with why; with
/// `--write`, drop them, regenerate the version files and check that
/// nothing coverage, the identities or decide say has changed.
pub(crate) fn run(session: &Session<'_>, args: &Args) -> Exit {
    let loaded = (|| {
        let changelog = session.changelog()?;
        Ok::<_, Failure>((
            session.root()?,
            changelog,
            session.settled()?,
            session.mapped()?,
        ))
    })();
    let (root, changelog, settled, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let wanted: Vec<PathBuf> = args
        .paths
        .iter()
        .map(|path| {
            let joined = if path.is_absolute() {
                path.clone()
            } else {
                std::env::current_dir().map_or_else(|_| path.clone(), |dir| dir.join(path))
            };
            joined.canonicalize().unwrap_or(joined)
        })
        .collect();
    let index = &changelog.index;
    let resolution = match changelog_model::resolve(root, index, &changelog.rewrites) {
        Ok(resolution) => resolution,
        Err(error) => {
            crate::refs::git_error(&error);
            return Exit::Findings;
        }
    };
    let mut records = Vec::new();
    // Each candidate's merge-introduced commits, by path, while its
    // extra commits wait to be judged.
    let mut pending: BTreeMap<PathBuf, (Vec<String>, Vec<String>)> = BTreeMap::new();
    let mut extras: BTreeMap<String, Extra> = BTreeMap::new();
    for entry in index.family(Family::Changes) {
        let path = entry.path();
        if entry.failed()
            || !(wanted.is_empty() || wanted.iter().any(|want| path.starts_with(want)))
        {
            continue;
        }
        let slugs: Vec<String> = entry
            .values()
            .iter()
            .filter_map(|value| match value {
                ItemKind::Change(change) => Some(change.slug.as_str().to_owned()),
                _ => None,
            })
            .collect();
        if slugs.is_empty() {
            continue;
        }
        let refs: Vec<&changelog_model::Ref> = resolution
            .refs()
            .iter()
            .filter(|r| r.path() == path && matches!(r.owner(), Owner::Change(_)))
            .collect();
        // A record that names no commit already is given its pull
        // request's commits when indexed, and refs that resolve to them.
        let fate = if index.derived(path) || refs.is_empty() {
            Fate::Hashless
        } else {
            judge(root, path, &refs, &mut pending, &mut extras)
        };
        records.push(Record {
            path: path.to_path_buf(),
            slugs,
            fate,
        });
    }
    // The extra commits are judged as coverage judges them, read from
    // git in one batch for every candidate.
    let judged = match exemptions_of(root, settled, mapped, &extras) {
        Ok(judged) => judged,
        Err(exit) => return exit,
    };
    for record in &mut records {
        let Some((named, derived)) = pending.remove(&record.path) else {
            continue;
        };
        let mut added = Vec::new();
        let mut refused = None;
        for commit in derived.iter().filter(|commit| !named.contains(commit)) {
            match judged.get(commit) {
                Some((subject, Some(exemption))) => added.push(Added {
                    commit: commit.clone(),
                    subject: subject.clone(),
                    exemption: exemption.clone(),
                }),
                Some((subject, None)) => {
                    refused = Some(format!(
                        "its pull request brings in commit {commit} ({subject}), which it does not name and coverage does not exempt"
                    ));
                    break;
                }
                None => {
                    refused = Some(format!(
                        "its pull request brings in commit {commit}, which git does not show"
                    ));
                    break;
                }
            }
        }
        record.fate = match refused {
            Some(reason) => Fate::Skip(reason),
            None => Fate::Migrate {
                named,
                derived,
                added,
            },
        };
    }
    let migrating: Vec<&Record> = records
        .iter()
        .filter(|record| matches!(record.fate, Fate::Migrate { .. }))
        .collect();
    let mut written = 0usize;
    let mut refusal: Vec<String> = Vec::new();
    let mut exit = Exit::Clean;
    if args.write && !migrating.is_empty() {
        match write(session, root, &migrating, args) {
            Ok(count) => written = count,
            Err((exit_now, differences)) => {
                exit = exit_now;
                refusal = differences;
            }
        }
    }
    let hashless = count(&records, |fate| matches!(fate, Fate::Hashless));
    let skipped = count(&records, |fate| matches!(fate, Fate::Skip(_)));
    if args.json {
        let rows: Vec<Value> = records.iter().map(|record| row(root, record)).collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "changes derive",
            "head": resolution.head(),
            "records": rows,
            "migrate": migrating.len(),
            "skipped": skipped,
            "hashless": hashless,
            "written": written,
            "refused": refusal,
        });
        if let Err(failed) = vet::print_json(document, Some(mapped)) {
            return failed;
        }
    } else {
        for record in &records {
            let shown = paths::shown(root, &record.path);
            match &record.fate {
                Fate::Hashless => {}
                Fate::Migrate {
                    named,
                    derived,
                    added,
                } => {
                    let adds: Vec<String> = added
                        .iter()
                        .map(|added| format!("{} {}", short(&added.commit), added.exemption))
                        .collect();
                    let verb = if written > 0 { "migrated" } else { "migrate" };
                    outln!(
                        "{verb} {shown} named={} derived={} adds [{}]",
                        named.len(),
                        derived.len(),
                        adds.join(", ")
                    );
                }
                Fate::Skip(reason) => outln!("skip {shown}: {reason}"),
            }
        }
        outln!(
            "changes derive records={} migrate={} skipped={skipped} hashless={hashless} written={written}",
            records.len(),
            migrating.len()
        );
    }
    exit
}

/// The fate of the record at `path`, which names the commits of
/// `refs`, as far as it can be told before its extra commits are
/// judged: a candidate is left in `pending`, its extras in `extras`.
fn judge(
    root: &Path,
    path: &Path,
    refs: &[&changelog_model::Ref],
    pending: &mut BTreeMap<PathBuf, (Vec<String>, Vec<String>)>,
    extras: &mut BTreeMap<String, Extra>,
) -> Fate {
    let mut named: Vec<String> = Vec::new();
    for r in refs {
        match r.outcome() {
            Ok((commit, Via::Direct)) => {
                if !named.iter().any(|known| known == commit) {
                    named.push(commit.to_owned());
                }
            }
            Ok((commit, _)) => {
                return Fate::Skip(format!(
                    "it names commit {} through a rewrite record (now {commit}), which would go unused",
                    r.raw()
                ));
            }
            Err(why) => {
                return Fate::Skip(format!(
                    "it names commit {}, which does not resolve: {}",
                    r.raw(),
                    why.reason()
                ));
            }
        }
    }
    let commits = match changelog_model::introduction(root, path) {
        Some(Introduction::Merge { commits }) => commits,
        Some(Introduction::Branch { .. }) => {
            return Fate::Skip(
                "not added by a pull request merge: it is on a branch the default branch does not hold yet"
                    .to_owned(),
            );
        }
        Some(Introduction::Commit { commit }) => {
            return Fate::Skip(format!(
                "not added by a pull request merge: commit {commit} added it (a squash merge or a direct commit)"
            ));
        }
        None => {
            return Fate::Skip(
                "not added by a pull request merge: no commit of the first-parent history added it"
                    .to_owned(),
            );
        }
    };
    let derived: Vec<String> = commits.iter().map(|(hash, _)| hash.clone()).collect();
    if let Some(missing) = named.iter().find(|commit| !derived.contains(commit)) {
        return Fate::Skip(format!(
            "it names commit {missing}, which the merge that added it does not bring in"
        ));
    }
    for (hash, parents) in commits {
        if !named.contains(&hash) {
            extras.entry(hash).or_insert(Extra { parents });
        }
    }
    pending.insert(path.to_path_buf(), (named, derived));
    // Settled once the extras are judged.
    Fate::Hashless
}

/// Each of `extras` with its subject and the exemption coverage gives
/// it, `None` where it needs a reference: one `diff-tree` and one
/// `merge-tree` for them all.
fn exemptions_of(
    root: &Path,
    settled: &changelog_model::Settled,
    mapped: &vet::Mapped,
    extras: &BTreeMap<String, Extra>,
) -> Result<BTreeMap<String, (String, Option<String>)>, Exit> {
    if extras.is_empty() {
        return Ok(BTreeMap::new());
    }
    let hashes: Vec<String> = extras.keys().cloned().collect();
    let (changed, _) = changelog_model::changed(root, &hashes).map_err(|error| {
        crate::coverage::git_error(&error);
        Exit::Findings
    })?;
    let merges: Vec<Merge<'_>> = extras
        .iter()
        .filter_map(
            |(hash, extra)| match (changed.get(hash), &extra.parents[..]) {
                (Some(found), [first, second]) => Some(Merge {
                    hash,
                    tree: &found.tree,
                    parents: [first, second],
                }),
                _ => None,
            },
        )
        .collect();
    let (clean, _) = changelog_model::clean_merges(root, &merges).map_err(|error| {
        crate::coverage::git_error(&error);
        Exit::Findings
    })?;
    let mut lines: Vec<String> = mapped
        .model
        .lines()
        .map(|line| line.name.as_str().to_owned())
        .collect();
    lines.sort();
    let config = root.join("changelog").join("config.kdl");
    let (exemptions, problems) = Exemptions::new(settled, &config, Some(&lines));
    vet::render_problems(root, &problems);
    if !problems.is_empty() {
        return Err(Exit::Findings);
    }
    let exemptions = exemptions.with_clean_merges(clean);
    let ephemeral = crate::affected::ephemeral_lines(mapped, settled);
    let mut judged = BTreeMap::new();
    for (hash, extra) in extras {
        let Some(found) = changed.get(hash) else {
            continue;
        };
        let commit = Commit {
            hash: hash.clone(),
            subject: found.subject.clone(),
            date: found.date.clone(),
            parents: extra.parents.clone(),
            paths: found.paths.clone(),
        };
        let mut reached = map_model::lines_reached(
            &mapped.model,
            &mapped.classified,
            &mapped.graph,
            &commit.paths,
            changelog_model::stamps_release(&commit.paths),
            &ephemeral,
        );
        reached.sort();
        reached.dedup();
        let exemption = exemptions.exemption(&commit, &reached).or_else(|| {
            reached
                .is_empty()
                .then(|| changelog_model::NO_LINE.to_owned())
        });
        judged.insert(hash.clone(), (found.subject.clone(), exemption));
    }
    Ok(judged)
}

/// Drop the `commit` lines of `migrating`, regenerate the version files
/// and compare coverage, the identities and decide with before; the
/// records written. On a difference every file is put back.
fn write(
    session: &Session<'_>,
    root: &Path,
    migrating: &[&Record],
    args: &Args,
) -> Result<usize, (Exit, Vec<String>)> {
    let refuse = |why: String| {
        eprintln!("relmap: nothing was written: {why}");
        Err((Exit::Findings, vec![why]))
    };
    // The version files must be what the changelog derives before, so
    // what map writes afterwards is the migration's alone.
    if !relmap(root, &["map", "--check"]).0 {
        return refuse(
            "the version files are not what the changelog derives; run relmap map first".to_owned(),
        );
    }
    let before = match Standing::read(session, root, args) {
        Ok(standing) => standing,
        Err(why) => return refuse(why),
    };
    let saved = match Saved::take(root, session) {
        Ok(saved) => saved,
        Err(why) => return refuse(why),
    };
    let mut edited = Vec::new();
    for record in migrating {
        let shown = paths::shown(root, &record.path);
        let text = match std::fs::read_to_string(&record.path) {
            Ok(text) => text,
            Err(error) => {
                saved.restore(root);
                return refuse(format!("cannot read {shown}: {error}"));
            }
        };
        if let Err(error) = std::fs::write(&record.path, without_commits(&text)) {
            saved.restore(root);
            return refuse(format!("cannot write {shown}: {error}"));
        }
        edited.push(shown);
    }
    crate::run::format_written(root, &edited, "changes derive");
    let after = (|| {
        // A standing lock of a period whose records changed no longer
        // matches its sources; it is re-created as the hooks would.
        crate::lock::refresh_quietly(root, true)
            .map_err(|_| "the changelog's locks could not be re-created".to_owned())?;
        if !relmap(root, &["map"]).0 {
            return Err("relmap map did not regenerate the version files".to_owned());
        }
        let fresh = Session::new(
            Some(root.to_path_buf()),
            session.indexing(),
            session.families(),
        );
        let changelog = fresh
            .changelog()
            .map_err(|_| "the migrated changelog does not vet".to_owned())?;
        if let Some(record) = migrating
            .iter()
            .find(|record| !changelog.index.derived(&record.path))
        {
            return Err(format!(
                "{} still names a commit once its commit lines are dropped",
                paths::shown(root, &record.path)
            ));
        }
        Standing::read(&fresh, root, args)
    })();
    let differences = match after {
        Ok(after) => before.differences(&after),
        Err(why) => vec![why],
    };
    if differences.is_empty() {
        return Ok(edited.len());
    }
    saved.restore(root);
    eprintln!("relmap: nothing was written; the migration would change:");
    for difference in &differences {
        eprintln!("  {difference}");
    }
    Err((Exit::Findings, differences))
}

/// What the migration must leave as it is: coverage over the whole
/// history, the identity of every version file, and decide's answer.
struct Standing {
    verdicts: BTreeMap<String, (String, BTreeSet<String>)>,
    identities: BTreeMap<String, String>,
    decide: (bool, String),
}

impl Standing {
    fn read(session: &Session<'_>, root: &Path, args: &Args) -> Result<Self, String> {
        let changelog = session
            .changelog()
            .map_err(|_| "the changelog does not vet".to_owned())?;
        let settled = session
            .settled()
            .map_err(|_| "the changelog configuration does not settle".to_owned())?;
        let mapped = session
            .mapped()
            .map_err(|_| "the map does not vet".to_owned())?;
        let report = crate::coverage::assess_whole(
            root,
            &changelog.index,
            &changelog.rewrites,
            settled,
            mapped,
        )
        .map_err(|_| "coverage cannot be judged".to_owned())?;
        let decide = relmap(
            root,
            &[
                "decide",
                "--branch",
                &args.branch,
                "--remote",
                &args.remote,
                "--json",
            ],
        );
        Ok(Self {
            verdicts: verdicts(&report),
            identities: identities(root),
            decide,
        })
    }

    /// Every way `after` differs from this standing. A commit coverage
    /// exempted may come to be referenced: that is the migration.
    fn differences(&self, after: &Standing) -> Vec<String> {
        let mut found = Vec::new();
        let commits: BTreeSet<&String> =
            self.verdicts.keys().chain(after.verdicts.keys()).collect();
        for commit in commits {
            let was = self.verdicts.get(commit);
            let now = after.verdicts.get(commit);
            let kept = match (was, now) {
                (Some((was, by_was)), Some((now, by_now))) => {
                    was == now && by_was.is_subset(by_now)
                        || was.starts_with("exempt") && now == "referenced"
                }
                _ => false,
            };
            if !kept {
                let shown = |verdict: Option<&(String, BTreeSet<String>)>| {
                    verdict.map_or_else(|| "out of scope".to_owned(), |(word, _)| word.clone())
                };
                found.push(format!(
                    "coverage of commit {commit}: {} before, {} after",
                    shown(was),
                    shown(now)
                ));
            }
        }
        let files: BTreeSet<&String> = self
            .identities
            .keys()
            .chain(after.identities.keys())
            .collect();
        for file in files {
            let (was, now) = (self.identities.get(file), after.identities.get(file));
            if was != now {
                found.push(format!(
                    "identity of {file}: {} before, {} after",
                    was.map_or("none", String::as_str),
                    now.map_or("none", String::as_str)
                ));
            }
        }
        if self.decide != after.decide {
            found.push(format!(
                "decide's answer: {} before, {} after",
                summary(&self.decide.1),
                summary(&after.decide.1)
            ));
        }
        found
    }
}

/// Each judged commit's verdict word (`exempt` with its label) and the
/// records that reference it.
fn verdicts(report: &Report) -> BTreeMap<String, (String, BTreeSet<String>)> {
    report
        .in_scope
        .iter()
        .map(|row| {
            let verdict = match &row.verdict {
                Verdict::Referenced { by, .. } => {
                    ("referenced".to_owned(), by.iter().cloned().collect())
                }
                Verdict::Exempt { exemption } => (format!("exempt {exemption}"), BTreeSet::new()),
                _ => ("uncovered".to_owned(), BTreeSet::new()),
            };
            (row.commit.clone(), verdict)
        })
        .collect()
}

/// The identity every version file holds, by its path from the root.
fn identities(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.join(VERSIONS)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                let identity = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|value| {
                        value
                            .get("identity")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .unwrap_or_default();
                found.insert(paths::shown(root, &path), identity);
            }
        }
    }
    found
}

/// Every decision line of a `decide --json` answer, short.
fn summary(answer: &str) -> String {
    let Ok(document) = serde_json::from_str::<Value>(answer) else {
        return "no answer".to_owned();
    };
    let decisions: Vec<String> = document["decisions"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|decision| {
                    format!(
                        "{} {} {} rebuilt_at={}",
                        decision["line"].as_str().unwrap_or("-"),
                        decision["decision"].as_str().unwrap_or("-"),
                        decision["version"].as_str().unwrap_or("-"),
                        decision["rebuilt_at"].as_str().map_or("-", short)
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    format!("[{}]", decisions.join("; "))
}

/// Every file the migration may write, as it was: the changelog's
/// files and the markdown changelog.
struct Saved {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl Saved {
    fn take(root: &Path, session: &Session<'_>) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        let mut stack = vec![root.join("changelog")];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir)
                .map_err(|error| format!("cannot read {}: {error}", paths::shown(root, &dir)))?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let bytes = std::fs::read(&path).map_err(|error| {
                        format!("cannot read {}: {error}", paths::shown(root, &path))
                    })?;
                    files.insert(path, bytes);
                }
            }
        }
        if let Some(markdown) = session
            .settled()
            .ok()
            .and_then(|settled| settled.markdown_path())
        {
            let path = root.join(markdown);
            if let Ok(bytes) = std::fs::read(&path) {
                files.insert(path, bytes);
            }
        }
        Ok(Self { files })
    }

    /// Put every saved file back, and remove each file under
    /// `changelog/` that was not there.
    fn restore(&self, root: &Path) {
        let mut stack = vec![root.join("changelog")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if !self.files.contains_key(&path) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        for (path, bytes) in &self.files {
            if std::fs::read(path).ok().as_deref() != Some(bytes.as_slice()) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(error) = std::fs::write(path, bytes) {
                    eprintln!(
                        "relmap: cannot put back {}: {error}",
                        paths::shown(root, path)
                    );
                }
            }
        }
    }
}

/// `text` without the `commit` nodes of its records: each line that
/// opens one, with the lines it continues onto. A line inside a
/// multi-line string is never one.
pub(crate) fn without_commits(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut in_string = false;
    let mut continuing = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if continuing {
            continuing = body.trim_end().ends_with('\\');
            continue;
        }
        if !in_string {
            let trimmed = body.trim_start();
            if trimmed == "commit"
                || trimmed.starts_with("commit ")
                || trimmed.starts_with("commit\t")
            {
                continuing = body.trim_end().ends_with('\\');
                continue;
            }
        }
        if body.matches("\"\"\"").count() % 2 == 1 {
            in_string = !in_string;
        }
        kept.push_str(line);
    }
    kept
}

/// Run this relmap with `args` over `root`: whether it passed, and
/// what it wrote to stdout.
fn relmap(root: &Path, args: &[&str]) -> (bool, String) {
    let Ok(exe) = std::env::current_exe() else {
        return (false, String::new());
    };
    let ran = std::process::Command::new(exe)
        .args(args)
        .arg("--root")
        .arg(root)
        .stderr(std::process::Stdio::null())
        .output();
    match ran {
        Ok(output) => (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ),
        Err(_) => (false, String::new()),
    }
}

fn count(records: &[Record], test: impl Fn(&Fate) -> bool) -> usize {
    records.iter().filter(|record| test(&record.fate)).count()
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

/// One record as the JSON document lists it.
fn row(root: &Path, record: &Record) -> Value {
    let mut value = json!({
        "path": paths::shown(root, &record.path),
        "changes": record.slugs,
    });
    match &record.fate {
        Fate::Hashless => value["action"] = json!("hashless"),
        Fate::Migrate {
            named,
            derived,
            added,
        } => {
            value["action"] = json!("migrate");
            value["named"] = json!(named);
            value["derived"] = json!(derived);
            value["adds"] = json!(
                added
                    .iter()
                    .map(|added| json!({
                        "commit": added.commit,
                        "subject": added.subject,
                        "exemption": added.exemption,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        Fate::Skip(reason) => {
            value["action"] = json!("skip");
            value["reason"] = json!(reason);
        }
    }
    value
}
