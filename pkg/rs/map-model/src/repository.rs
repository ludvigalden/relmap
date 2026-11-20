//! The repositories a repository needs: what a `repository` node
//! declares, the form its `checkout` path and `origin` are compared in,
//! and the manifest paths that leave the repository. Nothing here looks
//! at the file system outside the repository: whether a checkout is
//! there is the machine's state, and `relmap list repositories` asks.

use map_kdl::types::Repository as RepositoryNode;

use crate::{Finding, Site};

/// One `repository NAME { … }` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    /// The declaration's name, unique among the map's repositories.
    pub name: String,
    /// `origin git="URL"`, as written.
    pub origin: String,
    /// `checkout "PATH"` in its plain form (`checkout_path`): relative
    /// to the repository root and leaving it. `None`: the repository
    /// must only be reachable.
    pub checkout: Option<String>,
    /// Why the repository is needed.
    pub reason: String,
    /// The repository works without it.
    pub optional: bool,
    /// Where the declaration is written.
    pub site: Site,
}

/// Reads a declaration, reporting what the schema cannot express: a
/// `checkout` that is absolute or stays inside the repository, and an
/// `origin` that names no host and repository. A declaration with a
/// finding is kept out of the model.
pub(crate) fn declare(
    node: &RepositoryNode,
    site: &Site,
    findings: &mut Vec<Finding>,
) -> Option<Repository> {
    let name = node.name.as_str();
    let mut sound = true;
    let mut problem = |reason: String| {
        findings.push(Finding::new(
            &diagnostics::REPOSITORY_DECLARATION,
            format!("repository {name} {reason}"),
            site.clone(),
        ));
        sound = false;
    };
    let origin = node.origin.git.as_str();
    if origin_key(origin).is_none() {
        problem(format!(
            "has origin git=\"{origin}\", which names no host and repository; write a URL such as https://HOST/OWNER/NAME or git@HOST:OWNER/NAME"
        ));
    }
    let checkout = match node.checkout.as_ref().map(|path| path.as_str()) {
        Some(written) => match checkout_path(written) {
            Ok(path) => Some(path),
            Err(why) => {
                problem(format!(
                    "has checkout \"{written}\", which {why}; a checkout is relative to the repository root and leaves it: it starts with .."
                ));
                None
            }
        },
        None => None,
    };
    sound.then(|| Repository {
        name: name.to_owned(),
        origin: origin.to_owned(),
        checkout,
        reason: node.reason.as_str().to_owned(),
        optional: node.optional,
        site: site.clone(),
    })
}

/// A `checkout` path in its plain form: `/` separators, no `.` or empty
/// segment, every `..` leading. An absolute path and one that does not
/// leave the repository are refused, with the reason.
pub fn checkout_path(written: &str) -> Result<String, &'static str> {
    if written.starts_with('/') || written.starts_with('\\') || drive(written) {
        return Err("is absolute");
    }
    match leaving(".", written) {
        Some(path) => Ok(path),
        None => Err("stays inside the repository"),
    }
}

/// Whether a path opens with a drive letter (`C:\`, `C:/`).
fn drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

/// `relative`, read from the repository directory `at`, as a path from
/// the repository root when it leaves the repository: it starts with
/// `..`. `None` when it stays inside, and for an absolute path, which
/// is no path from the root at all.
pub(crate) fn leaving(at: &str, relative: &str) -> Option<String> {
    if relative.starts_with('/') || relative.starts_with('\\') || drive(relative) {
        return None;
    }
    let mut segments: Vec<&str> = if at == "." {
        Vec::new()
    } else {
        at.split('/').collect()
    };
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => match segments.last() {
                Some(&last) if last != ".." => {
                    segments.pop();
                }
                _ => segments.push(".."),
            },
            name => segments.push(name),
        }
    }
    (segments.first() == Some(&"..")).then(|| segments.join("/"))
}

/// Whether the outside path `path` (as `leaving` gives it) is the
/// checkout `checkout` or lies below it.
pub(crate) fn covers(checkout: &str, path: &str) -> bool {
    path == checkout
        || path
            .strip_prefix(checkout)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// What two remotes of one repository share: the host and the path,
/// lower case, without the scheme, the user (`git@`), a port, a
/// trailing `/` and a trailing `.git`. So `git@github.com:Owner/Name.git`
/// and `https://github.com/owner/name` give `github.com/owner/name`.
/// `None` when the text names no host or no path.
pub fn origin_key(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.contains(char::is_whitespace) {
        return None;
    }
    let (authority, path) = match url.split_once("://") {
        Some((scheme, rest)) => {
            if scheme.is_empty()
                || !scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            // A port is no part of which repository it is.
            let host = match host.rsplit_once(':') {
                Some((name, port))
                    if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) =>
                {
                    name
                }
                _ => host,
            };
            (host, path)
        }
        // The scp form: [USER@]HOST:PATH.
        None => {
            let (authority, path) = url.split_once(':')?;
            if authority.contains('/') {
                return None;
            }
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            (host, path)
        }
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    if authority.is_empty()
        || path.is_empty()
        || !authority
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._[]:".contains(c))
    {
        return None;
    }
    Some(format!("{authority}/{path}").to_lowercase())
}
