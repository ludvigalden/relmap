//! The one place the command line starts git.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// `git -C ROOT`, ready for its arguments. Its messages are in the C
/// locale, so what relmap reads of them does not depend on the user's,
/// and it never waits on a credential prompt: relmap runs unattended.
pub(crate) fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

/// Whether HEAD names a commit: false in a repository whose first
/// commit is still to be made, or where git cannot say.
pub(crate) fn head_is_born(root: &Path) -> bool {
    command(root)
        .args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// How a commit the repository does not hold reads in a shallow
/// checkout, where `no such commit` would be a guess.
pub(crate) const NOT_IN_SHALLOW: &str = "not in this shallow clone";

/// A checkout whose history is cut: how many commits HEAD reaches, and
/// the commits the cut made parentless.
pub(crate) struct Shallow {
    commits: usize,
    boundary: BTreeSet<String>,
}

impl Shallow {
    /// Whether `commit` is one the cut made parentless: the history
    /// behind it is not in this checkout.
    pub(crate) fn cuts(&self, commit: &str) -> bool {
        self.boundary.contains(commit)
    }

    /// How many commits HEAD reaches in this checkout.
    pub(crate) fn commits(&self) -> usize {
        self.commits
    }

    /// The line a verb that could not look past the cut ends with.
    pub(crate) fn say(&self) {
        eprintln!(
            "relmap: this checkout is shallow ({} commits); refs and coverage cannot be judged past its boundary. Deepen it: git fetch --unshallow",
            self.commits
        );
    }
}

/// The one shallow probe: whether the repository holding `root` is a
/// shallow checkout (`git rev-parse --is-shallow-repository`), and if
/// so where it is cut. A verb asks when it meets a commit the
/// repository does not hold or HEAD does not reach, or a history that
/// ends, and at most once.
/// A repository that cannot be asked reads as whole: the verb's own
/// git calls report why.
pub(crate) fn shallow(root: &Path) -> Option<Shallow> {
    let answer = |args: &[&str]| -> Option<String> {
        let output = command(root).args(args).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    if answer(&["rev-parse", "--is-shallow-repository"])? != "true" {
        return None;
    }
    let commits = answer(&["rev-list", "--count", "HEAD"])
        .and_then(|count| count.parse().ok())
        .unwrap_or(0);
    let boundary = answer(&["rev-parse", "--git-path", "shallow"])
        .map(|file| {
            let file = Path::new(&file);
            if file.is_absolute() {
                file.to_path_buf()
            } else {
                root.join(file)
            }
        })
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default();
    Some(Shallow { commits, boundary })
}

/// How a commit the repository holds, but HEAD does not reach, reads in
/// a shallow checkout: the history that would say whether it is an
/// ancestor is cut.
pub(crate) const NO_ANCESTRY_IN_SHALLOW: &str = "ancestry not in this shallow clone";

/// Whether `why` is something a shallow checkout cannot say: the commit
/// is behind the cut, or the path from HEAD to it is.
pub(crate) fn beyond(why: changelog_model::Unresolved, shallow: Option<&Shallow>) -> bool {
    shallow.is_some()
        && matches!(
            why,
            changelog_model::Unresolved::Missing | changelog_model::Unresolved::NotAncestor
        )
}

/// The reason a ref does not resolve, as a verb says it: in a shallow
/// checkout a commit the repository does not hold is not called
/// missing, and one HEAD does not reach is not called no ancestor.
pub(crate) fn reason(why: changelog_model::Unresolved, shallow: Option<&Shallow>) -> &'static str {
    match (why, shallow) {
        (changelog_model::Unresolved::Missing, Some(_)) => NOT_IN_SHALLOW,
        (changelog_model::Unresolved::NotAncestor, Some(_)) => NO_ANCESTRY_IN_SHALLOW,
        _ => why.reason(),
    }
}
