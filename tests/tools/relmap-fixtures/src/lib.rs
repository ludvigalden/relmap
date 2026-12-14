//! The relmap fixture harness: runs the relmap and kdlith binaries as
//! child processes over scratch copies of the committed fixtures and
//! checks each run against the case files.

mod args;
mod cases;
mod civil;
mod history;
mod json;
mod protocol;
mod records;
mod scratch;
mod translate;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::time::{Duration, Instant};

use args::Options;
use cases::{Case, Check, Expect, Group, Kind};

/// The id the tool store names this host's entries and lock lines by
/// (`linux-x64-gnu`, `macos-arm64`), so a case's expectation holds on
/// any host; an unsupported host leaves `%platform%` unspelled, and the
/// expectation then fails.
fn host_platform() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        tool_store::Platform::detect().map_or_else(|_| "%platform%".to_owned(), |p| p.id())
    })
}

/// `0` every selected case passed, `1` a case failed, `2` the run could
/// not start: a usage error, a missing binary or git, an unreadable
/// case file or fixture, or a selection of no cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Passed,
    Failed,
    Setup,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        match exit {
            Exit::Passed => Self::SUCCESS,
            Exit::Failed => Self::from(1),
            Exit::Setup => Self::from(2),
        }
    }
}

/// Run the harness over `argv` (without the program name).
pub fn run(argv: Vec<OsString>) -> Exit {
    let options = match args::parse(argv) {
        Ok(args::Parsed::Run(options)) => options,
        Ok(args::Parsed::Help) => {
            print!("{}", args::HELP);
            return Exit::Passed;
        }
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            return Exit::Setup;
        }
    };
    match prepare(&options) {
        Ok(groups) => execute(&options, &groups),
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            Exit::Setup
        }
    }
}

/// Read the case files, select the cases, and prove every input the
/// selection needs is present before any case runs.
fn prepare(options: &Options) -> Result<Vec<Group>, String> {
    let all = cases::read(&options.schema(), &options.cases(), &options.repo)?;
    history_kinds(&all)?;
    let groups = select(all, &options.selected, options.only.as_deref())?;
    if options.list {
        return Ok(groups);
    }
    for case in groups.iter().flat_map(|group| &group.cases) {
        let at = || format!("case {}/{}", case.group, case.name);
        let fixture = options.fixtures().join(&case.fixture);
        if !fixture.is_dir() {
            return Err(format!(
                "{}: fixture {} is not a directory",
                at(),
                fixture.display()
            ));
        }
        if let Some(overlay) = &case.overlay {
            let dir = fixture.join("scenarios").join(overlay);
            if !dir.is_dir() {
                return Err(format!(
                    "{}: overlay {} is not a directory",
                    at(),
                    dir.display()
                ));
            }
        }
        for layer in &case.layers {
            let dir = options.fixtures().join(&layer.dir);
            if !dir.is_dir() {
                return Err(format!(
                    "{}: layer {} is not a directory",
                    at(),
                    dir.display()
                ));
            }
        }
    }
    let library = options.library();
    if !library.is_dir() {
        return Err(format!(
            "profile library {} is not a directory",
            library.display()
        ));
    }
    for kind in [Kind::Relmap, Kind::Kdlith, Kind::History, Kind::Program] {
        let needed = groups
            .iter()
            .flat_map(|group| &group.cases)
            .any(|case| case.kind == kind || (kind == Kind::History && case.in_history.is_some()));
        if needed {
            require_tool(options, kind)?;
        }
    }
    Ok(groups)
}

/// The group holding a pass and a fail case for each reference kind.
const HISTORY_GROUP: &str = "released-history";

/// The group holding a case for each vet rule that reads a sealed record
/// and either skips a pinned release or checks its integrity.
const PINNED_GROUP: &str = "sealed-pins";

/// Refuse a suite lacking, for a reference kind, a case named after it
/// that passes and a `KIND-never-held` that fails, or, for a vet rule
/// that reads a sealed record, its `pinned-RULE` case.
fn history_kinds(groups: &[Group]) -> Result<(), String> {
    let exits = |group: &str, name: &str| -> Vec<i32> {
        groups
            .iter()
            .filter(|held| held.stem == group)
            .flat_map(|group| &group.cases)
            .filter(|case| case.name == name)
            .flat_map(|case| &case.checks)
            .flat_map(|check| &check.expects)
            .filter_map(|expect| match expect {
                Expect::Exit(code) => Some(*code),
                _ => None,
            })
            .collect()
    };
    for kind in changelog_model::ReferenceKind::ALL {
        let name = kind.name();
        for (case, exit) in [(name.to_owned(), 0), (format!("{name}-never-held"), 1)] {
            if exits(HISTORY_GROUP, &case) != [exit] {
                return Err(format!(
                    "reference kind {name} needs case {HISTORY_GROUP}/{case} expecting exit {exit}"
                ));
            }
        }
    }
    // A rule that reads present state must leave a pinned release alone
    // (it passes); an integrity rule must catch what it checks (it fails).
    for rule in changelog_model::SealedRule::all() {
        let exit = match rule.disposition() {
            changelog_model::Disposition::SkippedForPinned => 0,
            changelog_model::Disposition::Integrity => 1,
            changelog_model::Disposition::RecordOnly => continue,
        };
        let case = format!("pinned-{}", rule.name());
        if exits(PINNED_GROUP, &case) != [exit] {
            return Err(format!(
                "sealed rule {} needs case {PINNED_GROUP}/{case} expecting exit {exit}",
                rule.name()
            ));
        }
    }
    Ok(())
}

/// `pattern`, where `*` stands for any run of characters, matches all of
/// `text`.
fn glob(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((head, rest)) => {
            let Some(after) = text.strip_prefix(head) else {
                return false;
            };
            (0..=after.len())
                .filter(|at| after.is_char_boundary(*at))
                .any(|at| glob(rest, &after[at..]))
        }
    }
}

/// `case` cut down to the checks `keep` names; `None` when it keeps none.
fn keeping(case: &Case, keep: impl Fn(&Check) -> bool) -> Option<Case> {
    let checks: Vec<Check> = case
        .checks
        .iter()
        .filter(|check| keep(check))
        .cloned()
        .collect();
    (!checks.is_empty()).then(|| Case {
        checks,
        ..case.clone()
    })
}

/// The groups `names` select (all when none is named), then the cases
/// `only` matches, by `CASE` or `CASE/CHECK`. A name is `GROUP`,
/// `GROUP/CASE` (a row is `TABLE/ROW`) or `GROUP/CASE/CHECK`.
fn select(all: Vec<Group>, names: &[String], only: Option<&str>) -> Result<Vec<Group>, String> {
    let mut chosen: BTreeMap<String, Vec<Case>> = BTreeMap::new();
    if names.is_empty() {
        for group in &all {
            chosen.insert(group.stem.clone(), group.cases.clone());
        }
    }
    for name in names {
        let (stem, rest) = name.split_once('/').unwrap_or((name, ""));
        let group = all
            .iter()
            .find(|group| group.stem == stem)
            .ok_or_else(|| format!("no case file named {stem}"))?;
        let picked: Vec<Case> = if rest.is_empty() {
            group.cases.clone()
        } else if let Some(case) = group.cases.iter().find(|case| case.name == rest) {
            vec![case.clone()]
        } else {
            let found = rest.rsplit_once('/').and_then(|(case, check)| {
                let case = group.cases.iter().find(|found| found.name == case)?;
                keeping(case, |part| part.name.as_deref() == Some(check))
            });
            vec![found.ok_or_else(|| format!("no case named {rest} in {}", group.path))?]
        };
        let into = chosen.entry(stem.to_owned()).or_default();
        for case in picked {
            match into.iter_mut().find(|held| held.name == case.name) {
                Some(held) if held.checks.len() < case.checks.len() => *held = case,
                Some(held) => {
                    for check in case.checks {
                        if !held.checks.iter().any(|kept| kept.name == check.name) {
                            held.checks.push(check);
                        }
                    }
                }
                None => into.push(case),
            }
        }
    }
    let mut groups = Vec::new();
    for group in all {
        let Some(mut picked) = chosen.remove(&group.stem) else {
            continue;
        };
        // Document order, whatever order the names came in.
        let order = |case: &Case| group.cases.iter().position(|held| held.name == case.name);
        picked.sort_by_key(order);
        for case in &mut picked {
            if let Some(written) = group.cases.iter().find(|held| held.name == case.name) {
                case.checks.sort_by_key(|check| {
                    written
                        .checks
                        .iter()
                        .position(|held| held.name == check.name)
                });
            }
        }
        if let Some(only) = only {
            picked = picked
                .iter()
                .filter_map(|case| {
                    if glob(only, &case.name) {
                        Some(case.clone())
                    } else {
                        keeping(case, |check| {
                            check.name.is_some() && glob(only, &case.part(check))
                        })
                    }
                })
                .collect();
        }
        if !picked.is_empty() {
            groups.push(Group {
                cases: picked,
                ..group
            });
        }
    }
    if groups.is_empty() {
        return Err("the selection holds no case; an empty run proves nothing".to_owned());
    }
    Ok(groups)
}

fn require_tool(options: &Options, kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Relmap => require_binary("--relmap", options.relmap.as_deref()),
        Kind::Kdlith => require_binary("--kdlith", options.kdlith.as_deref()),
        Kind::History => {
            let output = Command::new(&options.git)
                .arg("--version")
                .output()
                .map_err(|error| {
                    format!("git ({}) cannot be run: {error}", options.git.display())
                })?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "git ({}) --version exited {}",
                    options.git.display(),
                    output.status
                ))
            }
        }
        Kind::Program => Ok(()),
    }
}

fn require_binary(flag: &str, path: Option<&Path>) -> Result<(), String> {
    let path = path.ok_or_else(|| format!("a selected case needs {flag} <FILE>"))?;
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("{flag} {} is not a file", path.display()))
    }
}

/// What one named part of a group came to: a case, or a scenario's
/// check, by the name it is reported under.
pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) verdict: Verdict,
    /// The expectations it checked.
    pub(crate) checks: usize,
    pub(crate) millis: u128,
}

pub(crate) enum Verdict {
    Passed(Vec<String>),
    Failed(Vec<String>),
    /// It could not be put to the test: its tree could not be composed,
    /// or a step before its command failed.
    Errored(Vec<String>),
}

fn execute(options: &Options, groups: &[Group]) -> Exit {
    if options.list && options.structured {
        return protocol::list(groups);
    }
    if options.list {
        for group in groups {
            if !options.names {
                println!("{}", group.stem);
                continue;
            }
            for case in &group.cases {
                if case.scenario() {
                    for check in &case.checks {
                        println!("{}/{}", group.stem, case.part(check));
                    }
                } else {
                    println!("{}/{}", group.stem, case.name);
                }
            }
        }
        return Exit::Passed;
    }
    let mut records = match options.records.as_deref().map(protocol::Records::create) {
        Some(Ok(records)) => Some(records),
        Some(Err(message)) => {
            eprintln!("relmap-fixtures: {message}");
            return Exit::Setup;
        }
        None => None,
    };
    let root = match scratch::Root::create(options.scratch.as_deref()) {
        Ok(root) => root,
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            return Exit::Setup;
        }
    };
    let mut failed = 0usize;
    let (mut parts_run, mut parts_failed) = (0usize, 0usize);
    let mut index = 0usize;
    for group in groups {
        if let Some(records) = &mut records {
            records.start(group);
        }
        let started = Instant::now();
        let mut parts = Vec::new();
        for case in &group.cases {
            parts.extend(run_case(options, &root, index, case));
            index += 1;
        }
        let millis = started.elapsed().as_millis();
        let bad = parts
            .iter()
            .filter(|part| !matches!(part.verdict, Verdict::Passed(_)))
            .count();
        parts_run += parts.len();
        parts_failed += bad;
        if let Some(records) = &mut records {
            records.group(group, &parts, millis);
        }
        for part in &parts {
            let shown = format!("{}/{}", group.stem, part.name);
            match &part.verdict {
                Verdict::Passed(detail) => {
                    println!("  ok {shown} ({}ms)", part.millis);
                    for line in detail {
                        println!("    {line}");
                    }
                }
                // To a reader of the lines a case that could not be set
                // up is a failed one; the records keep the two apart.
                Verdict::Failed(problems) | Verdict::Errored(problems) => {
                    let setup = if matches!(part.verdict, Verdict::Errored(_)) {
                        "setup: "
                    } else {
                        ""
                    };
                    println!("  FAILED {shown} ({}ms)", part.millis);
                    for problem in problems {
                        eprintln!("{shown}: {setup}{problem}");
                    }
                }
            }
        }
        if bad == 0 {
            println!("ok {} ({millis}ms)", group.stem);
        } else {
            failed += 1;
            println!("FAILED {} ({millis}ms)", group.stem);
        }
    }
    if let Some(records) = &mut records {
        records.end(groups.len());
    }
    let kept = root.finish(options.keep);
    println!(
        "named: cases={parts_run} passed={} failed={parts_failed}",
        parts_run - parts_failed
    );
    println!(
        "summary: cases={} passed={} failed={failed}",
        groups.len(),
        groups.len() - failed
    );
    let written = records.map_or(Ok(()), protocol::Records::finish);
    match (kept, written) {
        (Err(message), _) | (_, Err(message)) => {
            eprintln!("relmap-fixtures: {message}");
            Exit::Failed
        }
        _ if failed > 0 => Exit::Failed,
        _ => Exit::Passed,
    }
}

/// Compose one case and run its checks, each part's verdict in order. A
/// case that could not be put to the test at all (its tree could not be
/// composed, or a step before its commands failed) errs in every part.
fn run_case(options: &Options, root: &scratch::Root, index: usize, case: &Case) -> Vec<Part> {
    let started = Instant::now();
    match run_checks(options, root, index, case) {
        Ok(parts) => parts,
        Err(problems) => {
            let millis = started.elapsed().as_millis();
            case.checks
                .iter()
                .map(|check| Part {
                    name: case.part(check),
                    verdict: Verdict::Errored(problems.clone()),
                    checks: 0,
                    millis,
                })
                .collect()
        }
    }
}

/// Every file of the composed tree, by its path from the tree, with its
/// bytes or its link's target: what a scenario's checks must leave as
/// they found it. git's index is left out, since reading a repository
/// may refresh it.
fn snapshot(dir: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, String> {
    fn walk(top: &Path, dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) -> Result<(), String> {
        let entries = std::fs::read_dir(dir)
            .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
        for entry in entries {
            let path = entry
                .map_err(|error| format!("cannot read {}: {error}", dir.display()))?
                .path();
            let inside = path.strip_prefix(top).unwrap_or(&path).to_path_buf();
            if inside == Path::new(".git/index") {
                continue;
            }
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                // Gone since the directory was listed: a lock file a
                // process held for a moment is not part of the tree.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
            };
            if meta.is_dir() {
                into.insert(inside, Vec::new());
                walk(top, &path, into)?;
            } else if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
                into.insert(inside, target.into_os_string().into_encoded_bytes());
            } else {
                let bytes = std::fs::read(&path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
                into.insert(inside, bytes);
            }
        }
        Ok(())
    }
    let mut into = BTreeMap::new();
    walk(dir, dir, &mut into)?;
    Ok(into)
}

/// What differs between two snapshots, by path.
fn changed(before: &BTreeMap<PathBuf, Vec<u8>>, after: &BTreeMap<PathBuf, Vec<u8>>) -> Vec<String> {
    let mut paths: Vec<String> = before
        .iter()
        .filter(|(path, bytes)| after.get(*path) != Some(bytes))
        .map(|(path, _)| path.display().to_string())
        .chain(
            after
                .keys()
                .filter(|path| !before.contains_key(*path))
                .map(|path| path.display().to_string()),
        )
        .collect();
    paths.sort();
    paths
}

fn run_checks(
    options: &Options,
    root: &scratch::Root,
    index: usize,
    case: &Case,
) -> Result<Vec<Part>, Vec<String>> {
    let started = Instant::now();
    let dir = root
        .compose(index, case, &options.fixtures(), &options.library())
        .map_err(|message| vec![message])?;
    for (from, to) in &case.renames {
        let target = dir.join(to);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| vec![format!("cannot create {}: {error}", parent.display())])?;
        }
        std::fs::rename(dir.join(from), &target).map_err(|error| {
            vec![format!(
                "cannot move {} to {}: {error}",
                dir.join(from).display(),
                target.display()
            )]
        })?;
    }
    for file in &case.remove {
        let path = dir.join(file);
        std::fs::remove_file(&path)
            .map_err(|error| vec![format!("cannot remove {}: {error}", path.display())])?;
    }
    for (link, target) in &case.symlinks {
        let path = dir.join(link);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| vec![format!("cannot create {}: {error}", parent.display())])?;
        }
        std::os::unix::fs::symlink(target, &path)
            .map_err(|error| vec![format!("cannot link {}: {error}", path.display())])?;
    }
    let history = match &case.in_history {
        Some(head) => {
            let map =
                history::materialise_in(&options.git, &dir, &root.case_dir(index), head.as_deref())
                    .map_err(|message| vec![message])?;
            translate::into_tree(&dir.join("changelog"), &map).map_err(|message| vec![message])?;
            // Version files where they live, and where they lived before
            // (still read, and moved by `relmap map`).
            for at in ["changelog/versions", ".config/generated/releases"] {
                translate::into_version_files(&dir.join(at), &map)
                    .map_err(|message| vec![message])?;
            }
            if let Some(depth) = case.shallow {
                history::make_shallow(&options.git, &dir, &root.case_dir(index), depth)
                    .map_err(|message| vec![message])?;
            }
            if let Some(remote) = &case.remote_tags {
                history::serve_remote(
                    &options.git,
                    &dir,
                    &root.case_dir(index),
                    &dir.join(&remote.file),
                    &map,
                    remote.fetched,
                )
                .map_err(|message| vec![message])?;
            }
            Some(map)
        }
        None => None,
    };
    if case.kind == Kind::History {
        let check = &case.checks[0];
        let report = history::check(&options.git, &dir, &root.case_dir(index))
            .map_err(|message| vec![message])?;
        let problems: Vec<String> = check
            .expects
            .iter()
            .filter(|expect| !matches!(expect, Expect::Exit(0)))
            .map(|expect| format!("expectation {expect:?} does not apply to a history case"))
            .chain(report.problems)
            .collect();
        let verdict = if problems.is_empty() {
            Verdict::Passed(report.detail)
        } else {
            Verdict::Failed(problems)
        };
        return Ok(vec![Part {
            name: case.part(check),
            verdict,
            checks: check.expects.len(),
            millis: started.elapsed().as_millis(),
        }]);
    }
    let case_dir = root.case_dir(index);
    // The kdlith binary the harness was given, for a relmap case whose
    // map formats with the real formatter.
    let kdlith = options.kdlith.as_ref().map_or_else(
        || "%kdlith%".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    // What `%tree%`, `%case%`, `%kdlith%` and `%repo%` stand for in a
    // case's words.
    // In a materialised history a fixture hash stands for its real
    // commit, as it does in the changelog's documents.
    let spelled = |word: &str| -> String {
        let word = word
            .replace("%tree%", &dir.to_string_lossy())
            .replace("%case%", &case_dir.to_string_lossy())
            .replace("%kdlith%", &kdlith)
            .replace("%repo%", &options.repo.to_string_lossy())
            .replace("%platform%", host_platform());
        match &history {
            Some(map) => translate::into_word(&word, map),
            None => word,
        }
    };
    let home = case_dir.join("home");
    let tmp = case_dir.join("tmp");
    // A directory of relmap shims on the harness's PATH would make
    // a case's tool its shim, running the machine's relmap against
    // the case's map: no case sees one, as relmap's store never does.
    let mut path: Option<OsString> = Some(path_without_shims(
        std::env::var_os("PATH").unwrap_or_default(),
    ));
    if !case.path_without.is_empty() {
        path = Some(path_without(&case.path_without).map_err(|message| vec![message])?);
    }
    if matches!(case.kind, Kind::Relmap | Kind::Program) {
        // relmap reads git's ignore rules, whose global excludes file the
        // developer's own configuration names: a case's home and config
        // home are its own, so no case reads the developer's. Its tool
        // store and its scratch directories lie there too.
        for made in [&home, &tmp] {
            std::fs::create_dir_all(made)
                .map_err(|error| vec![format!("cannot create {}: {error}", made.display())])?;
        }
        if let Some(config) = &case.config_home {
            scratch::copy_tree(
                &options.fixtures().join(config),
                &home.join(".config"),
                None,
            )
            .map_err(|message| vec![message])?;
        }
        // The stub tool and relmap itself, by name, ahead of whatever the
        // case's PATH holds.
        if let Some(stub) = &options.stub {
            let bin = case_dir.join("bin");
            std::fs::create_dir_all(&bin)
                .map_err(|error| vec![format!("cannot create {}: {error}", bin.display())])?;
            for (name, target) in [("stub", Some(stub)), ("relmap", options.relmap.as_ref())] {
                if let Some(target) = target {
                    std::os::unix::fs::symlink(target, bin.join(name)).map_err(|error| {
                        vec![format!("cannot link {name} into the case PATH: {error}")]
                    })?;
                }
            }
            let rest = path
                .take()
                .or_else(|| std::env::var_os("PATH"))
                .unwrap_or_default();
            let mut dirs = vec![bin];
            dirs.extend(std::env::split_paths(&rest));
            path = Some(
                std::env::join_paths(dirs)
                    .map_err(|error| vec![format!("cannot build the case PATH: {error}")])?,
            );
        }
    }
    // One environment for the case's steps and its commands.
    let dress = |command: &mut Command| {
        // git never looks above the case for a repository, so a case
        // without one runs outside git wherever the scratch root lies.
        command.env("GIT_CEILING_DIRECTORIES", &case_dir);
        command.env(
            history::GIT_CONFIG_PARAMETERS.0,
            history::GIT_CONFIG_PARAMETERS.1,
        );
        if matches!(case.kind, Kind::Relmap | Kind::Program) {
            command.env("HOME", &home);
            command.env("XDG_CONFIG_HOME", home.join(".config"));
            command.env("TMPDIR", &tmp);
            command.env("GIT_CONFIG_NOSYSTEM", "1");
            command.env_remove("GIT_CONFIG_GLOBAL");
            command.env_remove("XDG_CACHE_HOME");
            command.env_remove("RELMAP_STORE");
            command.env_remove("RELMAP_STORE_FAULT");
            command.env_remove("RELMAP_MEMINFO");
            // The harness runs as a task: its own root and tools are no
            // case's.
            command.env_remove("RELMAP_SHIM_ROOT");
            command.env_remove("RELMAP_SHIM_TOOL");
            // No case reads the cgroup the harness runs in: one names
            // a cgroup of its own tree where it needs one.
            command.env("RELMAP_CGROUP", "");
            command.env_remove("RELMAP_PLATFORM");
            command.env_remove("STUB_VERSION");
            for (name, value) in [
                ("GIT_AUTHOR_NAME", "A Fixture"),
                ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
                ("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z"),
                ("GIT_COMMITTER_NAME", "A Fixture"),
                ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
                ("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z"),
            ] {
                command.env(name, value);
            }
        }
        if history.is_some() {
            command.envs(history::fenced_env(&case_dir));
        }
        if let Some(path) = &path {
            command.env("PATH", path);
        }
        for name in &case.unset {
            command.env_remove(name);
        }
        for (name, value) in &case.env {
            command.env(name, spelled(value));
        }
    };
    for step in &case.steps {
        let words: Vec<String> = step.command.iter().map(|word| spelled(word)).collect();
        let Some((first, rest)) = words.split_first() else {
            continue;
        };
        let step_program = match first.as_str() {
            "relmap" => options.relmap.clone(),
            "stub" => options.stub.clone(),
            other => Some(PathBuf::from(other)),
        };
        let Some(step_program) = step_program else {
            return Err(vec![format!("step {first}: the binary was not given")]);
        };
        let mut command = Command::new(&step_program);
        command.args(rest).current_dir(&dir);
        dress(&mut command);
        let output = command
            .output()
            .map_err(|error| vec![format!("cannot run step {first}: {error}")])?;
        if step.must_pass && !output.status.success() {
            return Err(vec![
                format!("step `{}` exited {}", words.join(" "), output.status),
                format!(
                    "its stdout was: {}",
                    String::from_utf8_lossy(&output.stdout).trim_end()
                ),
                format!(
                    "its stderr was: {}",
                    String::from_utf8_lossy(&output.stderr).trim_end()
                ),
            ]);
        }
    }
    let fixture = options.fixtures().join(&case.fixture);
    let places = records::Places {
        tree: &dir,
        case: &case_dir,
        bless: options.bless,
        history: history.as_ref(),
    };
    let scenario = case.scenario();
    let mut parts = Vec::new();
    let mut since = started;
    for check in &case.checks {
        // A scenario's checks share one tree, so each must leave it as it
        // found it: one that writes is a case of its own.
        let before = if scenario {
            Some(snapshot(&dir).map_err(|message| vec![message])?)
        } else {
            None
        };
        let command_line: Vec<String> = check.command.iter().map(|word| spelled(word)).collect();
        let (program, args) = match case.kind {
            Kind::Relmap => (options.relmap.clone(), command_line.as_slice()),
            Kind::Kdlith => (options.kdlith.clone(), command_line.as_slice()),
            _ => match command_line.split_first() {
                Some((first, rest)) => (Some(PathBuf::from(first)), rest),
                None => (None, command_line.as_slice()),
            },
        };
        let Some(program) = program else {
            return Err(vec!["binary not given".to_owned()]);
        };
        let mut command = Command::new(&program);
        command.args(args);
        command.current_dir(match &case.cwd {
            Some(cwd) => dir.join(cwd),
            None => dir.clone(),
        });
        dress(&mut command);
        let ran = match &case.signal {
            None => command.output(),
            Some((signal, file)) => signalled(&mut command, signal, &dir.join(file)),
        };
        if let Some(seconds) = case.settle {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
        let (code, stdout, stderr) = match ran {
            Ok(output) => (
                output.status.code(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ),
            // A program the case PATH cannot resolve reads as the shell's
            // 127, so a case can expect it.
            Err(error)
                if case.kind == Kind::Program && error.kind() == std::io::ErrorKind::NotFound =>
            {
                (
                    Some(127),
                    String::new(),
                    format!("{}: not found on the case PATH", program.display()),
                )
            }
            Err(error) => {
                return Err(vec![format!("cannot run {}: {error}", program.display())]);
            }
        };
        let (stdout, stderr) = match &history {
            Some(map) => (
                translate::out_of(&stdout, map),
                translate::out_of(&stderr, map),
            ),
            None => (stdout, stderr),
        };
        let problems = check_run(check, code, (&stdout, &stderr), &dir, &fixture, &places);
        let verdict = match before {
            Some(before) => {
                let after = snapshot(&dir).map_err(|message| vec![message])?;
                let moved = changed(&before, &after);
                if moved.is_empty() {
                    None
                } else {
                    Some(Verdict::Errored(vec![format!(
                        "check {} changed the tree its scenario shares: {}",
                        check.name.as_deref().unwrap_or_default(),
                        moved.join(", ")
                    )]))
                }
            }
            None => None,
        };
        let verdict = verdict.unwrap_or(if problems.is_empty() {
            Verdict::Passed(vec![format!("exit={}", code.unwrap_or(-1))])
        } else {
            Verdict::Failed(problems)
        });
        let now = Instant::now();
        parts.push(Part {
            name: case.part(check),
            verdict,
            checks: check.expects.len(),
            millis: now.duration_since(since).as_millis(),
        });
        since = now;
    }
    Ok(parts)
}

/// Run `command`, and send it `signal` once `file` exists: how a case
/// interrupts a run that is under way. A file that never appears sends
/// nothing, and the command ends as it would have.
fn signalled(command: &mut Command, signal: &str, file: &Path) -> std::io::Result<Output> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id().to_string();
    let signal = signal.to_owned();
    let file = file.to_path_buf();
    let sender = std::thread::spawn(move || {
        for _ in 0..600 {
            if file.exists() {
                // What the file marks has started; give it a moment to
                // be under way.
                std::thread::sleep(Duration::from_millis(200));
                let _ = Command::new("kill").args(["-s", &signal, &pid]).status();
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let output = child.wait_with_output();
    let _ = sender.join();
    output
}

/// `path` without the directories `relmap tools shims` writes, each
/// marked by its `.relmap-shims` file.
fn path_without_shims(path: OsString) -> OsString {
    let kept: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|dir| !dir.join(".relmap-shims").exists())
        .collect();
    std::env::join_paths(kept).unwrap_or(path)
}

/// The harness's own PATH minus every entry holding one of `programs`,
/// so a case runs where none of them resolve. A directory aliasing a
/// dropped one holds the program too, so the same test drops it.
fn path_without(programs: &[String]) -> Result<OsString, String> {
    let path = path_without_shims(std::env::var_os("PATH").unwrap_or_default());
    let kept: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|dir| !programs.iter().any(|program| dir.join(program).exists()))
        .collect();
    std::env::join_paths(kept).map_err(|error| format!("cannot build the case PATH: {error}"))
}

fn check_run(
    check: &Check,
    code: Option<i32>,
    (stdout, stderr): (&str, &str),
    dir: &Path,
    fixture: &Path,
    places: &records::Places<'_>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let spelled = |text: &str| -> String {
        text.replace("%tree%", &places.tree.to_string_lossy())
            .replace("%case%", &places.case.to_string_lossy())
            .replace("%platform%", host_platform())
    };
    // Where an expectation's path lies: in the composed tree, or in the
    // case's own directory.
    let placed = |path: &str| -> PathBuf {
        match path.strip_prefix("%case%/") {
            Some(inside) => places.case.join(inside),
            None => dir.join(path),
        }
    };
    let mut blessed: Vec<&String> = Vec::new();
    for expect in &check.expects {
        match expect {
            Expect::Exit(want) => {
                if code != Some(*want) {
                    problems.push(format!("exit {code:?}, expected {want}"));
                }
            }
            Expect::Stdout(text) => {
                if !stdout.contains(spelled(text).as_str()) {
                    problems.push(format!("stdout lacks {text:?}"));
                }
            }
            Expect::Stderr(text) => {
                if !stderr.contains(spelled(text).as_str()) {
                    problems.push(format!("stderr lacks {text:?}"));
                }
            }
            Expect::StdoutLacks(text) => {
                if stdout.contains(spelled(text).as_str()) {
                    problems.push(format!("stdout holds {text:?}"));
                }
            }
            Expect::StderrLacks(text) => {
                if stderr.contains(spelled(text).as_str()) {
                    problems.push(format!("stderr holds {text:?}"));
                }
            }
            Expect::Errors(want) => {
                let found = error_codes(stderr);
                if &found != want {
                    problems.push(format!("error codes {found:?}, expected {want:?}"));
                }
            }
            Expect::NoNode { file, node } => match declares_node(&dir.join(file), node) {
                Ok(false) => {}
                Ok(true) => problems.push(format!("{file} declares a {node} node")),
                Err(message) => problems.push(message),
            },
            Expect::Json(file) => {
                if let Err(message) = json::matches(stdout, &dir.join(file)) {
                    problems.push(format!("stdout differs from {file}: {message}"));
                }
            }
            Expect::JsonFixture(file) => {
                if let Err(message) = json::matches(stdout, &fixture.join(file)) {
                    problems.push(format!("stdout differs from {file}: {message}"));
                }
            }
            Expect::JsonAt { file, pointer } => {
                if let Err(message) = json::matches_at(stdout, &dir.join(file), pointer) {
                    problems.push(format!("stdout differs from {file}: {message}"));
                }
            }
            // A blessing waits for the case's other expectations: what
            // a failing run printed is not written down as expected.
            Expect::Records(file) if places.bless => blessed.push(file),
            Expect::Records(file) => {
                if let Err(message) = records::matches(stdout, &fixture.join(file), places) {
                    problems.push(format!("stdout differs from {file}: {message}"));
                }
            }
            Expect::FileHolds { file, text } => match read_lossy(&placed(file)) {
                Ok(held) if held.contains(spelled(text).as_str()) => {}
                Ok(held) => problems.push(format!(
                    "{file} lacks {text:?}; it holds {:?}",
                    held.trim_end()
                )),
                Err(error) => problems.push(format!("cannot read {file}: {error}")),
            },
            Expect::FileLacks { file, text } => match read_lossy(&placed(file)) {
                Ok(held) if held.contains(spelled(text).as_str()) => {
                    problems.push(format!("{file} holds {text:?}"));
                }
                Ok(_) => {}
                Err(error) => problems.push(format!("cannot read {file}: {error}")),
            },
            Expect::NoFile(file) => {
                if std::fs::symlink_metadata(placed(file)).is_ok() {
                    problems.push(format!("{file} exists"));
                }
            }
            Expect::Overlap { file, most } => match std::fs::read_to_string(placed(file)) {
                Ok(log) => {
                    let (mut live, mut peak) = (0usize, 0usize);
                    for line in log.lines() {
                        if line.starts_with("start") {
                            live += 1;
                            peak = peak.max(live);
                        } else if line.starts_with("end") {
                            live = live.saturating_sub(1);
                        }
                    }
                    if peak != *most {
                        problems.push(format!(
                            "{file} shows {peak} at once, expected {most}; it holds {:?}",
                            log.trim_end()
                        ));
                    }
                }
                Err(error) => problems.push(format!("cannot read {file}: {error}")),
            },
            Expect::Alone { file, name } => match std::fs::read_to_string(placed(file)) {
                Ok(log) => match beside(&log, name) {
                    Ok(others) if others.is_empty() => {}
                    Ok(others) => problems.push(format!(
                        "{file} shows {} running beside {name}; it holds {:?}",
                        others.join(", "),
                        log.trim_end()
                    )),
                    Err(why) => problems.push(format!("{file}: {why}")),
                },
                Err(error) => problems.push(format!("cannot read {file}: {error}")),
            },
            Expect::Beside { file, name, other } => match std::fs::read_to_string(placed(file)) {
                Ok(log) => match beside(&log, name) {
                    Ok(others) if others.contains(other) => {}
                    Ok(_) => problems.push(format!(
                        "{file} shows nothing named {other} running beside {name}; it holds {:?}",
                        log.trim_end()
                    )),
                    Err(why) => problems.push(format!("{file}: {why}")),
                },
                Err(error) => problems.push(format!("cannot read {file}: {error}")),
            },
            Expect::NoFilesBelow(path) => {
                if let Some(found) = first_file(&placed(path)) {
                    problems.push(format!("{} exists", found.display()));
                }
            }
            Expect::Written { file, oracle } => {
                // An oracle a layer composed in (a contract document)
                // is read from the composed tree.
                let committed = fixture.join(oracle);
                let oracle_at = if committed.exists() {
                    committed
                } else {
                    dir.join(oracle)
                };
                if let Err(message) = written(&placed(file), &oracle_at, places.history) {
                    problems.push(format!("{file} differs from {oracle}: {message}"));
                }
            }
            Expect::StdoutBytes(oracle) => {
                if let Err(message) = same_bytes(stdout.as_bytes(), &fixture.join(oracle)) {
                    problems.push(format!("stdout differs from {oracle}: {message}"));
                }
            }
        }
    }
    for file in blessed {
        if !problems.is_empty() {
            problems.push(format!(
                "{file} is not blessed: the run fails the case's other expectations"
            ));
        } else if let Err(message) = records::matches(stdout, &fixture.join(file), places) {
            problems.push(format!("{file} could not be blessed: {message}"));
        }
    }
    if !problems.is_empty() {
        problems.push(format!("stdout was: {}", stdout.trim_end()));
        problems.push(format!("stderr was: {}", stderr.trim_end()));
    }
    problems
}

/// What of a `start X` / `end X` log ran while `name` did: started and
/// not ended when it started, or started before it ended. `name` must
/// start once, and end.
fn beside(log: &str, name: &str) -> Result<Vec<String>, String> {
    let mut live: Vec<&str> = Vec::new();
    let mut within = false;
    let (mut started, mut ended) = (false, false);
    let mut out: Vec<String> = Vec::new();
    let note = |other: &str, out: &mut Vec<String>| {
        if !out.iter().any(|seen| seen == other) {
            out.push(other.to_owned());
        }
    };
    for line in log.lines() {
        let (verb, who) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "start" if who == name => {
                if started {
                    return Err(format!("{name} starts more than once"));
                }
                started = true;
                within = true;
                for other in &live {
                    note(other, &mut out);
                }
            }
            "end" if who == name => {
                if !within {
                    return Err(format!("{name} ends without having started"));
                }
                within = false;
                ended = true;
            }
            "start" => {
                if within {
                    note(who, &mut out);
                }
                live.push(who);
            }
            "end" => {
                if let Some(at) = live.iter().position(|other| *other == who) {
                    live.remove(at);
                }
            }
            _ => {}
        }
    }
    if !started {
        return Err(format!("{name} never starts"));
    }
    if !ended {
        return Err(format!("{name} never ends"));
    }
    Ok(out)
}

/// The first file at or below `path`, if any.
fn first_file(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_dir() {
        return Some(path.to_path_buf());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries.iter().find_map(|entry| first_file(entry))
}

/// `Ok` when the file a run wrote holds the bytes `oracle` holds.
fn written(
    file: &Path,
    oracle: &Path,
    history: Option<&BTreeMap<String, String>>,
) -> Result<(), String> {
    let mut got =
        std::fs::read(file).map_err(|error| format!("the run wrote no readable file: {error}"))?;
    // The commits a written file names are mapped back, as stdout's are.
    if let (Some(map), Ok(text)) = (history, std::str::from_utf8(&got)) {
        got = translate::out_of(text, map).into_bytes();
    }
    same_bytes(&got, oracle)
}

/// `Ok` when `got` holds the bytes `oracle` holds. A `.json` oracle is
/// first compared as a JSON document, then by layout with its
/// `seconds` numbers levelled as that comparison levels them.
fn same_bytes(got: &[u8], oracle: &Path) -> Result<(), String> {
    if oracle
        .extension()
        .is_some_and(|extension| extension == "json")
    {
        let text = std::str::from_utf8(got).map_err(|_| "the output is not UTF-8".to_owned())?;
        json::matches(text, oracle)?;
        let want = std::fs::read_to_string(oracle)
            .map_err(|error| format!("cannot read {}: {error}", oracle.display()))?;
        return same_layout(
            json::level_seconds(text).as_bytes(),
            json::level_seconds(&want).as_bytes(),
        );
    }
    let want = std::fs::read(oracle)
        .map_err(|error| format!("cannot read {}: {error}", oracle.display()))?;
    same_layout(got, &want)
}

/// `Ok` when `got` and `want` are the same bytes; otherwise where they
/// first differ.
fn same_layout(got: &[u8], want: &[u8]) -> Result<(), String> {
    match got.iter().zip(want).position(|(got, want)| got != want) {
        None if got.len() == want.len() => Ok(()),
        None => Err(format!(
            "{} bytes found, {} expected",
            got.len(),
            want.len()
        )),
        Some(offset) => {
            let line = got[..offset].iter().filter(|byte| **byte == b'\n').count() + 1;
            Err(format!(
                "first differing byte at offset {offset} (line {line})"
            ))
        }
    }
}

/// The codes of the `error[CODE]` lines in `stderr`, sorted; warnings
/// and notes are not counted.
fn error_codes(stderr: &str) -> Vec<String> {
    let mut codes: Vec<String> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("error["))
        .filter_map(|rest| rest.split_once(']'))
        .map(|(code, _)| code.to_owned())
        .collect();
    codes.sort();
    codes
}

/// Whether a KDL document has a line opening a `node` node, ignoring
/// line comments. A textual check, enough to show a layer is silent on
/// a node.
fn declares_node(path: &PathBuf, node: &str) -> Result<bool, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(text.lines().map(str::trim_start).any(|line| {
        !line.starts_with("//")
            && line
                .strip_prefix(node)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '{']))
    }))
}

/// A file's text, bytes that are not UTF-8 read as U+FFFD: a case can
/// look for text in a file that is not all text.
fn read_lossy(path: &Path) -> std::io::Result<String> {
    std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}
