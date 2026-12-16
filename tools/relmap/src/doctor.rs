//! `relmap doctor`: the release pipeline's known traps, found in the
//! repository and named with the fix. It reads files and, where `gh`
//! answers, one repository visibility; it changes nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Exit;

/// The reusable workflow a caller names.
pub(crate) const REUSABLE: &str = "/.github/workflows/relmap.yml@";

/// What to diagnose, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Error,
    Warn,
    Info,
}

#[derive(Default)]
struct Report {
    lines: Vec<(Level, &'static str, String, String)>,
}

impl Report {
    fn add(&mut self, level: Level, code: &'static str, what: String, fix: &str) {
        self.lines.push((level, code, what, fix.to_string()));
    }
}

pub(crate) fn run(args: Args) -> Exit {
    let root = match crate::paths::open_root(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let mut report = Report::default();
    let callers = callers(&root, &mut report);
    for (file, text) in &callers {
        trigger(file, text, &mut report);
        release_build(&root, file, text, &mut report);
    }
    map_entries(&root, &mut report);
    derived_files(&root, &mut report);
    tags(&root, &mut report);
    if !callers.is_empty() {
        visibility(&root, &callers, &mut report);
    }
    let mut errors = 0;
    for (level, code, what, fix) in &report.lines {
        let word = match level {
            Level::Error => {
                errors += 1;
                "error"
            }
            Level::Warn => "warn",
            Level::Info => "info",
        };
        outln!("doctor {word} {code} {what}");
        if !fix.is_empty() {
            outln!("  fix: {fix}");
        }
    }
    if report.lines.is_empty() {
        outln!("doctor ok: no trap of the release pipeline found");
    }
    if errors > 0 {
        Exit::Findings
    } else {
        Exit::Clean
    }
}

/// The workflow files that call relmap's reusable workflow.
fn callers(root: &Path, report: &mut Report) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut provider = false;
    let dir = root.join(".github/workflows");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    for path in files {
        let named = path
            .extension()
            .is_some_and(|ext| ext == "yml" || ext == "yaml");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        provider |= named && text.contains("workflow_call:");
        if named && text.contains(REUSABLE) {
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned());
            found.push((file.unwrap_or_default(), text));
        }
    }
    if found.is_empty() && !provider {
        report.add(
            Level::Warn,
            "no-caller",
            "no workflow under .github/workflows calls relmap's reusable workflow".into(),
            "copy .github/caller/relmap.yml of the relmap repository to .github/workflows/relmap.yml",
        );
    }
    found
}

/// The lines of a caller's `on.push` block, by indentation.
fn push_block(text: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|line| line.trim_end() == "  push:")?;
    let block = lines[start + 1..]
        .iter()
        .take_while(|line| line.trim().is_empty() || line.starts_with("    "))
        .copied()
        .collect();
    Some(block)
}

fn trigger(file: &str, text: &str, report: &mut Report) {
    let Some(block) = push_block(text) else {
        report.add(
            Level::Error,
            "no-push-trigger",
            format!("{file} has no push trigger: a merge to the default branch starts no release"),
            "add `on: push: branches: [main]`",
        );
        return;
    };
    if !block
        .iter()
        .any(|line| line.trim_start().starts_with("branches:"))
    {
        report.add(
            Level::Warn,
            "push-any-branch",
            format!("{file} runs on a push to any branch"),
            "name the default branch under `push: branches:`",
        );
    }
    if block
        .iter()
        .any(|line| line.trim_start().starts_with("paths-ignore:"))
    {
        report.add(
            Level::Warn,
            "paths-ignore",
            format!("{file} filters pushes with paths-ignore: a push of only ignored paths starts no run"),
            "drop the filter, or keep only what cannot change a release",
        );
    }
    if block
        .iter()
        .any(|line| line.trim_start().starts_with("paths:"))
        && !block.iter().any(|line| line.contains("changelog/releases"))
    {
        report.add(
            Level::Error,
            "paths-swallow",
            format!("{file} filters pushes with paths: that omit changelog/releases/**, so the merge of a release record starts no run"),
            "drop the paths filter, or list \"changelog/releases/**\" and \"changelog/versions/**\"",
        );
    }
}

/// The caller's `release-build` input, where it sets one.
fn release_build_input(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let value = line.trim().strip_prefix("release-build:")?.trim();
        let value = value.trim_matches(['"', '\'']);
        (!value.is_empty()).then_some(value)
    })
}

/// A release of archives with no build to make them, or made by a script
/// where relmap's own build would make them.
fn release_build(root: &Path, file: &str, text: &str, report: &mut Report) {
    let kinds = crate::release_map::artifact_kinds(root);
    if !kinds
        .iter()
        .any(|kind| kind == "tarball" || kind == "binary" || kind == "file")
    {
        return;
    }
    let built_in = crate::release_init::BUILT_IN;
    match release_build_input(text) {
        None => report.add(
            Level::Warn,
            "no-release-build",
            format!("{file} names no release-build, and the map's artifacts ship archives: the workflow publishes none of them"),
            &format!("set `release-build: {built_in}`, relmap's own build of the archives, with `release-build-runs-on` naming a runner per platform (`relmap release init` writes both into a new caller)"),
        ),
        Some(action) if action != built_in && root.join(".github/release/dist.sh").is_file() => {
            report.add(
                Level::Info,
                "dist-script",
                format!("{file} builds the archives with {action} and .github/release/dist.sh, which relmap's own build does from the map"),
                &format!("set `release-build: {built_in}` and remove the script and its action, once `relmap release preflight --build {built_in}` builds the release"),
            );
        }
        Some(_) => {}
    }
}

fn map_entries(root: &Path, report: &mut Report) {
    let mut text = String::new();
    if let Ok(entries) = std::fs::read_dir(root.join("map")) {
        for entry in entries.flatten() {
            if let Ok(part) = std::fs::read_to_string(entry.path()) {
                text.push_str(&part);
            }
        }
    }
    if text.is_empty() || !root.join(".github").is_dir() {
        return;
    }
    let tracks = text.lines().any(|line| {
        let line = line.trim_start();
        !line.starts_with("//") && line.contains(".github")
    });
    if !tracks {
        report.add(
            Level::Warn,
            "github-untracked",
            "map/ does not track .github/: the workflow and its scripts are outside the map".into(),
            "add `track \".github/\"` to the repo block of map/git.kdl",
        );
    }
    if !text.contains("workflow-lint") {
        report.add(
            Level::Info,
            "workflow-lint-off",
            "the workflow lint tasks are not enabled in the map".into(),
            "add `enable core.workflow-lint github.act-list` (with the github profile imported) to map/run.kdl",
        );
    }
}

/// Whether the per-version files `relmap map` derives are current.
fn derived_files(root: &Path, report: &mut Report) {
    if !root.join("changelog").is_dir() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let current = Command::new(exe)
        .args(["map", "--check", "--root"])
        .arg(root)
        .output()
        .is_ok_and(|output| output.status.success());
    if !current {
        report.add(
            Level::Warn,
            "derived-stale",
            "the derived version files differ from what the changelog derives".into(),
            "run `relmap map` and commit changelog/versions/",
        );
    }
}

/// Releases are on record but no tag is here to compare them with.
fn tags(root: &Path, report: &mut Report) {
    let releases = root.join("changelog/releases");
    if !releases.is_dir() {
        return;
    }
    let tagged = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["tag", "--list"])
        .output()
        .map(|output| !output.stdout.is_empty())
        .unwrap_or(true);
    if !tagged {
        report.add(
            Level::Warn,
            "tags-not-fetched",
            "the changelog holds releases but this checkout holds no tag: decide reads the remote's tags and cannot compare them (RELMAP-TAG001)".into(),
            "run `git fetch --tags origin`",
        );
    }
}

/// A public repository cannot call a reusable workflow of a private one.
fn visibility(root: &Path, callers: &[(String, String)], report: &mut Report) {
    let private = |name: &str| -> Option<bool> {
        let output = Command::new("gh")
            .args(["api", &format!("repos/{name}"), "--jq", ".private"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim() == "true")
    };
    let this = github_repo(root);
    for (file, text) in callers {
        let Some(used) = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("uses:").map(str::trim))
            .and_then(|uses| uses.split(REUSABLE).next())
        else {
            continue;
        };
        // No GitHub origin: nothing to compare, and gh is not asked.
        let Some(this) = this.as_deref() else {
            return;
        };
        let Some(called) = private(used) else {
            report.add(
                Level::Info,
                "visibility-unchecked",
                format!(
                    "{file}: could not ask GitHub whether {used} and this repository are private"
                ),
                "",
            );
            return;
        };
        if private(this) == Some(false) && called {
            report.add(
                Level::Error,
                "private-workflow",
                format!("{file} calls a reusable workflow in {used}, which is private, from a public repository: GitHub refuses the call"),
                "make the workflow's repository public, or call a copy that is",
            );
        }
    }
}

/// OWNER/NAME of the repository `origin` names, where it is on GitHub.
pub(crate) fn github_repo(root: &Path) -> Option<String> {
    let origin = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    origin.split("github.com").nth(1).map(|rest| {
        rest.trim_start_matches([':', '/'])
            .trim_end_matches(".git")
            .to_string()
    })
}
