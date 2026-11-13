//! The files `.gitattributes` marks `linguist-generated`: generated
//! output the repository commits, which every tool that judges
//! authored files passes over. Read from the files on disk with git's
//! rules and without running git.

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

/// One line of a `.gitattributes` that sets or unsets the attribute.
struct Rule {
    pattern: Gitignore,
    generated: bool,
}

/// The `linguist-generated` lines of every `.gitattributes` of a tree,
/// shallowest file first, each file's lines in order.
pub(crate) struct Generated {
    rules: Vec<Rule>,
}

impl Generated {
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
    /// line that matches it decides, a deeper file after a shallower.
    pub(crate) fn holds(&self, path: &str) -> bool {
        self.rules
            .iter()
            .rev()
            .find(|rule| matches!(rule.pattern.matched(path, false), Match::Ignore(_)))
            .is_some_and(|rule| rule.generated)
    }
}

/// The rule one line makes, when it sets (`linguist-generated`,
/// `=true`) or unsets (`-linguist-generated`, `=false`) the attribute.
/// A pattern matches as an ignore pattern does, from the directory of
/// its file; attributes have no negated pattern.
fn rule(dir: &str, line: &str) -> Option<Rule> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }
    let mut words = line.split_whitespace();
    let pattern = words.next()?;
    let mut generated = None;
    for word in words {
        generated = match word {
            GENERATED => Some(true),
            _ if word == format!("-{GENERATED}") || word == format!("!{GENERATED}") => Some(false),
            _ => match word
                .strip_prefix(GENERATED)
                .and_then(|rest| rest.strip_prefix('='))
            {
                Some("true") => Some(true),
                Some(_) => Some(false),
                None => generated,
            },
        };
    }
    let generated = generated?;
    let mut builder = GitignoreBuilder::new(dir);
    builder.add_line(None, pattern).ok()?;
    let pattern = builder.build().ok()?;
    Some(Rule { pattern, generated })
}
