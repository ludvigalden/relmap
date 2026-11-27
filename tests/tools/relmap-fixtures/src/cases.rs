//! The case files under `tests/fixtures/cases`, one per group, read by
//! the generated `cases-kdl` reader. Defaults merge under each case, a
//! table row becomes a case, and cross-field rules are checked here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cases_kdl::types as kdl;
use cases_kdl::{CheckScope, DiagnosticRecord, Extensions, Item, ReadOptions, TypedItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Relmap,
    Kdlith,
    History,
    /// The first `run` word is a program resolved through the case's
    /// PATH; used to show what a case environment can and cannot run.
    Program,
}

#[derive(Clone, Debug)]
pub(crate) enum Expect {
    Exit(i32),
    Stdout(String),
    Stderr(String),
    /// Stdout does not contain this text.
    StdoutLacks(String),
    /// Stderr does not contain this text.
    StderrLacks(String),
    /// The `error[CODE]` lines of stderr name exactly these codes, sorted.
    Errors(Vec<String>),
    NoNode {
        file: String,
        node: String,
    },
    /// Stdout is one JSON document equal to the one in this file of the
    /// composed tree: objects compare as maps, arrays in order.
    Json(String),
    /// Stdout is one JSON document equal to the one in this file of the
    /// committed fixture, read before composition, so a scenario's
    /// `expected/` directory, which composition drops, is reachable.
    JsonFixture(String),
    /// The value one JSON pointer selects in stdout equals the value
    /// the same pointer selects in this file of the composed tree.
    JsonAt {
        file: String,
        pointer: String,
    },
    /// The run wrote `file` in the composed tree, and it equals
    /// `oracle` of the committed fixture, read before composition: a
    /// `.json` oracle compares as `json` does, any other byte for byte.
    Written {
        file: String,
        oracle: String,
    },
    /// Stdout equals this file of the committed fixture, read before
    /// composition, byte for byte: a `.json` oracle compares as `json`
    /// does first, so a content difference names its JSON pointer.
    StdoutBytes(String),
    /// Stdout is JSON lines equal, record by record, to the lines of
    /// this file of the committed fixture, once what differs from run
    /// to run is levelled.
    Records(String),
    /// A file of the composed tree holds this text after the run.
    FileHolds {
        file: String,
        text: String,
    },
    /// A file of the composed tree does not hold this text after the
    /// run.
    FileLacks {
        file: String,
        text: String,
    },
    /// Nothing exists at this path of the composed tree after the run.
    NoFile(String),
    /// No file lies at or below this path after the run; directories
    /// may.
    NoFilesBelow(String),
    /// The most `start` lines of this file not yet followed by their
    /// `end` line, at any point, is this number: how many of the
    /// commands that logged there ran at once.
    Overlap {
        file: String,
        most: usize,
    },
    /// Between the `start` and the `end` line of `name` in this file, no
    /// other command that logged there was running: none started
    /// before it and had not ended, and none started before it ended.
    Alone {
        file: String,
        name: String,
    },
    /// `other` was running at some point between the `start` and the
    /// `end` line of `name`: what `Alone` refuses, caught.
    Beside {
        file: String,
        name: String,
        other: String,
    },
}

/// A command run in the composed tree before the case's own.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    /// The program and its arguments.
    pub(crate) command: Vec<String>,
    /// Whether the step must exit 0 for the case to go on.
    pub(crate) must_pass: bool,
}

/// A layer: a directory under tests/fixtures, and where in the composed
/// tree it lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layer {
    pub(crate) dir: String,
    /// A directory of the composed tree; absent, its root.
    pub(crate) at: Option<String>,
}

/// What a case's remote holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteTags {
    /// A tab-separated file of the composed tree: tag, fixture commit,
    /// identity.
    pub(crate) file: String,
    /// Whether the work tree holds the tags too, as after a fetch.
    pub(crate) fetched: bool,
}

/// One command of a case and what it must show. A plain case has one,
/// unnamed; a scenario has one per `check`, all run in one composed
/// tree; a history case has one with no command.
#[derive(Clone, Debug)]
pub(crate) struct Check {
    pub(crate) name: Option<String>,
    pub(crate) command: Vec<String>,
    pub(crate) expects: Vec<Expect>,
}

#[derive(Clone, Debug)]
pub(crate) struct Case {
    /// The case's name in its group: `CASE`, or `TABLE/ROW` for a row.
    pub(crate) name: String,
    /// The group: the stem of the file the case is written in.
    pub(crate) group: String,
    pub(crate) kind: Kind,
    pub(crate) fixture: String,
    pub(crate) overlay: Option<String>,
    /// Directories under tests/fixtures copied over the fixture in the
    /// order written, each at the root of the composed tree or at the
    /// directory its `at=` names.
    pub(crate) layers: Vec<Layer>,
    /// Programs the case's PATH must not resolve.
    pub(crate) path_without: Vec<String>,
    /// Files of the composed tree removed before the case runs.
    pub(crate) remove: Vec<String>,
    /// Files of the composed tree moved before the case runs, as
    /// `(from, to)`: how a fixture ships a `.gitignore` or a `.git/`
    /// file, which this repository could not hold under that name.
    pub(crate) renames: Vec<(String, String)>,
    /// Symbolic links made in the composed tree before the case runs,
    /// as `(link, target)`, the target as the link holds it: a fixture
    /// is plain files, so a link exists only where a case makes one.
    pub(crate) symlinks: Vec<(String, String)>,
    /// A directory of the fixture tree copied to the case's config home
    /// (`$XDG_CONFIG_HOME`): the place a case's global git configuration
    /// and default excludes file come from, outside the walked tree.
    pub(crate) config_home: Option<String>,
    /// Run inside the fixture's materialised history: `Some(None)` at
    /// the main branch, `Some(Some(hash))` with HEAD at that fixture
    /// commit.
    pub(crate) in_history: Option<Option<String>>,
    /// Serve a remote for an in-history case: a bare repository with
    /// the mapped commits and one annotated tag per row of the file, as
    /// the work tree's `origin`; unfetched tags exist only there.
    pub(crate) remote_tags: Option<RemoteTags>,
    /// Make the materialised history a shallow checkout: every branch
    /// and HEAD cut at this many commits, the objects behind the cut
    /// absent, as `git clone --depth` leaves them.
    pub(crate) shallow: Option<u32>,
    /// Commands run in the composed tree, in order, before the case's.
    pub(crate) steps: Vec<Step>,
    /// Variables set for the steps and the case's command.
    pub(crate) env: Vec<(String, String)>,
    /// Variables removed for the steps and the case's command.
    pub(crate) unset: Vec<String>,
    /// The directory of the composed tree the case's command runs in.
    pub(crate) cwd: Option<String>,
    /// A signal sent to the case's command once a file of the composed
    /// tree exists, as `(signal, file)`.
    pub(crate) signal: Option<(String, String)>,
    /// Seconds the harness waits after the case's command ends before
    /// it checks the expectations: room for anything the command left
    /// running to show itself.
    pub(crate) settle: Option<f64>,
    /// The commands and what each must show, in the order written.
    pub(crate) checks: Vec<Check>,
}

impl Case {
    /// Whether the case is a scenario: named checks in one tree.
    pub(crate) fn scenario(&self) -> bool {
        self.checks.iter().any(|check| check.name.is_some())
    }

    /// The name a check is reported under: the case's own, or
    /// `CASE/CHECK` for a scenario's check.
    pub(crate) fn part(&self, check: &Check) -> String {
        match &check.name {
            Some(name) => format!("{}/{name}", self.name),
            None => self.name.clone(),
        }
    }
}

/// One file of cases: its stem, its path from the repository's root and
/// its cases in the order written.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) stem: String,
    pub(crate) path: String,
    pub(crate) cases: Vec<Case>,
}

/// The setup fields as the harness holds them before a case is whole:
/// what `defaults`, a case and a table's template each give.
#[derive(Clone, Debug, Default)]
struct Setup {
    kind: Option<Kind>,
    fixture: Option<String>,
    overlay: Option<String>,
    layers: Vec<Layer>,
    path_without: Vec<String>,
    remove: Vec<String>,
    renames: Vec<(String, String)>,
    symlinks: Vec<(String, String)>,
    config_home: Option<String>,
    in_history: Option<Option<String>>,
    remote_tags: Option<RemoteTags>,
    shallow: Option<i64>,
    steps: Vec<Step>,
    env: Vec<(String, String)>,
    unset: Vec<String>,
    cwd: Option<String>,
    signal: Option<(String, String)>,
    settle: Option<String>,
}

impl Setup {
    /// `self` under `defaults`: a value given here wins, a list is the
    /// defaults' entries followed by these.
    fn under(self, defaults: &Setup) -> Setup {
        fn list<T: Clone>(first: &[T], then: Vec<T>) -> Vec<T> {
            first.iter().cloned().chain(then).collect()
        }
        Setup {
            kind: self.kind.or(defaults.kind),
            fixture: self.fixture.or_else(|| defaults.fixture.clone()),
            overlay: self.overlay.or_else(|| defaults.overlay.clone()),
            layers: list(&defaults.layers, self.layers),
            path_without: list(&defaults.path_without, self.path_without),
            remove: list(&defaults.remove, self.remove),
            renames: list(&defaults.renames, self.renames),
            symlinks: list(&defaults.symlinks, self.symlinks),
            config_home: self.config_home.or_else(|| defaults.config_home.clone()),
            in_history: self.in_history.or_else(|| defaults.in_history.clone()),
            remote_tags: self.remote_tags.or_else(|| defaults.remote_tags.clone()),
            shallow: self.shallow.or(defaults.shallow),
            steps: list(&defaults.steps, self.steps),
            env: list(&defaults.env, self.env),
            unset: list(&defaults.unset, self.unset),
            cwd: self.cwd.or_else(|| defaults.cwd.clone()),
            signal: self.signal.or_else(|| defaults.signal.clone()),
            settle: self.settle.or_else(|| defaults.settle.clone()),
        }
    }

    /// Every text of the setup, for a table row's placeholders.
    fn texts(&mut self) -> Vec<&mut String> {
        let mut texts: Vec<&mut String> = Vec::new();
        texts.extend(self.fixture.as_mut());
        texts.extend(self.overlay.as_mut());
        for layer in &mut self.layers {
            texts.push(&mut layer.dir);
            texts.extend(layer.at.as_mut());
        }
        texts.extend(self.path_without.iter_mut());
        texts.extend(self.remove.iter_mut());
        for (from, to) in self.renames.iter_mut().chain(self.symlinks.iter_mut()) {
            texts.push(from);
            texts.push(to);
        }
        texts.extend(self.config_home.as_mut());
        if let Some(remote) = &mut self.remote_tags {
            texts.push(&mut remote.file);
        }
        for step in &mut self.steps {
            texts.extend(step.command.iter_mut());
        }
        for (name, value) in &mut self.env {
            texts.push(name);
            texts.push(value);
        }
        texts.extend(self.cwd.as_mut());
        if let Some((name, file)) = &mut self.signal {
            texts.push(name);
            texts.push(file);
        }
        texts
    }
}

macro_rules! setup_of {
    ($from:expr) => {{
        let from = $from;
        Setup {
            kind: from.kind.as_ref().map(kind),
            fixture: from.fixture.as_ref().map(|path| path.as_str().to_owned()),
            overlay: from.overlay.as_ref().map(|path| path.as_str().to_owned()),
            layers: from
                .layers
                .iter()
                .map(|layer| Layer {
                    dir: layer.dir.as_str().to_owned(),
                    at: layer.at.as_ref().map(|at| at.as_str().to_owned()),
                })
                .collect(),
            path_without: from
                .path_without
                .iter()
                .map(|program| program.as_str().to_owned())
                .collect(),
            remove: from
                .remove
                .iter()
                .map(|file| file.as_str().to_owned())
                .collect(),
            renames: from.renames.iter().map(pair).collect(),
            symlinks: from.symlinks.iter().map(pair).collect(),
            config_home: from.config_home.as_ref().map(|dir| dir.as_str().to_owned()),
            in_history: from
                .in_history
                .as_ref()
                .map(|history| history.hash.as_ref().map(|hash| hash.as_str().to_owned())),
            remote_tags: from.remote_tags.as_ref().map(|remote| RemoteTags {
                file: remote.file.as_str().to_owned(),
                fetched: !remote.unfetched,
            }),
            shallow: from.shallow,
            steps: from.steps.iter().map(step).collect(),
            env: from
                .env
                .iter()
                .map(|var| (var.name.as_str().to_owned(), var.value.clone()))
                .collect(),
            unset: from
                .unset
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
            cwd: from.cwd.as_ref().map(|dir| dir.as_str().to_owned()),
            signal: from.signal.as_ref().map(|signal| {
                (
                    signal.name.as_str().to_owned(),
                    signal.file.as_str().to_owned(),
                )
            }),
            settle: from
                .settle
                .as_ref()
                .map(|seconds| seconds.as_str().to_owned()),
        }
    }};
}

fn kind(kind: &kdl::Kind) -> Kind {
    match kind {
        kdl::Kind::Relmap => Kind::Relmap,
        kdl::Kind::Kdlith => Kind::Kdlith,
        kdl::Kind::History => Kind::History,
        kdl::Kind::Program => Kind::Program,
    }
}

fn pair(pair: &kdl::PathPair) -> (String, String) {
    (pair.from.as_str().to_owned(), pair.to.as_str().to_owned())
}

fn step(step: &kdl::Step) -> Step {
    let (command, must_pass) = match step {
        kdl::Step::Step(command) => (command, true),
        kdl::Step::Try(command) => (command, false),
    };
    Step {
        command: command.words.clone(),
        must_pass,
    }
}

/// An expectation as written; paths and numbers are checked once the
/// case is whole.
fn expect(expect: &kdl::Expect) -> Raw {
    use kdl::Expect as E;
    let text = |text: &kdl::Text| text.as_str().to_owned();
    let path = |path: &kdl::RelPath| path.as_str().to_owned();
    match expect {
        E::Exit(exit) => Raw::Exit(exit.code),
        E::Stdout(found) => Raw::Done(Expect::Stdout(text(&found.text))),
        E::Stderr(found) => Raw::Done(Expect::Stderr(text(&found.text))),
        E::StdoutLacks(found) => Raw::Done(Expect::StdoutLacks(text(&found.text))),
        E::StderrLacks(found) => Raw::Done(Expect::StderrLacks(text(&found.text))),
        E::Errors(codes) => Raw::Done(Expect::Errors(
            codes
                .codes
                .iter()
                .map(|code| code.as_str().to_owned())
                .collect(),
        )),
        E::Absent(absent) => Raw::Done(Expect::NoNode {
            file: path(&absent.file),
            node: text(&absent.node),
        }),
        E::Json(file) => Raw::Done(Expect::Json(path(&file.file))),
        E::JsonFixture(file) => Raw::Done(Expect::JsonFixture(path(&file.file))),
        E::StdoutBytes(file) => Raw::Done(Expect::StdoutBytes(path(&file.file))),
        E::JsonAt(at) => Raw::Done(Expect::JsonAt {
            file: path(&at.file),
            pointer: text(&at.pointer),
        }),
        E::Written(written) => Raw::Done(Expect::Written {
            file: path(&written.file),
            oracle: path(&written.oracle),
        }),
        E::Records(file) => Raw::Done(Expect::Records(path(&file.file))),
        E::FileHolds(held) => Raw::Done(Expect::FileHolds {
            file: path(&held.file),
            text: text(&held.text),
        }),
        E::FileLacks(held) => Raw::Done(Expect::FileLacks {
            file: path(&held.file),
            text: text(&held.text),
        }),
        E::NoFile(file) => Raw::Done(Expect::NoFile(path(&file.file))),
        E::NoFilesBelow(file) => Raw::Done(Expect::NoFilesBelow(path(&file.file))),
        E::Overlap(overlap) => Raw::Overlap(path(&overlap.file), overlap.most),
        E::Alone(alone) => Raw::Done(Expect::Alone {
            file: path(&alone.file),
            name: text(&alone.name),
        }),
        E::Beside(beside) => Raw::Done(Expect::Beside {
            file: path(&beside.file),
            name: text(&beside.name),
            other: text(&beside.other),
        }),
    }
}

/// An expectation whose number is not yet checked.
#[derive(Clone, Debug)]
enum Raw {
    Done(Expect),
    Exit(i64),
    Overlap(String, i64),
}

/// A check as written, before its case is whole.
#[derive(Clone, Debug)]
struct RawCheck {
    name: Option<String>,
    command: Option<Vec<String>>,
    expects: Vec<Raw>,
}

fn expect_texts(expect: &mut Expect) -> Vec<&mut String> {
    match expect {
        Expect::Exit(_) | Expect::Overlap { .. } => Vec::new(),
        Expect::Errors(codes) => codes.iter_mut().collect(),
        Expect::Stdout(text)
        | Expect::Stderr(text)
        | Expect::StdoutLacks(text)
        | Expect::StderrLacks(text)
        | Expect::Json(text)
        | Expect::JsonFixture(text)
        | Expect::StdoutBytes(text)
        | Expect::Records(text)
        | Expect::NoFile(text)
        | Expect::NoFilesBelow(text) => vec![text],
        Expect::NoNode { file, node } => vec![file, node],
        Expect::JsonAt { file, pointer } => vec![file, pointer],
        Expect::Written { file, oracle } => vec![file, oracle],
        Expect::FileHolds { file, text } | Expect::FileLacks { file, text } => vec![file, text],
        Expect::Alone { file, name } => vec![file, name],
        Expect::Beside { file, name, other } => vec![file, name, other],
    }
}

/// Read every case file of `dir` (each `*.kdl` directly in it) under the
/// schema `schema`, as groups sorted by stem. `repo` is what paths are
/// shown from.
pub(crate) fn read(schema: &Path, dir: &Path, repo: &Path) -> Result<Vec<Group>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read the case directory {}: {error}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read the case directory {}: {error}", dir.display()))?;
    files.retain(|path| path.extension().is_some_and(|extension| extension == "kdl"));
    files.sort();
    if files.is_empty() {
        return Err(format!("{} holds no case file", dir.display()));
    }
    let shown = |path: &Path| {
        path.strip_prefix(repo)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let rendered = |records: &[DiagnosticRecord]| {
        records
            .iter()
            .map(DiagnosticRecord::render)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let definition = cases_kdl::load_with(
        &[schema],
        &Extensions::standard(),
        CheckScope::Complete,
        ReadOptions::new(),
    )
    .map_err(|records| {
        format!(
            "the case schema {} does not load:\n{}",
            schema.display(),
            rendered(&records)
        )
    })?;
    let reader = cases_kdl::reader(&definition)
        .map_err(|records| format!("the case schema has no reader:\n{}", rendered(&records)))?
        .link(CheckScope::Complete);
    let entries: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let reading = reader
        .collect(&entries)
        .map_err(|error| format!("cannot read the case files: {error}"))?;
    if reading.failed() {
        return Err(format!(
            "the case files do not read:\n{}",
            rendered(reading.diagnostics())
        ));
    }
    let mut groups: Vec<Group> = Vec::new();
    // Each file's items follow its document item: its defaults first,
    // then its cases and tables in the order written.
    let mut open: Option<(Group, Setup, BTreeSet<String>)> = None;
    let close = |open: Option<(Group, Setup, BTreeSet<String>)>,
                 groups: &mut Vec<Group>|
     -> Result<(), String> {
        if let Some((group, _, _)) = open {
            if group.cases.is_empty() {
                return Err(format!("{}: the file holds no case", group.path));
            }
            groups.push(group);
        }
        Ok(())
    };
    for item in reading.items() {
        match item {
            TypedItem::Document { path, .. } => {
                close(open.take(), &mut groups)?;
                let path = Path::new(path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
                };
                let stem = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !is_name(&stem) {
                    return Err(format!(
                        "{}: {stem:?} is no group name: lowercase letters and digits in words joined by - or .",
                        shown(&path)
                    ));
                }
                open = Some((
                    Group {
                        stem,
                        path: shown(&path),
                        cases: Vec::new(),
                    },
                    Setup::default(),
                    BTreeSet::new(),
                ));
            }
            TypedItem::Record { value, .. } | TypedItem::Declaration { value, .. } => {
                let Some((group, defaults, names)) = open.as_mut() else {
                    return Err("a case was read outside any case file".to_owned());
                };
                let at = |what: String| format!("{}: {what}", group.path);
                match value {
                    Item::Setup(setup) => *defaults = setup_of!(setup),
                    Item::Case(case) => {
                        let name = case.name.as_str().to_owned();
                        if !names.insert(name.clone()) {
                            return Err(at(format!("{name} is declared twice")));
                        }
                        let setup = setup_of!(case).under(defaults);
                        let mut checks = Vec::new();
                        if case.run.is_some() || !case.expects.is_empty() {
                            checks.push(RawCheck {
                                name: None,
                                command: case.run.clone(),
                                expects: case.expects.iter().map(expect).collect(),
                            });
                        }
                        for check in &case.checks {
                            checks.push(RawCheck {
                                name: Some(check.name.as_str().to_owned()),
                                command: Some(check.run.clone()),
                                expects: check.expects.iter().map(expect).collect(),
                            });
                        }
                        let whole = finish(&name, &group.stem, setup, checks)
                            .map_err(|problem| at(format!("case {name}: {problem}")))?;
                        group.cases.push(whole);
                    }
                    Item::Table(table) => {
                        let name = table.name.as_str().to_owned();
                        if !names.insert(name.clone()) {
                            return Err(at(format!("{name} is declared twice")));
                        }
                        if table.rows.is_empty() {
                            return Err(at(format!("table {name} has no row")));
                        }
                        let setup = setup_of!(&table.template).under(defaults);
                        let template = RawCheck {
                            name: None,
                            command: Some(table.template.run.clone()),
                            expects: table.template.expects.iter().map(expect).collect(),
                        };
                        let mut rows = BTreeSet::new();
                        for row in &table.rows {
                            let row_name = row.name.as_str();
                            if !rows.insert(row_name.to_owned()) {
                                return Err(at(format!(
                                    "table {name}: row {row_name} is declared twice"
                                )));
                            }
                            let unit = format!("{name}/{row_name}");
                            let (setup, check) = expand(row, setup.clone(), template.clone())
                                .map_err(|problem| at(format!("{unit}: {problem}")))?;
                            let whole = finish(&unit, &group.stem, setup, vec![check])
                                .map_err(|problem| at(format!("{unit}: {problem}")))?;
                            group.cases.push(whole);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    close(open.take(), &mut groups)?;
    groups.sort_by(|left, right| left.stem.cmp(&right.stem));
    Ok(groups)
}

/// A case, check, table, row or group name.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.split(['-', '.']).all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// A table row's values by key, in the order a row is spelled.
const ROW_KEYS: [&str; 9] = [
    "only",
    "target",
    "rec",
    "verb",
    "layer",
    "tools",
    "flags",
    "args",
    "stub-tools",
];

/// The value a row gives a key: none when it gives none. A key that is
/// no row value is an error.
fn row_value<'a>(row: &'a kdl::Row, key: &str) -> Result<Option<&'a str>, String> {
    let text = match key {
        "only" => row.only.as_ref(),
        "target" => row.target.as_ref(),
        "rec" => row.rec.as_ref(),
        "verb" => row.verb.as_ref(),
        "layer" => row.layer.as_ref(),
        "tools" => row.tools.as_ref(),
        "flags" => row.flags.as_ref(),
        "args" => row.args.as_ref(),
        "stub-tools" => row.stub_tools.as_ref(),
        _ => return Err(format!("%row.{key}% names no row value")),
    };
    Ok(text.map(|text| text.as_str()))
}

/// The key of a text that is one `%row.KEY%` and nothing else.
fn alone(text: &str) -> Option<&str> {
    text.strip_prefix("%row.")
        .and_then(|rest| rest.strip_suffix('%'))
        .filter(|key| !key.contains('%'))
}

/// `text` with every `%row.KEY%` spelled from the row, each key noted
/// as used.
fn spelled(text: &str, row: &kdl::Row, used: &mut BTreeSet<String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("%row.") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "%row.".len()..];
        let end = after
            .find('%')
            .ok_or_else(|| format!("{text:?} opens a %row. placeholder it never closes"))?;
        let key = &after[..end];
        let Some(found) = row_value(row, key)? else {
            return Err(format!("the row gives no {key} for %row.{key}%"));
        };
        used.insert(key.to_owned());
        out.push_str(found);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn spell(text: &mut String, row: &kdl::Row, used: &mut BTreeSet<String>) -> Result<(), String> {
    *text = spelled(text, row, used)?;
    Ok(())
}

/// A command's words with their placeholders spelled. A word that is a
/// placeholder by itself becomes the value's words, split at spaces, and
/// no word when the row gives none.
fn command(
    words: &mut Vec<String>,
    row: &kdl::Row,
    used: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut out = Vec::with_capacity(words.len());
    for word in std::mem::take(words) {
        if let Some(key) = alone(&word) {
            let value = row_value(row, key)?;
            used.insert(key.to_owned());
            out.extend(
                value
                    .into_iter()
                    .flat_map(str::split_whitespace)
                    .map(str::to_owned),
            );
        } else {
            out.push(spelled(&word, row, used)?);
        }
    }
    *words = out;
    Ok(())
}

/// A table row's case: the template spelled from the row, the row's
/// `exit` in place of the template's. An unused row value is refused;
/// so is an empty placeholder, but in a whole command word or layer.
fn expand(
    row: &kdl::Row,
    mut setup: Setup,
    mut check: RawCheck,
) -> Result<(Setup, RawCheck), String> {
    let mut used = BTreeSet::new();
    let mut layers = Vec::new();
    for mut layer in std::mem::take(&mut setup.layers) {
        if layer.dir == "%row.layer%" && layer.at.is_none() && row_value(row, "layer")?.is_none() {
            used.insert("layer".to_owned());
            continue;
        }
        spell(&mut layer.dir, row, &mut used)?;
        if let Some(at) = layer.at.as_mut() {
            spell(at, row, &mut used)?;
        }
        layers.push(layer);
    }
    setup.layers = layers;
    for step in &mut setup.steps {
        command(&mut step.command, row, &mut used)?;
    }
    setup.steps.retain(|step| !step.command.is_empty());
    command(
        check.command.as_mut().expect("a template runs a command"),
        row,
        &mut used,
    )?;
    for text in setup.texts() {
        spell(text, row, &mut used)?;
    }
    for raw in &mut check.expects {
        match raw {
            Raw::Done(expect) => {
                for text in expect_texts(expect) {
                    spell(text, row, &mut used)?;
                }
            }
            Raw::Overlap(file, _) => spell(file, row, &mut used)?,
            Raw::Exit(_) => {}
        }
    }
    for key in ROW_KEYS {
        if row_value(row, key)?.is_some() && !used.contains(key) {
            return Err(format!("the template uses no %row.{key}%"));
        }
    }
    if let Some(code) = row.exit {
        check.expects.retain(|raw| !matches!(raw, Raw::Exit(_)));
        check.expects.insert(0, Raw::Exit(code));
    }
    Ok((setup, check))
}

/// A case made whole: required fields present, the fields that do not
/// combine refused, every path checked.
fn finish(name: &str, group: &str, setup: Setup, checks: Vec<RawCheck>) -> Result<Case, String> {
    let kind = setup.kind.ok_or("no kind")?;
    let fixture = safe_relative(&setup.fixture.ok_or("no fixture")?)?;
    let scenario = checks.iter().any(|check| check.name.is_some());
    if scenario && checks.iter().any(|check| check.name.is_none()) {
        return Err("a case runs one command or holds checks, not both".to_owned());
    }
    if scenario && kind == Kind::History {
        return Err("a history case runs no command; it holds no check".to_owned());
    }
    let mut names = BTreeSet::new();
    for check in checks.iter().filter_map(|check| check.name.as_ref()) {
        if !names.insert(check) {
            return Err(format!("check {check} is declared twice"));
        }
    }
    if checks.is_empty() || checks.iter().any(|check| check.expects.is_empty()) {
        return Err("no expectation; a case that checks nothing proves nothing".to_owned());
    }
    let has_command = |check: &RawCheck| check.command.as_ref().is_some_and(|run| !run.is_empty());
    if kind != Kind::History && !checks.iter().all(has_command) {
        return Err("no run line".to_owned());
    }
    if kind == Kind::History && checks.iter().any(|check| check.command.is_some()) {
        return Err("a history case takes no run line".to_owned());
    }
    if kind == Kind::History && !setup.path_without.is_empty() {
        return Err("a history case needs git; it takes no path-without".to_owned());
    }
    if kind != Kind::Relmap && setup.in_history.is_some() {
        return Err("only a relmap case runs in history".to_owned());
    }
    if setup.remote_tags.is_some() && setup.in_history.is_none() {
        return Err(
            "`remote-tags` needs `in-history`: it serves the materialised history".to_owned(),
        );
    }
    if setup.shallow.is_some() && setup.in_history.is_none() {
        return Err("`shallow` needs `in-history`: it cuts the materialised history".to_owned());
    }
    if setup.shallow.is_some() && setup.remote_tags.is_some() {
        return Err(
            "`shallow` and `remote-tags` do not combine: the shallow checkout keeps no remote"
                .to_owned(),
        );
    }
    if setup.config_home.is_some() && (kind != Kind::Relmap || setup.in_history.is_some()) {
        return Err(
            "`config-home` needs a relmap case outside history: the materialised \
                    history fences the global git configuration away"
                .to_owned(),
        );
    }
    for program in &setup.path_without {
        if program.contains('/') {
            return Err(format!("{program} must be a bare program name"));
        }
    }
    let shallow = match setup.shallow {
        None => None,
        Some(depth) => Some(
            u32::try_from(depth)
                .ok()
                .filter(|depth| *depth > 0)
                .ok_or("`shallow` takes a depth of 1 or more")?,
        ),
    };
    let settle = match &setup.settle {
        None => None,
        Some(seconds) => Some(
            seconds
                .parse::<f64>()
                .ok()
                .filter(|seconds| (0.0..=30.0).contains(seconds))
                .ok_or("`settle` needs seconds from 0 to 30")?,
        ),
    };
    let mut layers = Vec::new();
    for layer in setup.layers {
        layers.push(Layer {
            dir: safe_relative(&layer.dir)?,
            at: layer.at.as_deref().map(safe_relative).transpose()?,
        });
    }
    let pairs = |pairs: Vec<(String, String)>| -> Result<Vec<(String, String)>, String> {
        pairs
            .into_iter()
            .map(|(from, to)| Ok((safe_relative(&from)?, safe_relative(&to)?)))
            .collect()
    };
    let mut whole = Vec::new();
    for check in checks {
        let mut expects = Vec::new();
        for raw in check.expects {
            expects.push(match raw {
                Raw::Exit(code) => Expect::Exit(
                    i32::try_from(code).map_err(|_| format!("exit code {code} is out of range"))?,
                ),
                Raw::Overlap(file, most) => Expect::Overlap {
                    file: after_run(&file)?,
                    most: usize::try_from(most).map_err(|_| format!("{most} is not a count"))?,
                },
                Raw::Done(expect) => placed(expect)?,
            });
        }
        whole.push(Check {
            name: check.name,
            command: check.command.unwrap_or_default(),
            expects,
        });
    }
    Ok(Case {
        name: name.to_owned(),
        group: group.to_owned(),
        kind,
        fixture,
        overlay: setup.overlay.as_deref().map(safe_relative).transpose()?,
        layers,
        path_without: setup.path_without,
        remove: setup
            .remove
            .iter()
            .map(|file| safe_relative(file))
            .collect::<Result<_, _>>()?,
        renames: pairs(setup.renames)?,
        symlinks: pairs(setup.symlinks)?,
        config_home: setup
            .config_home
            .as_deref()
            .map(safe_relative)
            .transpose()?,
        in_history: setup.in_history,
        remote_tags: match setup.remote_tags {
            Some(remote) => Some(RemoteTags {
                file: safe_relative(&remote.file)?,
                fetched: remote.fetched,
            }),
            None => None,
        },
        shallow,
        steps: setup.steps,
        env: setup.env,
        unset: setup.unset,
        cwd: setup.cwd.as_deref().map(safe_relative).transpose()?,
        signal: match setup.signal {
            Some((name, file)) => Some((name, safe_relative(&file)?)),
            None => None,
        },
        settle,
        checks: whole,
    })
}

/// An expectation with its paths checked and its texts as the run
/// compares them: `\n` in a file text is a line break, and error codes
/// compare sorted.
fn placed(expect: Expect) -> Result<Expect, String> {
    Ok(match expect {
        Expect::Errors(mut codes) => {
            codes.sort();
            Expect::Errors(codes)
        }
        Expect::NoNode { file, node } => Expect::NoNode {
            file: safe_relative(&file)?,
            node,
        },
        Expect::Json(file) => Expect::Json(safe_relative(&file)?),
        Expect::JsonFixture(file) => Expect::JsonFixture(safe_relative(&file)?),
        Expect::StdoutBytes(file) => Expect::StdoutBytes(safe_relative(&file)?),
        Expect::Records(file) => Expect::Records(safe_relative(&file)?),
        Expect::JsonAt { file, pointer } => {
            if !pointer.starts_with('/') {
                return Err(format!("the JSON pointer {pointer} must start with /"));
            }
            Expect::JsonAt {
                file: safe_relative(&file)?,
                pointer,
            }
        }
        Expect::Written { file, oracle } => Expect::Written {
            file: after_run(&file)?,
            oracle: safe_relative(&oracle)?,
        },
        Expect::FileHolds { file, text } => Expect::FileHolds {
            file: after_run(&file)?,
            text: text.replace("\\n", "\n"),
        },
        Expect::FileLacks { file, text } => Expect::FileLacks {
            file: after_run(&file)?,
            text: text.replace("\\n", "\n"),
        },
        Expect::NoFile(file) => Expect::NoFile(after_run(&file)?),
        Expect::NoFilesBelow(file) => Expect::NoFilesBelow(after_run(&file)?),
        Expect::Alone { file, name } => Expect::Alone {
            file: after_run(&file)?,
            name,
        },
        Expect::Beside { file, name, other } => Expect::Beside {
            file: after_run(&file)?,
            name,
            other,
        },
        other => other,
    })
}

/// A path an expectation looks at after the run: in the composed tree,
/// or, written `%case%/PATH`, in the case's own directory.
fn after_run(path: &str) -> Result<String, String> {
    safe_relative(path.strip_prefix("%case%/").unwrap_or(path))?;
    Ok(path.to_owned())
}

/// A case's path names a place inside the fixture tree: relative, and
/// with no parent step.
fn safe_relative(path: &str) -> Result<String, String> {
    let escapes =
        path.starts_with('/') || path.split('/').any(|part| part == ".." || part.is_empty());
    if escapes {
        Err(format!("{path} must be a relative path inside the fixture"))
    } else {
        Ok(path.to_owned())
    }
}
