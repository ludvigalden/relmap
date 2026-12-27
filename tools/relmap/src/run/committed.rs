//! The `committed-tests` task of `relmap check` and the hook's check
//! duty: test code the change adds to tracked files, and tracked files
//! git ignores. Static text only; earlier content via `git cat-file`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use diagnostics::{Code, Level};
use run_model::committed::{self, Exception, Mode, Subject, Verdict};
use run_model::glob::{Glob, under};
use run_model::model::ActionKind;
use run_model::work::WorkSpec;

use super::World;
use super::commits::Merged;

/// The name of the task, and of the action its findings carry.
pub(crate) const TASK: &str = "committed-tests";

/// The most of one file read for the test names it declares.
const TEXT_LIMIT: usize = 4 << 20;

/// What a run asks of the rule.
pub(crate) enum Change<'a> {
    /// The pre-commit hook: what is staged, against `HEAD`.
    Staged,
    /// `relmap check`: what changed between the base and `HEAD`, what
    /// is not committed, and what git does not know yet, without what
    /// a merge of the default branch brought in.
    Tree {
        base: Option<&'a str>,
        merged: Option<&'a Merged>,
    },
}

/// One thing the rule reports, at a path.
pub(crate) struct Problem {
    pub(crate) code: &'static Code,
    pub(crate) message: String,
    pub(crate) path: String,
}

impl Problem {
    pub(crate) fn render(&self, level: Level) -> String {
        diagnostics::render(level, self.code, &self.message, &self.path, None)
    }
}

/// What the rule found.
#[derive(Default)]
pub(crate) struct Report {
    /// What fails the run.
    pub(crate) errors: Vec<Problem>,
    /// What is said and fails nothing.
    pub(crate) warnings: Vec<Problem>,
    /// The summary lines, each starting with the task's name.
    pub(crate) lines: Vec<String>,
    /// The task's row; `None` where nothing was looked at.
    pub(crate) detail: Option<String>,
}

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

/// The NUL-separated records of a listing.
fn records(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split('\0')
        .filter(|record| !record.is_empty())
        .map(str::to_owned)
        .collect()
}

/// One line of output, trimmed; `None` when git fails or says nothing.
fn line(root: &Path, args: &[&str]) -> Option<String> {
    let text = String::from_utf8_lossy(&git(root, args)?).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// How a path of the change came to be.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    /// The change makes the file.
    Created,
    /// The file was there, and its content changed.
    Edited,
    /// The file was there under another name; `edited` when its content
    /// changed too.
    Renamed { from: String, edited: bool },
    /// The file is tracked and nothing says what it was before.
    Unknown,
}

/// What the change is measured against.
enum Basis {
    /// The index against `HEAD`.
    Staged,
    /// The work tree against a commit: the merge base of the base and
    /// `HEAD`.
    Since { commit: String, shown: String },
    /// The work tree against `HEAD`: no base is known.
    Uncommitted,
    /// A base was named and cannot be read.
    Unreadable(String),
}

impl Basis {
    /// The revision earlier content is read from.
    fn revision(&self) -> &str {
        match self {
            Basis::Since { commit, .. } => commit,
            _ => "HEAD",
        }
    }
}

/// The entries of `git diff --name-status -z`: deletions left out.
fn name_status(bytes: &[u8]) -> BTreeMap<String, Origin> {
    let fields = records(bytes);
    let mut entries = BTreeMap::new();
    let mut at = 0;
    while at < fields.len() {
        let status = fields[at].as_str();
        let paired = status.starts_with('R') || status.starts_with('C');
        let Some(path) = fields.get(at + if paired { 2 } else { 1 }) else {
            break;
        };
        let origin = match status.chars().next() {
            Some('A') => Some(Origin::Created),
            // A copy is a new file whose content happens to exist.
            Some('C') => Some(Origin::Created),
            Some('R') => Some(Origin::Renamed {
                from: fields[at + 1].clone(),
                edited: status != "R100",
            }),
            Some('D') => None,
            _ => Some(Origin::Edited),
        };
        if let Some(origin) = origin {
            entries.insert(path.clone(), origin);
        }
        at += if paired { 3 } else { 2 };
    }
    entries
}

/// What the files of a change were on the default branch merged in: a
/// test it holds is not the branch's, whatever the base says.
struct Theirs<'a> {
    commit: &'a str,
    /// Where the base and that commit parted, and how the base differs
    /// from it.
    fork: Option<(String, BTreeMap<String, Origin>)>,
    /// How the work tree differs from that commit.
    entries: BTreeMap<String, Origin>,
}

impl<'a> Theirs<'a> {
    fn of(root: &Path, commit: &'a str, base: &str) -> Option<Theirs<'a>> {
        let since =
            |from: &[&str]| git(root, &[&DIFF[..], from].concat()).map(|bytes| name_status(&bytes));
        Some(Theirs {
            commit,
            fork: line(root, &["merge-base", base, commit]).and_then(|fork| {
                let entries = since(&[&fork, base])?;
                Some((fork, entries))
            }),
            entries: since(&[commit])?,
        })
    }

    /// Whether the change makes the file, seen from the default branch.
    fn lacks(&self, path: &str) -> bool {
        matches!(
            self.entries.get(path),
            Some(Origin::Created | Origin::Renamed { .. } | Origin::Unknown)
        )
    }
}

/// Where a file was before the entries' change, which may have renamed
/// it; none for one they make.
fn earlier_path<'p>(entries: &'p BTreeMap<String, Origin>, path: &'p str) -> Option<&'p str> {
    match entries.get(path) {
        Some(Origin::Created | Origin::Unknown) => None,
        Some(Origin::Renamed { from, .. }) => Some(from),
        Some(Origin::Edited) | None => Some(path),
    }
}

const DIFF: [&str; 5] = ["diff", "--name-status", "-z", "-M", "--relative"];

/// The basis of a run and the paths of its change, from the root.
fn change_of(
    root: &Path,
    change: &Change<'_>,
    tracked: &[String],
) -> (Basis, BTreeMap<String, Origin>) {
    let head = line(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
    let everything = |origin: Origin| -> BTreeMap<String, Origin> {
        tracked
            .iter()
            .map(|path| (path.clone(), origin.clone()))
            .collect()
    };
    let (basis, mut entries) = match change {
        Change::Staged => {
            let mut args = DIFF.to_vec();
            args.push("--cached");
            let entries = git(root, &args)
                .map(|bytes| name_status(&bytes))
                .unwrap_or_default();
            return (Basis::Staged, entries);
        }
        Change::Tree {
            base: Some(base),
            merged,
        } => {
            let named = format!("{base}^{{commit}}");
            match line(root, &["rev-parse", "--verify", "--quiet", &named]) {
                Some(commit) if head.is_some() => {
                    // What the branch did since it left the base, not
                    // what the base did since.
                    let commit = line(root, &["merge-base", &commit, "HEAD"]).unwrap_or(commit);
                    let mut args = DIFF.to_vec();
                    args.push(&commit);
                    match git(root, &args) {
                        Some(bytes) => {
                            let shown = commit[..commit.len().min(12)].to_owned();
                            let mut entries = name_status(&bytes);
                            if let Some(merged) = merged {
                                entries.retain(|path, _| !merged.paths.contains(path));
                            }
                            (Basis::Since { commit, shown }, entries)
                        }
                        None => (
                            Basis::Unreadable((*base).to_owned()),
                            everything(Origin::Unknown),
                        ),
                    }
                }
                _ => (
                    Basis::Unreadable((*base).to_owned()),
                    everything(Origin::Unknown),
                ),
            }
        }
        Change::Tree { base: None, .. } => {
            let entries = if head.is_some() {
                let mut args = DIFF.to_vec();
                args.push("HEAD");
                git(root, &args)
                    .map(|bytes| name_status(&bytes))
                    .unwrap_or_default()
            } else {
                // Before the first commit everything tracked is new.
                everything(Origin::Created)
            };
            (Basis::Uncommitted, entries)
        }
    };
    // What git does not track yet and does not ignore is one `git add`
    // from a commit: a new file of the change.
    if let Some(bytes) = git(root, &["ls-files", "-z", "-o", "--exclude-standard"]) {
        for path in records(&bytes) {
            entries.entry(path).or_insert(Origin::Created);
        }
    }
    (basis, entries)
}

/// The one `git cat-file --batch` of a run, started on first use.
struct Blobs<'a> {
    root: &'a Path,
    process: Option<(Child, ChildStdin, BufReader<ChildStdout>)>,
    /// Whether the process could not be started or stopped answering.
    broken: bool,
    /// How many earlier contents were read.
    earlier: usize,
}

impl<'a> Blobs<'a> {
    fn new(root: &'a Path) -> Blobs<'a> {
        Blobs {
            root,
            process: None,
            broken: false,
            earlier: 0,
        }
    }

    /// The text of the blob `REVISION:./PATH` (the index when the
    /// revision is empty), or why it cannot be read.
    fn text(&mut self, revision: &str, path: &str) -> Result<String, String> {
        if path.contains('\n') {
            return Err("its name holds a line break".to_owned());
        }
        if self.broken {
            return Err("git cat-file --batch does not answer".to_owned());
        }
        if self.process.is_none() {
            let spawned = crate::git::command(self.root)
                .args(["cat-file", "--batch"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            match spawned {
                Ok(mut child) => match (child.stdin.take(), child.stdout.take()) {
                    (Some(stdin), Some(stdout)) => {
                        self.process = Some((child, stdin, BufReader::new(stdout)));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                },
                Err(error) => {
                    self.broken = true;
                    return Err(format!("git cannot be run ({error})"));
                }
            }
        }
        let Some((_, stdin, stdout)) = self.process.as_mut() else {
            self.broken = true;
            return Err("git cat-file --batch does not answer".to_owned());
        };
        let asked = writeln!(stdin, "{revision}:./{path}").and_then(|()| stdin.flush());
        let mut header = String::new();
        if asked.is_err() || stdout.read_line(&mut header).unwrap_or(0) == 0 {
            self.broken = true;
            return Err("git cat-file --batch does not answer".to_owned());
        }
        let header = header.trim_end();
        let mut fields = header.rsplitn(3, ' ');
        let (size, kind) = (fields.next(), fields.next());
        let Some(size) = size.and_then(|size| size.parse::<usize>().ok()) else {
            return Err(if revision.is_empty() {
                "it is not in the index".to_owned()
            } else {
                format!(
                    "{revision} does not hold it, or its objects are not in this repository (a shallow clone)"
                )
            });
        };
        // The whole object is taken off the pipe, its end of line too;
        // only the head of a very large one is kept.
        let mut bytes = vec![0; size];
        let mut end = [0; 1];
        if stdout.read_exact(&mut bytes).is_err() || stdout.read_exact(&mut end).is_err() {
            self.broken = true;
            return Err("git cat-file --batch does not answer".to_owned());
        }
        if kind != Some("blob") {
            return Err("it was no file there".to_owned());
        }
        bytes.truncate(TEXT_LIMIT);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The earlier content of a file, counted.
    fn earlier(&mut self, revision: &str, path: &str) -> Result<String, String> {
        let text = self.text(revision, path)?;
        self.earlier += 1;
        Ok(text)
    }
}

impl Drop for Blobs<'_> {
    fn drop(&mut self) {
        if let Some((mut child, stdin, _)) = self.process.take() {
            drop(stdin);
            let _ = child.wait();
        }
    }
}

/// The head of the work tree's file at `path`, as text.
fn read_text(root: &Path, path: &str) -> String {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(root.join(path))
        .and_then(|file| file.take(TEXT_LIMIT as u64).read_to_end(&mut bytes));
    match read {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// What the map makes of the tree for the rule: the work blocks whose
/// `test-names` find tests, the exceptions in force, and what is no
/// test code by construction.
struct Rule<'a> {
    world: &'a World,
    specs: Vec<&'a WorkSpec>,
    exceptions: Vec<Exception>,
    /// The roots of every suite: cases, their data and their goldens.
    suite_roots: Vec<&'a str>,
    /// What suites declare their cases use.
    suite_uses: Vec<Glob>,
    /// The requested paths; empty for the whole repository.
    scope: &'a [String],
    /// Each path a symbolic link of the change or the tree shows a file
    /// of the map at, with that file's path.
    links: BTreeMap<String, String>,
    /// Each such link, with the paths it shows: itself, or what lies
    /// under the directory it names.
    shown: BTreeMap<String, Vec<String>>,
}

impl<'a> Rule<'a> {
    fn new(world: &'a World, scope: &'a [String]) -> Rule<'a> {
        // A repository that disables its language's test action
        // because it holds no test is checked all the same: the
        // expressions are the library's, whatever the map runs.
        let specs = world
            .decls
            .actions
            .values()
            .filter(|resolved| resolved.action.kind == ActionKind::Test)
            .filter_map(|resolved| resolved.action.work.as_ref())
            .collect();
        let suites = world.mapped.tests.suites.values();
        let suite_roots = suites
            .clone()
            .flat_map(|suite| suite.roots.iter().map(String::as_str))
            .collect();
        let suite_uses = suites
            .flat_map(|suite| {
                suite
                    .uses
                    .iter()
                    .chain(suite.relates.iter().flat_map(|relate| relate.uses.iter()))
            })
            .map(|pattern| Glob::new(pattern))
            .collect();
        Rule {
            world,
            specs,
            exceptions: committed::exceptions(&world.mapped.declared),
            suite_roots,
            suite_uses,
            scope,
            links: BTreeMap::new(),
            shown: BTreeMap::new(),
        }
    }

    /// Read the symbolic links among `paths` that lie in the map and
    /// resolve inside the repository to a file of the map, or to a
    /// directory holding some. Any other link is no file the rule reads.
    fn read_links<'p>(&mut self, paths: impl IntoIterator<Item = &'p String>) {
        let mapped = &self.world.mapped;
        let Ok(root) = self.world.root.canonicalize() else {
            return;
        };
        for path in paths {
            if mapped.index.file(path).is_some() || !self.placed(path) {
                continue;
            }
            let on_disk = self.world.root.join(path);
            let linked =
                std::fs::symlink_metadata(&on_disk).is_ok_and(|meta| meta.file_type().is_symlink());
            let Some(target) = linked
                .then(|| on_disk.canonicalize().ok())
                .flatten()
                .and_then(|real| Some(real.strip_prefix(&root).ok()?.to_str()?.replace('\\', "/")))
            else {
                continue;
            };
            let mut shown = Vec::new();
            if mapped.index.file(&target).is_some() {
                shown.push((path.clone(), target));
            } else {
                for file in mapped.index.files() {
                    if let Some(rest) = file.path.strip_prefix(&format!("{target}/")) {
                        shown.push((format!("{path}/{rest}"), file.path.clone()));
                    }
                }
            }
            for (at, file) in &shown {
                self.links.insert(at.clone(), file.clone());
            }
            if !shown.is_empty() {
                self.shown
                    .insert(path.clone(), shown.into_iter().map(|(at, _)| at).collect());
            }
        }
    }

    /// Whether the map holds `path`: in an area, neither excluded nor
    /// declared untracked.
    fn placed(&self, path: &str) -> bool {
        let mapped = &self.world.mapped;
        mapped.index.in_area(path)
            && matches!(
                map_model::status(&mapped.model, path),
                map_model::FileClass::Placed
            )
    }

    /// The paths the rule reads for `path`: those a link shows, else
    /// the path itself.
    fn reads<'p>(&'p self, path: &'p String) -> Vec<&'p String> {
        match self.shown.get(path) {
            Some(shown) => shown.iter().collect(),
            None => vec![path],
        }
    }

    /// The file whose text `path` holds: what a link shows there.
    fn text_path<'p>(&'p self, path: &'p str) -> &'p str {
        self.links.get(path).map_or(path, String::as_str)
    }

    fn in_scope(&self, path: &str) -> bool {
        self.scope.is_empty() || self.scope.iter().any(|asked| under(path, asked))
    }

    /// The file as the rule reads it; `None` for one that is no test
    /// code by construction: outside the map, fixture data, or in a
    /// suite's roots or declared scope.
    fn subject<'p>(&'p self, path: &'p str) -> Option<Subject<'p>> {
        let mapped = &self.world.mapped;
        if self.suite_roots.iter().any(|root| under(path, root))
            || self.suite_uses.iter().any(|glob| glob.matches(path))
        {
            return None;
        }
        // A link is read as the file it shows, where it shows it.
        if let Some(target) = self.links.get(path) {
            let fixture = mapped
                .index
                .areas()
                .any(|(root, fixture)| fixture && under(path, root));
            if fixture {
                return None;
            }
            let mut subject = Subject::of(&mapped.index, &mapped.catalog, target)?;
            subject.path = path;
            return Some(subject);
        }
        if mapped.index.file(path)?.fixture {
            return None;
        }
        Subject::of(&mapped.index, &mapped.catalog, path)
    }

    /// How a file of test code is named in a finding, and the link it
    /// is read through.
    fn held(&self, subject: &Subject<'_>, names: &[String]) -> String {
        let held = held(subject, names);
        match self.links.get(subject.path) {
            Some(target) => format!("{held}, through a link to {target}"),
            None => held,
        }
    }

    /// The languages whose test files lie here unread: an unclassified
    /// file among `paths` that a test class of a library not in effect
    /// would claim, by that library, unless an exception covers it.
    fn dormant<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p String>,
    ) -> BTreeMap<String, Vec<String>> {
        let mapped = &self.world.mapped;
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in paths {
            let Some(file) = mapped.index.file(path) else {
                continue;
            };
            if file.class.is_some()
                || file.fixture
                || !self.in_scope(path)
                || self.suite_roots.iter().any(|root| under(path, root))
                || self.suite_uses.iter().any(|glob| glob.matches(path))
            {
                continue;
            }
            for language in mapped.catalog.dormant_test_profiles(path) {
                let subject = Subject {
                    path,
                    class: None,
                    tagged: false,
                    language: Some(language),
                    units: file
                        .units
                        .iter()
                        .map(|(kind, root)| (kind.as_str(), root.as_str()))
                        .collect(),
                };
                if !self.excepted(&subject) {
                    found
                        .entry(language.to_owned())
                        .or_default()
                        .push(path.clone());
                }
            }
        }
        found
    }

    fn excepted(&self, subject: &Subject<'_>) -> bool {
        self.exceptions
            .iter()
            .any(|exception| exception.covers(subject))
    }

    /// Whether a tracked file git ignores is fixture data or lies in
    /// what the map excludes: kept on purpose, byte for byte.
    fn keeps_ignored(&self, path: &str) -> bool {
        let mapped = &self.world.mapped;
        mapped
            .index
            .areas()
            .any(|(root, fixture)| fixture && under(path, root))
            || matches!(
                map_model::status(&mapped.model, path),
                map_model::FileClass::Excluded(_)
            )
    }
}

/// How a file of test code is named in a finding.
fn held(subject: &Subject<'_>, names: &[String]) -> String {
    match (names.first(), subject.class) {
        (Some(first), _) if names.len() == 1 => format!("test {first}"),
        (Some(first), _) => format!("test {first} and {} more", names.len() - 1),
        (None, Some(class)) => format!("a file of the test class {class}"),
        (None, None) => "test code".to_owned(),
    }
}

// A finding's message is shown to its first two hundred characters.
const REMEDY: &str =
    "test code is not committed: make it a work test or a suite case, or allow it (tests allow)";

/// The rule over one change. `strict_flag` is `check --strict-tests`:
/// what `strict` would refuse is reported, as warnings. `reported`
/// names the tracked files another task already said git ignores.
/// `None` outside a git work tree, where the map asks for nothing.
pub(crate) fn assess(
    world: &World,
    change: Change<'_>,
    scope: &[String],
    strict_flag: bool,
    reported: &BTreeSet<String>,
) -> Option<Report> {
    let declared = &world.mapped.declared;
    let stated = committed::mode(declared);
    let mode = stated.value;
    let site = stated
        .site
        .as_ref()
        .map(|site| crate::paths::shown(&world.root, Path::new(site.path())));
    let mut report = Report::default();
    if mode == Mode::Allow && !strict_flag {
        report.lines.push(format!(
            "{TASK}: off: policy committed-tests allow ({}); committed test code is not looked for",
            site.as_deref().unwrap_or("map")
        ));
        report.detail = Some("off: policy committed-tests allow".to_owned());
        return Some(report);
    }
    let Some(tracked) = git(&world.root, &["ls-files", "-z", "--cached"]) else {
        // Only a map that asks for the rule is told it did not run.
        if site.is_none() && !strict_flag {
            return None;
        }
        report.lines.push(format!(
            "{TASK}: not checked: this is no git work tree, and the rule reads what git tracks"
        ));
        return Some(report);
    };
    let tracked: Vec<String> = {
        let mut tracked = records(&tracked);
        tracked.sort();
        tracked.dedup();
        tracked
    };
    let mut rule = Rule::new(world, scope);
    let (basis, entries) = change_of(&world.root, &change, &tracked);
    rule.read_links(tracked.iter().chain(entries.keys()));
    let rule = rule;
    let staged = matches!(basis, Basis::Staged);
    let theirs = match &change {
        Change::Tree {
            merged: Some(merged),
            ..
        } => Theirs::of(&world.root, &merged.commit, basis.revision()),
        _ => None,
    };
    let mut blobs = Blobs::new(&world.root);
    // The paths said something about, so nothing is said twice.
    let mut said: BTreeSet<String> = BTreeSet::new();
    // Changed files that hold test code the change did not add.
    let mut earlier: BTreeSet<String> = BTreeSet::new();
    let mut examined = 0;

    // What the file holds as the change leaves it: the index for a
    // commit being made, the work tree otherwise.
    let now_text = |blobs: &mut Blobs<'_>, path: &str| -> String {
        let path = rule.text_path(path);
        if staged {
            blobs
                .text("", path)
                .unwrap_or_else(|_| read_text(&world.root, path))
        } else {
            read_text(&world.root, path)
        }
    };

    // A link the change makes or points elsewhere shows each file anew;
    // one only renamed shows what it showed.
    let changed: Vec<(&String, Origin)> = entries
        .iter()
        .flat_map(|(path, origin)| {
            let linked = rule.shown.contains_key(path);
            let origin = match origin {
                Origin::Edited | Origin::Renamed { edited: true, .. } if linked => Origin::Created,
                origin => origin.clone(),
            };
            rule.reads(path)
                .into_iter()
                .map(move |path| (path, origin.clone()))
        })
        .collect();
    if mode == Mode::Changed {
        for (path, origin) in changed.iter().map(|(path, origin)| (*path, origin)) {
            if !rule.in_scope(path) {
                continue;
            }
            let Some(subject) = rule.subject(path) else {
                continue;
            };
            if rule.excepted(&subject) {
                continue;
            }
            let text = now_text(&mut blobs, path);
            let now = subject.names(&text, rule.specs.iter().copied());
            if !subject.is_test_code(&now) {
                continue;
            }
            examined += 1;
            // The names the default branch, merged in, holds in the file.
            let held = |blobs: &mut Blobs<'_>| {
                let theirs = theirs.as_ref()?;
                let text = blobs
                    .earlier(theirs.commit, earlier_path(&theirs.entries, path)?)
                    .ok()?;
                Some(subject.names(&text, rule.specs.iter().copied()))
            };
            let mut brought = None;
            if *origin == Origin::Created {
                brought = held(&mut blobs);
            }
            let before = match origin {
                Origin::Created if brought.is_some() => Ok(String::new()),
                Origin::Created => {
                    said.insert(path.clone());
                    report.errors.push(Problem {
                        code: &diagnostics::COMMITTED_TEST,
                        message: format!(
                            "{path} is a new file holding {}; {REMEDY}",
                            rule.held(&subject, &now)
                        ),
                        path: path.clone(),
                    });
                    continue;
                }
                Origin::Renamed { edited: false, .. } => {
                    earlier.insert(path.clone());
                    continue;
                }
                Origin::Edited => blobs.earlier(basis.revision(), path),
                Origin::Renamed { from, .. } => blobs.earlier(basis.revision(), from),
                Origin::Unknown => Err(match &basis {
                    Basis::Unreadable(base) => format!(
                        "the base {base} names no commit here: fetch it, or name another --base"
                    ),
                    _ => "nothing says what it was before".to_owned(),
                }),
            };
            match before {
                Ok(old) => {
                    let mut before = subject.names(&old, rule.specs.iter().copied());
                    let mut now = now;
                    let mut verdict = committed::judge(&before, &now);
                    // A name the default branch added since the two parted
                    // is none the change adds, and one it dropped since is
                    // none the change took away.
                    if verdict != Verdict::Earlier
                        && let Some(brought) = brought.or_else(|| held(&mut blobs))
                    {
                        let was = match origin {
                            Origin::Renamed { from, .. } => from,
                            _ => path,
                        };
                        let parted = theirs
                            .as_ref()
                            .and_then(|theirs| theirs.fork.as_ref())
                            .and_then(|(fork, entries)| {
                                blobs.earlier(fork, earlier_path(entries, was)?).ok()
                            })
                            .map(|text| subject.names(&text, rule.specs.iter().copied()))
                            .unwrap_or_default();
                        now.retain(|name| {
                            before.contains(name)
                                || !brought.contains(name)
                                || parted.contains(name)
                        });
                        before.retain(|name| {
                            now.contains(name) || brought.contains(name) || !parted.contains(name)
                        });
                        verdict = committed::judge(&before, &now);
                    }
                    match verdict {
                        Verdict::Earlier => {
                            earlier.insert(path.clone());
                        }
                        Verdict::Renamed(names) => {
                            said.insert(path.clone());
                            report.warnings.push(Problem {
                                code: &diagnostics::COMMITTED_TEST_RENAMED,
                                message: format!(
                                    "{path}: {} test name(s) went and as many came ({}); taken for renamed tests, not for new ones",
                                    names.len(),
                                    committed::listed(&names)
                                ),
                                path: path.clone(),
                            });
                        }
                        Verdict::Added(names) => {
                            said.insert(path.clone());
                            report.errors.push(Problem {
                                code: &diagnostics::COMMITTED_TEST,
                                message: format!(
                                    "{path} gains test code it did not hold before ({}); {REMEDY}",
                                    committed::listed(&names)
                                ),
                                path: path.clone(),
                            });
                        }
                    }
                }
                Err(why) => {
                    said.insert(path.clone());
                    report.errors.push(Problem {
                        code: &diagnostics::COMMITTED_TEST,
                        message: format!(
                            "{path} holds {}, all of it counted as new: its earlier content could not be read ({why})",
                            rule.held(&subject, &now)
                        ),
                        path: path.clone(),
                    });
                }
            }
        }
    }

    // Every tracked file plus what the change adds: all of it under `strict`
    // and `--strict-tests`, by class alone for what `changed` left alone. A
    // commit is judged by what it stages.
    let whole: Vec<&String> = if staged && mode == Mode::Strict {
        entries.keys().collect()
    } else {
        let mut whole: Vec<&String> = tracked.iter().chain(entries.keys()).collect();
        whole.sort();
        whole.dedup();
        whole
    };
    let reads = mode == Mode::Strict || strict_flag;
    let mut strict_found = 0;
    for path in whole.into_iter().flat_map(|path| rule.reads(path)) {
        if !rule.in_scope(path) || said.contains(path) {
            continue;
        }
        let Some(subject) = rule.subject(path) else {
            continue;
        };
        if rule.excepted(&subject) {
            continue;
        }
        if !reads {
            if subject.tagged {
                earlier.insert(path.clone());
            }
            continue;
        }
        let text = now_text(&mut blobs, path);
        let now = subject.names(&text, rule.specs.iter().copied());
        if !subject.is_test_code(&now) {
            continue;
        }
        strict_found += 1;
        let problem = Problem {
            code: &diagnostics::COMMITTED_TEST,
            message: format!(
                "{path} holds committed test code ({}); {REMEDY}",
                rule.held(&subject, &now)
            ),
            path: path.clone(),
        };
        if mode == Mode::Strict {
            report.errors.push(problem);
        } else {
            report.warnings.push(problem);
        }
    }

    // Tracked files git's own ignore rules ignore: a work file forced
    // into the index is found here wherever it lies.
    let ignored = git(
        &world.root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "-i",
            "--exclude-per-directory=.gitignore",
        ],
    )
    .map(|bytes| records(&bytes))
    .unwrap_or_default();
    let mut ignored_earlier = 0;
    for path in ignored {
        if !rule.in_scope(&path) || reported.contains(&path) || rule.keeps_ignored(&path) {
            continue;
        }
        let added = matches!(
            entries.get(&path),
            Some(Origin::Created | Origin::Renamed { .. } | Origin::Unknown)
        ) && theirs.as_ref().is_none_or(|theirs| theirs.lacks(&path));
        let problem = Problem {
            code: &diagnostics::TRACKED_IGNORED,
            message: format!(
                "git tracks {path}, which the repository's own ignore rules ignore; stop committing it (git rm --cached {path}), or stop ignoring it"
            ),
            path: path.clone(),
        };
        if mode == Mode::Strict || (mode == Mode::Changed && added) {
            report.errors.push(problem);
        } else if strict_flag {
            report.warnings.push(problem);
        } else {
            ignored_earlier += 1;
        }
    }

    // The summary: what the lenient default did not look at, what is
    // excused, and what the rule cannot see.
    match &basis {
        Basis::Uncommitted if mode == Mode::Changed => report.lines.push(format!(
            "{TASK}: uncommitted changes only, no base: what earlier commits added is not looked at; --base REF names where the change starts"
        )),
        Basis::Unreadable(base) if mode == Mode::Changed => report.lines.push(format!(
            "{TASK}: the base {base} cannot be read, so every tracked file holding test code counts as new"
        )),
        _ => {}
    }
    if strict_flag && mode != Mode::Strict {
        report.lines.push(format!(
            "{TASK}: --strict-tests: {strict_found} more file(s) of committed test code, reported as warnings"
        ));
    } else if mode == Mode::Changed && !earlier.is_empty() {
        report.lines.push(format!(
            "{TASK}: {} earlier test file(s) not reported; policy committed-tests strict, or check --strict-tests, reports them",
            earlier.len()
        ));
    }
    if ignored_earlier > 0 {
        report.lines.push(format!(
            "{TASK}: {ignored_earlier} earlier tracked file(s) git ignores not reported; strict reports them"
        ));
    }
    for exception in &rule.exceptions {
        let target = match &exception.form {
            committed::Form::Paths(patterns) => patterns
                .iter()
                .map(|pattern| format!("\"{pattern}\""))
                .collect::<Vec<_>>()
                .join(" "),
            committed::Form::Kind(kind) => format!("{kind} (the rule is off for it)"),
            committed::Form::Unit(unit) => unit.clone(),
        };
        report.lines.push(format!(
            "{TASK}: allowed {} {target}: {}",
            exception.form_name(),
            exception.reason
        ));
    }
    let unchecked = committed::unchecked(
        &world.mapped.index,
        &world.mapped.catalog,
        rule.specs.iter().copied(),
    );
    if !unchecked.is_empty() {
        report.lines.push(format!(
            "{TASK}: unchecked for {}: no library of theirs declares a test class or test-names",
            unchecked.join(", ")
        ));
    }
    let mut candidates: Vec<&String> = tracked.iter().chain(entries.keys()).collect();
    candidates.sort();
    candidates.dedup();
    for (language, paths) in rule.dormant(candidates) {
        report.lines.push(format!(
            "{TASK}: unchecked for {language}: its library is not in effect, so {} file(s) its test classes would claim are not read ({}); import it, or exclude them",
            paths.len(),
            committed::listed(&paths)
        ));
    }

    let over = match (&basis, mode) {
        (Basis::Staged, Mode::Strict) => "strict, what is staged".to_owned(),
        (_, Mode::Strict) => "strict, every tracked file".to_owned(),
        (Basis::Staged, _) => "what is staged".to_owned(),
        (Basis::Since { shown, .. }, _) => format!("changed since {shown}"),
        (Basis::Uncommitted, _) => "uncommitted changes, no base".to_owned(),
        (Basis::Unreadable(base), _) => format!("base {base} unreadable"),
    };
    let mut detail = if mode == Mode::Strict {
        format!("{over}: {strict_found} file(s) of test code")
    } else {
        format!(
            "{over}: {} changed file(s), {examined} with test code, {} earlier content(s) read, {} earlier test file(s) not reported",
            entries.keys().filter(|path| rule.in_scope(path)).count(),
            blobs.earlier,
            earlier.len()
        )
    };
    if !report.warnings.is_empty() {
        detail.push_str(&format!("; {} warning(s)", report.warnings.len()));
    }
    if !rule.exceptions.is_empty() {
        detail.push_str(&format!("; {} exception(s)", rule.exceptions.len()));
    }
    report.detail = Some(detail);
    Some(report)
}

/// The report as a task of a check run with its findings: the errors.
/// Warnings and the summary are the caller's to say.
pub(crate) fn task(
    report: &Report,
    seconds: f64,
) -> Option<(
    run_model::record::TaskRecord,
    Vec<run_model::record::Finding>,
)> {
    use run_model::status::TaskStatus;
    let detail = report.detail.clone()?;
    let findings: Vec<run_model::record::Finding> = report
        .errors
        .iter()
        .map(|problem| {
            let mut finding = run_model::record::Finding::new(TASK, None);
            finding.rule = Some(problem.code.code().to_owned());
            finding.severity = run_model::model::Severity::Error;
            finding.message = problem.message.clone();
            finding.path = Some(problem.path.clone());
            finding
        })
        .collect();
    let record = run_model::record::TaskRecord {
        id: TASK.to_owned(),
        action: TASK.to_owned(),
        form: "check".to_owned(),
        status: if findings.is_empty() {
            TaskStatus::Clean
        } else {
            TaskStatus::Findings
        },
        cause: None,
        detail: Some(detail),
        exit: None,
        members: Vec::new(),
        widened: false,
        blocked: Vec::new(),
        findings: findings.len() as u64,
        tests: run_model::record::TestCounts::default(),
        changed: Vec::new(),
        seconds,
        argv: Vec::new(),
        provenance: run_model::record::Provenance::default(),
        output: None,
        failed: !findings.is_empty(),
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
    };
    Some((record, findings))
}
