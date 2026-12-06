//! A GitHub repository through the API: a release asset, by its tag
//! and id, and the repository's tags, which a private repository serves
//! only there. curl sends the token to the API alone, never to the host
//! a redirect leads to.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::{proc, sys};

/// The server GitHub's release URLs name unless `GITHUB_SERVER_URL`
/// names another (GitHub Enterprise; GitHub's runners set it).
const SERVER: &str = "https://github.com";

/// The API of [`SERVER`]; another server's is `GITHUB_API_URL`, else
/// `SERVER/api/v3`.
const API: &str = "https://api.github.com";

/// The variables a token is read from, in order.
pub(crate) const TOKEN_VARIABLES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// A release asset a URL names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asset {
    /// The server's API, without a trailing `/`.
    pub(crate) api: String,
    /// The host the server is at, as `gh` names it.
    pub(crate) host: String,
    pub(crate) owner: String,
    pub(crate) repo: String,
    pub(crate) tag: String,
    /// The asset's name, percent-decoded.
    pub(crate) name: String,
}

/// A repository of the GitHub server the environment names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Repo {
    /// The server's API, without a trailing `/`.
    pub(crate) api: String,
    /// The host the server is at, as `gh` names it.
    pub(crate) host: String,
    pub(crate) owner: String,
    pub(crate) repo: String,
}

impl Repo {
    /// The repository `url` names, `SERVER/OWNER/REPO` with or without
    /// `.git`, when the server is the one the environment names.
    pub(crate) fn of(url: &str, env: &BTreeMap<String, String>) -> Option<Self> {
        let (rest, at) = on_server(url, env)?;
        let rest = rest.trim_end_matches('/');
        let rest = rest.strip_suffix(".git").unwrap_or(rest);
        let (owner, repo) = rest.split_once('/')?;
        if owner.is_empty() || repo.is_empty() || repo.contains('/') {
            return None;
        }
        Some(Self {
            api: at.api,
            host: at.host,
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        })
    }

    /// The API URL that lists the repository's tags: every ref under
    /// `refs/tags`, as `git ls-remote --tags --refs` lists them.
    pub(crate) fn tags_url(&self) -> String {
        format!(
            "{}/repos/{}/{}/git/matching-refs/tags",
            self.api, self.owner, self.repo
        )
    }

    /// The tag names of the refs document `text`.
    pub(crate) fn tags_in(&self, text: &str) -> Result<Vec<String>, String> {
        let refs: Value = serde_json::from_str(text).map_err(|error| {
            format!(
                "the tags of {}/{} do not read: {error}",
                self.owner, self.repo
            )
        })?;
        let refs = refs.as_array().ok_or_else(|| {
            format!(
                "the tags of {}/{} are not a list of refs",
                self.owner, self.repo
            )
        })?;
        Ok(refs
            .iter()
            .filter_map(|found| found.get("ref").and_then(Value::as_str))
            .filter_map(|name| name.strip_prefix("refs/tags/"))
            .map(str::to_owned)
            .collect())
    }
}

/// The server the environment names, its API and its host.
struct Server {
    api: String,
    host: String,
}

/// What follows the server in `url`, after its `/`, when `url` is on
/// the GitHub server the environment names; and that server.
fn on_server<'u>(url: &'u str, env: &BTreeMap<String, String>) -> Option<(&'u str, Server)> {
    let server = env
        .get("GITHUB_SERVER_URL")
        .map_or(SERVER, String::as_str)
        .trim_end_matches('/');
    let rest = url.strip_prefix(server)?.strip_prefix('/')?;
    let api = match env.get("GITHUB_API_URL") {
        Some(api) => api.trim_end_matches('/').to_owned(),
        None if server == SERVER => API.to_owned(),
        None => format!("{server}/api/v3"),
    };
    let host = server
        .split_once("://")
        .map_or(server, |(_, host)| host)
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    Some((rest, Server { api, host }))
}

impl Asset {
    /// The asset `url` names, when it is a release download URL of the
    /// GitHub server the environment names.
    pub(crate) fn of(url: &str, env: &BTreeMap<String, String>) -> Option<Self> {
        let (rest, at) = on_server(url, env)?;
        let (owner, rest) = rest.split_once('/')?;
        let (repo, rest) = rest.split_once('/')?;
        let rest = rest.strip_prefix("releases/download/")?;
        let (tag, name) = rest.rsplit_once('/')?;
        if [owner, repo, tag, name].iter().any(|part| part.is_empty()) {
            return None;
        }
        Some(Self {
            api: at.api,
            host: at.host,
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            tag: decoded(tag),
            name: decoded(name),
        })
    }

    /// The API URL of the release the asset belongs to.
    pub(crate) fn release_url(&self) -> String {
        format!(
            "{}/repos/{}/{}/releases/tags/{}",
            self.api,
            self.owner,
            self.repo,
            encoded(&self.tag)
        )
    }

    /// The API URL of the asset with the id `id`.
    pub(crate) fn asset_url(&self, id: u64) -> String {
        format!(
            "{}/repos/{}/{}/releases/assets/{id}",
            self.api, self.owner, self.repo
        )
    }

    /// The id of the asset in the release document `text`.
    pub(crate) fn id_in(&self, text: &str) -> Result<u64, String> {
        let release: Value = serde_json::from_str(text)
            .map_err(|error| format!("the release of {} does not read: {error}", self.tag))?;
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("the release of {} lists no assets", self.tag))?;
        assets
            .iter()
            .find(|asset| asset.get("name").and_then(Value::as_str) == Some(&self.name))
            .and_then(|asset| asset.get("id").and_then(Value::as_u64))
            .ok_or_else(|| {
                format!(
                    "the release {} of {}/{} has no asset {}",
                    self.tag, self.owner, self.repo, self.name
                )
            })
    }
}

/// A token for the API and where it came from: the first of `tokens`
/// (the store's, by [`TOKEN_VARIABLES`]) that is not empty, else what
/// `gh auth token` prints for the server's host when `gh` is on `path`
/// and signed in.
pub(crate) fn token(
    tokens: &[(String, String)],
    env: &BTreeMap<String, String>,
    path: &str,
    host: &str,
) -> Option<(String, String)> {
    for (name, value) in tokens {
        let value = value.trim();
        if !value.is_empty() {
            return Some((value.to_owned(), name.clone()));
        }
    }
    let gh = sys::which("gh", path)?;
    let mut command = Command::new(gh);
    command
        .args(["auth", "token", "--hostname", host])
        .env_clear()
        .envs(env)
        .stdin(Stdio::null());
    let done = proc::run(command, proc::limit::PROBE).ok()?;
    let text = String::from_utf8(done.stdout).ok()?;
    let token = text.trim();
    (done.code == Some(0) && !token.is_empty() && !token.contains(char::is_whitespace))
        .then(|| (token.to_owned(), "gh auth token".to_owned()))
}

/// Writes the header that carries `token` into a file only its owner
/// can read, for curl's `--header @FILE`: a token is never an argument
/// another process could list.
pub(crate) fn write_header(file: &Path, token: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut out = options.open(file)?;
    writeln!(out, "Authorization: Bearer {token}")
}

/// `%XX` sequences decoded; anything else as it is.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(byte) = text
                .get(at + 1..at + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// A path segment percent-encoded where a URL needs it.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
