//! Work tests: temporary tests kept under an ignored work root, bound to
//! the repository by the path they mirror, and placed where a test
//! action's tool runs them.
//!
//! A work root (`work ".work" { tests "tests" "*/tests" }`) holds
//! binding roots: the first directory below the root whose path matches
//! a `tests` pattern. Below a binding root a path mirrors the
//! repository: `.work/tests/pkg/x/probe_test.go` belongs to `pkg/x/`.
//! A work file is a work test of an action when its class carries the
//! test tag or the action's `work` block names its class in
//! `test-names`, and the expression finds a test name in it; every other
//! work file is a companion, placed beside the work tests of its group.
//!
//! Everything here is pure: the caller walks the work root, reads the
//! files and hands over their text.

use std::collections::{BTreeMap, BTreeSet};

use crate::glob::{Glob, join, parent, under};
use crate::model::{ArgsGroup, TestStatus};
use crate::outcome::TaskResult;
use crate::plan::Task;
use crate::record::{TestCounts, TestRecord};
use crate::status::{Cause, TaskStatus};

/// The binding root patterns a work root takes when it names none.
pub const DEFAULT_TESTS: [&str; 2] = ["tests", "*/tests"];

/// The tag every test class carries.
pub const TEST_TAG: &str = "test";

/// The ignore set whose files a work copy never holds.
pub const SECRET_SET: &str = "core.secrets";

/// Where work tests live: an ignored directory, and the patterns its
/// binding roots match, relative to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkRoot {
    pub root: String,
    pub tests: Vec<String>,
}

impl WorkRoot {
    pub fn new(root: &str, tests: &[String]) -> WorkRoot {
        WorkRoot {
            root: root
                .trim_end_matches('/')
                .strip_prefix("./")
                .unwrap_or(root.trim_end_matches('/'))
                .to_owned(),
            tests: if tests.is_empty() {
                DEFAULT_TESTS
                    .iter()
                    .map(|test| (*test).to_owned())
                    .collect()
            } else {
                tests.to_vec()
            },
        }
    }

    /// Whether a repository path lies at or below the work root.
    pub fn holds(&self, path: &str) -> bool {
        under(path, &self.root)
    }

    /// The binding root a work file lies in and the repository path it
    /// mirrors; `None` for a file in no binding root.
    pub fn bind(&self, path: &str) -> Option<(String, String)> {
        let rest = path.strip_prefix(&format!("{}/", self.root))?;
        let segments: Vec<&str> = rest.split('/').collect();
        let globs: Vec<Glob> = self.tests.iter().map(|test| Glob::new(test)).collect();
        // The first directory that matches: a binding root holds at least
        // one more segment, the mirrored path.
        for depth in 1..segments.len() {
            let prefix = segments[..depth].join("/");
            if globs.iter().any(|glob| glob.matches(&prefix)) {
                return Some((join(&self.root, &prefix), segments[depth..].join("/")));
            }
        }
        None
    }
}

/// How a work test reaches the position its tool runs it from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaceMethod {
    /// A mapping file the tool reads; the tree is untouched.
    Overlay,
    /// Files rendered into the task's scratch.
    Template,
    /// A work copy of the group outside the repository.
    Copy,
}

impl PlaceMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceMethod::Overlay => "overlay",
            PlaceMethod::Template => "template",
            PlaceMethod::Copy => "copy",
        }
    }
}

/// `test-names REGEX [class=CLASS]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestNames {
    pub pattern: String,
    /// Absent: every class.
    pub class: Option<String>,
}

/// What an edit of a work copy does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMethod {
    AppendLine,
    Json,
    Toml,
}

impl EditMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            EditMethod::AppendLine => "append-line",
            EditMethod::Json => "json",
            EditMethod::Toml => "toml",
        }
    }
}

/// `edit METHOD FILE ["TEXT"] { else "FILE"…; OPERATION… }`, applied in
/// the work copy for each work test the rule places.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub method: EditMethod,
    /// The file, from the root of the work test's unit, else its group's
    /// directory; placeholders allowed.
    pub file: String,
    /// Files tried in order when `file` does not exist.
    pub fallbacks: Vec<String>,
    /// `append-line`: the line.
    pub text: Option<String>,
    /// `json`, `toml`: the operations, in order, as owned files have
    /// them.
    pub ops: Vec<file_model::Edit>,
}

/// One `place` rule of a work block.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub method: PlaceMethod,
    /// `when "path GLOB"`: every condition must hold for the mirrored
    /// path, read from the root of its unit, else its group's directory.
    pub when: Vec<String>,
    /// `overlay`: the key the mapping object is written under.
    pub mapping: Option<String>,
    /// The placed file's name in its mirrored directory.
    pub name: Option<String>,
    /// `template`: the files rendered into the scratch, by name.
    pub files: Vec<(String, String)>,
    /// `copy`: what is changed in the copy for each work test.
    pub edits: Vec<Edit>,
    /// The path the work test's tests are named under by its tool.
    pub qualify: Option<Qualify>,
}

/// `qualify "PATH" separator="SEP" [strip="DIR"]`: the tool names a
/// work test's test `NAME` as PATH SEP NAME, PATH expanded with the
/// item's values, its `/` turned into SEP, a first directory `strip`
/// and every `.` dropped. A work test so qualified is filtered by those
/// full names, and only a result of one of them is its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Qualify {
    pub path: String,
    pub separator: String,
    pub strip: Option<String>,
}

impl Qualify {
    /// The prefix of the item's full test names, separator included
    /// (empty for a path that is empty once stripped).
    fn prefix(&self, item: &WorkItem) -> String {
        let values = |name: &str| -> crate::expand::Lookup {
            let value = match name {
                "work.stem" => Some(item.stem().to_owned()),
                "work.name" => Some(item.name().to_owned()),
                "work.parent" => Some(item.parent()),
                "unit.path" => Some(item.base.clone()),
                _ => name
                    .strip_prefix("var.")
                    .and_then(|var| item.vars.get(var).cloned()),
            };
            match value {
                Some(value) => crate::expand::Lookup::Value(value),
                None => crate::expand::Lookup::Unknown,
            }
        };
        let path = crate::expand::expand(&self.path, &values)
            .map(|arg| arg.to_string())
            .unwrap_or_default();
        let mut parts: Vec<&str> = path
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        if let Some(strip) = &self.strip
            && parts.first() == Some(&strip.as_str())
        {
            parts.remove(0);
        }
        let mut prefix = parts.join(&self.separator);
        if !prefix.is_empty() {
            prefix.push_str(&self.separator);
        }
        prefix
    }
}

impl Place {
    /// Whether the rule's conditions hold for a path relative to the
    /// work test's unit (or group) root.
    pub fn applies(&self, relative: &str) -> bool {
        self.when.iter().all(|condition| {
            match condition.split_once(' ') {
                Some(("path", pattern)) => Glob::new(pattern.trim()).matches(relative),
                // vet reports any other condition; it never holds.
                _ => false,
            }
        })
    }
}

/// The `work` block of a test action.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WorkSpec {
    pub test_names: Vec<TestNames>,
    pub places: Vec<Place>,
    /// Read at the root of each work test's unit (its base), for its
    /// placed name and edits.
    pub vars: Vec<crate::model::Var>,
    /// Set for work tasks only.
    pub env: Vec<(String, String)>,
    /// Argument groups expanded for work tasks only, as nothing for the
    /// action's other tasks.
    pub args: Vec<ArgsGroup>,
}

impl WorkSpec {
    /// Whether the block names the class in `test-names`.
    pub fn names_class(&self, class: Option<&str>) -> bool {
        self.test_names
            .iter()
            .any(|names| names.class.is_some() && names.class.as_deref() == class)
    }

    /// The test names a file of the class declares: every match of each
    /// expression that applies to the class (its group `name`, else its
    /// first group, else the whole match), in order, once each.
    pub fn names(&self, class: Option<&str>, text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for names in &self.test_names {
            if names.class.is_some() && names.class.as_deref() != class {
                continue;
            }
            let Ok(regex) = regex::Regex::new(&format!("(?m){}", names.pattern)) else {
                continue;
            };
            for found in regex.captures_iter(text) {
                let name = found
                    .name("name")
                    .or_else(|| found.iter().skip(1).flatten().next())
                    .or_else(|| found.get(0))
                    .map(|matched| matched.as_str().to_owned());
                if let Some(name) = name
                    && !name.is_empty()
                    && !out.contains(&name)
                {
                    out.push(name);
                }
            }
        }
        out
    }
}

/// One file under a binding root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkFile {
    /// Repository-relative, under the work root.
    pub path: String,
    /// The binding root it lies in.
    pub binding: String,
    /// The repository path it mirrors.
    pub mirror: String,
    /// Its class, classified at the mirrored path.
    pub class: Option<String>,
    pub tags: Vec<String>,
    /// Its text, for the test names it declares.
    pub text: String,
}

impl WorkFile {
    /// Whether its class carries the test tag.
    pub fn test_class(&self) -> bool {
        self.tags.iter().any(|tag| tag == TEST_TAG)
    }
}

/// The work root walked: its files in binding roots, and those in none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkIndex {
    pub root: WorkRoot,
    pub files: Vec<WorkFile>,
    /// Files of the work root in no binding root.
    pub unbound: Vec<String>,
}

impl WorkIndex {
    /// Whether a work file is a work test of some action of `specs`: a
    /// class that carries the test tag or one a work block names, and a
    /// test name found in it.
    pub fn is_test<'a>(file: &WorkFile, specs: impl IntoIterator<Item = &'a WorkSpec>) -> bool {
        specs.into_iter().any(|spec| {
            (file.test_class() || spec.names_class(file.class.as_deref()))
                && !spec.names(file.class.as_deref(), &file.text).is_empty()
        })
    }

    /// The files a request selects: those at or below one of the paths,
    /// or mirroring a path at or below one; every file when none is
    /// given.
    pub fn selected<'a>(&'a self, paths: &'a [String]) -> impl Iterator<Item = &'a WorkFile> {
        self.files.iter().filter(move |file| {
            paths.is_empty()
                || paths
                    .iter()
                    .any(|path| under(&file.path, path) || under(&file.mirror, path))
        })
    }
}

/// What `relmap test --work` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkRequest {
    pub index: WorkIndex,
    /// Repository paths: in the work root, or ones work tests mirror.
    /// Empty: every work test.
    pub paths: Vec<String>,
}

/// One work file placed by a task.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkItem {
    /// The work file, repository-relative.
    pub source: String,
    /// The repository path it mirrors.
    pub mirror: String,
    /// Where it is placed, repository-relative: in the tree the overlay
    /// shows the tool, in the work copy, or, for a template, the work
    /// file itself.
    pub placed: String,
    /// A work test, as opposed to a companion.
    pub test: bool,
    /// The test names it declares.
    pub names: Vec<String>,
    /// The root of the unit its mirrored path lies in, of the action's
    /// kinds; else its group's directory.
    pub base: String,
    /// The action's variables read at that root.
    pub vars: BTreeMap<String, String>,
    /// The edits of its place rule (work tests only).
    pub edits: Vec<Edit>,
    /// The prefix its tool names its tests under (`qualify`), when its
    /// place rule declares one: its full test names are this and a
    /// name.
    pub qualified: Option<String>,
    /// The files its place rule renders into a work copy for it.
    pub files: Vec<(String, String)>,
}

impl WorkItem {
    /// The names its tool runs its tests as: qualified where its rule
    /// says how.
    pub fn full_names(&self) -> Vec<String> {
        match &self.qualified {
            Some(prefix) => self
                .names
                .iter()
                .map(|name| format!("{prefix}{name}"))
                .collect(),
            None => self.names.clone(),
        }
    }

    /// Whether a test record is one of its tests: under a qualified
    /// rule, exactly one of its full names (or a subtest of one,
    /// `NAME/case`); else the name itself or one qualified by a module,
    /// class or suite.
    pub fn owns(&self, record: &str) -> bool {
        match &self.qualified {
            Some(_) => self
                .full_names()
                .iter()
                .any(|name| record == name || record.starts_with(&format!("{name}/"))),
            None => names_one(record, &self.names),
        }
    }
}

impl WorkItem {
    /// The file name without its last extension.
    pub fn stem(&self) -> &str {
        let name = self.mirror.rsplit('/').next().unwrap_or(&self.mirror);
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }

    /// The file name.
    pub fn name(&self) -> &str {
        self.mirror.rsplit('/').next().unwrap_or(&self.mirror)
    }

    /// The directory it mirrors, from the root of its unit (its base):
    /// `src/foo` for `src/foo/probe.rs`, `.` at the root.
    pub fn parent(&self) -> String {
        let dir = parent(&self.mirror);
        if self.base == "." {
            dir.to_owned()
        } else if dir == self.base {
            ".".to_owned()
        } else {
            dir.strip_prefix(&format!("{}/", self.base))
                .unwrap_or(dir)
                .to_owned()
        }
    }
}

/// What a task does with work tests.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkTask {
    pub method: PlaceMethod,
    pub items: Vec<WorkItem>,
    /// `overlay`: the key of the mapping object.
    pub mapping: Option<String>,
    /// `template`: the files rendered into the scratch.
    pub files: Vec<(String, String)>,
    /// `{work.source-dir}`: the directory its work tests lie in,
    /// absolute, when the action names it (each directory then has a
    /// task of its own).
    pub source_dir: Option<String>,
}

impl WorkTask {
    /// The work tests it places, as opposed to companions.
    pub fn tests(&self) -> impl Iterator<Item = &WorkItem> {
        self.items.iter().filter(|item| item.test)
    }

    /// Every test name the work tests declare, once each, in order:
    /// each the full name its tool runs it as, where the work test's
    /// rule qualifies it.
    pub fn test_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for name in self.tests().flat_map(WorkItem::full_names) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// `{work.test-filter}`: an expression that matches exactly the
    /// test names, `^(A|B)$`.
    pub fn test_filter(&self) -> String {
        let names: Vec<String> = self
            .test_names()
            .iter()
            .map(|name| regex::escape(name))
            .collect();
        format!("^({})$", names.join("|"))
    }

    /// The work file a placed path stands for.
    pub fn source_of(&self, placed: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|item| item.placed == placed)
            .map(|item| item.source.as_str())
    }
}

/// An absolute path under a root given as an absolute path.
pub fn absolute(root: &str, path: &str) -> String {
    let root = root.trim_end_matches('/');
    if path == "." || path.is_empty() {
        root.to_owned()
    } else {
        format!("{root}/{path}")
    }
}

/// The value of a placeholder of one work item's edits and placed name:
/// `work.placed` and `work.mirror` absolute under `root` (the tree the
/// task runs in), `work.source` absolute under `repo`, `work.stem`,
/// `work.name`, `unit.path` and `unit.root` (from the root and absolute),
/// `var.NAME`, `repo` and `group.root`.
pub fn item_value(
    item: &WorkItem,
    task: &Task,
    name: &str,
    root: &str,
    repo: &str,
) -> Option<String> {
    Some(match name {
        "work.placed" => absolute(root, &item.placed),
        "work.mirror" => absolute(root, &item.mirror),
        "work.source" => absolute(repo, &item.source),
        "work.stem" => item.stem().to_owned(),
        "work.name" => item.name().to_owned(),
        "work.parent" => item.parent(),
        "unit.path" => item.base.clone(),
        "unit.root" => absolute(root, &item.base),
        "repo" => root.trim_end_matches('/').to_owned(),
        "group.root" => absolute(root, &task.group),
        _ => {
            let var = name.strip_prefix("var.")?;
            return item.vars.get(var).cloned();
        }
    })
}

/// The names an item's placed name and edits may use.
pub const ITEM_PLACEHOLDERS: &[&str] = &[
    "work.placed",
    "work.mirror",
    "work.source",
    "work.stem",
    "work.name",
    "work.parent",
    "unit.path",
    "unit.root",
    "repo",
    "group.root",
];

/// The names a template file's `{%NAME%}` placeholders may use.
pub const TEMPLATE_PLACEHOLDERS: &[&str] = &[
    "config",
    "work.files",
    "work.dir",
    "work.mirror",
    "group.root",
    "repo",
    "unit.path",
    "unit.root",
    "unit.id",
];

/// The names a work action's arguments, environment and argument
/// groups may use beside the action's own.
pub const ARG_PLACEHOLDERS: &[&str] = &[
    "work.test-filter",
    "work.test-names",
    "work.files",
    "work.overlay",
    "work.dir",
    "work.source-dir",
];

/// The placeholder whose use gives each directory of work tests a task
/// of its own.
pub const SOURCE_DIR: &str = "{work.source-dir}";

/// Expands `{%NAME%}` placeholders in a template's text; a brace on its
/// own is literal. A name `value` cannot give stays as written.
pub fn render(text: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{%") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("%}") {
            Some(end) => {
                let name = after[..end].trim();
                match value(name) {
                    Some(found) => out.push_str(&found),
                    None => {
                        out.push_str("{%");
                        out.push_str(&after[..end]);
                        out.push_str("%}");
                    }
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str("{%");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Every `{%NAME%}` of a template's text.
pub fn template_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{%") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("%}") else { break };
        out.push(after[..end].trim().to_owned());
        rest = &after[end + 2..];
    }
    out
}

fn json_string(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// The value of a template placeholder: `work.files` the work tests'
/// files as a JSON array of absolute paths, `work.mirror` a JSON object
/// from each work file's directory to the directory it mirrors, both
/// absolute, `work.dir` the directory the files are rendered into.
pub fn template_value(
    task: &Task,
    work: &WorkTask,
    name: &str,
    root: &str,
    dir: &str,
) -> Option<String> {
    Some(match name {
        "work.files" => {
            let files: Vec<String> = work
                .tests()
                .map(|item| json_string(&absolute(root, &item.placed)))
                .collect();
            format!("[{}]", files.join(", "))
        }
        "work.mirror" => {
            let mut pairs: BTreeMap<String, String> = BTreeMap::new();
            for item in &work.items {
                pairs.insert(
                    absolute(root, parent(&item.source)),
                    absolute(root, parent(&item.mirror)),
                );
            }
            let members: Vec<String> = pairs
                .iter()
                .map(|(from, to)| format!("{}: {}", json_string(from), json_string(to)))
                .collect();
            format!("{{{}}}", members.join(", "))
        }
        "work.dir" => dir.to_owned(),
        "config" => absolute(root, task.config.as_deref()?),
        "group.root" => absolute(root, &task.group),
        "repo" => root.trim_end_matches('/').to_owned(),
        "unit.path" => work.items.first()?.base.clone(),
        "unit.root" => absolute(root, &work.items.first()?.base),
        _ => return None,
    })
}

// ---- attribution ------------------------------------------------------

/// How one work test came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkStatus {
    Passed,
    Failed,
    /// No executed test was attributed to it.
    Vacuous,
    /// It did not compile, or the task failed before any verdict.
    Error,
    /// The task did not run.
    Skipped,
}

impl WorkStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkStatus::Passed => "passed",
            WorkStatus::Failed => "failed",
            WorkStatus::Vacuous => "vacuous",
            WorkStatus::Error => "error",
            WorkStatus::Skipped => "skipped",
        }
    }
}

/// One work test's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkRow {
    pub path: String,
    pub mirror: String,
    pub placed: String,
    /// `None` for a work test no task placed (one whose test names
    /// nothing found).
    pub method: Option<PlaceMethod>,
    pub status: WorkStatus,
    pub tests: TestCounts,
    /// One line of evidence.
    pub detail: Option<String>,
}

/// Whether a test record names one of a work test's names: the name
/// itself, a name qualified by a module, class or suite (`m::NAME`,
/// `m.NAME`, `suite > NAME`), or a subtest of it (`NAME/case`).
fn names_one(record: &str, names: &[String]) -> bool {
    names.iter().any(|name| {
        record == name
            || record.starts_with(&format!("{name}/"))
            || [
                format!("::{name}"),
                format!(".{name}"),
                format!(" {name}"),
                format!("/{name}"),
            ]
            .iter()
            .any(|suffix| record.ends_with(suffix.as_str()))
    })
}

/// The work test a test record belongs to: the one whose file it is
/// located in, else the first whose names it names.
fn owner<'a>(work: &'a WorkTask, record: &TestRecord) -> Option<&'a WorkItem> {
    if let Some(path) = &record.path
        && let Some(item) = work.tests().find(|item| &item.source == path)
    {
        return Some(item);
    }
    work.tests().find(|item| item.owns(&record.name))
}

/// The rows of a work task's tests, and the result rewritten: a placed
/// path read back as its work file, a work test that does not compile
/// named in the tool error, and one with no executed test attributed a
/// vacuous result. `output` is what the tool printed.
pub fn settle(task: &Task, mut result: TaskResult, output: &str) -> (TaskResult, Vec<WorkRow>) {
    let Some(work) = task.work.as_deref() else {
        return (result, Vec::new());
    };
    for finding in result
        .findings
        .iter_mut()
        .chain(result.all_findings.iter_mut())
    {
        if let Some(source) = finding
            .path
            .as_deref()
            .and_then(|path| work.source_of(path))
        {
            finding.path = Some(source.to_owned());
        }
    }
    for test in &mut result.tests {
        if let Some(source) = test.path.as_deref().and_then(|path| work.source_of(path)) {
            test.path = Some(source.to_owned());
        }
    }
    // A failed test the output places nowhere is placed in the work
    // test that declares it.
    for finding in result
        .findings
        .iter_mut()
        .chain(result.all_findings.iter_mut())
    {
        if finding.path.is_none()
            && let Some(name) = finding.message.strip_prefix("test failed: ")
            && let Some(item) = work.tests().find(|item| item.owns(name))
        {
            finding.path = Some(item.source.clone());
            finding.origin = None;
        }
    }
    let row =
        |item: &WorkItem, status: WorkStatus, tests: TestCounts, detail: Option<String>| WorkRow {
            path: item.source.clone(),
            mirror: item.mirror.clone(),
            placed: item.placed.clone(),
            method: Some(work.method),
            status,
            tests,
            detail,
        };
    let mut attributed: BTreeMap<&str, Vec<&TestRecord>> = BTreeMap::new();
    for record in &result.tests {
        if let Some(item) = owner(work, record) {
            attributed
                .entry(item.source.as_str())
                .or_default()
                .push(record);
        }
    }
    let executed = |records: &[&TestRecord]| {
        records
            .iter()
            .filter(|record| record.status != TestStatus::Skipped)
            .count()
    };
    if result.status == TaskStatus::Skipped {
        let rows = work
            .tests()
            .map(|item| row(item, WorkStatus::Skipped, TestCounts::default(), None))
            .collect();
        return (result, rows);
    }
    let any_executed = attributed.values().any(|records| executed(records) > 0);
    if matches!(result.status, TaskStatus::Error | TaskStatus::Unverified) && !any_executed {
        // The tool failed before any work test ran: a work test the
        // output names did not compile; the rest are withheld by it.
        let mut broken: Vec<&WorkItem> = Vec::new();
        for item in work.tests() {
            let placed_name = item.placed.rsplit('/').next().unwrap_or(&item.placed);
            let located = result
                .all_findings
                .iter()
                .any(|finding| finding.path.as_deref() == Some(item.source.as_str()));
            if located
                || output.contains(&item.placed)
                || output.contains(&item.source)
                || output.contains(placed_name)
            {
                broken.push(item);
            }
        }
        let names: Vec<&str> = broken.iter().map(|item| item.source.as_str()).collect();
        let rows = work
            .tests()
            .map(|item| {
                if names.contains(&item.source.as_str()) {
                    row(
                        item,
                        WorkStatus::Error,
                        TestCounts::default(),
                        Some("does not compile".to_owned()),
                    )
                } else if broken.is_empty() {
                    row(
                        item,
                        WorkStatus::Error,
                        TestCounts::default(),
                        result.detail.clone(),
                    )
                } else {
                    row(
                        item,
                        WorkStatus::Vacuous,
                        TestCounts::default(),
                        Some(format!("withheld: {} does not compile", names.join(", "))),
                    )
                }
            })
            .collect();
        if !broken.is_empty() {
            let detail = format!(
                "{} does not compile{}",
                names.join(", "),
                result
                    .detail
                    .as_deref()
                    .map_or(String::new(), |why| format!(" ({why})"))
            );
            result.status = TaskStatus::Error;
            result.cause = Some(Cause::WorkCompile);
            result.detail = Some(detail);
        }
        return (result, rows);
    }
    let mut rows = Vec::new();
    let mut vacuous: Vec<&str> = Vec::new();
    for item in work.tests() {
        let records = attributed
            .get(item.source.as_str())
            .cloned()
            .unwrap_or_default();
        let counts = TestCounts::of(
            &records
                .iter()
                .map(|record| (*record).clone())
                .collect::<Vec<_>>(),
        );
        let status = if executed(&records) == 0 {
            vacuous.push(item.source.as_str());
            WorkStatus::Vacuous
        } else if counts.failed > 0 {
            WorkStatus::Failed
        } else {
            WorkStatus::Passed
        };
        let detail = (status == WorkStatus::Vacuous).then(|| {
            if records.is_empty() {
                format!("no test it declares ran ({})", item.names.join(", "))
            } else {
                format!("its {} test(s) were skipped", records.len())
            }
        });
        rows.push(row(item, status, counts, detail));
    }
    if !vacuous.is_empty() && matches!(result.status, TaskStatus::Clean | TaskStatus::Findings) {
        let kept = result.findings.len();
        let mut detail = format!("work test(s) that ran nothing: {}", vacuous.join(", "));
        if kept > 0 {
            detail.push_str(&format!("; {kept} finding(s) kept"));
        }
        result.status = TaskStatus::Error;
        result.cause = Some(Cause::Vacuous);
        result.detail = Some(detail);
    }
    (result, rows)
}

// ---- planning ---------------------------------------------------------

use crate::glob::GlobSet;
use crate::index;
use crate::model::{Action, ActionKind, Group, On, WorkDir};
use crate::plan::{Cx, Mode, Plan, Role};
use crate::status::{Skip, SkipReason};

/// The member a work test gives an action, and the directory its place
/// conditions and edits are read from: `None` when the action does not
/// select the mirrored path.
fn member_of(cx: &Cx<'_>, action: &Action, file: &WorkFile) -> Option<(String, String)> {
    let select = &action.select;
    let except = GlobSet::new(&action.except);
    let mirror = file.mirror.as_str();
    if except.matches(mirror) {
        return None;
    }
    let mut kinds: Vec<String> = select.kinds.clone();
    if let Some(Group::Kind(kind)) = &action.group {
        kinds.push(kind.clone());
    }
    let base_of = |member: &str| -> String {
        kinds
            .iter()
            .find_map(|kind| index::unit_of(cx.index, mirror, Some(kind)))
            .map(|unit| unit.root.clone())
            .unwrap_or_else(|| member.to_owned())
    };
    match action.on {
        On::Files | On::Dirs => {
            let tags = cx.tags_of(mirror, &file.tags);
            let globs = GlobSet::new(&select.globs);
            let any_term =
                !(select.classes.is_empty() && select.tags.is_empty() && select.globs.is_empty());
            let hit = any_term
                && (select.classes.is_empty()
                    || file
                        .class
                        .as_ref()
                        .is_some_and(|class| select.classes.contains(class)))
                && (select.tags.is_empty() || tags.iter().any(|tag| select.tags.contains(tag)))
                && (select.globs.is_empty() || globs.matches(mirror))
                && !tags.iter().any(|tag| select.not_tags.contains(tag));
            if !hit {
                return None;
            }
            let member = if action.on == On::Files {
                mirror.to_owned()
            } else {
                parent(mirror).to_owned()
            };
            let base = base_of(parent(mirror));
            Some((member, base))
        }
        On::Units => {
            let unit = cx
                .index
                .units()
                .iter()
                .filter(|unit| {
                    under(mirror, &unit.root)
                        && (select.kinds.is_empty()
                            || unit.kinds.iter().any(|kind| select.kinds.contains(kind)))
                        && (select.tags.is_empty()
                            || unit.tags.iter().any(|tag| select.tags.contains(tag)))
                        && !unit.tags.iter().any(|tag| select.not_tags.contains(tag))
                        && !except.matches(&unit.root)
                })
                .max_by_key(|unit| unit.root.split('/').count() + usize::from(unit.root != "."))?;
            Some((unit.root.clone(), unit.root.clone()))
        }
        On::Workspaces => {
            let workspace = cx
                .index
                .workspaces()
                .iter()
                .filter(|ws| {
                    under(mirror, &ws.root)
                        && (select.kinds.is_empty()
                            || ws.kinds.iter().any(|kind| select.kinds.contains(kind)))
                        && !except.matches(&ws.root)
                })
                .max_by_key(|ws| ws.root.split('/').count() + usize::from(ws.root != "."))?;
            Some((workspace.root.clone(), workspace.root.clone()))
        }
        On::Repo | On::Commits => None,
    }
}

/// A path relative to a directory it lies under.
fn below(path: &str, dir: &str) -> String {
    if dir == "." {
        path.to_owned()
    } else {
        path.strip_prefix(&format!("{dir}/"))
            .unwrap_or(path)
            .to_owned()
    }
}

/// The placed name of a work file: the rule's `name` with the item's
/// values, else its own name.
fn placed_name(rule: &Place, item: &WorkItem) -> String {
    let Some(template) = &rule.name else {
        return item.name().to_owned();
    };
    let values = |name: &str| -> crate::expand::Lookup {
        match name {
            "work.stem" => crate::expand::Lookup::Value(item.stem().to_owned()),
            "work.name" => crate::expand::Lookup::Value(item.name().to_owned()),
            _ => match name.strip_prefix("var.").and_then(|var| item.vars.get(var)) {
                Some(value) => crate::expand::Lookup::Value(value.clone()),
                None => crate::expand::Lookup::Unknown,
            },
        }
    };
    crate::expand::expand(template, &values)
        .map(|arg| arg.to_string())
        .unwrap_or_else(|_| item.name().to_owned())
}

/// What one group of one action places, before it becomes a task.
struct Draft {
    action: String,
    group: String,
    method: PlaceMethod,
    rule: usize,
    /// The work tests' own directory, when the action names it.
    source_dir: Option<String>,
    members: BTreeSet<String>,
    items: Vec<WorkItem>,
}

/// Whether a work test whose mirrored directory does not exist is
/// placed all the same: it lies inside a unit of an action that takes
/// it and places it in a work copy, which makes the directory (a crate
/// without `tests/`).
pub fn mirror_made(
    decls: &crate::model::Decls,
    index: &dyn crate::index::Index,
    file: &WorkFile,
) -> bool {
    let class = file.class.as_deref();
    decls.actions.values().any(|resolved| {
        let action = &resolved.action;
        let Some(spec) = action.work.as_ref().filter(|_| resolved.enabled) else {
            return false;
        };
        if action.kind != ActionKind::Test
            || !(file.test_class() || spec.names_class(class))
            || spec.names(class, &file.text).is_empty()
        {
            return false;
        }
        let mut kinds: Vec<String> = action.select.kinds.clone();
        if let Some(Group::Kind(kind)) = &action.group {
            kinds.push(kind.clone());
        }
        let Some(unit) = kinds
            .iter()
            .find_map(|kind| index::unit_of(index, &file.mirror, Some(kind)))
        else {
            return false;
        };
        let relative = below(&file.mirror, &unit.root);
        spec.places
            .iter()
            .find(|rule| rule.applies(&relative))
            .is_some_and(|rule| rule.method == PlaceMethod::Copy)
    })
}

/// Whether an action names the work tests' directory in its work
/// block's environment or arguments, its own environment or argument
/// groups, or its forms.
fn names_source_dir(action: &Action) -> bool {
    let named = |text: &String| text.contains(SOURCE_DIR);
    let work = action.work.as_ref();
    work.is_some_and(|work| {
        work.env.iter().any(|(_, value)| named(value))
            || work.args.iter().any(|group| group.argv.iter().any(named))
    }) || action.env.iter().any(|(_, value)| named(value))
        || action.args.iter().any(|group| group.argv.iter().any(named))
        || [&action.check, &action.fix, &action.run]
            .into_iter()
            .flatten()
            .any(|form| form.argv.iter().any(named))
}

/// The tasks `relmap test --work` asks for: one per action, group and
/// placement, holding the work tests the request selects and the
/// companions placed beside them. Work tests no action places are the
/// plan's unselected paths; actions passed over are its skips.
pub(crate) fn drafts(
    cx: &Cx<'_>,
    request: &WorkRequest,
    want: &[ActionKind],
    plan: &mut Plan,
) -> Vec<Task> {
    let decls = cx.decls;
    let mut actions: Vec<&Action> = Vec::new();
    for (name, resolved) in &decls.actions {
        let action = &resolved.action;
        let named = cx.req.only.contains(name);
        if (!cx.req.only.is_empty() && !named)
            || !want.contains(&action.kind)
            || action.work.is_none()
        {
            continue;
        }
        let mut skip = |reason: SkipReason, evidence: String| {
            plan.skips.push(Skip {
                id: name.clone(),
                action: name.clone(),
                reason,
                evidence,
            });
        };
        if !resolved.enabled {
            if resolved.disabled {
                skip(
                    SkipReason::Disabled,
                    "disabled by the repository".to_owned(),
                );
            } else if named {
                skip(
                    SkipReason::Disabled,
                    "declared default=off and not enabled".to_owned(),
                );
            }
            continue;
        }
        if action.run.is_none() {
            continue;
        }
        if !action.labels.is_empty()
            && !named
            && !action
                .labels
                .iter()
                .any(|label| cx.req.with.contains(label))
        {
            skip(
                SkipReason::OptIn,
                format!("runs with --with {}", action.labels.join(" or --with ")),
            );
            continue;
        }
        actions.push(action);
    }
    let specs: Vec<&WorkSpec> = actions
        .iter()
        .filter_map(|action| action.work.as_ref())
        .collect();
    let mut drafts: BTreeMap<(String, String, PlaceMethod, usize, String), Draft> = BTreeMap::new();
    let mut unselected: Vec<String> = Vec::new();
    let mut notes: Vec<(String, String)> = Vec::new();
    for file in request.index.selected(&request.paths) {
        if !WorkIndex::is_test(file, specs.iter().copied()) {
            continue;
        }
        let class = file.class.as_deref();
        let mut taken = false;
        for action in &actions {
            let Some(spec) = &action.work else { continue };
            if !(file.test_class() || spec.names_class(class)) {
                continue;
            }
            let names = spec.names(class, &file.text);
            if names.is_empty() {
                continue;
            }
            let Some((member, base)) = member_of(cx, action, file) else {
                continue;
            };
            let dir = if action.on == On::Files {
                parent(&member).to_owned()
            } else {
                member.clone()
            };
            let Some(group) = cx.group_of(action, &member, &dir) else {
                continue;
            };
            let relative = below(&file.mirror, &base);
            let Some((rule_at, rule)) = spec
                .places
                .iter()
                .enumerate()
                .find(|(_, rule)| rule.applies(&relative))
            else {
                notes.push((
                    action.name.clone(),
                    format!("no place rule of {} applies to {}", action.name, file.path),
                ));
                continue;
            };
            let mut vars = cx.read_vars(action, &group, Some(&member));
            for var in &spec.vars {
                let value = var
                    .reads
                    .iter()
                    .find_map(|read| cx.index.read_var(read, &base))
                    .or_else(|| var.default.clone());
                if let Some(value) = value {
                    vars.insert(var.name.clone(), value);
                }
            }
            let mut item = WorkItem {
                source: file.path.clone(),
                mirror: file.mirror.clone(),
                placed: String::new(),
                test: true,
                names,
                base,
                vars,
                edits: rule.edits.clone(),
                qualified: None,
                files: if rule.method == PlaceMethod::Copy {
                    rule.files.clone()
                } else {
                    Vec::new()
                },
            };
            item.qualified = rule.qualify.as_ref().map(|qualify| qualify.prefix(&item));
            item.placed = match rule.method {
                PlaceMethod::Template => file.path.clone(),
                _ => join(parent(&file.mirror), &placed_name(rule, &item)),
            };
            let member = if action.on == On::Files {
                item.placed.clone()
            } else {
                member
            };
            let rule_key = if rule.method == PlaceMethod::Copy {
                0
            } else {
                rule_at
            };
            // An action that names the work tests' directory runs the
            // work tests of each directory on their own.
            let source_dir = names_source_dir(action).then(|| parent(&file.path).to_owned());
            let draft = drafts
                .entry((
                    action.name.clone(),
                    group.clone(),
                    rule.method,
                    rule_key,
                    source_dir.clone().unwrap_or_default(),
                ))
                .or_insert_with(|| Draft {
                    action: action.name.clone(),
                    group: group.clone(),
                    method: rule.method,
                    rule: rule_at,
                    source_dir: source_dir.clone(),
                    members: BTreeSet::new(),
                    items: Vec::new(),
                });
            draft.members.insert(member);
            draft.items.push(item);
            taken = true;
        }
        if !taken {
            unselected.push(file.path.clone());
        }
    }
    // A file of a test class in which no action that would run it
    // finds a test name runs nothing: it is vacuous, on a row of its
    // own, and withholds the verdict. It is still placed beside the
    // work tests of its group, as companions are. A file only a
    // `class=` expression names is a companion when it declares no
    // name: it cannot be told from a helper of that class.
    for file in request.index.selected(&request.paths) {
        if WorkIndex::is_test(file, specs.iter().copied()) {
            continue;
        }
        let class = file.class.as_deref();
        let runners: Vec<&str> = actions
            .iter()
            .filter(|action| {
                action.work.as_ref().is_some_and(|spec| {
                    file.test_class()
                        && spec
                            .test_names
                            .iter()
                            .any(|names| names.class.is_none() || names.class.as_deref() == class)
                })
            })
            .filter(|action| member_of(cx, action, file).is_some())
            .map(|action| action.name.as_str())
            .collect();
        if runners.is_empty() {
            continue;
        }
        plan.work_rows.push(WorkRow {
            path: file.path.clone(),
            mirror: file.mirror.clone(),
            placed: String::new(),
            method: None,
            status: WorkStatus::Vacuous,
            tests: TestCounts::default(),
            detail: Some(format!(
                "no test names found: the test-names of {} find none in it",
                runners.join(", ")
            )),
        });
    }
    // Companions: beside a work test of an overlay, under the group of a
    // copy or a template.
    for draft in drafts.values_mut() {
        let dirs: BTreeSet<String> = draft
            .items
            .iter()
            .map(|item| parent(&item.mirror).to_owned())
            .collect();
        let tests: BTreeSet<String> = draft.items.iter().map(|item| item.source.clone()).collect();
        let action = cx.action(&draft.action);
        let rule = action
            .work
            .as_ref()
            .and_then(|spec| spec.places.get(draft.rule))
            .cloned();
        for file in &request.index.files {
            if tests.contains(&file.path) || WorkIndex::is_test(file, specs.iter().copied()) {
                continue;
            }
            let near = match draft.method {
                PlaceMethod::Overlay => dirs.contains(parent(&file.mirror)),
                PlaceMethod::Copy | PlaceMethod::Template => under(&file.mirror, &draft.group),
            };
            if !near {
                continue;
            }
            let mut item = WorkItem {
                source: file.path.clone(),
                mirror: file.mirror.clone(),
                placed: String::new(),
                test: false,
                names: Vec::new(),
                base: draft.group.clone(),
                vars: BTreeMap::new(),
                edits: Vec::new(),
                qualified: None,
                files: Vec::new(),
            };
            item.placed = match (draft.method, &rule) {
                (PlaceMethod::Template, _) => file.path.clone(),
                (PlaceMethod::Overlay, Some(rule)) => {
                    join(parent(&file.mirror), &placed_name(rule, &item))
                }
                _ => file.mirror.clone(),
            };
            draft.items.push(item);
        }
        draft
            .items
            .sort_by(|left, right| left.source.cmp(&right.source));
    }
    plan.unselected.extend(unselected);
    for (action, note) in notes {
        plan.skips.push(Skip {
            id: action.clone(),
            action,
            reason: SkipReason::NoTargets,
            evidence: note,
        });
    }
    let mut out = Vec::new();
    for draft in drafts.into_values() {
        let action = cx.action(&draft.action);
        let group = draft.group.clone();
        let config = if action.config.is_empty() {
            None
        } else {
            cx.index.nearest_config(&group, &action.config)
        };
        if config.is_none() && action.config_required {
            plan.skips.push(Skip {
                id: format!("{}@{group}", action.name),
                action: action.name.clone(),
                reason: SkipReason::ConfigMissing,
                evidence: format!("no {} at or above {group}", action.config.join(", ")),
            });
            continue;
        }
        let members: Vec<String> = draft.members.into_iter().collect();
        let vars = if action.vars.is_empty() {
            BTreeMap::new()
        } else {
            cx.read_vars(action, &group, members.first().map(String::as_str))
        };
        let cwd = match &action.cwd {
            WorkDir::Group => group.clone(),
            WorkDir::Repo => ".".to_owned(),
            WorkDir::Unit => index::unit_of(cx.index, &group, None)
                .map_or(group.clone(), |unit| unit.root.clone()),
            WorkDir::Path(path) => path.clone(),
        };
        let rule = action
            .work
            .as_ref()
            .and_then(|spec| spec.places.get(draft.rule));
        let work = WorkTask {
            method: draft.method,
            items: draft.items,
            mapping: rule.and_then(|rule| rule.mapping.clone()),
            files: rule.map(|rule| rule.files.clone()).unwrap_or_default(),
            source_dir: draft
                .source_dir
                .as_deref()
                .map(|dir| absolute(&absolute(&cx.req.repo_root, "."), dir)),
        };
        let mut task = cx.skeleton(action, &group, &cwd, members, config, vars);
        task.mode = Mode::Normal;
        task.role = Role::Requested;
        task.work = Some(Box::new(work));
        out.push(task);
    }
    out
}

/// The work files a request selects that no planned task places.
pub fn unplaced(request: &WorkRequest, tasks: &[Task]) -> Vec<String> {
    let placed: BTreeSet<&str> = tasks
        .iter()
        .filter_map(|task| task.work.as_deref())
        .flat_map(|work| work.tests().map(|item| item.source.as_str()))
        .collect();
    request
        .index
        .selected(&request.paths)
        .filter(|file| !placed.contains(file.path.as_str()))
        .map(|file| file.path.clone())
        .collect()
}
