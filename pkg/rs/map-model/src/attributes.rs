//! The files `.gitattributes` marks `linguist-generated` (passed over
//! by tools that judge authored files) or `filter=lfs` (passed over by
//! a size limit), read from disk with git's rules, without git.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::glob;

/// The file git reads attributes from in every directory.
const ATTRIBUTES_FILE: &str = ".gitattributes";

/// The attribute that marks a file as generated.
const GENERATED: &str = "linguist-generated";

/// The attribute git-lfs is set as, and its value.
const FILTER: &str = "filter";
const LFS: &str = "lfs";

/// One `.gitattributes` line that sets or unsets either attribute:
/// `None` where it leaves one as it was.
struct Rule {
    /// The directory of the `.gitattributes` the line is in: it speaks
    /// for what lies below it alone.
    dir: String,
    pattern: Gitignore,
    generated: Option<bool>,
    lfs: Option<bool>,
}

/// The `linguist-generated` and `filter` lines of every
/// `.gitattributes` of a tree, shallowest file first, each file's lines
/// in order.
pub(crate) struct Marks {
    rules: Vec<Rule>,
}

impl Marks {
    /// The rules of the `.gitattributes` files in `dirs` (root-relative
    /// directories) under `root`. A file that cannot be read, or a line
    /// that is no valid pattern, marks nothing.
    pub(crate) fn load<'a>(root: &Path, dirs: impl Iterator<Item = &'a str>) -> Self {
        let mut dirs: Vec<&str> = dirs.collect::<BTreeSet<_>>().into_iter().collect();
        dirs.sort_by_key(|dir| (glob::depth(dir), *dir));
        let mut rules = Vec::new();
        for dir in dirs {
            let file = if dir == "." {
                root.join(ATTRIBUTES_FILE)
            } else {
                root.join(dir).join(ATTRIBUTES_FILE)
            };
            let Ok(meta) = fs::symlink_metadata(&file) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let Ok(bytes) = fs::read(&file) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            // git reads past a byte-order mark.
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            for line in text.lines() {
                if let Some(rule) = rule(dir, line) {
                    rules.push(rule);
                }
            }
        }
        Self { rules }
    }

    /// Whether the root-relative file `path` is generated: the last
    /// line that sets or unsets `linguist-generated` for it decides, a
    /// deeper file after a shallower.
    pub(crate) fn generated(&self, path: &str) -> bool {
        self.last(path, |rule| rule.generated)
    }

    /// Whether git-lfs stores the root-relative file `path`: the last
    /// line that names `filter` for it says `filter=lfs`.
    pub(crate) fn lfs(&self, path: &str) -> bool {
        self.last(path, |rule| rule.lfs)
    }

    fn last(&self, path: &str, says: impl Fn(&Rule) -> Option<bool>) -> bool {
        self.rules
            .iter()
            .rev()
            .filter(|rule| {
                glob::below(path, &rule.dir).is_some_and(|inside| {
                    matches!(rule.pattern.matched(inside, false), Match::Ignore(_))
                })
            })
            .find_map(says)
            .unwrap_or(false)
    }
}

/// The rule a line makes when it sets or unsets `linguist-generated`
/// or `filter`. Patterns match as ignore patterns do, from the file's
/// directory; attributes have no negated pattern.
fn rule(dir: &str, line: &str) -> Option<Rule> {
    let line = line.trim();
    // A macro definition (`[attr]NAME …`) marks no file.
    if line.is_empty()
        || line.starts_with('#')
        || line.starts_with('!')
        || line.starts_with("[attr]")
    {
        return None;
    }
    let (pattern, rest) = file_model::git::attribute_pattern(line)?;
    let mut generated = None;
    let mut lfs = None;
    for word in rest.split_whitespace() {
        let bare = word.trim_start_matches(['-', '!']);
        let (name, value) = bare.split_once('=').unwrap_or((bare, ""));
        let set = !word.starts_with(['-', '!']);
        if name == GENERATED {
            generated = Some(set && (value.is_empty() || value == "true"));
        } else if name == FILTER {
            lfs = Some(set && value == LFS);
        }
    }
    if generated.is_none() && lfs.is_none() {
        return None;
    }
    // Matched against the path from the file's own directory.
    let mut builder = GitignoreBuilder::new("");
    builder
        .add_line(None, &file_model::git::literal_braces(&pattern))
        .ok()?;
    let pattern = builder.build().ok()?;
    Some(Rule {
        dir: dir.to_owned(),
        pattern,
        generated,
        lfs,
    })
}
