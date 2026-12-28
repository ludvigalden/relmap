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
/// and the last line that matches decides.
struct Level {
    /// The directory of the file: it speaks for what lies below it alone.
    dir: String,
    generated: Vec<Gitignore>,
    lfs: Vec<Gitignore>,
}

/// The most lines matched as one: a pattern set has a size limit.
const LINES: usize = 1000;

/// The lines as sets of patterns, the last lines first. A set over the
/// size limit is halved; a line that is no valid pattern is left out.
fn sets(lines: &[String]) -> Vec<Gitignore> {
    let mut found = Vec::new();
    for chunk in lines.rchunks(LINES) {
        // Matched against the path from the file's own directory.
        let mut builder = GitignoreBuilder::new("");
        for line in chunk {
            let _invalid_pattern_marks_nothing = builder.add_line(None, line);
        }
        if let Ok(set) = builder.build() {
            found.push(set);
        } else if chunk.len() > 1 {
            let (first, last) = chunk.split_at(chunk.len() / 2);
            found.extend(sets(last));
            found.extend(sets(first));
        }
    }
    found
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
            let mut generated = Vec::new();
            let mut lfs = Vec::new();
            for line in text.lines() {
                let Some(rule) = rule(line) else {
                    continue;
                };
                for (lines, set) in [(&mut generated, rule.generated), (&mut lfs, rule.lfs)] {
                    if let Some(set) = set {
                        let not = if set { "" } else { "!" };
                        lines.push(format!("{not}{}", rule.pattern));
                    }
                }
            }
            if !generated.is_empty() || !lfs.is_empty() {
                levels.push(Level {
                    dir: dir.to_owned(),
                    generated: sets(&generated),
                    lfs: sets(&lfs),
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

    fn last(&self, path: &str, lines: impl Fn(&Level) -> &[Gitignore]) -> bool {
        self.levels
            .iter()
            .filter_map(|level| Some((glob::below(path, &level.dir)?, lines(level))))
            .flat_map(|(inside, sets)| sets.iter().map(move |set| set.matched(inside, false)))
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
    // Quoted, it may be blank or begin as an ignore file's comment.
    if pattern.trim().is_empty() || pattern.starts_with(['!', '#']) {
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
