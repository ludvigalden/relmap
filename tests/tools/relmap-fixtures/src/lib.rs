//! The relmap fixture harness: runs the relmap and kdlith binaries as
//! child processes over scratch copies of the committed fixtures and
//! checks each run against the case manifest.

mod args;
mod civil;
mod history;
mod manifest;
mod scratch;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use args::Options;
use manifest::{Case, Expect, Kind};

/// `0` every selected case passed, `1` a case failed, `2` the run could
/// not start: a usage error, a missing binary or git, an unreadable
/// manifest or fixture, or a selection of no cases.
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
        Ok(cases) => execute(&options, &cases),
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            Exit::Setup
        }
    }
}

/// Read the manifest, select the cases, and prove every input the
/// selection needs is present before any case runs.
fn prepare(options: &Options) -> Result<Vec<Case>, String> {
    let manifest = options.manifest();
    let text = std::fs::read_to_string(&manifest)
        .map_err(|error| format!("cannot read manifest {}: {error}", manifest.display()))?;
    let all = manifest::parse(&text).map_err(|error| format!("{}: {error}", manifest.display()))?;
    let cases = select(all, &options.cases)?;
    if options.list {
        return Ok(cases);
    }
    for case in &cases {
        let fixture = options.fixtures().join(&case.fixture);
        if !fixture.is_dir() {
            return Err(format!(
                "case {}: fixture {} is not a directory",
                case.name,
                fixture.display()
            ));
        }
        if let Some(overlay) = &case.overlay {
            let dir = fixture.join("scenarios").join(overlay);
            if !dir.is_dir() {
                return Err(format!(
                    "case {}: overlay {} is not a directory",
                    case.name,
                    dir.display()
                ));
            }
        }
        if let Some(layer) = &case.layer {
            let dir = options.fixtures().join(layer);
            if !dir.is_dir() {
                return Err(format!(
                    "case {}: layer {} is not a directory",
                    case.name,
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
    for kind in [Kind::Relmap, Kind::Kdlith, Kind::History] {
        if cases.iter().any(|case| case.kind == kind) {
            require_tool(options, kind)?;
        }
    }
    Ok(cases)
}

fn select(all: Vec<Case>, names: &[String]) -> Result<Vec<Case>, String> {
    for name in names {
        if !all.iter().any(|case| &case.name == name) {
            return Err(format!("no case named {name} in the manifest"));
        }
    }
    let cases: Vec<Case> = all
        .into_iter()
        .filter(|case| names.is_empty() || names.contains(&case.name))
        .collect();
    if cases.is_empty() {
        return Err("the selection holds no case; an empty run proves nothing".to_owned());
    }
    Ok(cases)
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

fn execute(options: &Options, cases: &[Case]) -> Exit {
    if options.list {
        for case in cases {
            println!("{}", case.name);
        }
        return Exit::Passed;
    }
    let root = match scratch::Root::create(options.scratch.as_deref()) {
        Ok(root) => root,
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            return Exit::Setup;
        }
    };
    let mut failed = 0usize;
    for (index, case) in cases.iter().enumerate() {
        let started = Instant::now();
        let verdict = run_case(options, &root, index, case);
        let millis = started.elapsed().as_millis();
        match verdict {
            Ok(detail) => {
                for line in detail {
                    println!("  {line}");
                }
                println!("ok {} ({millis}ms)", case.name);
            }
            Err(problems) => {
                failed += 1;
                println!("FAILED {} ({millis}ms)", case.name);
                for problem in problems {
                    eprintln!("{}: {problem}", case.name);
                }
            }
        }
    }
    let kept = root.finish(options.keep);
    println!(
        "summary: cases={} passed={} failed={failed}",
        cases.len(),
        cases.len() - failed
    );
    match kept {
        Err(message) => {
            eprintln!("relmap-fixtures: {message}");
            Exit::Failed
        }
        Ok(()) if failed > 0 => Exit::Failed,
        Ok(()) => Exit::Passed,
    }
}

/// Compose one case and run it; `Ok` carries detail lines worth
/// printing, `Err` every expectation it missed.
fn run_case(
    options: &Options,
    root: &scratch::Root,
    index: usize,
    case: &Case,
) -> Result<Vec<String>, Vec<String>> {
    let dir = root
        .compose(index, case, &options.fixtures(), &options.library())
        .map_err(|message| vec![message])?;
    match case.kind {
        Kind::History => {
            let report = history::check(&options.git, &dir, &root.case_dir(index))
                .map_err(|message| vec![message])?;
            let problems: Vec<String> = case
                .expects
                .iter()
                .filter(|expect| !matches!(expect, Expect::Exit(0)))
                .map(|expect| format!("expectation {expect:?} does not apply to a history case"))
                .chain(report.problems)
                .collect();
            if problems.is_empty() {
                Ok(report.detail)
            } else {
                Err(problems)
            }
        }
        Kind::Relmap | Kind::Kdlith => {
            let binary = match case.kind {
                Kind::Relmap => options.relmap.as_deref(),
                _ => options.kdlith.as_deref(),
            };
            let Some(binary) = binary else {
                return Err(vec!["binary not given".to_owned()]);
            };
            let output = Command::new(binary)
                .args(&case.command)
                .current_dir(&dir)
                .output()
                .map_err(|error| vec![format!("cannot run {}: {error}", binary.display())])?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let problems = check_run(case, output.status.code(), &stdout, &stderr, &dir);
            if problems.is_empty() {
                Ok(vec![format!("exit={}", output.status.code().unwrap_or(-1))])
            } else {
                Err(problems)
            }
        }
    }
}

fn check_run(
    case: &Case,
    code: Option<i32>,
    stdout: &str,
    stderr: &str,
    dir: &Path,
) -> Vec<String> {
    let mut problems = Vec::new();
    for expect in &case.expects {
        match expect {
            Expect::Exit(want) => {
                if code != Some(*want) {
                    problems.push(format!("exit {code:?}, expected {want}"));
                }
            }
            Expect::Stdout(text) => {
                if !stdout.contains(text.as_str()) {
                    problems.push(format!("stdout lacks {text:?}"));
                }
            }
            Expect::Stderr(text) => {
                if !stderr.contains(text.as_str()) {
                    problems.push(format!("stderr lacks {text:?}"));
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
        }
    }
    if !problems.is_empty() {
        problems.push(format!("stdout was: {}", stdout.trim_end()));
        problems.push(format!("stderr was: {}", stderr.trim_end()));
    }
    problems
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
