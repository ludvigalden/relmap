//! The `tree` block of the graph and delivery documents: the commit
//! HEAD names, read from the repository's files without running git.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// How many symbolic refs are followed from `HEAD`, as git does.
const MAX_SYMREF_DEPTH: usize = 5;

/// `{"commit": …}` for the repository at `root`; `None` when the root
/// holds no repository or HEAD names no commit yet.
pub(super) fn block(root: &Path) -> Option<Value> {
    head(root).map(|commit| json!({ "commit": commit }))
}

/// The commit HEAD names: a detached hash, or the hash of the branch
/// it points at, loose or packed.
fn head(root: &Path) -> Option<String> {
    let (git_dir, common) = repository(root)?;
    let mut text = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    for _ in 0..MAX_SYMREF_DEPTH {
        let Some(target) = text.trim().strip_prefix("ref:").map(str::trim) else {
            return commit(text.trim());
        };
        let target = target.to_owned();
        text = match std::fs::read_to_string(common.join(&target))
            .or_else(|_| std::fs::read_to_string(git_dir.join(&target)))
        {
            Ok(loose) => loose,
            Err(_) => return packed(&common, &target),
        };
    }
    None
}

/// The hash `name` has in the repository's packed refs.
fn packed(common: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(common.join("packed-refs")).ok()?;
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('^'))
        .find_map(|line| {
            let (hash, held) = line.split_once(' ')?;
            (held.trim() == name).then(|| commit(hash)).flatten()
        })
}

/// `text` as a commit name: 40 or 64 lowercase hex digits.
fn commit(text: &str) -> Option<String> {
    let hex = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (hex && matches!(text.len(), 40 | 64)).then(|| text.to_owned())
}

/// The work tree's git directory and the common one: `.git` or what a
/// `.git` file's `gitdir:` names, and what its `commondir` names.
fn repository(root: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = root.join(".git");
    let meta = std::fs::symlink_metadata(&dot_git).ok()?;
    let git_dir = if meta.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        root.join(text.trim_end().strip_prefix("gitdir:")?.trim())
    } else if meta.is_dir() {
        dot_git
    } else {
        return None;
    };
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(named) => git_dir.join(named.trim_end()),
        Err(_) => git_dir.clone(),
    };
    Some((git_dir, common))
}
