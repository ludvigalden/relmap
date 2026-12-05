//! Which repository a root is a checkout of: its git common directory,
//! shared by every work tree of it, and its `origin` URL. Read from
//! git's files, never by running git, so a verb that reads stays quick.

use std::path::{Path, PathBuf};

/// A git checkout's repository and that repository's origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Checkout {
    /// The git common directory, canonical: the same for a main work
    /// tree and every work tree linked to it.
    pub(crate) repository: PathBuf,
    /// The URL of the `origin` remote, without any user or password
    /// its authority carries (`without_userinfo`).
    pub(crate) origin: Option<String>,
}

/// The checkout `dir` lies in, at it or the nearest directory above it
/// that holds `.git`. `None` outside git.
pub(crate) fn of(dir: &Path) -> Option<Checkout> {
    let repository = tool_store::repository_of(dir)?;
    let origin = std::fs::read_to_string(repository.join("config"))
        .ok()
        .and_then(|config| remote_url(&config, "origin"))
        .map(|url| without_userinfo(&url));
    Some(Checkout { repository, origin })
}

/// The `url` of `[remote "NAME"]` in a git config file; the last one
/// written wins, as git reads it.
pub(crate) fn remote_url(config: &str, name: &str) -> Option<String> {
    let mut inside = false;
    let mut found = None;
    for line in config.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let header = header.split(']').next().unwrap_or_default().trim();
            inside = header
                .strip_prefix("remote")
                .map(str::trim)
                .and_then(|rest| rest.strip_prefix('"'))
                .and_then(|rest| rest.strip_suffix('"'))
                == Some(name);
            continue;
        }
        if !inside || line.starts_with(['#', ';']) {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("url") {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            found = Some(value.to_owned());
        }
    }
    found
}

/// A remote URL as relmap may print it: the user and password of its
/// authority (`https://user:TOKEN@host/…`) left out. An scp-like
/// address (`git@host:path`) has no authority and is kept.
pub(crate) fn without_userinfo(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    match authority.rsplit_once('@') {
        Some((_, host)) => format!("{scheme}://{host}{path}"),
        None => url.to_owned(),
    }
}
