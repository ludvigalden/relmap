//! A release's tag minted through GitHub's REST API when the remote
//! refuses its push (a session's git proxy takes its own branch alone).
//! A tag already there stands only with the same commit and message.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// The API of github.com; another server's is `GITHUB_API_URL`.
const API: &str = "https://api.github.com";

/// The variables a token is read from, in order.
const TOKEN_VARIABLES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// Mints the annotated tag `tag` of `commit` with `message` in the
/// GitHub repository `remote` names. `None` when that remote is not a
/// github.com repository or no token is at hand, so nothing was tried;
/// otherwise whether the remote now holds that tag, or why not.
pub(crate) fn mint(
    root: &Path,
    remote: &str,
    tag: &str,
    commit: &str,
    message: &str,
) -> Option<Result<(), String>> {
    let repo = Repo::of_remote(root, remote)?;
    let token = token()?;
    let session = match Session::open(&token) {
        Ok(session) => session,
        Err(error) => return Some(Err(error)),
    };
    Some(repo.mint(&session, tag, commit, message))
}

/// A repository on github.com.
struct Repo {
    api: String,
    owner: String,
    repo: String,
}

impl Repo {
    /// The repository the remote's URL names, over HTTPS or SSH.
    fn of_remote(root: &Path, remote: &str) -> Option<Self> {
        let out = crate::git::command(root)
            .args(["remote", "get-url", remote])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let url = String::from_utf8(out.stdout).ok()?;
        let url = url.trim();
        let rest = url
            .strip_prefix("https://github.com/")
            .or_else(|| url.strip_prefix("ssh://git@github.com/"))
            .or_else(|| url.strip_prefix("git@github.com:"))?
            .trim_end_matches('/');
        let rest = rest.strip_suffix(".git").unwrap_or(rest);
        let (owner, repo) = rest.split_once('/')?;
        if owner.is_empty() || repo.is_empty() || repo.contains('/') {
            return None;
        }
        let api = std::env::var("GITHUB_API_URL")
            .ok()
            .filter(|api| !api.trim().is_empty())
            .unwrap_or_else(|| API.to_owned());
        Some(Self {
            api: api.trim_end_matches('/').to_owned(),
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/repos/{}/{}/{path}", self.api, self.owner, self.repo)
    }

    fn mint(
        &self,
        session: &Session,
        tag: &str,
        commit: &str,
        message: &str,
    ) -> Result<(), String> {
        if let Some(held) = self.held(session, tag)? {
            return same(tag, &held, commit, message);
        }
        let (status, made) = session.call(
            "POST",
            &self.url("git/tags"),
            Some(&json!({ "tag": tag, "message": message, "object": commit, "type": "commit" })),
        )?;
        let Some(sha) = made["sha"].as_str().filter(|_| status == 201) else {
            return Err(format!(
                "creating the tag object answered {status}: {}",
                said(&made)
            ));
        };
        let (status, answer) = session.call(
            "POST",
            &self.url("git/refs"),
            Some(&json!({ "ref": format!("refs/tags/{tag}"), "sha": sha })),
        )?;
        match status {
            201 => Ok(()),
            // Made meanwhile: it stands if it is the same tag.
            422 => match self.held(session, tag)? {
                Some(held) => same(tag, &held, commit, message),
                None => Err(format!(
                    "creating refs/tags/{tag} answered 422: {}",
                    said(&answer)
                )),
            },
            _ => Err(format!(
                "creating refs/tags/{tag} answered {status}: {}",
                said(&answer)
            )),
        }
    }

    /// The commit and message of the tag `tag` the repository holds; a
    /// lightweight tag has no message.
    fn held(&self, session: &Session, tag: &str) -> Result<Option<Held>, String> {
        let (status, reference) = session.call(
            "GET",
            &self.url(&format!("git/ref/tags/{}", encoded(tag))),
            None,
        )?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!(
                "reading refs/tags/{tag} answered {status}: {}",
                said(&reference)
            ));
        }
        let object = &reference["object"];
        let sha = object["sha"].as_str().unwrap_or_default();
        if object["type"].as_str() != Some("tag") {
            return Ok(Some(Held {
                commit: sha.to_owned(),
                message: None,
            }));
        }
        let (status, annotated) =
            session.call("GET", &self.url(&format!("git/tags/{sha}")), None)?;
        if status != 200 {
            return Err(format!(
                "reading the tag {tag} answered {status}: {}",
                said(&annotated)
            ));
        }
        Ok(Some(Held {
            commit: annotated["object"]["sha"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            message: annotated["message"].as_str().map(str::to_owned),
        }))
    }
}

/// A tag a repository holds.
struct Held {
    commit: String,
    message: Option<String>,
}

/// Whether the tag held is the one to mint. GitHub keeps a message as
/// given; its last newline is not held against it.
fn same(tag: &str, held: &Held, commit: &str, message: &str) -> Result<(), String> {
    let trimmed = |text: &str| text.trim_end_matches('\n').to_owned();
    let message_matches = held
        .message
        .as_deref()
        .is_some_and(|held| trimmed(held) == trimmed(message));
    if held.commit == commit && message_matches {
        Ok(())
    } else {
        Err(format!(
            "the remote holds a tag {tag} that names another commit or message than the release"
        ))
    }
}

/// A token for the API: the first variable of [`TOKEN_VARIABLES`] set,
/// else what `gh auth token` prints.
fn token() -> Option<String> {
    for name in TOKEN_VARIABLES {
        if let Ok(value) = std::env::var(name) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    let out = Command::new("gh")
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let token = text.trim();
    (out.status.success() && !token.is_empty() && !token.contains(char::is_whitespace))
        .then(|| token.to_owned())
}

/// The calls of one mint: a directory only its owner can read, holding
/// the header that carries the token, so the token is never an argument
/// another process could list. It goes with the session.
struct Session {
    dir: PathBuf,
}

impl Session {
    fn open(token: &str) -> Result<Self, String> {
        use std::io::Write as _;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("relmap-publish-{}-{nanos}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder
            .create(&dir)
            .map_err(|error| format!("cannot make a directory for the API's header: {error}"))?;
        let session = Self { dir };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut header = options
            .open(session.dir.join("header"))
            .map_err(|error| format!("cannot write the API's header: {error}"))?;
        writeln!(header, "Authorization: Bearer {token}")
            .map_err(|error| format!("cannot write the API's header: {error}"))?;
        Ok(session)
    }

    /// One call: its HTTP status and the document it answered.
    fn call(&self, method: &str, url: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        use std::io::Write as _;
        let answer = self.dir.join("answer");
        let _ = std::fs::remove_file(&answer);
        let mut command = Command::new("curl");
        command
            .args(["--silent", "--show-error", "--request", method])
            .arg("--header")
            .arg(format!("@{}", self.dir.join("header").display()))
            .args([
                "--header",
                "Accept: application/vnd.github+json",
                "--header",
                "X-GitHub-Api-Version: 2022-11-28",
                "--output",
            ])
            .arg(&answer)
            .args(["--write-out", "%{http_code}"]);
        if body.is_some() {
            command.args([
                "--header",
                "Content-Type: application/json",
                "--data-binary",
                "@-",
            ]);
        }
        command
            .arg(url)
            .stdin(if body.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot run curl: {error}"))?;
        if let Some(body) = body {
            child
                .stdin
                .take()
                .ok_or("curl took no input")?
                .write_all(body.to_string().as_bytes())
                .map_err(|error| format!("cannot hand curl the request: {error}"))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|error| format!("curl did not finish: {error}"))?;
        let status: u16 = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0);
        if !out.status.success() || status == 0 {
            return Err(format!(
                "curl could not reach {url}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let text = std::fs::read_to_string(&answer).unwrap_or_default();
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What an answer says of itself: GitHub's `message`, else nothing.
fn said(answer: &Value) -> String {
    answer["message"]
        .as_str()
        .unwrap_or("no message")
        .to_owned()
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
