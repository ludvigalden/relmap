//! `relmap publish`: the release workflow's steps for source tags, run
//! here: gate, `decide`, then mint and push each tag as `release-mint`
//! does. A release that ships files stays the workflow's.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use diagnostics::Level;
use serde_json::{Value, json};

use crate::Exit;
use crate::decide;
use crate::session::Session;

/// What to publish, as the command line gives it.
pub(crate) struct Args {
    /// The branch whose releases are published; `None` is the branch
    /// checked out.
    pub(crate) branch: Option<String>,
    pub(crate) remote: String,
    /// Forwarded to `check` and `test`, as the workflow forwards the
    /// platforms this host cannot run.
    pub(crate) allow_skip: Option<String>,
    /// Labels whose actions check and test also run (`--with`).
    pub(crate) with: Vec<String>,
    /// Gate and decide, and say what would be minted; mint nothing.
    pub(crate) dry_run: bool,
    pub(crate) json: bool,
}

/// One tag to mint: a release decision of `decide`.
struct Mint {
    line: String,
    version: String,
    tag: String,
    commit: String,
    message: String,
    what: String,
}

/// Run `relmap publish`. Refusals exit 1; a run that cannot vouch for
/// the commit (a gate that withholds its verdict) exits 3.
pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let root = match session.root() {
        Ok(root) => root.clone(),
        Err(_) => return Exit::Withheld,
    };
    let Some(branch) = args.branch.clone().or_else(|| current_branch(&root)) else {
        refuse(
            &diagnostics::PUBLISH_NOT_AT_REMOTE,
            "HEAD is on no branch: give --branch",
            "HEAD",
        );
        return Exit::Findings;
    };
    if let Some(exit) = clean(&root) {
        return exit;
    }
    if crate::git::shallow(&root).is_some() {
        refuse(
            &diagnostics::PUBLISH_NOT_AT_REMOTE,
            "the checkout is shallow: a release's history cannot be judged in part; fetch it whole (git fetch --unshallow)",
            ".",
        );
        return Exit::Findings;
    }
    let Some(head) = rev(&root, "HEAD") else {
        return Exit::Withheld;
    };
    match remote_tip(&root, &args.remote, &branch) {
        Some(tip) if tip == head => {}
        Some(tip) => {
            refuse(
                &diagnostics::PUBLISH_NOT_AT_REMOTE,
                &format!(
                    "HEAD is {head}, but {} {branch} is at {tip}: publish what the branch holds, from its tip",
                    args.remote
                ),
                &branch,
            );
            return Exit::Findings;
        }
        None => {
            refuse(
                &diagnostics::PUBLISH_NOT_AT_REMOTE,
                &format!("{} has no branch {branch}", args.remote),
                &branch,
            );
            return Exit::Findings;
        }
    }
    // decide first: a branch that releases nothing needs no gate, and
    // an error in what it releases stops the run before anything runs.
    let decide_args = decide::Args {
        branch: branch.clone(),
        remote: args.remote.clone(),
        assume_covered: None,
        json: false,
        explain: None,
    };
    let evaluated = match decide::evaluate(session, &decide_args) {
        Ok(evaluated) => evaluated,
        Err(Exit::Usage) => return Exit::Usage,
        Err(_) => return Exit::Withheld,
    };
    if evaluated.shallow.is_some() {
        return decide::cut_short(evaluated.shallow.as_ref(), Exit::Findings);
    }
    let decisions: Vec<Value> = evaluated
        .decisions
        .iter()
        .map(|decision| decide::decision_json(decision, &evaluated.head))
        .collect();
    let mut errors = 0;
    for decision in decisions.iter().filter(|d| word(d) == "error") {
        errors += 1;
        refuse(
            &diagnostics::PUBLISH_DECIDE_ERROR,
            &format!(
                "decide finds an error in {}: {}",
                describe(decision),
                decision["error"].as_str().unwrap_or("error")
            ),
            &branch,
        );
    }
    if errors > 0 {
        return Exit::Findings;
    }
    let mut mints = Vec::new();
    for decision in decisions.iter().filter(|d| word(d) == "release") {
        let files: usize = decision["components"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|component| component["publish"].as_array().into_iter().flatten())
            .map(|publish| publish["files"].as_array().map_or(0, Vec::len))
            .sum();
        if files > 0 {
            refuse(
                &diagnostics::PUBLISH_SHIPS_FILES,
                &format!(
                    "{} ships {files} file(s): their digests belong in its tag and only a build makes them; the release workflow publishes it",
                    describe(decision)
                ),
                &branch,
            );
            return Exit::Findings;
        }
        let (Some(tag), Some(commit), Some(message)) = (
            decision["tag"].as_str(),
            decision["build_commit"].as_str(),
            decision["tag_message"].as_str(),
        ) else {
            return Exit::Withheld;
        };
        mints.push(Mint {
            line: decision["line"].as_str().unwrap_or_default().to_owned(),
            version: decision["version"].as_str().unwrap_or_default().to_owned(),
            tag: tag.to_owned(),
            commit: commit.to_owned(),
            // release-mint's message of a release of no files.
            message: format!("{message}\n"),
            what: describe(decision),
        });
    }
    // Two channels can release one tag: it is minted once.
    mints.dedup_by(|a, b| a.tag == b.tag && a.commit == b.commit);
    if mints.is_empty() {
        return say(&args, &head, &mints, &[], "nothing to release");
    }
    // A release written with a built digest must build to it again at
    // its build commit: the record's claim is checked, not hoped.
    if let Some(exit) = reproduces(session, &root, &head, &mints) {
        return exit;
    }
    // The workflow's check job, at HEAD. A release built from an older
    // commit is vouched for by decide, which refuses a line that any
    // commit after its release reaches (unreleased-code).
    if let Some(exit) = gate(&root, args.allow_skip.as_deref(), &args.with) {
        return exit;
    }
    if args.dry_run {
        return say(&args, &head, &mints, &[], "would mint");
    }
    let mut minted = Vec::new();
    for mint in &mints {
        if let Some(exit) = mint_one(&root, &args.remote, mint) {
            return exit;
        }
        eprintln!(
            "relmap: minted {} at {} ({})",
            mint.tag, mint.commit, mint.what
        );
        minted.push(mint.tag.clone());
    }
    // The remote must now publish each tag at its commit.
    match changelog_model::remote_tags(&root, &args.remote) {
        Ok((tags, _)) => {
            for mint in &mints {
                let peeled = tags.get(&mint.tag).and_then(|tag| tag.peeled.as_deref());
                if peeled != Some(mint.commit.as_str()) {
                    refuse(
                        &diagnostics::PUBLISH_TAG_FAILED,
                        &format!(
                            "{} does not publish {} as an annotated tag of {} after the push",
                            args.remote, mint.tag, mint.commit
                        ),
                        &mint.tag,
                    );
                    return Exit::Findings;
                }
            }
        }
        Err(_) => return Exit::Withheld,
    }
    say(&args, &head, &mints, &minted, "minted")
}

/// Each release to mint whose record keeps a `built` digest has its
/// fingerprint run again by `relmap built` in its build commit's tree:
/// HEAD's, or a worktree made for it. `Some` is the refusal.
fn reproduces(session: &Session<'_>, root: &Path, head: &str, mints: &[Mint]) -> Option<Exit> {
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(_) => return Some(Exit::Withheld),
    };
    for mint in mints {
        let Some(recorded) = declared
            .records
            .line(&mint.line)
            .iter()
            .find(|release| release.version() == mint.version)
            .and_then(|release| release.built())
        else {
            continue;
        };
        let worktree = if mint.commit == head {
            None
        } else {
            match Worktree::add(root, &mint.commit) {
                Ok(worktree) => Some(worktree),
                Err(why) => {
                    eprintln!(
                        "relmap: publish: cannot check out {} to fingerprint {}: {why}",
                        mint.commit, mint.what
                    );
                    return Some(Exit::Withheld);
                }
            }
        };
        let dir = worktree
            .as_ref()
            .map_or(root, |worktree| worktree.dir.as_path());
        eprintln!(
            "relmap: publish: relmap built {} at {}",
            mint.line, mint.commit
        );
        let ran = relmap(dir)
            .args(["built", "--json", "--no-reach", "--root"])
            .arg(dir)
            .arg(&mint.line)
            .stderr(Stdio::inherit())
            .output();
        let digest = ran.ok().and_then(|output| {
            output
                .status
                .success()
                .then(|| serde_json::from_slice::<Value>(&output.stdout).ok())
                .flatten()
                .and_then(|document| document["lines"][0]["digest"].as_str().map(str::to_owned))
        });
        let Some(digest) = digest else {
            refuse(
                &diagnostics::PUBLISH_BUILT_MISMATCH,
                &format!(
                    "{} was written with built digest {recorded}, but its fingerprint could not be run at {}; nothing was minted",
                    mint.what, mint.commit
                ),
                &mint.tag,
            );
            return Some(Exit::Findings);
        };
        if digest != recorded {
            refuse(
                &diagnostics::PUBLISH_BUILT_MISMATCH,
                &format!(
                    "{} was written with built digest {recorded}, but its fingerprint prints {digest} at {}: the build does not reproduce, and nothing was minted",
                    mint.what, mint.commit
                ),
                &mint.tag,
            );
            return Some(Exit::Findings);
        }
    }
    None
}

/// A detached worktree of one commit, removed with it.
struct Worktree {
    repo: std::path::PathBuf,
    dir: std::path::PathBuf,
}

impl Worktree {
    fn add(repo: &Path, commit: &str) -> Result<Worktree, String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        // Beside the checkout, so a path its declarations name relative
        // to it, out of it, resolves in the worktree as it does there.
        let name = format!(
            ".{}.relmap-publish-{}-{}",
            repo.file_name()
                .map_or_else(|| "root".into(), |name| name.to_string_lossy()),
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let dir = repo.parent().map_or_else(
            || std::env::temp_dir().join(&name),
            |parent| parent.join(&name),
        );
        let output = crate::git::command(repo)
            .args(["worktree", "add", "--detach", "--quiet"])
            .arg(&dir)
            .arg(commit)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        Ok(Worktree {
            repo: repo.to_path_buf(),
            dir,
        })
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        let _ = crate::git::command(&self.repo)
            .args(["worktree", "remove", "--force"])
            .arg(&self.dir)
            .output();
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = crate::git::command(&self.repo)
            .args(["worktree", "prune"])
            .output();
    }
}

/// The decision's word: release, published, none or error.
fn word(decision: &Value) -> &str {
    decision["decision"].as_str().unwrap_or("")
}

/// `LINE VERSION (TAG) on CHANNEL`.
fn describe(decision: &Value) -> String {
    let field = |name: &str| decision[name].as_str().unwrap_or("").to_owned();
    format!(
        "{} {} ({}) on {}",
        field("line"),
        field("version"),
        field("tag"),
        decision["channel"].as_str().unwrap_or("every channel")
    )
}

/// The summary: a line per tag, or one JSON document.
fn say(args: &Args, head: &str, mints: &[Mint], minted: &[String], verb: &str) -> Exit {
    if args.json {
        let tags: Vec<Value> = mints
            .iter()
            .map(|mint| {
                json!({
                    "tag": mint.tag,
                    "build_commit": mint.commit,
                    "release": mint.what,
                    "minted": minted.contains(&mint.tag),
                })
            })
            .collect();
        let document = json!({
            "schema": 1,
            "query": "publish",
            "head": head,
            "dry_run": args.dry_run,
            "tags": tags,
        });
        outln!("{document}");
    } else if mints.is_empty() {
        outln!("publish: {verb}");
    } else {
        for mint in mints {
            outln!(
                "publish: {verb} {} at {} ({})",
                mint.tag,
                mint.commit,
                mint.what
            );
        }
    }
    Exit::Clean
}

/// The working tree must be what HEAD holds: a tag vouches for a
/// commit, and checks of uncommitted files vouch for none.
fn clean(root: &Path) -> Option<Exit> {
    let output = crate::git::command(root)
        .args(["status", "--porcelain", "--untracked-files=normal"])
        .output()
        .ok()?;
    if !output.status.success() {
        return Some(Exit::Withheld);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let changed: Vec<&str> = text
        .lines()
        .take(5)
        .map(|line| line.get(3..).unwrap_or(line))
        .collect();
    if changed.is_empty() {
        return None;
    }
    refuse(
        &diagnostics::PUBLISH_UNCLEAN,
        &format!(
            "the working tree differs from HEAD ({}{}): commit or remove it, then publish",
            changed.join(", "),
            if text.lines().count() > 5 {
                ", …"
            } else {
                ""
            }
        ),
        ".",
    );
    Some(Exit::Findings)
}

/// The branch HEAD is on.
fn current_branch(root: &Path) -> Option<String> {
    let output = crate::git::command(root)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .output()
        .ok()?;
    let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !name.is_empty()).then_some(name)
}

/// The commit `name` resolves to.
fn rev(root: &Path, name: &str) -> Option<String> {
    let output = crate::git::command(root)
        .args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ])
        .output()
        .ok()?;
    let hash = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !hash.is_empty()).then_some(hash)
}

/// The commit the remote's branch is at, asked of the remote itself.
fn remote_tip(root: &Path, remote: &str, branch: &str) -> Option<String> {
    let output = crate::git::command(root)
        .args([
            "ls-remote",
            "--heads",
            remote,
            &format!("refs/heads/{branch}"),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.split('\t').next().map(str::to_owned))
}

/// The workflow's check job: `install`, `check`, then `test`, a map
/// that plans no test passing as the workflow passes it. Each runs
/// with this relmap, in the root.
fn gate(root: &Path, allow_skip: Option<&str>, with: &[String]) -> Option<Exit> {
    let mut extra: Vec<&str> = allow_skip.map_or(Vec::new(), |value| vec!["--allow-skip", value]);
    for label in with {
        extra.extend(["--with", label.as_str()]);
    }
    let labels: Vec<&str> = with
        .iter()
        .flat_map(|label| ["--with", label.as_str()])
        .collect();
    let steps: [(&str, Vec<&str>); 2] = [("install", vec![]), ("check", extra.clone())];
    for (verb, extra) in steps {
        if let Some(exit) = step(root, verb, &extra) {
            return Some(exit);
        }
    }
    let planned = relmap(root)
        .args(["plan", "test", "--json"])
        .args(&labels)
        .stderr(Stdio::inherit())
        .output()
        .ok()?;
    let tasks = String::from_utf8_lossy(&planned.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|value| value["type"] == "plan")
        .and_then(|plan| plan["tasks"].as_u64())
        .unwrap_or(0);
    if tasks == 0 {
        eprintln!("relmap: publish: the map declares no test to run here; nothing was tested");
        return None;
    }
    step(root, "test", &extra)
}

/// One gate step; `Some` is the refusal.
fn step(root: &Path, verb: &str, extra: &[&str]) -> Option<Exit> {
    eprintln!("relmap: publish: relmap {verb}");
    let status = relmap(root).arg(verb).args(extra).status();
    match status {
        Ok(status) if status.success() => None,
        Ok(status) => {
            refuse(
                &diagnostics::PUBLISH_GATE_FAILED,
                &format!(
                    "relmap {verb} did not pass ({status}): the commit is not gated, and nothing was minted"
                ),
                verb,
            );
            Some(if status.code() == Some(3) {
                Exit::Withheld
            } else {
                Exit::Findings
            })
        }
        Err(error) => {
            eprintln!("relmap: cannot run relmap {verb}: {error}");
            Some(Exit::Withheld)
        }
    }
}

/// This relmap, in the root.
fn relmap(root: &Path) -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| "relmap".into());
    let mut command = Command::new(exe);
    command.current_dir(root).stdin(Stdio::null());
    command
}

/// Creates the annotated tag, or accepts a local one of the commit and
/// message, and pushes it without force. A refused push falls back to
/// GitHub's API (`publish_github`), as a session's git proxy refuses it.
fn mint_one(root: &Path, remote: &str, mint: &Mint) -> Option<Exit> {
    let local = crate::git::command(root)
        .args(["cat-file", "-p", &format!("refs/tags/{}", mint.tag)])
        .output()
        .ok()?;
    if local.status.success() {
        let text = String::from_utf8_lossy(&local.stdout);
        let (header, message) = text.split_once("\n\n").unwrap_or((&text, ""));
        let object = header.lines().find_map(|line| line.strip_prefix("object "));
        if object != Some(mint.commit.as_str()) || message != mint.message {
            refuse(
                &diagnostics::PUBLISH_TAG_FAILED,
                &format!(
                    "a local tag {} names another commit or message than {} releases: remove it (git tag -d {}), then publish",
                    mint.tag, mint.what, mint.tag
                ),
                &mint.tag,
            );
            return Some(Exit::Findings);
        }
    } else {
        let mut child = crate::git::command(root)
            .args([
                "tag",
                "--annotate",
                "--cleanup=verbatim",
                "--file=-",
                &mint.tag,
                &mint.commit,
            ])
            .stdin(Stdio::piped())
            .spawn()
            .ok()?;
        child
            .stdin
            .take()?
            .write_all(mint.message.as_bytes())
            .ok()?;
        let status = child.wait().ok()?;
        if !status.success() {
            refuse(
                &diagnostics::PUBLISH_TAG_FAILED,
                &format!(
                    "git could not create the tag {} at {}",
                    mint.tag, mint.commit
                ),
                &mint.tag,
            );
            return Some(Exit::Findings);
        }
    }
    let status = crate::git::command(root)
        .args([
            "push",
            "--quiet",
            remote,
            &format!("refs/tags/{0}:refs/tags/{0}", mint.tag),
        ])
        .status()
        .ok()?;
    if !status.success() {
        let why =
            match crate::publish_github::mint(root, remote, &mint.tag, &mint.commit, &mint.message)
            {
                Some(Ok(())) => {
                    eprintln!(
                        "relmap: {remote} refused the push of {}; minted it through GitHub's API",
                        mint.tag
                    );
                    return None;
                }
                Some(Err(why)) => format!("; GitHub's API did not take it either: {why}"),
                None => "; it may have been created meanwhile: run again to check it".to_owned(),
            };
        refuse(
            &diagnostics::PUBLISH_TAG_FAILED,
            &format!("{remote} refused the tag {} ({status}){why}", mint.tag),
            &mint.tag,
        );
        return Some(Exit::Findings);
    }
    None
}

fn refuse(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}
