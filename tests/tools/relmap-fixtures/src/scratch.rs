//! The per-run scratch root: one numbered directory per case holding a
//! copy of the fixture, with its overlay and layer applied, and of the
//! profile library at the checkout's relative depth, so relative source
//! paths resolve.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::manifest::Case;

pub(crate) struct Root {
    path: PathBuf,
}

impl Root {
    pub(crate) fn create(parent: Option<&Path>) -> Result<Self, String> {
        let parent = parent.map_or_else(std::env::temp_dir, Path::to_path_buf);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_nanos());
        let path = parent.join(format!("relmap-fixtures-{}-{nanos}", std::process::id()));
        fs::create_dir(&path)
            .map_err(|error| format!("cannot create scratch root {}: {error}", path.display()))?;
        Ok(Self { path })
    }

    pub(crate) fn case_dir(&self, index: usize) -> PathBuf {
        self.path.join(format!("{index:03}"))
    }

    /// Compose `case` and return the directory its command runs in: the
    /// fixture copy.
    pub(crate) fn compose(
        &self,
        index: usize,
        case: &Case,
        fixtures: &Path,
        library: &Path,
    ) -> Result<PathBuf, String> {
        let dir = self.case_dir(index);
        let source = fixtures.join(&case.fixture);
        let target = dir.join("tests").join("fixtures").join(&case.fixture);
        copy_tree(&source, &target, Some("scenarios"))?;
        if let Some(overlay) = &case.overlay {
            copy_tree(
                &source.join("scenarios").join(overlay),
                &target,
                Some("expected"),
            )?;
        }
        for layer in &case.layers {
            let at = match &layer.at {
                Some(at) => target.join(at),
                None => target.clone(),
            };
            copy_tree(&fixtures.join(&layer.dir), &at, None)?;
        }
        copy_tree(library, &dir.join("pkg").join("kdl"), None)?;
        Ok(target)
    }

    /// Remove the scratch root, or keep it and say where it is.
    pub(crate) fn finish(self, keep: bool) -> Result<(), String> {
        if keep {
            eprintln!("relmap-fixtures: kept scratch root {}", self.path.display());
            return Ok(());
        }
        fs::remove_dir_all(&self.path).map_err(|error| {
            format!(
                "cannot remove scratch root {}: {error}",
                self.path.display()
            )
        })?;
        if self.path.exists() {
            return Err(format!(
                "scratch root {} still exists after removal",
                self.path.display()
            ));
        }
        Ok(())
    }
}

/// Copy `from` into `to`, replacing files that exist, skipping a
/// top-level entry named `skip`. Symlinks are refused: a fixture is
/// plain files, and a link could reach outside the copy.
pub(crate) fn copy_tree(from: &Path, to: &Path, skip: Option<&str>) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("cannot create {}: {error}", to.display()))?;
    let mut entries: Vec<_> = fs::read_dir(from)
        .map_err(|error| format!("cannot read {}: {error}", from.display()))?
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read {}: {error}", from.display()))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        if skip.is_some_and(|skip| name == skip) {
            continue;
        }
        let path = entry.path();
        let kind = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?
            .file_type();
        let dest = to.join(&name);
        if kind.is_dir() {
            copy_tree(&path, &dest, None)?;
        } else if kind.is_file() {
            fs::copy(&path, &dest)
                .map_err(|error| format!("cannot copy {}: {error}", path.display()))?;
        } else {
            return Err(format!(
                "{} is not a plain file or directory",
                path.display()
            ));
        }
    }
    Ok(())
}
