//! A remote's tags, read through git without fetching: one
//! `ls-remote --tags` for names and objects, one `cat-file --batch`
//! for the annotations the repository already holds. Nothing is
//! written.

use std::collections::BTreeMap;
use std::path::Path;

use crate::resolve::{GitError, Probe, git};

/// One tag a remote advertises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTag {
    /// The object the tag ref names: a tag object when annotated.
    pub object: String,
    /// The commit an annotated tag peels to; `None` for a lightweight
    /// tag, whose object is the commit itself.
    pub peeled: Option<String>,
}

/// What a tag object holds, as the local repository has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagObject {
    /// An annotated tag object, with its message.
    Annotated { message: String },
    /// The object exists and is no tag object.
    Other,
    /// The repository does not hold the object.
    Missing,
}

/// Every tag `remote` advertises, by name: one `git ls-remote --tags`.
/// The remote is a configured name or a URL; nothing is fetched.
pub fn remote_tags(
    root: &Path,
    remote: &str,
) -> Result<(BTreeMap<String, RemoteTag>, Probe), GitError> {
    const LS_REMOTE: &str = "ls-remote --tags";
    let output = git(root, &["ls-remote", "--tags", remote], b"")?;
    let text = String::from_utf8(output).map_err(|_| GitError::Output {
        command: LS_REMOTE.to_owned(),
        detail: "non-UTF-8 output".to_owned(),
    })?;
    let mut tags: BTreeMap<String, RemoteTag> = BTreeMap::new();
    let mut peeled: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (object, reference) = line.split_once('\t').ok_or_else(|| GitError::Output {
            command: LS_REMOTE.to_owned(),
            detail: format!("a line without a tab: {line:?}"),
        })?;
        let Some(name) = reference.strip_prefix("refs/tags/") else {
            continue;
        };
        match name.strip_suffix("^{}") {
            Some(name) => {
                peeled.insert(name.to_owned(), object.to_owned());
            }
            None => {
                tags.insert(
                    name.to_owned(),
                    RemoteTag {
                        object: object.to_owned(),
                        peeled: None,
                    },
                );
            }
        }
    }
    for (name, commit) in peeled {
        if let Some(tag) = tags.get_mut(&name) {
            tag.peeled = Some(commit);
        }
    }
    let count = tags.len();
    Ok((tags, Probe::new(LS_REMOTE, count)))
}

/// What each of `objects` is in the repository at `root`: one
/// `git cat-file --batch`, none when no object is asked for.
pub fn tag_objects(
    root: &Path,
    objects: &[String],
) -> Result<(BTreeMap<String, TagObject>, Option<Probe>), GitError> {
    const CAT_FILE: &str = "cat-file --batch";
    if objects.is_empty() {
        return Ok((BTreeMap::new(), None));
    }
    let mut input = String::new();
    for object in objects {
        input.push_str(object);
        input.push('\n');
    }
    let output = git(root, &["cat-file", "--batch"], input.as_bytes())?;
    let unreadable = |detail: String| GitError::Output {
        command: CAT_FILE.to_owned(),
        detail,
    };
    let mut found = BTreeMap::new();
    let mut rest = output.as_slice();
    for object in objects {
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or_else(|| unreadable(format!("no answer for {object}")))?;
        let header = std::str::from_utf8(&rest[..end])
            .map_err(|_| unreadable("a non-UTF-8 header".to_owned()))?;
        rest = &rest[end + 1..];
        let fields: Vec<&str> = header.split(' ').collect();
        let answer = match fields[..] {
            [_, "missing"] | [_, "ambiguous"] => TagObject::Missing,
            [_, kind, size] => {
                let size: usize = size
                    .parse()
                    .map_err(|_| unreadable(format!("a header with size {size:?}")))?;
                if rest.len() < size + 1 {
                    return Err(unreadable(format!("{object}: the content is cut short")));
                }
                let content = &rest[..size];
                rest = &rest[size + 1..];
                if kind == "tag" {
                    TagObject::Annotated {
                        message: message(content),
                    }
                } else {
                    TagObject::Other
                }
            }
            _ => return Err(unreadable(format!("an unexpected header {header:?}"))),
        };
        found.insert(object.clone(), answer);
    }
    Ok((found, Some(Probe::new(CAT_FILE, objects.len()))))
}

/// The message of a raw tag object: everything after its header block.
fn message(content: &[u8]) -> String {
    let text = String::from_utf8_lossy(content);
    text.split_once("\n\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default()
}
