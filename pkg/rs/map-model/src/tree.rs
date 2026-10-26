//! The file tree a map describes, read from the file system only. What
//! the map excludes or declares untracked is not walked, and neither is
//! `.git`, the version control store, which relmap never reads.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::Model;
use crate::glob;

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
    /// or declares untracked. Symbolic links are neither followed nor
    /// listed.
    pub fn walk(root: &Path, model: &Model) -> io::Result<Self> {
        let mut files = BTreeSet::new();
        walk(root, ".", model, &mut files)?;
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

fn walk(root: &Path, dir: &str, model: &Model, files: &mut BTreeSet<String>) -> io::Result<()> {
    let on_disk = if dir == "." {
        root.to_path_buf()
    } else {
        root.join(dir)
    };
    for entry in std::fs::read_dir(on_disk)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = glob::join(dir, name);
        let kind = entry.file_type()?;
        if name == VCS_STORE || model.untracked(&path).is_some() {
            continue;
        }
        if kind.is_dir() {
            if model.excluded_dir(&path).is_none() {
                walk(root, &path, model, files)?;
            }
        } else if kind.is_file() && model.excluded(&path).is_none() {
            files.insert(path);
        }
    }
    Ok(())
}
