//! The environment of a task.
//!
//! Inherit (the default): the caller's environment, minus the variables
//! the task's tool drops, minus the engine's own (`RELMAP_*`). Clean:
//! only an allowlist. Then, in both modes: the tools' declared variables
//! and cache locations, a PATH led by the tools' directories, colour
//! off, a private TMPDIR, and last the declared `env` of the repository
//! and the action.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tool_store::TaskEnv;

use crate::options::{EnvMode, Options};

/// The engine's own variables never reach a child.
const OWN_PREFIX: &str = "RELMAP_";

/// What `--env clean` lets through beside PATH.
const ALLOW: [&str; 3] = ["HOME", "USER", "LANG"];

/// Variables that force colour on; removed, since output is captured.
const COLOUR_FORCE: [&str; 2] = ["CLICOLOR_FORCE", "FORCE_COLOR"];

/// Whether a variable configures a proxy or a certificate authority:
/// judged by the shape of its name, in either case, so that no tool's
/// spelling is listed here.
fn is_network_trust(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.ends_with("_PROXY")
        || upper.contains("SSL_CERT")
        || upper.contains("CA_BUNDLE")
        || upper.contains("CA_CERTS")
        || upper.contains("CAINFO")
        || upper.ends_with("_CAFILE")
        || upper.ends_with("_CERT")
}

/// Builds the complete environment of one task.
pub fn build(
    options: &Options,
    tools: &TaskEnv,
    drop: &[String],
    tmp: &Path,
    declared: &[(String, String)],
) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = match options.env_mode {
        EnvMode::Inherit => options
            .env
            .iter()
            .filter(|(name, _)| !drop.contains(name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        EnvMode::Clean => options
            .env
            .iter()
            .filter(|(name, _)| {
                ALLOW.contains(&name.as_str())
                    || options.env_allow.contains(name)
                    || is_network_trust(name)
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    };
    env.retain(|name, _| !name.starts_with(OWN_PREFIX) && !COLOUR_FORCE.contains(&name.as_str()));
    for (name, value) in &tools.vars {
        env.insert(name.clone(), value.clone());
    }
    let inherited = options.env.get("PATH").map_or("", String::as_str);
    env.insert("PATH".to_string(), tools.path_var(inherited));
    env.insert("NO_COLOR".to_string(), "1".to_string());
    env.insert("CLICOLOR".to_string(), "0".to_string());
    env.insert("TERM".to_string(), "dumb".to_string());
    env.insert("TMPDIR".to_string(), tmp.to_string_lossy().into_owned());
    for (name, value) in declared {
        env.insert(name.clone(), value.clone());
    }
    env
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The executable a program name means: a path with a slash is taken
/// relative to the working directory, a bare name is searched on the
/// task's PATH.
pub fn which(program: &str, cwd: &Path, path: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let candidate = cwd.join(program);
        return is_executable(&candidate).then_some(candidate);
    }
    path.split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(program))
        .find(|candidate| is_executable(candidate))
}
