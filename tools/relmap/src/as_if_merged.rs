//! `relmap decide --as-if-merged REF`: the decision the pipeline takes
//! once REF is merged into the branch CD builds. The merge is made in a
//! scratch worktree, decide runs there, and the plan action's judgement
//! is read off its document.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::Exit;
use crate::decide::Args;
use crate::session::Session;

/// A scratch worktree, removed when it goes out of scope.
struct Scratch {
    repo: PathBuf,
    dir: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = git(
            &self.repo,
            &["worktree", "remove", "--force", &path_text(&self.dir)],
        );
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = git(&self.repo, &["worktree", "prune"]);
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Run git in `dir` with the hooks off and a throwaway committer, so
/// the simulated merge writes nothing but its own objects.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_COMMITTER_NAME", "relmap")
        .env("GIT_COMMITTER_EMAIL", "relmap@localhost")
        .env("GIT_AUTHOR_NAME", "relmap")
        .env("GIT_AUTHOR_EMAIL", "relmap@localhost")
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Whether `name` resolves to a commit in the repository at `dir`.
fn resolves(dir: &Path, name: &str) -> bool {
    git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ],
    )
    .is_ok()
}

pub(crate) fn run(session: &Session<'_>, args: Args, merged: &str, green: &[String]) -> Exit {
    let Ok(root) = session.root() else {
        return Exit::Withheld;
    };
    let base = [
        args.branch.clone(),
        format!("{}/{}", args.remote, args.branch),
    ]
    .into_iter()
    .find(|name| resolves(root, name));
    let Some(base) = base else {
        eprintln!(
            "relmap: neither {} nor {}/{} is a commit here: fetch the branch CD builds",
            args.branch, args.remote, args.branch
        );
        return Exit::Withheld;
    };
    // The name is the caller's: resolved here, where HEAD is the
    // caller's checkout, never in the scratch worktree, whose HEAD is
    // the base it was made at.
    let Ok(commit) = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{merged}^{{commit}}"),
        ],
    ) else {
        eprintln!("relmap: --as-if-merged {merged:?} is not a commit here");
        return Exit::Usage;
    };
    // Already in the base, the merge would change nothing, and the
    // decision would be the base's own: no check of what the branch
    // brings.
    if git(root, &["merge-base", "--is-ancestor", &commit, &base]).is_ok() {
        eprintln!(
            "relmap: --as-if-merged {merged} is {commit}, which {base} already holds: \
             the merge would bring nothing, so there is no merged decision to take; \
             name a commit {base} does not hold yet, or run decide without --as-if-merged"
        );
        return Exit::Usage;
    }
    let dir = std::env::temp_dir().join(format!("relmap-as-if-merged-{}", std::process::id()));
    if let Err(error) = git(
        root,
        &["worktree", "add", "--detach", &path_text(&dir), &base],
    ) {
        eprintln!("relmap: cannot make a worktree of {base}: {error}");
        return Exit::Withheld;
    }
    let scratch = Scratch {
        repo: root.clone(),
        dir,
    };
    let message = format!("Merge {merged} into {}", args.branch);
    if let Err(error) = git(
        &scratch.dir,
        &["merge", "--no-ff", "--no-edit", "-m", &message, &commit],
    ) {
        eprintln!("relmap: {merged} does not merge into {base} cleanly: {error}");
        return Exit::Withheld;
    }
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("relmap: cannot find relmap's own executable");
        return Exit::Withheld;
    };
    let ask = |json: bool| {
        let mut command = Command::new(&exe);
        command.arg("decide").arg("--root").arg(&scratch.dir).args([
            "--branch",
            &args.branch,
            "--remote",
            &args.remote,
        ]);
        if let Some(commit) = &args.assume_covered {
            command.args(["--assume-covered", commit]);
        }
        if json {
            command.arg("--json");
        }
        command
    };
    let document = match ask(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("relmap: cannot run decide in the merge: {error}");
            return Exit::Withheld;
        }
    };
    let status = document.status.code().unwrap_or(3);
    let parsed: Option<Value> = serde_json::from_slice(&document.stdout).ok();
    let Some(parsed) = parsed else {
        eprintln!("relmap: decide wrote no document for the merge (exit {status})");
        return Exit::Withheld;
    };
    let plan = plan(&parsed, green);
    if args.json {
        let mut parsed = parsed;
        parsed["as_if_merged"] =
            json!({"branch": merged, "commit": commit, "base": base, "plan": plan});
        outln!(
            "{}",
            serde_json::to_string_pretty(&parsed).unwrap_or_default()
        );
    } else {
        let text = ask(false).stderr(Stdio::null()).output();
        if let Ok(text) = text {
            out!("{}", String::from_utf8_lossy(&text.stdout));
        }
        outln!(
            "as-if-merged {merged} ({commit}) into {base} at {}",
            parsed["head"].as_str().unwrap_or("")
        );
        print_plan(&plan);
    }
    match status {
        0 => Exit::Clean,
        1 => Exit::Findings,
        2 => Exit::Usage,
        _ => Exit::Withheld,
    }
}

/// The plan action's judgement of each `release` decision: one built
/// from `head` publishes; an older commit must be in `green` (GitHub is
/// not asked), else it waits and holds back later releases of its line
/// and channel. Each waiting release says why and the way out, in the
/// words of the release-plan action.
pub(crate) fn plan(document: &Value, green: &[String]) -> Value {
    let head = document["head"].as_str().unwrap_or("");
    let mut held: Vec<(String, String, String)> = Vec::new();
    let mut items = Vec::new();
    for decision in document["decisions"].as_array().into_iter().flatten() {
        if decision["decision"] != "release" {
            continue;
        }
        let text = |key: &str| decision[key].as_str().unwrap_or("").to_string();
        let (line, channel, version) = (text("line"), text("channel"), text("version"));
        let what = format!("{line} {version} ({}) on {channel}", text("tag"));
        let commit = text("build_commit");
        let holder = held
            .iter()
            .find(|(held_line, held_channel, _)| *held_line == line && *held_channel == channel)
            .map(|(_, _, holder)| holder.clone());
        let (state, reason, way) = if let Some(holder) = holder {
            (
                "waiting",
                Some(format!(
                    "waits behind {holder}, the earlier release of {line} {channel}: releases of one line and channel reach their targets in version order"
                )),
                Some(format!("come after it: publish {holder} first")),
            )
        } else if commit == head || green.contains(&commit) {
            ("release", None, None)
        } else {
            held.push((line.clone(), channel.clone(), what.clone()));
            (
                "waiting",
                Some(format!(
                    "is built from {commit}, and {commit} has no green run of the gating workflow to gate the tree that would be built"
                )),
                Some(format!(
                    "merge a commit that touches its release record, so that commit is the release commit and is gated, or run the gating workflow on {commit}, then plan again"
                )),
            )
        };
        items.push(json!({
            "state": state, "line": line, "channel": channel, "version": version,
            "tag": text("tag"), "build_commit": commit, "reason": reason, "way_out": way,
        }));
    }
    Value::Array(items)
}

/// One line per planned release: its state, and for a waiting one why
/// and the way out.
pub(crate) fn print_plan(plan: &Value) {
    for item in plan.as_array().into_iter().flatten() {
        let field = |key: &str, label: &str| {
            item[key]
                .as_str()
                .map(|value| format!(" {label} {value}"))
                .unwrap_or_default()
        };
        outln!(
            "plan {} {} {} {} tag {} build-commit {}{}{}",
            item["state"].as_str().unwrap_or(""),
            item["line"].as_str().unwrap_or(""),
            item["channel"].as_str().unwrap_or(""),
            item["version"].as_str().unwrap_or(""),
            item["tag"].as_str().unwrap_or(""),
            item["build_commit"].as_str().unwrap_or(""),
            field("reason", "reason"),
            field("way_out", "way-out"),
        );
    }
}
