//! The file tree a map describes, read from disk within its areas
//! only. Excluded, untracked and git-ignored paths, tool output
//! directories, nested work trees and `.git` are never walked.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use ignore::gitignore::Gitignore;

use crate::Model;
use crate::glob;
use crate::ignored::{self, Ignored};

/// The version control store's directory name.
const VCS_STORE: &str = ".git";

/// How much of a file a class's content expression is tested on.
const HEAD_BYTES: u64 = 2048;

/// The files of one repository's areas, by root-relative path, in byte
/// order.
#[derive(Clone, Debug)]
pub struct Tree {
    root: PathBuf,
    files: BTreeSet<String>,
    /// Each file or directory an area pattern matched, with whether
    /// the area holds fixture data.
    roots: BTreeMap<String, bool>,
    /// Files named like a marker or manifest in a directory above an
    /// area: they make units, and are no files of the index.
    anchors: BTreeSet<String>,
    /// Each area pattern with whether it matched anything.
    matched: Vec<(String, bool)>,
}

impl Tree {
    /// Walk the areas of the repository at `root`, leaving out what
    /// `model` excludes, prunes or declares untracked and what git
    /// ignores. Symbolic links are neither followed nor listed. An
    /// ignored directory is not entered, so nothing below it is listed,
    /// as in git. In each directory above an area, a file named as one
    /// of `anchors` is recorded and nothing else is looked at.
    pub fn walk(root: &Path, model: &Model, anchors: &BTreeSet<String>) -> io::Result<Self> {
        Self::walk_excluding(root, model, anchors, &[])
    }

    /// [`Self::walk`], the root-relative directories `skipped` never
    /// entered: the work root, whose files are walked on their own.
    pub fn walk_excluding(
        root: &Path,
        model: &Model,
        anchors: &BTreeSet<String>,
        skipped: &[String],
    ) -> io::Result<Self> {
        let areas: Vec<(String, bool)> = model
            .areas()
            .map(|(pattern, fixture)| (pattern.to_owned(), fixture))
            .collect();
        Self::walk_areas(root, model, &areas, anchors, skipped)
    }

    /// Walk the whole repository at `root` as if it were one area,
    /// with the exclusions [`Self::walk`] applies; the areas `model`
    /// declares as fixture data stay fixture data.
    pub fn whole(root: &Path, model: &Model) -> io::Result<Self> {
        let mut areas = vec![(".".to_owned(), false)];
        areas.extend(
            model
                .areas()
                .filter(|(_, fixture)| *fixture)
                .map(|(pattern, fixture)| (pattern.to_owned(), fixture)),
        );
        Self::walk_areas(root, model, &areas, &BTreeSet::new(), &[])
    }

    /// Walk the directories `roots` of the repository at `root` as
    /// [`Self::walk`] walks areas, but into what `model` excludes: a
    /// corpus the map leaves out of its index is still enumerated where
    /// a declaration names it as a root. What git ignores, what the
    /// model declares untracked or prunes, nested work trees and
    /// symbolic links stay out.
    pub fn walk_roots(root: &Path, model: &Model, roots: &[String]) -> io::Result<Self> {
        let areas: Vec<(String, bool)> = roots.iter().map(|path| (path.clone(), false)).collect();
        Self::walk_with(root, model, &areas, &BTreeSet::new(), &[], false)
    }

    fn walk_areas(
        root: &Path,
        model: &Model,
        areas: &[(String, bool)],
        anchors: &BTreeSet<String>,
        skipped: &[String],
    ) -> io::Result<Self> {
        Self::walk_with(root, model, areas, anchors, skipped, true)
    }

    fn walk_with(
        root: &Path,
        model: &Model,
        areas: &[(String, bool)],
        anchors: &BTreeSet<String>,
        skipped: &[String],
        excludes: bool,
    ) -> io::Result<Self> {
        let patterns: Vec<Pattern> = areas
            .iter()
            .enumerate()
            .map(|(index, (path, fixture))| Pattern {
                index,
                segments: if path == "." {
                    Vec::new()
                } else {
                    path.split('/').map(str::to_owned).collect()
                },
                fixture: *fixture,
            })
            .collect();
        let mut tree = Self {
            root: root.to_path_buf(),
            files: BTreeSet::new(),
            roots: BTreeMap::new(),
            anchors: BTreeSet::new(),
            matched: areas
                .iter()
                .map(|(path, _)| (path.clone(), false))
                .collect(),
        };
        let walker = Walker {
            root,
            model,
            ignored: Ignored::load(root)?,
            anchors,
            skipped,
            excludes,
        };
        let mut whole = false;
        for pattern in patterns.iter().filter(|p| p.segments.is_empty()) {
            whole = true;
            tree.matched[pattern.index].1 = true;
            let fixture = tree.roots.entry(".".to_owned()).or_insert(true);
            *fixture &= pattern.fixture;
        }
        let pending: Vec<(&Pattern, usize)> = patterns
            .iter()
            .filter(|pattern| !pattern.segments.is_empty())
            .map(|pattern| (pattern, 0))
            .collect();
        walker.walk(".", whole, &pending, &mut Vec::new(), &mut tree)?;
        Ok(tree)
    }

    /// A tree of exactly `files`, root-relative, as one area rooted at
    /// `root`: nothing is walked, and no ignore rule is read. Work files
    /// are classified this way, under the binding root they mirror the
    /// repository from.
    pub fn listed(root: &Path, files: impl IntoIterator<Item = String>) -> Self {
        Self {
            root: root.to_path_buf(),
            files: files.into_iter().collect(),
            roots: BTreeMap::from([(".".to_owned(), false)]),
            anchors: BTreeSet::new(),
            matched: Vec::new(),
        }
    }

    /// Every file of the areas, by root-relative path.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// Every file a marker may name: the files of the areas, and the
    /// files found by name in the directories above them.
    pub(crate) fn markers(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .chain(self.anchors.iter())
            .map(String::as_str)
    }

    /// Whether the tree holds a file at `path`: in an area, or found by
    /// name above one.
    pub fn has(&self, path: &str) -> bool {
        self.files.contains(path) || self.anchors.contains(path)
    }

    /// Whether the tree holds a file at `path` or below it; the root `.`
    /// always holds.
    pub fn holds(&self, path: &str) -> bool {
        path == "."
            || self.has(path)
            || self
                .files
                .range(format!("{path}/")..)
                .next()
                .is_some_and(|file| glob::at_or_below(file, path))
    }

    /// Whether the file at `path` lies in an area declared as fixture
    /// data: the deepest area holding it decides.
    pub fn fixture(&self, path: &str) -> bool {
        self.roots
            .iter()
            .filter(|(root, _)| glob::at_or_below(path, root))
            .max_by_key(|(root, _)| glob::depth(root))
            .is_some_and(|(_, fixture)| *fixture)
    }

    /// Whether `path` lies in an area, whatever the walk found there.
    pub fn in_area(&self, path: &str) -> bool {
        self.roots.keys().any(|root| glob::at_or_below(path, root))
    }

    /// Each file or directory an area pattern matched, with whether the
    /// area holds fixture data.
    pub fn roots(&self) -> impl Iterator<Item = (&str, bool)> {
        self.roots
            .iter()
            .map(|(root, fixture)| (root.as_str(), *fixture))
    }

    /// Each area pattern that matched no file or directory.
    pub fn unmatched(&self) -> impl Iterator<Item = &str> {
        self.matched
            .iter()
            .filter(|(_, matched)| !matched)
            .map(|(pattern, _)| pattern.as_str())
    }

    /// The repository root the tree was walked from.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The text of the file at `path`.
    pub(crate) fn text(&self, path: &str) -> io::Result<String> {
        std::fs::read_to_string(self.root.join(path))
    }

    /// The head of the file at `path`, as text; bytes that are no UTF-8
    /// read as the replacement character.
    pub(crate) fn head(&self, path: &str) -> io::Result<String> {
        let mut bytes = Vec::new();
        std::fs::File::open(self.root.join(path))?
            .take(HEAD_BYTES)
            .read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// One area pattern, split at `/`; the root `.` has no segment.
struct Pattern {
    index: usize,
    segments: Vec<String>,
    fixture: bool,
}

struct Walker<'a> {
    root: &'a Path,
    model: &'a Model,
    ignored: Ignored,
    anchors: &'a BTreeSet<String>,
    /// Directories never entered, root-relative.
    skipped: &'a [String],
    /// Whether the model's `exclude` declarations keep the walk out.
    excludes: bool,
}

impl Walker<'_> {
    /// Visit the root-relative `dir`: every entry inside an area, only
    /// what `pending` can still match above one, in byte order. Whether
    /// an area root was found at or below `dir`.
    fn walk(
        &self,
        dir: &str,
        whole: bool,
        pending: &[(&Pattern, usize)],
        levels: &mut Vec<Gitignore>,
        tree: &mut Tree,
    ) -> io::Result<bool> {
        let on_disk = if dir == "." {
            self.root.to_path_buf()
        } else {
            self.root.join(dir)
        };
        let own = ignored::level(self.root, dir)?;
        let pushed = own.is_some();
        levels.extend(own);
        // Each failing call names its directory; the recursion below is
        // not wrapped, so a deep failure carries its own path once.
        let within = |error: io::Error| {
            io::Error::new(error.kind(), format!("{}: {error}", on_disk.display()))
        };
        let mut entries = Vec::new();
        let listed = whole
            || pending
                .iter()
                .any(|(pattern, at)| pattern.segments[*at].contains('*'));
        if listed {
            for entry in std::fs::read_dir(&on_disk).map_err(within)? {
                let entry = entry.map_err(within)?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let kind = entry.file_type().map_err(within)?;
                entries.push((name, kind.is_dir(), kind.is_file()));
            }
        } else {
            // Nothing here is listed: each name a pattern spells is
            // looked up on its own.
            let names: BTreeSet<&str> = pending
                .iter()
                .map(|(pattern, at)| pattern.segments[*at].as_str())
                .collect();
            for name in names {
                match std::fs::symlink_metadata(on_disk.join(name)) {
                    Ok(meta) => entries.push((name.to_owned(), meta.is_dir(), meta.is_file())),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(within(error)),
                }
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut found = whole;
        for (name, is_dir, is_file) in entries {
            let path = glob::join(dir, &name);
            if name == VCS_STORE {
                continue;
            }
            let advanced: Vec<(&Pattern, usize)> = pending
                .iter()
                .filter(|(pattern, at)| glob::segment(&pattern.segments[*at], &name))
                .map(|(pattern, at)| (*pattern, at + 1))
                .collect();
            let named: Vec<&Pattern> = advanced
                .iter()
                .filter(|(pattern, at)| pattern.segments.len() == *at)
                .map(|(pattern, _)| *pattern)
                .collect();
            // A pattern matches what it names even where an exclusion
            // then keeps the walk out.
            for pattern in &named {
                tree.matched[pattern.index].1 = true;
            }
            if self.model.untracked(&path).is_some() {
                continue;
            }
            let included = self.model.included(&path);
            if is_dir {
                if (self.excludes && self.model.excluded_dir(&path).is_some())
                    || self.skipped.contains(&path)
                    || self.model.pruned(&name)
                    || (!included && self.ignored.ignores(levels, &path, true))
                {
                    continue;
                }
                // Another repository's work tree is walked only where
                // an area names it.
                let inside = !named.is_empty()
                    || (whole
                        && std::fs::symlink_metadata(on_disk.join(&name).join(VCS_STORE)).is_err());
                let deeper: Vec<(&Pattern, usize)> = advanced
                    .into_iter()
                    .filter(|(pattern, at)| pattern.segments.len() > *at)
                    .collect();
                if !inside && deeper.is_empty() {
                    continue;
                }
                self.mark(&path, &named, tree);
                found |= self.walk(&path, inside, &deeper, levels, tree)?;
            } else if is_file
                && (whole || !named.is_empty())
                && (!self.excludes || self.model.excluded(&path).is_none())
                && (included || !self.ignored.ignores(levels, &path, false))
            {
                self.mark(&path, &named, tree);
                tree.files.insert(path);
                found = true;
            }
        }
        if found && !whole {
            for name in self.anchors {
                let path = glob::join(dir, name);
                if tree.files.contains(&path)
                    || self.model.untracked(&path).is_some()
                    || self.model.excluded(&path).is_some()
                    || self.ignored.ignores(levels, &path, false)
                {
                    continue;
                }
                match std::fs::symlink_metadata(on_disk.join(name)) {
                    Ok(meta) if meta.is_file() => {
                        tree.anchors.insert(path);
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(within(error)),
                }
            }
        }
        if pushed {
            levels.pop();
        }
        Ok(found)
    }

    /// Record `path` as the root of each area whose pattern it ends.
    fn mark(&self, path: &str, named: &[&Pattern], tree: &mut Tree) {
        for pattern in named {
            let fixture = tree.roots.entry(path.to_owned()).or_insert(true);
            *fixture &= pattern.fixture;
        }
    }
}
