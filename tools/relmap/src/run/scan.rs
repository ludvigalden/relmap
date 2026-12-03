//! The `scan` task of `relmap check`: the map's patterns over tracked
//! files, tracked paths and the commits of the window. Read-only.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;
use std::process::Stdio;

use diagnostics::Level;
use run_model::record::{Finding, TaskRecord, TestCounts};
use run_model::scan::{Excuse, Excused, Place, Policy, Reading, Rule, Target, Window};
use run_model::status::{Cause, TaskStatus};
use sha2::{Digest as _, Sha256};

use super::World;

/// The name of the task, and of the action its findings carry.
pub(crate) const TASK: &str = "scan";

/// How many bytes of a file are looked at to tell text from binary: a
/// NUL among them, as git decides.
const SNIFF: usize = 8000;

/// The largest text file whose lines are read, in bytes (500 KiB): a
/// larger one has its path read and its lines skipped, and the row
/// names it.
const MOST: usize = 500 << 10;

/// The longest excerpt of a match a finding shows.
const EXCERPT: usize = 80;

/// The standard output of `git ARGS` in `root`, when it succeeds.
fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = crate::git::command(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn text(root: &Path, args: &[&str]) -> Option<String> {
    git(root, args).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(12)]
}

/// Whether a line is one of the scan's own declarations in a map
/// document: a `deny` token or a `pattern`, which would match itself.
fn declares(path: &str, line: &str) -> bool {
    let document = path.starts_with("map/") && path.ends_with(".kdl");
    let line = line.trim_start();
    document && (line.starts_with("deny ") || line.starts_with("pattern "))
}

/// The 0-based lines of a map document that belong to the scan's own
/// declarations: a `deny` or `pattern` line and every line a trailing
/// `\` continues it onto, as a formatter wraps a long one.
fn declaration_lines(path: &str, content: &str) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    let mut continuing = false;
    for (at, line) in content.split('\n').enumerate() {
        let declaring = continuing || declares(path, line);
        if declaring {
            lines.insert(at);
        }
        continuing = declaring && line.trim_end().ends_with('\\');
    }
    lines
}

/// What a run of the scan found and said.
struct Scanner<'a> {
    policy: &'a Policy,
    findings: Vec<Finding>,
    /// The excuses that covered a match, by index.
    used: BTreeSet<usize>,
    /// How many matches each marker excused, by index.
    marked: BTreeMap<usize, usize>,
    matches: usize,
    excused: usize,
}

/// Where in a file a line lies, for the scoped patterns and the
/// markers: the file's reading, the byte the line starts at, and its
/// 1-based number.
type Within<'r> = Option<(&'r Reading, usize, usize)>;

impl Scanner<'_> {
    /// Every rule over one line of text at `place`, said as `at`; a
    /// line of a file is read `within` it, a path or a message whole.
    fn line(
        &mut self,
        text: &str,
        place: Place<'_>,
        at: &dyn Fn() -> String,
        line: Option<u32>,
        within: Within<'_>,
    ) {
        if place.path.is_some_and(|path| declares(path, text)) {
            return;
        }
        let rules: &[Rule] = &self.policy.rules;
        for rule in rules {
            let found = match within {
                Some((reading, offset, _)) => rule.find_in(text, reading, offset),
                None => rule.find(text),
            };
            let Some(found) = found else {
                continue;
            };
            self.matches += 1;
            let marked = within.map(|(reading, _, number)| (reading, number));
            match self.policy.excused_at(rule, place, marked) {
                Some(Excused::Excuse(excuse)) => {
                    self.used.insert(excuse);
                    self.excused += 1;
                    continue;
                }
                Some(Excused::Marker(marker)) => {
                    *self.marked.entry(marker).or_default() += 1;
                    self.excused += 1;
                    continue;
                }
                None => {}
            }
            let message = if rule.local {
                format!(
                    "{}: {} matches (a pattern of map.local/, whose matches are not shown)",
                    at(),
                    rule.label
                )
            } else {
                let mut excerpt: String = found.chars().take(EXCERPT).collect();
                if excerpt.len() < found.len() {
                    excerpt.push('…');
                }
                format!("{}: {} matches \"{excerpt}\"", at(), rule.label)
            };
            let mut finding = Finding::new(TASK, None);
            finding.rule = Some(diagnostics::SCAN_MATCH.code().to_owned());
            finding.severity = run_model::model::Severity::Error;
            finding.message = message;
            finding.path = place.path.map(str::to_owned);
            finding.line = line;
            self.findings.push(finding);
        }
    }
}

/// The tracked files, sorted; `None` outside a git work tree.
fn tracked(root: &Path) -> Option<Vec<String>> {
    let bytes = git(root, &["ls-files", "-z", "--cached"])?;
    let mut paths: Vec<String> = String::from_utf8_lossy(&bytes)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    paths.sort();
    paths.dedup();
    Some(paths)
}

/// The commits of the window, oldest first, or why they cannot all be
/// read: a shallow cut inside the window, or a floor HEAD cannot reach.
fn commits(root: &Path, window: &Window) -> Result<Vec<String>, String> {
    let Some(head) = text(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]) else {
        return Ok(Vec::new());
    };
    let listed = match window {
        Window::From(floor) => {
            let named = format!("{floor}^{{commit}}");
            if text(root, &["rev-parse", "--verify", "--quiet", &named]).is_none() {
                return Err(format!(
                    "the history floor {} is not in this repository: fetch it, or deepen a shallow clone",
                    short(floor)
                ));
            }
            if git(root, &["merge-base", "--is-ancestor", floor, &head]).is_none() {
                return Err(format!(
                    "the history floor {} is not an ancestor of HEAD, so no window runs from it",
                    short(floor)
                ));
            }
            // The floor is the first commit read.
            text(root, &["rev-list", "--reverse", &format!("{floor}..{head}")])
                .map(|later| format!("{floor}\n{later}"))
        }
        Window::Last(count) => text(
            root,
            &["rev-list", "--reverse", &format!("--max-count={count}"), &head],
        ),
    }
    .ok_or_else(|| "git cannot list the commits of the window".to_owned())?;
    let listed: Vec<String> = listed
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if let Some(shallow) = crate::git::shallow(root)
        && let Some(cut) = listed.iter().find(|sha| shallow.cuts(sha))
    {
        return Err(format!(
            "this checkout is shallow and its cut ({}) lies inside the window: the commits behind it cannot be read. Deepen it: git fetch --unshallow",
            short(cut)
        ));
    }
    Ok(listed)
}

/// One commit as the history surface reads it.
struct Commit {
    sha: String,
    message: String,
    merge: bool,
    /// Each file the commit adds lines to or creates: its path and its
    /// added lines with their line numbers. For a merge, the lines its
    /// resolution adds, which none of its parents has.
    files: Vec<(String, Vec<(u32, String)>)>,
}

/// The path of a `+++ ` header line: `None` for `/dev/null`. git quotes
/// a path that holds a quote, a backslash or a control character, with
/// C escapes, octal ones for bytes outside ASCII.
fn header_path(rest: &str) -> Option<String> {
    let rest = rest.trim_end();
    let path = match rest
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
    {
        Some(quoted) => c_unquote(quoted),
        None => rest.to_owned(),
    };
    path.strip_prefix("b/").map(str::to_owned)
}

/// The text of a C-quoted name git writes, its escapes read.
fn c_unquote(quoted: &str) -> String {
    let bytes = quoted.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'\\' || at + 1 >= bytes.len() {
            out.push(bytes[at]);
            at += 1;
            continue;
        }
        let next = bytes[at + 1];
        let octal = bytes
            .get(at + 1..at + 4)
            .filter(|digits| digits.iter().all(|digit| (b'0'..=b'7').contains(digit)));
        if let Some(digits) = octal {
            let value = digits
                .iter()
                .fold(0u32, |value, digit| value * 8 + u32::from(digit - b'0'));
            out.push(u8::try_from(value).unwrap_or(b'?'));
            at += 4;
            continue;
        }
        out.push(match next {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'v' => 11,
            other => other,
        });
        at += 2;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The added lines of a commit's patch (all of a root commit's lines),
/// and the paths it touches. A merge's combined diff has a column per
/// parent: a line is added only where every column holds `+`.
fn added(patch: &str, parents: usize) -> Vec<(String, Vec<(u32, String)>)> {
    let columns = parents.max(1);
    let mut files: Vec<(String, Vec<(u32, String)>)> = Vec::new();
    let mut in_header = false;
    let mut next = 0u32;
    for line in patch.split('\n') {
        if line.starts_with("diff --git ") || line.starts_with("diff --cc ") {
            in_header = true;
            continue;
        }
        if in_header {
            if let Some(rest) = line.strip_prefix("+++ ") {
                if let Some(path) = header_path(rest) {
                    files.push((path, Vec::new()));
                }
                continue;
            }
            if !line.starts_with("@@") {
                continue;
            }
            in_header = false;
        }
        if line.starts_with("@@") {
            next = line
                .trim_start_matches('@')
                .split(' ')
                .find_map(|part| part.strip_prefix('+'))
                .and_then(|range| range.split(',').next())
                .and_then(|start| start.parse().ok())
                .unwrap_or(1);
            continue;
        }
        let Some((marks, content)) = line.split_at_checked(columns) else {
            continue;
        };
        if marks.contains('-') || !marks.chars().all(|mark| mark == '+' || mark == ' ') {
            continue;
        }
        if marks.chars().all(|mark| mark == '+')
            && let Some((_, lines)) = files.last_mut()
        {
            lines.push((next, content.to_owned()));
        }
        next += 1;
    }
    files
}

/// The commits of `listed`, read with one `git show` each: the message,
/// whether it is a merge, and what it adds: a merge's combined diff,
/// whose added lines are its resolution's.
fn read_commit(root: &Path, sha: &str) -> Option<Commit> {
    let parents = text(root, &["rev-list", "--parents", "-n", "1", sha])?;
    let parents = parents.split(' ').count().saturating_sub(1);
    let merge = parents > 1;
    let message = git(root, &["log", "-1", "--format=%B", sha])?;
    let message = String::from_utf8_lossy(&message).trim_end().to_owned();
    let patch = git(
        root,
        &[
            // What is read is fixed here, never by the user's config: the
            // a/ and b/ prefixes the headers are read by, and a root
            // commit's diff, which log.showRoot=false would leave out.
            "-c",
            "core.quotePath=false",
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
            "-c",
            "log.showRoot=true",
            "show",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--format=",
            if merge { "--cc" } else { "--patch" },
            "--unified=0",
            "--no-renames",
            "--no-ext-diff",
            "--no-color",
            "--no-textconv",
            sha,
        ],
    )?;
    Some(Commit {
        sha: sha.to_owned(),
        message,
        merge,
        files: added(&String::from_utf8_lossy(&patch), parents),
    })
}

/// The file at `path` as commit `sha` holds it, read as the policy
/// reads it; the line alone where git cannot show it.
fn reading_at(root: &Path, sha: &str, path: &str, line: &str, policy: &Policy) -> Reading {
    match git(root, &["show", &format!("{sha}:{path}")]) {
        Some(bytes) => Reading::new(path, &String::from_utf8_lossy(&bytes), policy),
        None => Reading::new(path, line, policy),
    }
}

/// The window as the task's row and the summary say it.
fn window_shown(window: &Window, declared: bool) -> String {
    match (window, declared) {
        (Window::From(floor), _) => format!("from {}", short(floor)),
        (Window::Last(count), true) => format!("last {count}"),
        (Window::Last(count), false) => format!("last {count} (the default)"),
    }
}

/// The task over the whole repository; `None` when the map declares no
/// scan. Every excuse in force is said on standard error, on every run.
pub(crate) fn task(world: &World) -> Option<(TaskRecord, Vec<Finding>)> {
    let policy = run_model::scan::policy(&world.mapped.declared)?;
    let started = std::time::Instant::now();
    let root = &world.root;
    let mut scanner = Scanner {
        policy: &policy,
        findings: Vec::new(),
        used: BTreeSet::new(),
        marked: BTreeMap::new(),
        matches: 0,
        excused: 0,
    };
    let lexes = policy.lexes();
    let mut record = record();
    let Some(paths) = tracked(root) else {
        record.status = TaskStatus::Error;
        record.cause = Some(Cause::Incomplete);
        record.detail = Some(
            "not scanned: this is no git work tree, and the scan reads what git tracks".to_owned(),
        );
        say_excuses(world, &policy, &scanner.marked);
        return Some((record, Vec::new()));
    };

    // The tree: each tracked path, and each line of each text file as
    // the work tree holds it.
    let mut binary = 0;
    let mut large: Vec<&str> = Vec::new();
    // Each tracked file's digest, and the lines a text file holds: an
    // acceptance of the file covers the commits that added them.
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    let mut held: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in &paths {
        let mut bytes = Vec::new();
        let read =
            std::fs::File::open(root.join(path)).and_then(|mut file| file.read_to_end(&mut bytes));
        let digest = read.is_ok().then(|| hex(&Sha256::digest(&bytes)));
        let place = Place {
            path: Some(path),
            sha256: digest.as_deref(),
            commit: None,
            held: true,
        };
        scanner.line(path, place, &|| format!("tracked path {path}"), None, None);
        if let Some(digest) = &digest {
            digests.insert(path.clone(), digest.clone());
        }
        if read.is_err() {
            continue;
        }
        if bytes[..bytes.len().min(SNIFF)].contains(&0) {
            binary += 1;
            continue;
        }
        if bytes.len() > MOST {
            large.push(path);
            continue;
        }
        let content = String::from_utf8_lossy(&bytes);
        let reading = lexes.then(|| Reading::new(path, &content, &policy));
        let declared = declaration_lines(path, &content);
        let mut offset = 0;
        for (at, line) in content.split('\n').enumerate() {
            if declared.contains(&at) {
                offset += line.len() + 1;
                continue;
            }
            let number = u32::try_from(at + 1).unwrap_or(u32::MAX);
            let within = reading.as_ref().map(|reading| (reading, offset, at + 1));
            scanner.line(
                line,
                place,
                &|| format!("{path}:{number}"),
                Some(number),
                within,
            );
            offset += line.len() + 1;
        }
        held.insert(
            path.clone(),
            content.split('\n').map(str::to_owned).collect(),
        );
    }

    // The history: the commits of the window.
    let declared_window = policy.window_site.is_some();
    let shown_window = window_shown(&policy.window, declared_window);
    let mut inconclusive = None;
    let mut read = 0;
    let mut merges = 0;
    let mut in_window: BTreeSet<String> = BTreeSet::new();
    let mut span = String::new();
    match commits(root, &policy.window) {
        Err(why) => inconclusive = Some(why),
        Ok(listed) => {
            if let (Some(oldest), Some(newest)) = (listed.first(), listed.last()) {
                span = format!(": {}..{}", short(oldest), short(newest));
            }
            for sha in &listed {
                let Some(commit) = read_commit(root, sha) else {
                    inconclusive = Some(format!("git cannot read commit {}", short(sha)));
                    break;
                };
                read += 1;
                in_window.insert(commit.sha.clone());
                if commit.merge {
                    merges += 1;
                }
                let sha = commit.sha.as_str();
                for (at, line) in commit.message.split('\n').enumerate() {
                    let number = at + 1;
                    let place = Place {
                        path: None,
                        sha256: None,
                        commit: Some(sha),
                        held: false,
                    };
                    scanner.line(
                        line,
                        place,
                        &|| format!("commit {} message line {number}", short(sha)),
                        None,
                        None,
                    );
                }
                for (path, lines) in &commit.files {
                    let place = Place {
                        path: Some(path),
                        sha256: digests.get(path).map(String::as_str),
                        commit: Some(sha),
                        held: digests.contains_key(path),
                    };
                    scanner.line(
                        path,
                        place,
                        &|| format!("commit {} path {path}", short(sha)),
                        None,
                        None,
                    );
                    let now = held.get(path);
                    // The file as the commit holds it is read only where
                    // a pattern matches a line it adds.
                    let mut reading: Option<Reading> = None;
                    // A map document's declarations, as the commit holds
                    // it, never match themselves.
                    let declared = if declares(path, "pattern ") {
                        text(root, &["show", &format!("{sha}:{path}")])
                            .map(|content| declaration_lines(path, &content))
                            .unwrap_or_default()
                    } else {
                        BTreeSet::new()
                    };
                    for (number, line) in lines {
                        if declared.contains(&(*number as usize).saturating_sub(1)) {
                            continue;
                        }
                        let place = Place {
                            held: now.is_some_and(|lines| lines.contains(line)),
                            ..place
                        };
                        let matched =
                            lexes && policy.rules.iter().any(|rule| rule.find(line).is_some());
                        if matched && reading.is_none() {
                            reading = Some(reading_at(root, sha, path, line, &policy));
                        }
                        let within = reading.as_ref().filter(|_| matched).map(|reading| {
                            let at = *number as usize;
                            match reading.start(at) {
                                Some(offset) => (reading, offset, at),
                                None => (reading, 0, 1),
                            }
                        });
                        scanner.line(
                            line,
                            place,
                            &|| format!("commit {} adds {path}:{number}", short(sha)),
                            None,
                            within,
                        );
                    }
                }
            }
        }
    }

    // An acceptance that excused nothing is stale; one whose file is not
    // what it was pinned to, or whose commit lies outside the window,
    // says so.
    for (at, excuse) in policy.excuses.iter().enumerate() {
        if scanner.used.contains(&at) || excuse.form() != "accept" {
            continue;
        }
        let why = match &excuse.target {
            Target::File { path, sha256 } => match digests.get(path) {
                None => format!("{path} is no tracked file"),
                Some(now) if now != sha256 => format!(
                    "{path} is not the content it was accepted for: its bytes hash to {now}"
                ),
                Some(_) => format!("{} matches nothing in {path}", excuse.label),
            },
            Target::Commit(sha) if !in_window.contains(sha) && inconclusive.is_none() => format!(
                "commit {} is not in the window ({shown_window})",
                short(sha)
            ),
            // What the window could not read cannot be called stale.
            Target::Commit(_) if inconclusive.is_some() => continue,
            Target::Commit(sha) => format!(
                "{} matches nothing in the message or the added lines of commit {}",
                excuse.label,
                short(sha)
            ),
            _ => continue,
        };
        let mut finding = Finding::new(TASK, None);
        finding.rule = Some(diagnostics::SCAN_STALE.code().to_owned());
        finding.severity = run_model::model::Severity::Error;
        finding.message = format!(
            "accept {} {} excuses nothing: {why}",
            excuse.label,
            excuse.shown()
        );
        finding.path = Some(crate::paths::shown(root, Path::new(excuse.site.path())));
        finding.line = excuse.site.position().map(|(line, _)| line);
        scanner.findings.push(finding);
    }
    say_excuses(world, &policy, &scanner.marked);

    let mut detail = format!(
        "{} tracked file(s), {read} commit(s) of the window ({shown_window}){span}; {} match(es), {} excused",
        paths.len(),
        scanner.matches,
        scanner.excused
    );
    if binary > 0 {
        detail.push_str(&format!("; {binary} binary file(s) not read"));
    }
    // Each skipped file is named: a gate says what it did not read.
    for path in &large {
        eprintln!("note: scan: {path} is over 500 KiB: its path is read, its lines are not");
    }
    if !large.is_empty() {
        detail.push_str(&format!(
            "; {} text file(s) over 500 KiB not read",
            large.len()
        ));
    }
    if merges > 0 {
        detail.push_str(&format!("; {merges} merge(s): message and resolution"));
    }
    record.findings = scanner.findings.len() as u64;
    if let Some(why) = inconclusive {
        record.status = TaskStatus::Error;
        record.cause = Some(Cause::Incomplete);
        detail = format!("history not scanned: {why}; {detail}");
    } else if !scanner.findings.is_empty() {
        record.status = TaskStatus::Findings;
    }
    record.failed = !scanner.findings.is_empty();
    record.detail = Some(detail);
    record.seconds = started.elapsed().as_secs_f64();
    Some((record, scanner.findings))
}

/// What the patterns in effect find in a commit message not yet
/// committed: each line, as the history reads a commit's. A disable
/// everywhere excuses a match; one for some paths, or an acceptance,
/// cannot, as the message has no path and no commit yet.
pub(crate) fn message(policy: &Policy, message: &str) -> Vec<run_model::commits::Problem> {
    let mut scanner = Scanner {
        policy,
        findings: Vec::new(),
        used: BTreeSet::new(),
        marked: BTreeMap::new(),
        matches: 0,
        excused: 0,
    };
    for (at, line) in message.split('\n').enumerate() {
        let number = at + 1;
        scanner.line(
            line,
            Place::default(),
            &|| format!("commit message line {number}"),
            None,
            None,
        );
    }
    scanner
        .findings
        .into_iter()
        .map(|finding| run_model::commits::Problem {
            code: &diagnostics::SCAN_MATCH,
            message: finding.message,
        })
        .collect()
}

/// What the patterns in effect find in what is staged: each staged
/// path, and each line of each staged text file as the index holds it,
/// excused as the tree's are (an acceptance by the SHA-256 of the
/// staged bytes). Each match is said on standard error; how many there
/// were. `None` when the map declares no scan.
pub(crate) fn staged(world: &World, paths: &[String]) -> Option<usize> {
    let policy = run_model::scan::policy(&world.mapped.declared)?;
    let root = &world.root;
    let mut scanner = Scanner {
        policy: &policy,
        findings: Vec::new(),
        used: BTreeSet::new(),
        marked: BTreeMap::new(),
        matches: 0,
        excused: 0,
    };
    let lexes = policy.lexes();
    let blobs = staged_blobs(root, paths);
    for (path, bytes) in &blobs {
        let digest = hex(&Sha256::digest(bytes));
        let place = Place {
            path: Some(path),
            sha256: Some(&digest),
            commit: None,
            held: true,
        };
        scanner.line(path, place, &|| format!("staged path {path}"), None, None);
        if bytes[..bytes.len().min(SNIFF)].contains(&0) || bytes.len() > MOST {
            continue;
        }
        let content = String::from_utf8_lossy(bytes);
        let reading = lexes.then(|| Reading::new(path, &content, &policy));
        let declared = declaration_lines(path, &content);
        let mut offset = 0;
        for (at, line) in content.split('\n').enumerate() {
            if declared.contains(&at) {
                offset += line.len() + 1;
                continue;
            }
            let number = u32::try_from(at + 1).unwrap_or(u32::MAX);
            let within = reading.as_ref().map(|reading| (reading, offset, at + 1));
            scanner.line(
                line,
                place,
                &|| format!("staged {path}:{number}"),
                Some(number),
                within,
            );
            offset += line.len() + 1;
        }
    }
    for finding in &scanner.findings {
        let at = match (&finding.path, finding.line) {
            (Some(path), Some(line)) => format!("{path}:{line}"),
            (Some(path), None) => path.clone(),
            _ => "the index".to_owned(),
        };
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::SCAN_MATCH,
                &finding.message,
                &at,
                None
            )
        );
    }
    if scanner.findings.is_empty() {
        eprintln!(
            "hook checks: scan: {} staged file(s), no match{}",
            blobs.len(),
            if scanner.excused > 0 {
                format!(" but {} excused", scanner.excused)
            } else {
                String::new()
            }
        );
    }
    Some(scanner.findings.len())
}

/// The staged bytes of each of `paths` the index holds as a file, read
/// with one `git cat-file --batch`; a path staged for deletion, or that
/// the index holds as a link or a submodule, has none.
fn staged_blobs(root: &Path, paths: &[String]) -> Vec<(String, Vec<u8>)> {
    use std::io::{BufRead as _, Write as _};
    let Some(listed) = git(root, &["ls-files", "-z", "--stage", "--"]) else {
        return Vec::new();
    };
    // Each staged file at stage 0 (a conflicted one has none), regular
    // or executable, with its object.
    let mut objects: BTreeMap<String, String> = BTreeMap::new();
    for entry in String::from_utf8_lossy(&listed).split('\0') {
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let fields: Vec<&str> = meta.split(' ').collect();
        if let [mode, object, "0"] = fields.as_slice()
            && (*mode == "100644" || *mode == "100755")
        {
            objects.insert(path.to_owned(), (*object).to_owned());
        }
    }
    let wanted: Vec<(String, String)> = paths
        .iter()
        .filter_map(|path| {
            objects
                .get(path)
                .map(|object| (path.clone(), object.clone()))
        })
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let Ok(mut child) = crate::git::command(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let input: String = wanted
        .iter()
        .map(|(_, object)| format!("{object}\n"))
        .collect();
    let writer = child.stdin.take().map(|mut stdin| {
        std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        })
    });
    let mut found = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let mut reader = std::io::BufReader::new(stdout);
        for (path, _) in &wanted {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                break;
            }
            let fields: Vec<&str> = header.trim_end().split(' ').collect();
            let Some(size) = fields.get(2).and_then(|size| size.parse::<usize>().ok()) else {
                continue;
            };
            let mut bytes = vec![0; size + 1];
            if reader.read_exact(&mut bytes).is_err() {
                break;
            }
            bytes.truncate(size);
            found.push((path.clone(), bytes));
        }
    }
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let _ = child.wait();
    found
}

/// Every disable, acceptance and marker in force, with its reason: one
/// line, at the first one's place, for the excuses of one target and
/// reason, so a set turned off for one corpus is said once; a marker
/// with the matches it excused.
fn say_excuses(world: &World, policy: &Policy, marked: &BTreeMap<usize, usize>) {
    let mut groups: Vec<(&Excuse, String, Vec<&str>)> = Vec::new();
    for excuse in &policy.excuses {
        let shown = excuse.shown();
        let same = groups.iter_mut().find(|(first, first_shown, _)| {
            first.form() == excuse.form() && *first_shown == shown && first.reason == excuse.reason
        });
        match same {
            Some((_, _, labels)) => labels.push(&excuse.label),
            None => groups.push((excuse, shown, vec![&excuse.label])),
        }
    }
    for (excuse, shown, labels) in groups {
        let at = crate::paths::shown(&world.root, Path::new(excuse.site.path()));
        let at = match excuse.site.position() {
            Some((line, column)) => format!("{at}:{line}:{column}"),
            None => at,
        };
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Info,
                &diagnostics::SCAN_EXCUSED,
                &format!(
                    "{} {} {}: {}",
                    excuse.form(),
                    labels.join(", "),
                    shown,
                    excuse.reason
                ),
                &at,
                None,
            )
        );
    }
    for (index, marker) in policy.markers.iter().enumerate() {
        let at = crate::paths::shown(&world.root, Path::new(marker.site.path()));
        let at = match marker.site.position() {
            Some((line, column)) => format!("{at}:{line}:{column}"),
            None => at,
        };
        let count = marked.get(&index).copied().unwrap_or(0);
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Info,
                &diagnostics::SCAN_EXCUSED,
                &format!(
                    "marker {} \"{}\": {}; {count} match(es) on its lines",
                    marker.labels.join(", "),
                    marker.text,
                    marker.reason
                ),
                &at,
                None,
            )
        );
    }
}

fn record() -> TaskRecord {
    record_named(TASK)
}

/// A clean record of the built-in task `task`, for its run to fill.
pub(super) fn record_named(task: &str) -> TaskRecord {
    TaskRecord {
        id: task.to_owned(),
        action: task.to_owned(),
        form: "check".to_owned(),
        status: TaskStatus::Clean,
        cause: None,
        detail: None,
        exit: None,
        members: Vec::new(),
        widened: false,
        blocked: Vec::new(),
        findings: 0,
        tests: TestCounts::default(),
        changed: Vec::new(),
        seconds: 0.0,
        argv: Vec::new(),
        provenance: run_model::record::Provenance::default(),
        output: None,
        failed: false,
        below_threshold: false,
        partial: false,
        work: Vec::new(),
        env: None,
        suite: None,
        cases: Vec::new(),
        case_counts: Default::default(),
        started: 0,
        case_errors: Vec::new(),
        said: Default::default(),
        acceptances: Vec::new(),
        alone: None,
        expect_key: None,
        expected: None,
        store: None,
    }
}
