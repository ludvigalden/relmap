//! Reading a `kdlith.lock` as kdlith reads it: one `sources` node, each
//! `source NAME` holding one `origin git= rev= path=` and at most one
//! `pinned "sha256:<hex>"`. The words of a refusal are kdlith's.

use kdlith_parse::tree::{Block, Document, ItemKind, Node, Scalar};
use kdlith_parse::{Locator, Value};

use crate::key::{is_digest, normalize_path};

/// One origin source of a lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedSource {
    pub name: String,
    pub git: String,
    /// The normalised `path=`; the root is the empty string.
    pub path: Option<String>,
    pub rev: Option<String>,
    pub pinned: Option<String>,
    /// Where the `source` node starts, from 1.
    pub line: u32,
    pub column: u32,
}

/// What a lock cannot be read for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockError {
    pub line: u32,
    pub column: u32,
    pub subject: String,
    pub reason: String,
}

/// A kebab name: lowercase letters, digits and `-`, not empty.
fn is_source_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `rev` can only name one ref or commit: no option, range,
/// peel, reflog, glob or refspec syntax, which git would read as more.
fn is_plain_rev(rev: &str) -> bool {
    !rev.starts_with('-')
        && !rev.ends_with('/')
        && !rev.ends_with(".lock")
        && !rev.contains("..")
        && !rev.contains("@{")
        && !rev.contains([':', '+', '^', '~', '?', '*', '[', '\\'])
        && !rev.chars().any(|c| c.is_whitespace() || c.is_control())
}

struct Reader<'t> {
    locator: Locator<'t>,
    errors: Vec<LockError>,
    sources: Vec<LockedSource>,
    /// Every source name met, so a repeated one is refused as kdlith does.
    names: Vec<String>,
}

/// The nodes of `block`, slashdashed ones left out.
fn nodes<'a, 's>(block: &'a Block<'s>) -> Vec<&'a Node<'s>> {
    block
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Node(node) if !node.slashdash => Some(node),
            _ => None,
        })
        .collect()
}

/// The node's arguments and properties, slashdashed ones left out.
fn entries<'a, 's>(
    node: &'a Node<'s>,
) -> (
    Vec<&'a kdlith_parse::tree::Entry<'s>>,
    Vec<&'a kdlith_parse::tree::Entry<'s>>,
) {
    let mut args = Vec::new();
    let mut props = Vec::new();
    for entry in node.entries().filter(|entry| !entry.slashdash) {
        if entry.key.is_some() {
            props.push(entry);
        } else {
            args.push(entry);
        }
    }
    (args, props)
}

fn string<'a>(scalar: &'a Scalar<'_>) -> Option<&'a str> {
    match &scalar.value {
        Value::String(text) => Some(text),
        _ => None,
    }
}

impl Reader<'_> {
    fn fail(&mut self, node: &Node<'_>, subject: &str, reason: &str) {
        let at = self.locator.locate(node.span).start;
        self.errors.push(LockError {
            line: at.line,
            column: at.column,
            subject: subject.to_owned(),
            reason: reason.to_owned(),
        });
    }

    /// The node's string properties by key; a repeated, annotated,
    /// non-string, or unadmitted property fails.
    fn props(
        &mut self,
        node: &Node<'_>,
        subject: &str,
        admitted: &[&str],
    ) -> Vec<(String, String)> {
        let (_, props) = entries(node);
        let mut found: Vec<(String, String)> = Vec::new();
        for entry in props {
            let key = entry.key.as_ref().and_then(|key| string(key)).unwrap_or("");
            let name = string(&node.name).unwrap_or("");
            let reason = if !admitted.contains(&key) {
                Some(format!("{name} takes no {key}= property"))
            } else if found.iter().any(|(seen, _)| seen == key) {
                Some(format!("{key}= is given more than once"))
            } else {
                match string(&entry.value) {
                    Some(text) if entry.ty.is_none() => {
                        found.push((key.to_owned(), text.to_owned()));
                        None
                    }
                    _ => Some(format!("{key}= takes a string")),
                }
            };
            if let Some(reason) = reason {
                self.fail(node, subject, &reason);
            }
        }
        found
    }

    fn name(&mut self, node: &Node<'_>) -> Option<String> {
        let (args, _) = entries(node);
        if let [arg] = args.as_slice()
            && arg.ty.is_none()
            && node.ty.is_none()
            && let Some(name) = string(&arg.value)
        {
            if is_source_name(name) {
                return Some(name.to_owned());
            }
            self.fail(node, name, "the name is not a non-empty kebab name");
            return None;
        }
        self.fail(
            node,
            "source",
            "a source node takes one name and no annotation",
        );
        None
    }

    fn source(&mut self, node: &Node<'_>) {
        let Some(name) = self.name(node) else {
            return;
        };
        if self.names.contains(&name) {
            self.fail(node, &name, "a source name is given more than once");
            return;
        }
        self.names.push(name.clone());
        let props = self.props(node, &name, &["dir"]);
        if !props.is_empty() {
            self.fail(node, &name, "a lock declares origin sources only");
            return;
        }
        let mut origin: Option<(String, Option<String>, Option<String>)> = None;
        let mut origin_seen = false;
        let mut pinned: Option<String> = None;
        let mut pinned_seen = false;
        let mut failed = false;
        let children = node.children().map(nodes).unwrap_or_default();
        for child in children {
            let child_name = string(&child.name).unwrap_or("");
            match child_name {
                "origin" if !origin_seen => {
                    origin_seen = true;
                    origin = self.origin(child, &name);
                    failed |= origin.is_none();
                }
                "pinned" if !pinned_seen => {
                    pinned_seen = true;
                    pinned = self.pinned(child, &name);
                    failed |= pinned.is_none();
                }
                "origin" | "pinned" => {
                    self.fail(
                        child,
                        &name,
                        &format!("{child_name} is given more than once"),
                    );
                    failed = true;
                }
                other => {
                    self.fail(
                        child,
                        &name,
                        &format!("a source takes origin and pinned, not {other}"),
                    );
                    failed = true;
                }
            }
        }
        match origin {
            Some((git, path, rev)) if !failed => {
                let at = self.locator.locate(node.span).start;
                self.sources.push(LockedSource {
                    name,
                    git,
                    path,
                    rev,
                    pinned,
                    line: at.line,
                    column: at.column,
                });
            }
            None if !failed => self.fail(node, &name, "a source takes dir= or an origin child"),
            _ => {}
        }
    }

    fn origin(
        &mut self,
        node: &Node<'_>,
        name: &str,
    ) -> Option<(String, Option<String>, Option<String>)> {
        let (args, _) = entries(node);
        if node.ty.is_some()
            || !args.is_empty()
            || node.children().is_some_and(|b| !nodes(b).is_empty())
        {
            self.fail(node, name, "origin takes only git=, rev=, and path=");
            return None;
        }
        let props = self.props(node, name, &["git", "rev", "path"]);
        let get = |key: &str| {
            props
                .iter()
                .find(|(found, _)| found == key)
                .map(|(_, value)| value.clone())
        };
        let Some(git) = get("git").filter(|git| !git.is_empty()) else {
            self.fail(node, name, "origin takes a non-empty git=");
            return None;
        };
        if git.starts_with('-') {
            self.fail(node, name, "origin git= does not start with -");
            return None;
        }
        if let Some(rev) = get("rev")
            && !rev.is_empty()
            && !is_plain_rev(&rev)
        {
            self.fail(
                node,
                name,
                "origin rev= is a commit, a branch or a tag name, not a revision expression",
            );
            return None;
        }
        let path = match get("path") {
            Some(path) => {
                let Some(path) = normalize_path(&path) else {
                    self.fail(
                        node,
                        name,
                        "origin path= is a relative path that stays inside the repository",
                    );
                    return None;
                };
                Some(path)
            }
            None => None,
        };
        Some((git, path, get("rev")))
    }

    fn pinned(&mut self, node: &Node<'_>, name: &str) -> Option<String> {
        let (args, props) = entries(node);
        let digest = match args.as_slice() {
            [arg] if arg.ty.is_none() => string(&arg.value).filter(|digest| is_digest(digest)),
            _ => None,
        };
        let has_children = node.children().is_some_and(|b| !nodes(b).is_empty());
        match digest {
            Some(digest) if node.ty.is_none() && props.is_empty() && !has_children => {
                Some(digest.to_owned())
            }
            _ => {
                self.fail(
                    node,
                    name,
                    "pinned takes one digest, sha256: and 64 lowercase hex digits",
                );
                None
            }
        }
    }
}

/// The sources of the lock `text`, in the order written, or every reason
/// it cannot be read. `shown` names the lock in a refusal of the whole
/// document.
pub fn read_lock(text: &str, shown: &str) -> Result<Vec<LockedSource>, Vec<LockError>> {
    let mut reader = Reader {
        locator: Locator::new(text),
        errors: Vec::new(),
        sources: Vec::new(),
        names: Vec::new(),
    };
    let document = match Document::parse(text) {
        Ok(document) => document,
        Err(error) => {
            return Err(vec![LockError {
                line: 1,
                column: 1,
                subject: shown.to_owned(),
                reason: format!("it does not parse as KDL: {error}"),
            }]);
        }
    };
    match nodes(&document.block).as_slice() {
        [root] if string(&root.name) == Some("sources") => {
            let (args, props) = entries(root);
            if root.ty.is_some() || !args.is_empty() || !props.is_empty() {
                reader.fail(root, shown, "the sources node takes no values");
            }
            for node in root.children().map(nodes).unwrap_or_default() {
                match string(&node.name).unwrap_or("") {
                    "source" => reader.source(node),
                    "override" => reader.fail(node, "override", "a lock holds no overrides"),
                    other => reader.fail(
                        node,
                        other,
                        &format!("{other} is not a source or an override"),
                    ),
                }
            }
        }
        others => {
            let (line, column) = others.first().map_or((1, 1), |node| {
                let at = reader.locator.locate(node.span).start;
                (at.line, at.column)
            });
            reader.errors.push(LockError {
                line,
                column,
                subject: shown.to_owned(),
                reason: "the document holds one sources node and nothing else".to_owned(),
            });
        }
    }
    if reader.errors.is_empty() {
        Ok(reader.sources)
    } else {
        Err(reader.errors)
    }
}
