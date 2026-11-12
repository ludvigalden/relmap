//! The file tree a map describes, read from the file system only. Not
//! walked: what the map excludes or declares untracked, what git's
//! ignore rules leave out (read from disk, no git needed), and `.git`.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use ignore::gitignore::Gitignore;

use crate::Model;
use crate::glob;
use crate::ignored::{self, Ignored};

/// The version control store's directory name.
const VCS_STORE: &str = ".git";

/// The files of one repository, by root-relative path, in byte order.
#[derive(Clone, Debug)]
pub struct Tree {
    root: PathBuf,
    files: BTreeSet<String>,
}

impl Tree {
    /// Walk the repository at `root`, leaving out what `model` excludes
    /// or declares untracked and what git ignores. Symbolic links are
    /// neither followed nor listed. An ignored directory is not entered,
    /// so nothing below it is listed, as in git.
    pub fn walk(root: &Path, model: &Model) -> io::Result<Self> {
        let mut files = BTreeSet::new();
        let walker = Walker {
            root,
            model,
            ignored: Ignored::load(root)?,
        };
        walker.walk(".", &mut Vec::new(), &mut files)?;
        Ok(Self {
            root: root.to_path_buf(),
            files,
        })
    }

    /// Every file, by root-relative path.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// Whether the tree holds a file at `path`.
    pub fn has(&self, path: &str) -> bool {
        self.files.contains(path)
    }

    /// Whether the tree holds a file at `path` or below it; the root `.`
    /// always holds.
    pub fn holds(&self, path: &str) -> bool {
        path == "."
            || self.files.contains(path)
            || self
                .files
                .range(format!("{path}/")..)
                .next()
                .is_some_and(|file| glob::at_or_below(file, path))
    }

    /// The text of the file at `path`.
    pub(crate) fn text(&self, path: &str) -> io::Result<String> {
        std::fs::read_to_string(self.root.join(path))
    }
}

struct Walker<'a> {
    root: &'a Path,
    model: &'a Model,
    ignored: Ignored,
}

impl Walker<'_> {
    /// List the files below the root-relative `dir`, given the rules of
    /// the `.gitignore` files above it. Entries are visited in byte
    /// order, so every run reads the same files in the same order.
    fn walk(
        &self,
        dir: &str,
        levels: &mut Vec<Gitignore>,
        files: &mut BTreeSet<String>,
    ) -> io::Result<()> {
        let on_disk = if dir == "." {
            self.root.to_path_buf()
        } else {
            self.root.join(dir)
        };
        let own = ignored::level(self.root, dir)?;
        let pushed = own.is_some();
        levels.extend(own);
        let mut entries = Vec::new();
        // Each failing call names its directory; the recursion below is
        // not wrapped, so a deep failure carries its own path once.
        let within = |error: io::Error| {
            io::Error::new(error.kind(), format!("{}: {error}", on_disk.display()))
        };
        for entry in std::fs::read_dir(&on_disk).map_err(within)? {
            let entry = entry.map_err(within)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            entries.push((name, entry.file_type().map_err(within)?));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in entries {
            let path = glob::join(dir, &name);
            if name == VCS_STORE || self.model.untracked(&path).is_some() {
                continue;
            }
            if kind.is_dir() {
                if self.model.excluded_dir(&path).is_none()
                    && !self.ignored.ignores(levels, &path, true)
                {
                    self.walk(&path, levels, files)?;
                }
            } else if kind.is_file()
                && self.model.excluded(&path).is_none()
                && !self.ignored.ignores(levels, &path, false)
            {
                files.insert(path);
            }
        }
        if pushed {
            levels.pop();
        }
        Ok(())
    }
}
