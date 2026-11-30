//! A task's environment: the caller's minus dropped, `RELMAP_*` and
//! undeclared credential variables (or a clean allowlist), then tool
//! variables, a tool-first PATH, a private TMPDIR, `env`, and secrets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use run_model::secret::Withholding;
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

/// What a task may see of the caller's credentials, and what it is
/// given of its own.
pub struct Exposure<'a> {
    pub withholding: &'a Withholding,
    /// The secrets the task's action declares, and the variables a
    /// source's own tool reads: never withheld for being declared.
    pub declared: &'a BTreeSet<String>,
    /// Each secret the task receives: its value, or the path of the
    /// file that holds it.
    pub secrets: &'a [(String, String)],
}

/// Builds the complete environment of one task, and says which of the
/// caller's variables it withheld.
pub fn build(
    options: &Options,
    tools: &TaskEnv,
    tmp: &Path,
    declared: &[(String, String)],
    exposure: &Exposure<'_>,
) -> (BTreeMap<String, String>, Vec<String>) {
    let mut withheld = Vec::new();
    let mut env: BTreeMap<String, String> = match options.env_mode {
        EnvMode::Inherit => options
            .env
            .iter()
            .filter(|(name, _)| !tools.drop.contains(name))
            .filter(|(name, _)| {
                // A declared secret comes from its sources, not as the
                // caller happens to have it.
                let keep = options.env_allow.contains(name)
                    || !exposure.withholding.withholds(name)
                        && !exposure.declared.contains(name.as_str());
                if !keep && !exposure.declared.contains(name.as_str()) {
                    withheld.push((*name).clone());
                }
                keep
            })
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
    // A tool that keeps a cache as its TMPDIR (`cache NAME env=TMPDIR`)
    // keeps it: 1Password's op keeps its encrypted cache and its daemon
    // under TMPDIR, so a private one per task made every read start cold
    // and count against the account's read limit again. Every other task
    // gets its private TMPDIR.
    if !tools.vars.iter().any(|(name, _)| name == "TMPDIR") {
        env.insert("TMPDIR".to_string(), tmp.to_string_lossy().into_owned());
    }
    for (name, value) in declared {
        env.insert(name.clone(), value.clone());
    }
    for (name, value) in exposure.secrets {
        env.insert(name.clone(), value.clone());
    }
    (env, withheld)
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The executable a program name means: a path with a slash is taken
/// relative to the working directory, a bare name is searched on the
/// task's PATH. A directory of shims (`relmap tools shims`) is passed
/// over, as the store passes it over: a task's program is the tool the
/// map resolves, never the shim that would ask relmap for it again.
pub fn which(program: &str, cwd: &Path, path: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let candidate = cwd.join(program);
        return is_executable(&candidate).then_some(candidate);
    }
    path.split(':')
        .filter(|dir| !dir.is_empty())
        .filter(|dir| !Path::new(dir).join(tool_store::SHIM_MARKER).is_file())
        .map(|dir| Path::new(dir).join(program))
        .find(|candidate| is_executable(candidate))
}
