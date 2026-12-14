//! Materialise `fixtures/history.tsv` as a git repository and check it.
//! Synthetic hashes cannot be object names: each commit carries its
//! fixture hash in a trailer, and the run writes `history-map.tsv`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::civil;

const TRAILER: &str = "Fixture-Commit";

struct Row {
    hash: String,
    parents: Vec<String>,
    epoch: i64,
    offset: String,
    branch: String,
    subject: String,
    paths: Vec<String>,
}

pub(crate) struct Report {
    pub(crate) detail: Vec<String>,
    pub(crate) problems: Vec<String>,
}

/// Materialise the history of the fixture at `fixture` under `case_dir`
/// and check it.
pub(crate) fn check(git: &Path, fixture: &Path, case_dir: &Path) -> Result<Report, String> {
    let file = fixture.join("fixtures").join("history.tsv");
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let rows = parse(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    let git = Git::new(git, &case_dir.join("history"), case_dir)?;
    let map = materialise(&git, fixture, &rows)?;
    write_map(case_dir, &rows, &map)?;
    let mut report = Report {
        detail: Vec::new(),
        problems: Vec::new(),
    };
    compare_log(&git, &rows, &map, &mut report)?;
    compare_paths(&git, &rows, &map, &mut report)?;
    check_merges(&git, &rows, &map, &mut report)?;
    check_rewrite_dates(&git, fixture, &map, &mut report)?;
    Ok(report)
}

/// Materialise the history of the composed tree at `tree` with `tree`
/// itself as the work tree, so a command run there reads that
/// repository. HEAD names `head` (a fixture hash), detached, when one
/// is given, and the main branch otherwise. Returns the map from each
/// fixture hash to its real commit, also written to `history-map.tsv`
/// under `case_dir`.
pub(crate) fn materialise_in(
    git: &Path,
    tree: &Path,
    case_dir: &Path,
    head: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    let file = tree.join("fixtures").join("history.tsv");
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let rows = parse(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    let git = Git::new(git, tree, case_dir)?;
    let map = materialise(&git, tree, &rows)?;
    write_map(case_dir, &rows, &map)?;
    if let Some(head) = head {
        let real = map
            .get(head)
            .ok_or_else(|| format!("in-history names {head}, which history.tsv lacks"))?;
        git.run(&["update-ref", "--no-deref", "HEAD", real], &[], None)?;
    }
    Ok(map)
}

/// Turn the history materialised in `tree` into a shallow checkout, as
/// `git clone --depth` leaves one: every branch, and HEAD where it is
/// detached, is cut at `depth` commits, and the objects behind the cut
/// are not in the repository. The fixture refs, which keep rewritten
/// commits alive, do not survive either. The work tree is untouched.
pub(crate) fn make_shallow(
    git: &Path,
    tree: &Path,
    case_dir: &Path,
    depth: u32,
) -> Result<(), String> {
    const DETACHED: &str = "refs/heads/relmap-fixtures-head";
    let full = Git {
        binary: git.to_path_buf(),
        repo: tree.to_path_buf(),
        home: case_dir.join("home"),
        index: case_dir.join("history-index"),
    };
    let head = full
        .run(&["rev-parse", "HEAD"], &[], None)?
        .trim()
        .to_owned();
    // The branch HEAD names; none where it is detached, and then a
    // branch holds its commit for the clone to reach.
    let branch = full
        .run(&["symbolic-ref", "--quiet", "HEAD"], &[], None)
        .ok()
        .map(|name| name.trim().to_owned());
    if branch.is_none() {
        full.run(&["update-ref", DETACHED, &head], &[], None)?;
    }
    let cut = case_dir.join("shallow.git");
    let source = format!("file://{}", tree.display());
    let depth = depth.to_string();
    let cloner = Git {
        binary: git.to_path_buf(),
        repo: case_dir.to_path_buf(),
        home: case_dir.join("home"),
        index: case_dir.join("shallow-index"),
    };
    cloner.run(
        &[
            "clone",
            "--quiet",
            "--bare",
            "--no-single-branch",
            "--depth",
            &depth,
            &source,
            &cut.to_string_lossy(),
        ],
        &[],
        None,
    )?;
    let shallow = Git {
        binary: git.to_path_buf(),
        repo: cut.clone(),
        home: case_dir.join("home"),
        index: case_dir.join("shallow-index"),
    };
    match &branch {
        Some(branch) => shallow.run(&["symbolic-ref", "HEAD", branch], &[], None)?,
        None => {
            shallow.run(&["update-ref", "--no-deref", "HEAD", &head], &[], None)?;
            shallow.run(&["update-ref", "-d", DETACHED], &[], None)?
        }
    };
    shallow.run(&["config", "core.bare", "false"], &[], None)?;
    shallow.run(&["remote", "remove", "origin"], &[], None)?;
    let dot_git = tree.join(".git");
    std::fs::remove_dir_all(&dot_git)
        .map_err(|error| format!("cannot remove {}: {error}", dot_git.display()))?;
    std::fs::rename(&cut, &dot_git).map_err(|error| {
        format!(
            "cannot move {} to {}: {error}",
            cut.display(),
            dot_git.display()
        )
    })
}

/// git's configuration for every git a case runs, the harness's own
/// included: no automatic maintenance. A git that runs it (after a
/// commit, a merge or a fetch, in the background in recent releases)
/// packs objects and holds `objects/maintenance.lock` while the case
/// reads the repository, so what the case sees would follow the git
/// release and the moment. Given as `git -c` gives it, so it adds
/// to a case's own `GIT_CONFIG_COUNT` and reaches the gits git runs.
pub(crate) const GIT_CONFIG_PARAMETERS: (&str, &str) = (
    "GIT_CONFIG_PARAMETERS",
    "'gc.auto=0' 'maintenance.auto=false'",
);

/// The environment a command run inside a materialised history gets:
/// no system or global git configuration, no automatic maintenance, and
/// a scratch HOME and user cache, so no run reads or writes the
/// developer's device state.
pub(crate) fn fenced_env(case_dir: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("HOME", case_dir.join("home")),
        ("XDG_CACHE_HOME", case_dir.join("cache")),
        ("GIT_CONFIG_NOSYSTEM", PathBuf::from("1")),
        ("GIT_CONFIG_GLOBAL", PathBuf::from("/dev/null")),
        (
            GIT_CONFIG_PARAMETERS.0,
            PathBuf::from(GIT_CONFIG_PARAMETERS.1),
        ),
        ("TZ", PathBuf::from("UTC")),
    ]
}

fn parse(text: &str) -> Result<Vec<Row>, String> {
    let mut rows: Vec<Row> = Vec::new();
    let mut header = false;
    for (index, line) in text.lines().enumerate() {
        let at = index + 1;
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if !header {
            let want = [
                "hash",
                "parents",
                "committer_epoch",
                "committer_offset",
                "branch",
                "subject",
                "paths",
            ];
            if fields != want {
                return Err(format!("line {at}: the header is not {}", want.join(" ")));
            }
            header = true;
            continue;
        }
        let [hash, parents, epoch, offset, branch, subject, paths] = fields[..] else {
            return Err(format!(
                "line {at}: expected 7 tab-separated fields, found {}",
                fields.len()
            ));
        };
        if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("line {at}: {hash} is not a 40-hex hash"));
        }
        let parents: Vec<String> = if parents == "-" {
            Vec::new()
        } else {
            parents.split(' ').map(str::to_owned).collect()
        };
        for parent in &parents {
            if !rows.iter().any(|row| &row.hash == parent) {
                return Err(format!("line {at}: parent {parent} is not an earlier row"));
            }
        }
        if rows.iter().any(|row| row.hash == hash) {
            return Err(format!("line {at}: {hash} appears twice"));
        }
        let epoch = epoch
            .parse()
            .map_err(|_| format!("line {at}: epoch {epoch} is not an integer"))?;
        let valid_offset = offset.len() == 5
            && offset.starts_with(['+', '-'])
            && offset[1..].bytes().all(|byte| byte.is_ascii_digit());
        if !valid_offset {
            return Err(format!("line {at}: offset {offset} is not ±HHMM"));
        }
        let paths: Vec<String> = paths.split(';').map(str::to_owned).collect();
        if paths
            .iter()
            .any(|path| path.is_empty() || path.starts_with('/') || path.contains(".."))
        {
            return Err(format!("line {at}: a path is empty, absolute, or steps up"));
        }
        rows.push(Row {
            hash: hash.to_owned(),
            parents,
            epoch,
            offset: offset.to_owned(),
            branch: branch.to_owned(),
            subject: subject.to_owned(),
            paths,
        });
    }
    if rows.is_empty() {
        return Err("no commit rows".to_owned());
    }
    Ok(rows)
}

/// A git runner with a fenced environment: no system or global config,
/// a scratch HOME, and a fixed identity.
struct Git {
    binary: PathBuf,
    repo: PathBuf,
    home: PathBuf,
    index: PathBuf,
}

impl Git {
    fn new(binary: &Path, repo: &Path, case_dir: &Path) -> Result<Self, String> {
        let git = Self {
            binary: binary.to_path_buf(),
            repo: repo.to_path_buf(),
            home: case_dir.join("home"),
            index: case_dir.join("history-index"),
        };
        for dir in [&git.repo, &git.home] {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        }
        git.run(
            &[
                "init",
                "--quiet",
                "--object-format=sha1",
                "--initial-branch=main",
            ],
            &[],
            None,
        )?;
        Ok(git)
    }

    fn run(
        &self,
        args: &[&str],
        env: &[(&str, &str)],
        input: Option<&[u8]>,
    ) -> Result<String, String> {
        let mut command = Command::new(&self.binary);
        command
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env(GIT_CONFIG_PARAMETERS.0, GIT_CONFIG_PARAMETERS.1)
            .env("GIT_INDEX_FILE", &self.index)
            .envs(env.iter().copied())
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let shown = format!("git {}", args.join(" "));
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot run {shown}: {error}"))?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin
                .write_all(bytes)
                .map_err(|error| format!("cannot feed {shown}: {error}"))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|error| format!("cannot wait for {shown}: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "{shown} exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim_end()
            ));
        }
        String::from_utf8(output.stdout).map_err(|_| format!("{shown} printed non-UTF-8"))
    }

    fn blob(&self, bytes: &[u8]) -> Result<String, String> {
        Ok(self
            .run(&["hash-object", "-w", "--stdin"], &[], Some(bytes))?
            .trim()
            .to_owned())
    }

    /// The blob of `path` in `commit`, if it has one.
    fn blob_at(&self, commit: &str, path: &str) -> Result<Option<String>, String> {
        let listing = self.run(&["ls-tree", "-z", commit, "--", path], &[], None)?;
        Ok(listing
            .split('\0')
            .find_map(|entry| entry.split_once('\t').filter(|(_, name)| *name == path))
            .and_then(|(meta, _)| meta.split(' ').nth(2).map(str::to_owned)))
    }
}

/// Commit every row with a real tree. A named path gets the fixture's
/// bytes when this row is its last writer, else a stub naming the path
/// and commit; a merge takes each path from the side that changed it.
fn materialise(
    git: &Git,
    fixture: &Path,
    rows: &[Row],
) -> Result<BTreeMap<String, String>, String> {
    let mut last_writer: BTreeMap<&str, &str> = BTreeMap::new();
    for row in rows.iter().filter(|row| row.parents.len() < 2) {
        for path in &row.paths {
            last_writer.insert(path, &row.hash);
        }
    }
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        let parents: Vec<&str> = row
            .parents
            .iter()
            .map(|parent| map[parent].as_str())
            .collect();
        match parents.first() {
            Some(first) => git.run(&["read-tree", first], &[], None)?,
            None => git.run(&["read-tree", "--empty"], &[], None)?,
        };
        let mut index_info = String::new();
        for path in &row.paths {
            let blob = if parents.len() > 1 {
                merged_blob(git, &parents, path, row)?
            } else {
                let own = fixture.join(path);
                let bytes = if last_writer.get(path.as_str()) == Some(&row.hash.as_str())
                    && own.is_file()
                {
                    std::fs::read(&own)
                        .map_err(|error| format!("cannot read {}: {error}", own.display()))?
                } else {
                    format!("{path}\nwritten by {}\n", row.hash).into_bytes()
                };
                git.blob(&bytes)?
            };
            index_info.push_str(&format!("100644 {blob}\t{path}\n"));
        }
        git.run(
            &["update-index", "--add", "--index-info"],
            &[],
            Some(index_info.as_bytes()),
        )?;
        let tree = git.run(&["write-tree"], &[], None)?.trim().to_owned();
        let date = format!("{} {}", row.epoch, row.offset);
        let message = format!("{}\n\n{TRAILER}: {}\n", row.subject, row.hash);
        let mut args = vec!["commit-tree", tree.as_str()];
        for parent in &parents {
            args.extend(["-p", parent]);
        }
        let env = [
            ("GIT_AUTHOR_NAME", "tern fixture"),
            ("GIT_AUTHOR_EMAIL", "fixture@tern.invalid"),
            ("GIT_COMMITTER_NAME", "tern fixture"),
            ("GIT_COMMITTER_EMAIL", "fixture@tern.invalid"),
            ("GIT_AUTHOR_DATE", date.as_str()),
            ("GIT_COMMITTER_DATE", date.as_str()),
        ];
        args.extend(["-F", "-"]);
        let real = git
            .run(&args, &env, Some(message.as_bytes()))?
            .trim()
            .to_owned();
        git.run(
            &["update-ref", &format!("refs/fixture/{}", row.hash), &real],
            &[],
            None,
        )?;
        map.insert(row.hash.clone(), real);
    }
    let mut tips: BTreeMap<&str, &str> = BTreeMap::new();
    for row in rows {
        tips.insert(&row.branch, &row.hash);
    }
    for (branch, hash) in tips {
        git.run(
            &["update-ref", &format!("refs/heads/{branch}"), &map[hash]],
            &[],
            None,
        )?;
    }
    Ok(map)
}

/// A merge's named path comes from the parent whose blob differs from
/// the first parent's: the side that brought the change in.
fn merged_blob(git: &Git, parents: &[&str], path: &str, row: &Row) -> Result<String, String> {
    let first = git.blob_at(parents[0], path)?;
    for parent in &parents[1..] {
        let other = git.blob_at(parent, path)?;
        if let Some(blob) = other.filter(|blob| Some(blob) != first.as_ref()) {
            return Ok(blob);
        }
    }
    Err(format!(
        "merge {} names {path}, which no parent other than the first changed",
        row.hash
    ))
}

fn write_map(case_dir: &Path, rows: &[Row], map: &BTreeMap<String, String>) -> Result<(), String> {
    let mut table = String::from("fixture\tcommit\n");
    for row in rows {
        table.push_str(&format!("{}\t{}\n", row.hash, map[&row.hash]));
    }
    let path = case_dir.join("history-map.tsv");
    std::fs::write(&path, table)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// `git log` over every ref, mapped back through the trailer, must list
/// the file's rows exactly: hash, parents, committer time and offset,
/// subject.
fn compare_log(
    git: &Git,
    rows: &[Row],
    map: &BTreeMap<String, String>,
    report: &mut Report,
) -> Result<(), String> {
    let format = format!(
        "--format=%H%x09%P%x09%ct%x09%cI%x09%s%x09%(trailers:key={TRAILER},valueonly,separator=%x2C)"
    );
    let log = git.run(
        &["log", "--all", "--topo-order", "--reverse", &format],
        &[],
        None,
    )?;
    let back: BTreeMap<&str, &str> = map
        .iter()
        .map(|(fixture, real)| (real.as_str(), fixture.as_str()))
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for line in log.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [real, parents, epoch, iso, subject, trailer] = fields[..] else {
            report
                .problems
                .push(format!("unexpected git log line {line:?}"));
            continue;
        };
        let Some(row) = rows.iter().find(|row| row.hash == trailer) else {
            report
                .problems
                .push(format!("commit {real} names no fixture row ({trailer:?})"));
            continue;
        };
        seen.insert(row.hash.clone());
        if back.get(real) != Some(&row.hash.as_str()) {
            report
                .problems
                .push(format!("{}: mapped to {real}, not in the table", row.hash));
        }
        let parents: Vec<&str> = parents
            .split(' ')
            .filter(|parent| !parent.is_empty())
            .map(|parent| back.get(parent).copied().unwrap_or(parent))
            .collect();
        if parents != row.parents.iter().map(String::as_str).collect::<Vec<_>>() {
            report.problems.push(format!(
                "{}: parents {parents:?}, expected {:?}",
                row.hash, row.parents
            ));
        }
        if epoch != row.epoch.to_string() {
            report.problems.push(format!(
                "{}: committer time {epoch}, expected {}",
                row.hash, row.epoch
            ));
        }
        let want_offset = format!("{}:{}", &row.offset[..3], &row.offset[3..]);
        // git 2.45 and later render a UTC committer date with `Z`.
        let utc = row.offset == "+0000" && iso.ends_with('Z');
        if !utc && !iso.ends_with(&want_offset) {
            report.problems.push(format!(
                "{}: committer date {iso}, expected offset {}",
                row.hash, row.offset
            ));
        }
        if subject != row.subject {
            report.problems.push(format!(
                "{}: subject {subject:?}, expected {:?}",
                row.hash, row.subject
            ));
        }
    }
    for row in rows {
        if !seen.contains(&row.hash) {
            report.problems.push(format!(
                "{}: not reachable in the materialised repository",
                row.hash
            ));
        }
    }
    let count = git.run(&["rev-list", "--all", "--count"], &[], None)?;
    let count = count.trim();
    if count != rows.len().to_string() {
        report.problems.push(format!(
            "the repository holds {count} commits, the file {}",
            rows.len()
        ));
    }
    report.detail.push(format!(
        "commits={count} rows={} log-lines={}",
        rows.len(),
        log.lines().count()
    ));
    Ok(())
}

/// Each commit changes exactly the paths its row names, against its
/// first parent (or, for a root, holds exactly them).
fn compare_paths(
    git: &Git,
    rows: &[Row],
    map: &BTreeMap<String, String>,
    report: &mut Report,
) -> Result<(), String> {
    let mut paths = 0usize;
    for row in rows {
        let real = &map[&row.hash];
        let listing = match row.parents.first() {
            Some(parent) => git.run(
                &["diff-tree", "-r", "--name-only", "-z", &map[parent], real],
                &[],
                None,
            )?,
            None => git.run(&["ls-tree", "-r", "--name-only", "-z", real], &[], None)?,
        };
        let changed: BTreeSet<&str> = listing
            .split('\0')
            .filter(|path| !path.is_empty())
            .collect();
        let named: BTreeSet<&str> = row.paths.iter().map(String::as_str).collect();
        if changed != named {
            report.problems.push(format!(
                "{}: tree changes {:?}, the row names {:?}",
                row.hash, changed, named
            ));
        }
        paths += named.len();
    }
    report.detail.push(format!(
        "tree-check: {} commits, {paths} named paths match their trees",
        rows.len()
    ));
    Ok(())
}

/// Every merge row whose tree is the clean merge of its parents is
/// reported; one that is not is a problem.
fn check_merges(
    git: &Git,
    rows: &[Row],
    map: &BTreeMap<String, String>,
    report: &mut Report,
) -> Result<(), String> {
    for row in rows.iter().filter(|row| row.parents.len() > 1) {
        let mut args = vec!["merge-tree", "--write-tree"];
        args.extend(row.parents.iter().map(|parent| map[parent].as_str()));
        let clean = match git.run(&args, &[], None) {
            Ok(output) => output.lines().next().unwrap_or_default().trim().to_owned(),
            Err(message) => {
                report
                    .problems
                    .push(format!("{}: merge-tree failed: {message}", row.hash));
                continue;
            }
        };
        let tree = git.run(
            &["rev-parse", &format!("{}^{{tree}}", map[&row.hash])],
            &[],
            None,
        )?;
        if clean == tree.trim() {
            report.detail.push(format!(
                "clean-merge: {} tree equals git merge-tree of its parents",
                row.hash
            ));
        } else {
            report.problems.push(format!(
                "{}: tree {} is not the clean merge {clean}",
                row.hash,
                tree.trim()
            ));
        }
    }
    Ok(())
}

/// Every commit a rewrite record names with a committer date carries
/// that date in the repository.
fn check_rewrite_dates(
    git: &Git,
    fixture: &Path,
    map: &BTreeMap<String, String>,
    report: &mut Report,
) -> Result<(), String> {
    let mut files = Vec::new();
    collect_kdl(&fixture.join("changelog").join("rewrites"), &mut files)?;
    let mut checked = 0usize;
    for file in files {
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        for (hash, stamp) in dated_commits(&text) {
            checked += 1;
            let Some(real) = map.get(&hash) else {
                report.problems.push(format!(
                    "{}: names {hash}, which history.tsv lacks",
                    file.display()
                ));
                continue;
            };
            let Some(want) = civil::parse_utc(&stamp) else {
                report.problems.push(format!(
                    "{}: {stamp} is not YYYY-MM-DDTHH:MM:SSZ",
                    file.display()
                ));
                continue;
            };
            let got = git.run(&["show", "-s", "--format=%ct", real], &[], None)?;
            if got.trim() != want.to_string() {
                report.problems.push(format!(
                    "{hash}: committer time {}, the rewrite records {stamp}",
                    got.trim()
                ));
            }
        }
    }
    if checked == 0 {
        report
            .problems
            .push("no dated rewrite commit was found to check".to_owned());
    }
    report
        .detail
        .push(format!("rewrite-dates: {checked} committed= dates match"));
    Ok(())
}

fn collect_kdl(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_kdl(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "kdl") {
            out.push(path);
        }
    }
    Ok(())
}

/// The text's lines, each `\`-continued line joined with the next: a
/// node written over several lines reads as the one line it continues.
fn logical_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = String::new();
    for line in text.lines() {
        match line.strip_suffix('\\') {
            Some(head) => {
                pending.push_str(head);
                pending.push(' ');
            }
            None => {
                pending.push_str(if pending.is_empty() {
                    line
                } else {
                    line.trim_start()
                });
                out.push(std::mem::take(&mut pending));
            }
        }
    }
    if !pending.is_empty() {
        out.push(pending);
    }
    out
}

/// The `(hash, committed)` pairs of a rewrite record: the `from=` of a
/// `replace` or the argument of a `replaced`, with the `committed=` of
/// its node, read textually over joined continuation lines.
fn dated_commits(text: &str) -> Vec<(String, String)> {
    let quoted_after = |line: &str, key: &str| {
        let start = line.find(key)? + key.len();
        let rest = &line[start..];
        Some(rest[..rest.find('"')?].to_owned())
    };
    logical_lines(text)
        .iter()
        .map(|line| line.trim_start())
        .filter(|line| !line.starts_with("//"))
        .filter_map(|line| {
            let hash = if line.starts_with("replace ") {
                quoted_after(line, "from=\"")?
            } else if line.starts_with("replaced ") {
                quoted_after(line, "replaced \"")?
            } else {
                return None;
            };
            Some((hash, quoted_after(line, "committed=\"")?))
        })
        .collect()
}

/// Serve the tags of `file` (tab-separated: tag, fixture commit,
/// identity, and optionally a file of the composed tree holding the
/// whole message) from a bare repository under `case_dir`, configured
/// as the work tree's `origin`. Every mapped commit and every branch is
/// pushed there, and each row becomes an annotated tag on its commit
/// with the identity as its message, or with the message file as
/// written, whose first line must be the identity; the identity
/// `lightweight` makes a lightweight tag instead. When `fetched`, the
/// work tree holds the tags too; otherwise their objects exist only on
/// the remote.
pub(crate) fn serve_remote(
    git: &Path,
    tree: &Path,
    case_dir: &Path,
    file: &Path,
    map: &BTreeMap<String, String>,
    fetched: bool,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let (tag, commit, identity, message) = match fields[..] {
            [tag, commit, identity] => (tag, commit, identity, None),
            [tag, commit, identity, message] => (tag, commit, identity, Some(message)),
            _ => {
                return Err(format!(
                    "{} line {}: expected tag, commit, identity and an optional message file",
                    file.display(),
                    index + 1
                ));
            }
        };
        let message = match message {
            None => None,
            Some(path) => {
                let at = tree.join(path);
                let text = std::fs::read_to_string(&at)
                    .map_err(|error| format!("cannot read {}: {error}", at.display()))?;
                if text.lines().next() != Some(identity) {
                    return Err(format!(
                        "{} line {}: {path} does not start with the identity {identity}",
                        file.display(),
                        index + 1
                    ));
                }
                Some(at)
            }
        };
        let real = map
            .get(commit)
            .ok_or_else(|| format!("{} names {commit}, which history.tsv lacks", file.display()))?;
        rows.push((tag.to_owned(), real.clone(), identity.to_owned(), message));
    }
    let bare = case_dir.join("remote.git");
    std::fs::create_dir_all(&bare)
        .map_err(|error| format!("cannot create {}: {error}", bare.display()))?;
    let remote = Git {
        binary: git.to_path_buf(),
        repo: bare.clone(),
        home: case_dir.join("home"),
        index: case_dir.join("remote-index"),
    };
    remote.run(
        &["init", "--quiet", "--bare", "--object-format=sha1"],
        &[],
        None,
    )?;
    let work = Git {
        binary: git.to_path_buf(),
        repo: tree.to_path_buf(),
        home: case_dir.join("home"),
        index: case_dir.join("history-index"),
    };
    let bare_url = bare.to_string_lossy().into_owned();
    work.run(&["remote", "add", "origin", &bare_url], &[], None)?;
    // The branches too, at the commits the history leaves them at: a
    // deploy apply holds its plan to the branch's commit on the remote.
    work.run(
        &[
            "push",
            "--quiet",
            "origin",
            "refs/fixture/*:refs/fixture/*",
            "refs/heads/*:refs/heads/*",
        ],
        &[],
        None,
    )?;
    let identity = [
        ("GIT_COMMITTER_NAME", "tern fixture"),
        ("GIT_COMMITTER_EMAIL", "fixture@tern.invalid"),
        ("GIT_COMMITTER_DATE", "1761004800 +0000"),
    ];
    for (tag, real, message, file) in &rows {
        match file {
            None if message == "lightweight" => remote.run(&["tag", tag, real], &identity, None)?,
            None => remote.run(&["tag", "-a", tag, real, "-m", message], &identity, None)?,
            Some(file) => {
                let file = file.to_string_lossy();
                remote.run(
                    &["tag", "-a", tag, real, "--cleanup=verbatim", "-F", &file],
                    &identity,
                    None,
                )?
            }
        };
    }
    if fetched {
        work.run(&["fetch", "--quiet", "--tags", "origin"], &[], None)?;
    }
    Ok(())
}
