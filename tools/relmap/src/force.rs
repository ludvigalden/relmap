//! A component's forced-build state on this device: a file under the
//! user cache directory holding the changes that needed its release
//! when forced. Deleting it is always safe: it only drops the dirty marker.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The file's shape version.
const SCHEMA: u64 = 1;

/// The domain a state file's name is hashed in.
const KEY_DOMAIN: &str = "relmap force v1";

/// Where one component's state lives, and what it is recorded against.
pub(crate) struct Slot {
    path: PathBuf,
    root: String,
    component: String,
}

/// What a slot holds.
pub(crate) enum Held {
    Absent,
    /// The ids of the changes that needed the component's release when
    /// forced.
    Forced(BTreeSet<String>),
    /// The file is unreadable as a state; it counts as absent.
    Corrupt(String),
}

/// The user cache directory relmap keeps device state under: an
/// absolute `XDG_CACHE_HOME`, else `$HOME/.cache`.
fn cache_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    if let Some(xdg) = xdg.filter(|dir| dir.is_absolute()) {
        return Some(xdg);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".cache"))
}

impl Slot {
    /// The slot of `component` in the repository at the canonical
    /// `root`; `None` when no user cache directory can be named.
    pub(crate) fn of(root: &Path, component: &str) -> Option<Slot> {
        let root = root.to_string_lossy().into_owned();
        let mut hasher = blake3::Hasher::new();
        hasher.update(KEY_DOMAIN.as_bytes());
        hasher.update(&[0]);
        hasher.update(root.as_bytes());
        hasher.update(&[0]);
        hasher.update(component.as_bytes());
        let name = format!("{}.json", hasher.finalize().to_hex());
        Some(Slot {
            path: cache_dir()?.join("relmap").join("force").join(name),
            root,
            component: component.to_owned(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn load(&self) -> Held {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Held::Absent,
            Err(error) => return Held::Corrupt(error.to_string()),
        };
        match self.parse(&bytes) {
            Some(changes) => Held::Forced(changes),
            None => Held::Corrupt("not a forced-build state".to_owned()),
        }
    }

    fn parse(&self, bytes: &[u8]) -> Option<BTreeSet<String>> {
        let value: Value = serde_json::from_slice(bytes).ok()?;
        if value["schema"].as_u64() != Some(SCHEMA)
            || value["root"].as_str() != Some(self.root.as_str())
            || value["component"].as_str() != Some(self.component.as_str())
        {
            return None;
        }
        value["changes"]
            .as_array()?
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect()
    }

    /// Record the component forced with `changes` needing its release,
    /// through a temporary sibling and a rename so a reader never sees
    /// half a state.
    pub(crate) fn save(&self, changes: &BTreeSet<String>) -> io::Result<()> {
        let document = json!({
            "schema": SCHEMA,
            "root": self.root,
            "component": self.component,
            "changes": changes,
        });
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut temporary = self.path.as_os_str().to_owned();
        temporary.push(".relmap-tmp");
        let temporary = PathBuf::from(temporary);
        let bytes = diagnostics::json::pretty(&document).map_err(io::Error::other)?;
        if let Err(error) =
            std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, &self.path))
        {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn clear(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Whether `component` is forced, judged without writing: a recorded
/// state holds while it covers every change in `requiring`. A stale
/// state is left for `relmap version` to clear; an unreadable one
/// counts as absent.
pub(crate) fn held(root: &Path, component: &str, requiring: &BTreeSet<String>) -> bool {
    let Some(slot) = Slot::of(root, component) else {
        return false;
    };
    match slot.load() {
        Held::Absent => false,
        Held::Corrupt(detail) => {
            eprintln!(
                "relmap: note: ignoring the forced-build state {} ({detail})",
                slot.path().display()
            );
            false
        }
        Held::Forced(recorded) => requiring.is_subset(&recorded),
    }
}
