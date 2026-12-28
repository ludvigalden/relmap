//! The files `.gitattributes` marks `linguist-generated` (passed over
//! by tools that judge authored files) or `filter=lfs` (passed over by
//! a size limit), read from disk with git's rules, without git.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::glob;

/// The file git reads attributes from in every directory.
const ATTRIBUTES_FILE: &str = ".gitattributes";

/// The attribute that marks a file as generated.
const GENERATED: &str = "linguist-generated";

/// The attribute git-lfs is set as, and its value.
const FILTER: &str = "filter";
const LFS: &str = "lfs";

/// What one `.gitattributes` says of either attribute: a line that
/// sets one is an ignore pattern, a line that unsets it a negated one,
/// so the last line that matches decides, and a file is asked once
/// however many lines there are.
struct Level {
    /// The directory of the file: it speaks for what lies below it alone.
    dir: String,
    generated: Gitignore,
    lfs: Gitignore,
}

/// The `linguist-generated` and `filter` lines of every
/// `.gitattributes` of a tree, deepest file first.
pub(crate) struct Marks {
    levels: Vec<Level>,
}

impl Marks {
    /// The rules of the `.gitattributes` files in `dirs` (root-relative
    /// directories) under `root`. A file that cannot be read, or a line
    /// that is no valid pattern, marks nothing.
    pub(crate) fn load<'a>(root: &Path, dirs: impl Iterator<Item = &'a str>) -> Self {
        let mut dirs: Vec<&str> = dirs.collect::<BTreeSet<_>>().into_iter().collect();
        dirs.sort_by_key(|dir| (glob::depth(dir), *dir));
        let mut levels = Vec::new();
        for dir in dirs.into_iter().rev() {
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
            // Matched against the path from the file's own directory.
            let mut generated = GitignoreBuilder::new("");
            let mut lfs = GitignoreBuilder::new("");
            for line in text.lines() {
                let Some(rule) = rule(line) else {
                    continue;
                };
                for (builder, set) in [(&mut generated, rule.generated), (&mut lfs, rule.lfs)] {
                    let Some(set) = set else {
                        continue;
                    };
                    let not = if set { "" } else { "!" };
                    let _invalid_pattern_marks_nothing =
                        builder.add_line(None, &format!("{not}{}", rule.pattern));
                }
            }
            let (Ok(generated), Ok(lfs)) = (generated.build(), lfs.build()) else {
                continue;
            };
            if !generated.is_empty() || !lfs.is_empty() {
                levels.push(Level {
                    dir: dir.to_owned(),
                    generated,
                    lfs,
                });
            }
        }
        Self { levels }
    }

    /// Whether the root-relative file `path` is generated: the last
    /// line that sets or unsets `linguist-generated` for it decides, a
    /// deeper file after a shallower.
    pub(crate) fn generated(&self, path: &str) -> bool {
        self.last(path, |level| &level.generated)
    }

    /// Whether git-lfs stores the root-relative file `path`: the last
    /// line that names `filter` for it says `filter=lfs`.
    pub(crate) fn lfs(&self, path: &str) -> bool {
        self.last(path, |level| &level.lfs)
    }

    fn last(&self, path: &str, lines: impl Fn(&Level) -> &Gitignore) -> bool {
        self.levels
            .iter()
            .filter_map(|level| {
                let inside = glob::below(path, &level.dir)?;
                Some(lines(level).matched(inside, false))
            })
            .find(|found| !found.is_none())
            .is_some_and(|found| found.is_ignore())
    }
}

/// A line that sets or unsets either attribute, `None` for one it
/// leaves as it was, with its pattern as an ignore pattern.
struct Rule {
    pattern: String,
    generated: Option<bool>,
    lfs: Option<bool>,
}

/// The rule a line makes when it sets or unsets `linguist-generated`
/// or `filter`. Patterns match as ignore patterns do, from the file's
/// directory; attributes have no negated pattern.
fn rule(line: &str) -> Option<Rule> {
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
    if pattern.starts_with('!') {
        return None;
    }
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
    Some(Rule {
        pattern: file_model::git::literal_braces(&pattern).into_owned(),
        generated,
        lfs,
    })
}
