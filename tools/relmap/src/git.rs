//! The one place the command line starts git.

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
