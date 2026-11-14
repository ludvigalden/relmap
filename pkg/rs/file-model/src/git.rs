//! git's ignore and attribute rules, read as git reads them: the
//! `.gitignore` lines of a tree decide whether a path is ignored, an
//! ignored directory hiding everything below it; the `.gitattributes`
//! lines decide each attribute of a file, the last matching line that
//! names it winning. Nothing here reads a file: the caller hands the
//! lines over.

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// The ignore rules of one `.gitignore`, matched against paths below
/// the root-relative directory it lies in.
#[derive(Clone, Debug)]
pub struct Level {
    dir: String,
    rules: Gitignore,
}

impl Level {
    /// The rules `lines` make for the directory `dir` (`.` for the
    /// root). A line that is no valid pattern never matches, as in git.
    pub fn new<S: AsRef<str>>(dir: &str, lines: &[S]) -> Level {
        let dir = if dir.is_empty() { "." } else { dir };
        let mut builder = GitignoreBuilder::new(dir);
        for line in lines {
            let _never_matches = builder.add_line(None, line.as_ref());
        }
        let rules = builder.build().unwrap_or_else(|_| Gitignore::empty());
        Level {
            dir: dir.to_owned(),
            rules,
        }
    }

    /// What the last line matching `path` says: `Some(true)` ignored,
    /// `Some(false)` re-included, `None` when no line matches. Only the
    /// path itself is matched, not its directories.
    pub fn decided(&self, path: &str, dir: bool) -> Option<bool> {
        if !below(path, &self.dir) {
            return None;
        }
        match self.rules.matched(path, dir) {
            Match::Ignore(_) => Some(true),
            Match::Whitelist(_) => Some(false),
            Match::None => None,
        }
    }
}

/// Whether `path` lies below the directory `dir`.
fn below(path: &str, dir: &str) -> bool {
    dir == "."
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The `.gitignore` files of a tree, shallowest first.
#[derive(Clone, Debug, Default)]
pub struct Ignores {
    levels: Vec<Level>,
}

impl Ignores {
    /// The rules of the root's `.gitignore` alone.
    pub fn root<S: AsRef<str>>(lines: &[S]) -> Ignores {
        Ignores {
            levels: vec![Level::new(".", lines)],
        }
    }

    /// Lines read after the root's lines so far, as if appended to its
    /// `.gitignore`: git's last matching line still decides, since a
    /// later root level is asked before an earlier one. Nothing is
    /// recompiled but the new lines.
    pub fn append<S: AsRef<str>>(&mut self, lines: &[S]) {
        if !lines.is_empty() {
            self.push(Level::new(".", lines));
        }
    }

    /// Adds a deeper `.gitignore`'s rules.
    pub fn push(&mut self, level: Level) {
        self.levels.push(level);
        self.levels.sort_by_key(|level| depth(&level.dir));
    }

    /// What the rules say of `path` itself: the deepest file with a
    /// matching line decides, and its last such line wins.
    fn decided(&self, path: &str, dir: bool) -> Option<bool> {
        self.levels
            .iter()
            .rev()
            .find_map(|level| level.decided(path, dir))
    }

    /// Whether git ignores the root-relative `path`: a directory on the
    /// way that is ignored hides it whatever a later line says, as git
    /// never descends into an ignored directory.
    pub fn ignored(&self, path: &str, dir: bool) -> bool {
        self.ignored_at(path, dir).is_some()
    }

    /// [`Self::ignored_at`] with `extra` read after every root level, as
    /// if its lines were appended to the root's `.gitignore`. For rules
    /// that hold root levels only.
    pub fn ignored_at_with(&self, extra: &Level, path: &str, dir: bool) -> Option<(String, bool)> {
        self.walk(path, dir, Some(extra))
    }

    /// The first path on the way to `path` (one of its directories, or
    /// itself) that git ignores, with whether it is a directory.
    pub fn ignored_at(&self, path: &str, dir: bool) -> Option<(String, bool)> {
        self.walk(path, dir, None)
    }

    fn walk(&self, path: &str, dir: bool, extra: Option<&Level>) -> Option<(String, bool)> {
        let parts: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let mut here = String::new();
        for (at, part) in parts.iter().enumerate() {
            if !here.is_empty() {
                here.push('/');
            }
            here.push_str(part);
            let is_dir = at + 1 < parts.len() || dir;
            let decided = extra
                .and_then(|extra| extra.decided(&here, is_dir))
                .or_else(|| self.decided(&here, is_dir));
            if decided == Some(true) {
                return Some((here, is_dir));
            }
        }
        None
    }
}

fn depth(dir: &str) -> usize {
    if dir == "." {
        0
    } else {
        dir.split('/').count()
    }
}

/// Whether a pattern holds a wildcard of git's patterns.
pub fn has_wildcard(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '\\'])
}

// ---- attributes -----------------------------------------------------------

/// How one line of a `.gitattributes` leaves an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// `NAME`
    Set,
    /// `-NAME`
    Unset,
    /// `NAME=VALUE`
    Value(String),
    /// `!NAME`: back to unspecified.
    Unspecified,
}

/// One line of a `.gitattributes`: its pattern and what it does to each
/// attribute it names, macros expanded (`binary` is `-diff -merge
/// -text`).
#[derive(Clone, Debug)]
struct Line {
    pattern: Gitignore,
    states: Vec<(String, State)>,
}

/// The lines of a `.gitattributes` at the root, read as git reads them.
#[derive(Clone, Debug, Default)]
pub struct Attributes {
    lines: Vec<Line>,
}

/// The attribute words of a line, macros expanded.
pub fn states(words: &[&str]) -> Vec<(String, State)> {
    let mut out = Vec::new();
    for word in words {
        let (name, state) = if let Some(name) = word.strip_prefix('-') {
            (name, State::Unset)
        } else if let Some(name) = word.strip_prefix('!') {
            (name, State::Unspecified)
        } else if let Some((name, value)) = word.split_once('=') {
            (name, State::Value(value.to_owned()))
        } else {
            (*word, State::Set)
        };
        if name == "binary" && state == State::Set {
            for implied in ["diff", "merge", "text"] {
                out.push((implied.to_owned(), State::Unset));
            }
        }
        out.push((name.to_owned(), state));
    }
    out
}

impl Attributes {
    /// The rules of a root `.gitattributes` holding `text`. Comments,
    /// blank lines and negated patterns (which git refuses) say
    /// nothing.
    pub fn new(text: &str) -> Attributes {
        let mut lines = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let mut words = line.split_whitespace();
            let Some(pattern) = words.next() else {
                continue;
            };
            let words: Vec<&str> = words.collect();
            let mut builder = GitignoreBuilder::new(".");
            if builder.add_line(None, pattern).is_err() {
                continue;
            }
            let Ok(pattern) = builder.build() else {
                continue;
            };
            lines.push(Line {
                pattern,
                states: states(&words),
            });
        }
        Attributes { lines }
    }

    /// The state of `attribute` for the root-relative file `path`: that
    /// of the last line matching the file that names it; `None` while
    /// unspecified.
    pub fn of(&self, path: &str, attribute: &str) -> Option<State> {
        for line in self.lines.iter().rev() {
            if !matches!(line.pattern.matched(path, false), Match::Ignore(_)) {
                continue;
            }
            if let Some((_, state)) = line.states.iter().rev().find(|(name, _)| name == attribute) {
                return match state {
                    State::Unspecified => None,
                    other => Some(other.clone()),
                };
            }
        }
        None
    }
}
