//! The files `.gitattributes` marks `linguist-generated`: generated
//! output the repository commits, which every tool that judges
//! authored files passes over; and the files it sends through git-lfs
//! (`filter=lfs`), which a size limit passes over. Read from the files
//! on disk with git's rules and without running git.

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
            for line in String::from_utf8_lossy(&bytes).lines() {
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
            .filter(|rule| matches!(rule.pattern.matched(path, false), Match::Ignore(_)))
            .find_map(says)
            .unwrap_or(false)
    }
}

/// The rule a line makes when it sets or unsets `linguist-generated`
/// or `filter`. Patterns match as ignore patterns do, from the file's
/// directory; attributes have no negated pattern.
fn rule(dir: &str, line: &str) -> Option<Rule> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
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
    let mut builder = GitignoreBuilder::new(dir);
    builder.add_line(None, &pattern).ok()?;
    let pattern = builder.build().ok()?;
    Some(Rule {
        pattern,
        generated,
        lfs,
    })
}
