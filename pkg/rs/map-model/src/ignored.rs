//! The paths git leaves out of a work tree, decided from the files on
//! disk with git's rules and without running git.
use std::fs;
use std::io;
use std::path::Path;

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::gitconfig::{self, Repository};

/// The file git reads ignore rules from in every directory.
pub(crate) const IGNORE_FILE: &str = ".gitignore";

/// The repository-wide rules: `info/exclude`, then the global excludes
/// file, both below every `.gitignore` in precedence.
pub(crate) struct Ignored {
    exclude: Gitignore,
    global: Gitignore,
}

impl Ignored {
    /// The repository-wide rules for the work tree at `root`, resolved
    /// from the process environment the way git resolves them.
    pub(crate) fn load(root: &Path) -> io::Result<Self> {
        let repo = repository(root)?;
        let exclude = match &repo {
            Some(repo) => rules(".", &repo.common.join("info").join("exclude"))?,
            None => Gitignore::empty(),
        };
        let global = match gitconfig::excludes_file(root, repo.as_ref())? {
            Some(file) => rules(".", &file)?,
            None => Gitignore::empty(),
        };
        Ok(Self { exclude, global })
    }

    /// Whether git ignores the root-relative `path`, given the
    /// `.gitignore` rules above it, shallowest first: the deepest file
    /// with a matching line decides, and its last such line wins.
    pub(crate) fn ignores(&self, levels: &[Gitignore], path: &str, dir: bool) -> bool {
        let decided = levels
            .iter()
            .rev()
            .chain([&self.exclude, &self.global])
            .map(|rules| rules.matched(path, dir))
            .find(|found| !found.is_none());
        matches!(decided, Some(Match::Ignore(_)))
    }
}

/// The rules of the `.gitignore` in the root-relative directory `dir`,
/// when it holds one as a regular file; git reads no linked ignore file.
pub(crate) fn level(root: &Path, dir: &str) -> io::Result<Option<Gitignore>> {
    let file = if dir == "." {
        root.join(IGNORE_FILE)
    } else {
        root.join(dir).join(IGNORE_FILE)
    };
    match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => rules(dir, &file).map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!("cannot read {}: {error}", file.display()),
        )),
    }
}

/// The rules of the ignore file at `file`, matched against paths below
/// the root-relative directory `dir`; an absent file holds none. A line
/// that is no valid pattern never matches, as in git.
fn rules(dir: &str, file: &Path) -> io::Result<Gitignore> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Gitignore::empty()),
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("cannot read {}: {error}", file.display()),
            ));
        }
    };
    let mut builder = GitignoreBuilder::new(dir);
    let text = String::from_utf8_lossy(&bytes);
    // git reads past a byte-order mark.
    for line in text.strip_prefix('\u{feff}').unwrap_or(&text).lines() {
        let _invalid_pattern_never_matches =
            builder.add_line(None, &file_model::git::literal_braces(line));
    }
    builder.build().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("cannot compile {}: {error}", file.display()),
        )
    })
}

/// The repository of the work tree at `root`: the git directory is
/// `.git` or what a `.git` file's `gitdir:` names; the common one is
/// what its `commondir` names, else itself. `None` without `.git`.
fn repository(root: &Path) -> io::Result<Option<Repository>> {
    let dot_git = root.join(".git");
    let meta = match fs::symlink_metadata(&dot_git) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let git_dir = if meta.is_file() {
        let text = fs::read_to_string(&dot_git)?;
        let Some(named) = text.trim_end().strip_prefix("gitdir:") else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} names no gitdir", dot_git.display()),
            ));
        };
        root.join(named.trim())
    } else {
        dot_git
    };
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim_end()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => git_dir.clone(),
        Err(error) => return Err(error),
    };
    Ok(Some(Repository { git_dir, common }))
}

/// Whether git ignores the root-relative file `path` of the work tree at
/// `root`: every `.gitignore` from the root down to the file's
/// directory, then `info/exclude` and the global excludes file, as git
/// reads them. A directory git ignores ignores what lies in it.
pub fn git_ignores(root: &Path, path: &str) -> io::Result<bool> {
    let repo = Ignored::load(root)?;
    let mut levels: Vec<Gitignore> = Vec::new();
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut dir = String::from(".");
    for (at, part) in parts.iter().enumerate() {
        if let Some(rules) = level(root, &dir)? {
            levels.push(rules);
        }
        let here = if dir == "." {
            (*part).to_owned()
        } else {
            format!("{dir}/{part}")
        };
        let last = at + 1 == parts.len();
        if repo.ignores(&levels, &here, !last) {
            return Ok(true);
        }
        dir = here;
    }
    Ok(false)
}
