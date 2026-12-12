//! `relmap release preflight` and `release prepare`: relmap's own verbs
//! run as children, each step reported; all run, and the worst exit is
//! the answer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::Exit;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) branch: String,
    pub(crate) remote: String,
    pub(crate) as_if_merged: Option<String>,
    pub(crate) green: Vec<String>,
    pub(crate) build: Option<String>,
    pub(crate) build_dir: Option<PathBuf>,
}

/// Run the preflight: the release pipeline's traps (`doctor`), the map
/// and changelog vetted, the derived files current (`map --check`), the
/// workflows' own checks where the repository has any, then the
/// decision with its plan, of HEAD or of a merge.
pub(crate) fn run(args: Args) -> Exit {
    let root = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let mut decide = vec![
        "decide".to_owned(),
        "--branch".to_owned(),
        args.branch.clone(),
        "--remote".to_owned(),
        args.remote.clone(),
    ];
    match &args.as_if_merged {
        Some(merged) => decide.extend(["--as-if-merged".to_owned(), merged.clone()]),
        None => decide.push("--explain".to_owned()),
    }
    for commit in &args.green {
        decide.extend(["--green".to_owned(), commit.clone()]);
    }
    let mut steps: Vec<(&str, Vec<String>)> = vec![
        ("doctor", vec!["doctor".to_owned()]),
        ("vet-map", vec!["vet".to_owned(), "map".to_owned()]),
        (
            "vet-changelog",
            vec!["vet".to_owned(), "changelog".to_owned()],
        ),
        ("map", vec!["map".to_owned(), "--check".to_owned()]),
    ];
    if root.join(".github").is_dir() {
        steps.push(("workflows", vec!["check".to_owned(), ".github".to_owned()]));
    }
    steps.push(("decide", decide.clone()));
    let Some(action) = &args.build else {
        return run_steps(
            "preflight",
            &format!("branch={}", args.branch),
            &root,
            &steps,
        );
    };
    let mut outcome = Steps::default();
    for (name, argv) in &steps {
        outcome.run("preflight", name, &root, argv);
    }
    build(
        &root,
        action,
        args.build_dir.as_deref(),
        &decide,
        &mut outcome,
    );
    outcome.close("preflight", &format!("branch={}", args.branch))
}

/// Build each planned release that ships files as the release
/// workflow's build job does: `relmap run ACTION` with its `RELEASE_*`
/// variables, the files written held to its list. Nothing is published.
fn build(root: &Path, action: &str, dir: Option<&Path>, decide: &[String], outcome: &mut Steps) {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("relmap: cannot find relmap's own executable");
        outcome.record("build", Exit::Withheld);
        return;
    };
    let mut argv = decide.to_vec();
    argv.retain(|arg| arg != "--explain");
    argv.push("--json".to_owned());
    let output = Command::new(&exe)
        .args(&argv)
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output();
    let document: Option<Value> = output
        .ok()
        .and_then(|output| serde_json::from_slice(&output.stdout).ok());
    let Some(document) = document else {
        eprintln!("relmap: decide wrote no document to build from");
        outcome.record("build", Exit::Withheld);
        return;
    };
    let base = dir.map_or_else(
        || std::env::temp_dir().join(format!("relmap-preflight-{}", std::process::id())),
        Path::to_path_buf,
    );
    let mut built = 0;
    for decision in document["decisions"].as_array().into_iter().flatten() {
        if decision["decision"] != "release" {
            continue;
        }
        let files: BTreeSet<String> = decision["components"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|component| component["publish"].as_array().into_iter().flatten())
            .flat_map(|publish| publish["files"].as_array().into_iter().flatten())
            .filter_map(|file| file["name"].as_str().map(str::to_owned))
            .collect();
        if files.is_empty() {
            continue;
        }
        built += 1;
        let text = |key: &str| decision[key].as_str().unwrap_or_default().to_owned();
        let (line, version) = (text("line"), text("version"));
        let out = base.join(format!("{line}-{version}"));
        let exit = build_one(&exe, root, action, &out, decision, &files);
        outln!(
            "preflight step build {line} {version} {} (relmap run {action}) into {}",
            word(exit),
            out.display()
        );
        outcome.record("build", exit);
    }
    if built == 0 {
        outln!("preflight step build none (decide plans no release that ships files)");
    }
}

/// Build one release into `out`; the exit says whether it built and
/// wrote only the release's files.
fn build_one(
    exe: &Path,
    root: &Path,
    action: &str,
    out: &Path,
    decision: &Value,
    files: &BTreeSet<String>,
) -> Exit {
    let _ = std::fs::remove_dir_all(out);
    if let Err(error) = std::fs::create_dir_all(out) {
        eprintln!("relmap: cannot make {}: {error}", out.display());
        return Exit::Withheld;
    }
    let text = |key: &str| decision[key].as_str().unwrap_or_default();
    let status = Command::new(exe)
        .args(["run", action])
        .current_dir(root)
        .env("RELEASE_DIR", out)
        .env("RELEASE_DECISION", decision.to_string())
        .env("RELEASE_LINE", text("line"))
        .env("RELEASE_VERSION", text("version"))
        .env("RELEASE_TAG", text("tag"))
        .env(
            "RELEASE_FILES",
            files.iter().cloned().collect::<Vec<_>>().join("\n"),
        )
        .status();
    match status.map(|status| status.code()) {
        Ok(Some(0)) => {}
        Ok(_) | Err(_) => return Exit::Withheld,
    }
    let written: BTreeSet<String> = std::fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    if written.is_empty() {
        eprintln!("relmap: {action} wrote nothing into RELEASE_DIR");
        return Exit::Findings;
    }
    let stray: Vec<&String> = written.difference(files).collect();
    if !stray.is_empty() {
        eprintln!(
            "relmap: {action} wrote files no artifact of the release names: {}",
            stray
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        );
        return Exit::Findings;
    }
    Exit::Clean
}

/// What `release prepare` is asked, as the command line gives it.
pub(crate) struct PrepareArgs {
    pub(crate) root: Option<PathBuf>,
    pub(crate) base: Option<String>,
    pub(crate) no_commits: bool,
    pub(crate) lines: Vec<String>,
    pub(crate) channel: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) paragraph: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) write: bool,
}

/// Run `release prepare`: draft the records of the commits after
/// `--base` no record covers, write each line's next release record,
/// derive the per-version files, write the new version into each
/// version file the lines declare (and the lockfiles that repeat it),
/// then vet the changelog and check the version files. Without
/// `--write` every step only shows what it would write.
pub(crate) fn prepare(args: PrepareArgs) -> Exit {
    let root = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let write = |mut argv: Vec<String>| {
        if args.write {
            argv.push("--write".to_owned());
        }
        argv
    };
    let mut steps: Vec<(&str, Vec<String>)> = Vec::new();
    if let Some(base) = &args.base {
        let mut draft = vec![
            "changes".to_owned(),
            "draft".to_owned(),
            "--base".to_owned(),
            base.clone(),
        ];
        if args.no_commits {
            draft.push("--no-commits".to_owned());
        }
        steps.push(("draft", write(draft)));
    }
    let mut release = vec!["changes".to_owned(), "release".to_owned()];
    for line in &args.lines {
        release.extend(["--line".to_owned(), line.clone()]);
    }
    for (flag, value) in [
        ("--channel", &args.channel),
        ("--summary", &args.summary),
        ("--paragraph", &args.paragraph),
        ("--date", &args.date),
    ] {
        // As FLAG=VALUE, so a text that starts with - stays a value.
        if let Some(value) = value {
            release.push(format!("{flag}={value}"));
        }
    }
    steps.push(("release", write(release.clone())));
    if args.write {
        steps.push(("map", vec!["map".to_owned()]));
        steps.push((
            "version-files",
            vec!["versions".to_owned(), "--write".to_owned()],
        ));
    } else {
        // The records are not written, so the version files are shown
        // against the releases the release step would write.
        let planned = planned(&root, &release);
        if !planned.is_empty() {
            let mut plan = vec!["versions".to_owned()];
            for (line, version) in planned {
                plan.push(format!("--plan={line}={version}"));
            }
            steps.push(("version-files", plan));
        }
    }
    steps.push((
        "vet-changelog",
        vec!["vet".to_owned(), "changelog".to_owned()],
    ));
    steps.push(("versions", vec!["versions".to_owned()]));
    let what = if args.write { "written" } else { "dry-run" };
    run_steps("prepare", what, &root, &steps)
}

/// The line and version of each release record `changes release`
/// (asked as `release`) would write; none where it cannot tell.
fn planned(root: &Path, release: &[String]) -> Vec<(String, String)> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let output = Command::new(exe)
        .args(release)
        .arg("--json")
        .current_dir(root)
        .stderr(std::process::Stdio::null())
        .output();
    let document: Option<Value> = output
        .ok()
        .and_then(|output| serde_json::from_slice(&output.stdout).ok());
    document
        .as_ref()
        .and_then(|document| document["records"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|record| {
            Some((
                record["line"].as_str()?.to_owned(),
                record["version"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// Run each step as relmap's own verb in `root`, one `KIND step NAME
/// WORD` line after each and a closing line; the worst exit.
fn run_steps(kind: &str, about: &str, root: &Path, steps: &[(&str, Vec<String>)]) -> Exit {
    let mut outcome = Steps::default();
    for (name, argv) in steps {
        outcome.run(kind, name, root, argv);
    }
    outcome.close(kind, about)
}

/// The steps run so far: how many, which failed, and the worst exit.
#[derive(Default)]
pub(crate) struct Steps {
    count: usize,
    failed: Vec<String>,
    worst: Option<Exit>,
}

impl Steps {
    /// Run one step as relmap's own verb and report it.
    pub(crate) fn run(&mut self, kind: &str, name: &str, root: &Path, argv: &[String]) {
        let exit = match std::env::current_exe() {
            Ok(exe) => {
                let status = Command::new(exe).args(argv).current_dir(root).status();
                match status.map(|status| status.code()) {
                    Ok(Some(0)) => Exit::Clean,
                    Ok(Some(1)) => Exit::Findings,
                    Ok(Some(2)) => Exit::Usage,
                    _ => Exit::Withheld,
                }
            }
            Err(_) => {
                eprintln!("relmap: cannot find relmap's own executable");
                Exit::Withheld
            }
        };
        outln!(
            "{kind} step {name} {} (relmap {})",
            word(exit),
            argv.join(" ")
        );
        self.record(name, exit);
    }

    pub(crate) fn record(&mut self, name: &str, exit: Exit) {
        self.count += 1;
        if exit != Exit::Clean && !self.failed.iter().any(|failed| failed == name) {
            self.failed.push(name.to_owned());
        }
        self.worst = Some(worse(self.worst.unwrap_or(Exit::Clean), exit));
    }

    /// The closing line; the worst exit.
    pub(crate) fn close(self, kind: &str, about: &str) -> Exit {
        let named = if self.failed.is_empty() {
            String::new()
        } else {
            format!(" [{}]", self.failed.join(" "))
        };
        outln!(
            "{kind} {about} steps={} failed={}{named}",
            self.count,
            self.failed.len()
        );
        self.worst.unwrap_or(Exit::Clean)
    }
}

/// How a step's exit is reported.
fn word(exit: Exit) -> &'static str {
    match exit {
        Exit::Clean => "ok",
        Exit::Findings => "findings",
        Exit::Usage => "usage",
        _ => "withheld",
    }
}

/// The graver of two exits: withheld over usage over findings over
/// clean.
fn worse(one: Exit, other: Exit) -> Exit {
    let rank = |exit: Exit| match exit {
        Exit::Clean => 0,
        Exit::Findings => 1,
        Exit::Usage => 2,
        _ => 3,
    };
    if rank(other) > rank(one) { other } else { one }
}
