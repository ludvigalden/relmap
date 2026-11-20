//! `relmap list repositories`: the repositories the map says this one
//! needs, and whether the checkout each names is on this machine. The
//! declarations are the map's (`vet map` checks them); what is at a
//! path is the machine's state, read here and nowhere else. Nothing is
//! fetched: a repository that must only be reachable is `unchecked`.

use std::path::{Path, PathBuf};

use map_model::{Repository, origin_key};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The version of the JSON document.
const SCHEMA: u32 = 1;

/// What is at a declaration's checkout path.
enum State {
    /// A git work tree whose `origin` remote (its URL) names the
    /// declared repository, at this real path.
    Present(PathBuf, String),
    /// A git work tree with another `origin` (its URL), or none.
    Other(PathBuf, Option<String>),
    /// Nothing, or no git work tree.
    Absent,
    /// No `checkout`: nothing to look at.
    Unchecked,
}

impl State {
    fn name(&self) -> &'static str {
        match self {
            State::Present(..) => "present",
            State::Other(..) => "other",
            State::Absent => "absent",
            State::Unchecked => "unchecked",
        }
    }

    /// Where the checkout path lands, once symlinks are followed.
    fn at(&self) -> Option<&Path> {
        match self {
            State::Present(at, _) | State::Other(at, _) => Some(at),
            State::Absent | State::Unchecked => None,
        }
    }
}

/// One line, or one object of the JSON document, per declaration, in
/// the order of the names. Exit 1 when a declaration that is not
/// optional is `absent` or `other`.
pub(crate) fn run(session: &Session<'_>, json: bool) -> Exit {
    let root = match session.root() {
        Ok(root) => root.clone(),
        Err(failure) => return failure.into(),
    };
    let mapped = match session.mapped() {
        Ok(found) => found,
        Err(failure) => return failure.into(),
    };
    let model = &mapped.model;
    let mut exit = Exit::Clean;
    let mut objects: Vec<Value> = Vec::new();
    for repository in model.repositories() {
        let state = match state(&root, repository) {
            Ok(state) => state,
            Err(why) => {
                eprintln!("relmap: {why}");
                return Exit::Usage;
            }
        };
        if !repository.optional && matches!(state, State::Absent | State::Other(..)) {
            exit = Exit::Findings;
        }
        if json {
            objects.push(object(repository, &state));
        } else {
            println!("{}", line(repository, &state));
        }
    }
    if json {
        let mut document = Map::new();
        document.insert("schema".into(), json!(SCHEMA));
        document.insert("query".into(), json!("list repositories"));
        document.insert("repositories".into(), Value::Array(objects));
        if let Err(exit) = vet::print_json(Value::Object(document), Some(mapped)) {
            return exit;
        }
    }
    exit
}

/// `repository NAME origin URL checkout PATH|- state STATE [at DIR]
/// [remote URL|-] [optional]`.
fn line(repository: &Repository, state: &State) -> String {
    let mut line = format!(
        "repository {} origin {} checkout {} state {}",
        repository.name,
        repository.origin,
        repository.checkout.as_deref().unwrap_or("-"),
        state.name()
    );
    if let Some(at) = state.at() {
        line.push_str(&format!(" at {}", at.display()));
    }
    if let State::Other(_, remote) = state {
        line.push_str(&format!(" remote {}", remote.as_deref().unwrap_or("-")));
    }
    if repository.optional {
        line.push_str(" optional");
    }
    line
}

/// The declaration and its state; every member is always present.
/// `remote` is the URL of the `origin` remote of the work tree found.
fn object(repository: &Repository, state: &State) -> Value {
    let remote = match state {
        State::Present(_, remote) => Some(remote.clone()),
        State::Other(_, remote) => remote.clone(),
        State::Absent | State::Unchecked => None,
    };
    json!({
        "name": repository.name,
        "origin": repository.origin,
        "checkout": repository.checkout,
        "reason": repository.reason,
        "optional": repository.optional,
        "state": state.name(),
        "at": state.at().map(|at| at.to_string_lossy().into_owned()),
        "remote": remote,
    })
}

/// What is at the checkout path of `repository`, read from `root`. An
/// error is git itself failing to run.
fn state(root: &Path, repository: &Repository) -> Result<State, String> {
    let Some(checkout) = &repository.checkout else {
        return Ok(State::Unchecked);
    };
    // Symlinks are followed: a sibling linked into place is where it
    // really lies.
    let Ok(at) = root.join(checkout).canonicalize() else {
        return Ok(State::Absent);
    };
    // A work tree's root holds `.git`, a directory or (a linked work
    // tree, a submodule) a file. Without it nothing is asked of git,
    // which would answer for a repository further up.
    if !at.is_dir() || at.join(".git").symlink_metadata().is_err() {
        return Ok(State::Absent);
    }
    let Some(top) = git(&at, &["rev-parse", "--show-toplevel"])? else {
        return Ok(State::Absent);
    };
    if Path::new(&top).canonicalize().ok().as_deref() != Some(at.as_path()) {
        return Ok(State::Absent);
    }
    let remote = git(&at, &["config", "--get", "remote.origin.url"])?;
    // Compared without the scheme, the user, a trailing `.git` and
    // letter case: an SSH and an HTTPS remote of one repository agree.
    let wanted = origin_key(&repository.origin);
    Ok(match remote {
        Some(url) if wanted.is_some() && origin_key(&url) == wanted => State::Present(at, url),
        remote => State::Other(at, remote),
    })
}

/// The first line a git command prints in `dir`; `None` when it fails
/// or prints nothing. An error when git cannot be started.
fn git(dir: &Path, args: &[&str]) -> Result<Option<String>, String> {
    let output = crate::git::command(dir)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run git in {}: {error}", dir.display()))?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned))
}
