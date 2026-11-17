//! Clean verdicts of format checks, kept per checkout: a format check
//! over files whose inputs are what they were when it last ended clean
//! is clean again, and is not run. Only a clean verdict is kept; a check
//! that found anything runs every time.
//!
//! What a format check's verdict rests on goes into its key: this build
//! of relmap, the task (its action, group, members, arguments, variables
//! and environment, and the request it answers), the tools it runs as
//! resolved here, the content of every file it was given or could
//! format, of its configuration and of the files its claims read, and of
//! every file directly in each directory from its files up to the root,
//! where a formatter looks for its configuration.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use run_model::glob::parent;
use run_model::model::{ActionKind, FormName, On};
use run_model::plan::{Mode, Task, Verb};

use crate::exec::{self, Cx};
use crate::tree;

/// This build of relmap, by the digest of its executable: a verdict a
/// different relmap reached is not taken.
fn this_build() -> Option<&'static str> {
    static BUILD: OnceLock<Option<String>> = OnceLock::new();
    BUILD
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let digest = tree::digest(&exe)?;
            Some(hex(&digest))
        })
        .as_deref()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether the task's clean verdict may be kept and taken: a read-only
/// format check over files or directories, run by `check` (or the first
/// check of a fix), with nothing in it that differs between runs of the
/// same inputs.
pub(crate) fn eligible(cx: &Cx<'_>, task: &Task) -> bool {
    !cx.options.no_cache
        && cx.request.verb == Verb::Check
        && task.mode == Mode::Normal
        && task.form == FormName::Check
        && !task.writer
        && task.kind == ActionKind::Format
        && matches!(task.on, On::Files | On::Dirs)
        && task.work.is_none()
        && task.batch.is_none()
        && !task.scratch
        && task.errors.is_empty()
        && cx
            .decls
            .action(&task.action)
            .is_some_and(|action| action.secrets.is_empty())
}

/// The files directly in a directory of the checkout, sorted.
fn files_in(repo: &Path, dir: &str) -> Vec<String> {
    let path = if dir == "." || dir.is_empty() {
        repo.to_path_buf()
    } else {
        repo.join(dir)
    };
    let Ok(entries) = std::fs::read_dir(&path) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|name| {
            if dir == "." || dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            }
        })
        .collect();
    out.sort();
    out
}

/// The key of the task's verdict over the inputs as they are now; `None`
/// when one of them cannot be read, or relmap cannot name its own build.
pub(crate) fn key(cx: &Cx<'_>, task: &Task) -> Option<String> {
    let mut hasher = blake3::Hasher::new();
    let mut put = |label: &str, text: &str| {
        hasher.update(label.as_bytes());
        hasher.update(&(text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    put("relmap-memo", "1");
    put("build", this_build()?);
    put("id", &task.id);
    put("action", &task.action.to_string());
    put("group", &task.group);
    put("cwd", &task.cwd);
    put("on", task.on.as_str());
    put("widened", if task.widened { "1" } else { "0" });
    put("scope", &format!("{:?}", cx.request.scope));
    for arg in &task.argv {
        put("arg", &arg.to_string());
    }
    for (name, value) in &task.env {
        put("env", &format!("{name}={value}"));
    }
    for (name, value) in &task.vars {
        put("var", &format!("{name}={value}"));
    }
    for name in exec::tool_names(cx.decls, task) {
        match cx.tools.get(&name) {
            Some(Ok(resolved)) => put(
                "tool",
                &format!(
                    "{name} {} {}",
                    resolved.provenance,
                    resolved.version.as_deref().unwrap_or("-")
                ),
            ),
            _ => return None,
        }
    }
    // Every file it was given or could format: for a member directory,
    // the files directly in it.
    let mut files: BTreeSet<String> = BTreeSet::new();
    for member in task.members.iter().chain(&task.extent) {
        match task.on {
            On::Dirs => files.extend(files_in(&cx.repo, member)),
            _ => {
                files.insert(member.clone());
            }
        }
    }
    files.extend(task.config.iter().cloned());
    files.extend(task.claims.values().flatten().cloned());
    // Where a formatter looks for its configuration: every file directly
    // in each directory from its files up to the root.
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    for file in &files {
        let mut dir = parent(file).to_string();
        loop {
            if !dirs.insert(dir.clone()) || dir == "." || dir.is_empty() {
                break;
            }
            dir = parent(&dir).to_string();
        }
    }
    dirs.insert(".".to_string());
    for dir in &dirs {
        files.extend(files_in(&cx.repo, dir));
    }
    for file in &files {
        let path = cx.repo.join(file);
        let digest = if path.exists() {
            hex(&tree::digest(&path)?)
        } else {
            "absent".to_string()
        };
        put("file", &format!("{file} {digest}"));
    }
    Some(hasher.finalize().to_hex().to_string())
}

/// Where the clean verdict of a key is kept; `create` makes its
/// directory and records the checkout for `store gc`.
fn entry(cx: &Cx<'_>, key: &str, create: bool) -> Option<PathBuf> {
    let dir = tool_store::checkout_cache(&cx.options.env, &cx.repo, "relmap", "results", create)
        .ok()?
        .join(&key[..2]);
    if create {
        std::fs::create_dir_all(&dir).ok()?;
    }
    Some(dir.join(key))
}

/// Whether a clean verdict is kept under the key.
pub(crate) fn clean_before(cx: &Cx<'_>, key: &str) -> bool {
    entry(cx, key, false).is_some_and(|path| path.is_file())
}

/// Keeps a clean verdict under the key; a failure to keep it only costs
/// the next run a check.
pub(crate) fn keep_clean(cx: &Cx<'_>, key: &str) {
    if let Some(path) = entry(cx, key, true) {
        let _ = std::fs::write(path, "clean\n");
    }
}
