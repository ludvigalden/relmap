//! The placement protocol: a tree is written into a hidden sibling,
//! digested, and renamed into place only when its digest is the pin.
//! A tree is never modified in place; a replaced one is renamed away.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::digest::{NoDigest, tree_digest};
use crate::git::{Cache, GitError};
use crate::key::{is_commit, target};
use crate::lock::LockedSource;

/// How a source is placed.
pub struct Options<'a> {
    /// The store root: `sha256/` and `origin/` lie below it.
    pub store: &'a Path,
    pub cache: &'a Cache,
    /// Fetch nothing: serve what the store or the cache holds.
    pub offline: bool,
    /// Place only what the lock pins.
    pub frozen: bool,
    /// Also place each pinned entry at its `origin/<key>`, where
    /// `kdlith sources lock` reads it.
    pub origins: bool,
    /// Replace a target that digests to something other than its pin;
    /// without it that is a refusal and the tree is left as found.
    pub repair: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// A tree was put at the target.
    Placed,
    /// The target held what it should; nothing was written.
    Present,
    /// The target held something else; a checked tree took its place.
    Replaced,
}

/// A target the store now holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Relative to the store: `sha256/<hex>` or `origin/<key>`.
    pub target: String,
    pub status: Status,
    /// The digest of the tree at the target.
    pub digest: String,
    /// The commit fetched, when something was.
    pub commit: Option<String>,
    /// What a replaced target digested to.
    pub found: Option<String>,
}

/// Why a source was not placed. Nothing is left at the target that was
/// not there before, and no temporary tree survives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The origin's tree digests to something other than the pin.
    PinMismatch { digest: String },
    /// The tree has no digest, and why.
    NoDigest(String),
    /// The tree the store already holds at the target has no digest.
    HeldNoDigest(String),
    /// A fetch or a write failed, git is missing: the result cannot be
    /// vouched for.
    Failed(String),
    /// Offline, and neither the store nor the cache can place it.
    Offline,
    /// Frozen, and the entry is not pinned.
    Frozen,
    /// The commit holds no directory at the path.
    NoPath { commit: String },
    /// The store holds a tree at the pin's target that is not the pin,
    /// and repair was not asked for.
    Tampered { found: String },
}

/// What became of one target of a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Relative to the store: `sha256/<hex>` or `origin/<key>`.
    pub target: String,
    pub result: Result<Placement, Refusal>,
}

fn unique(kind: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(".{kind}-{}-{nanos}", std::process::id())
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn describe(digest: &Result<String, NoDigest>) -> String {
    match digest {
        Ok(digest) => digest.clone(),
        Err(why) => format!("no digest ({why})"),
    }
}

/// A tree written beside its target, not yet there.
struct Built {
    tmp: PathBuf,
    digest: String,
    commit: Option<String>,
}

impl Built {
    fn discard(&self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// Fetches (or finds in the cache) the tree of `source` and writes it
/// into a hidden sibling in `parent`.
fn build(
    source: &LockedSource,
    options: &Options<'_>,
    parent: &Path,
    commit: Option<&str>,
) -> Result<Built, Refusal> {
    let cache = options.cache;
    let commit = match commit {
        Some(commit) => commit.to_owned(),
        None => cache
            .resolve(&source.git, source.rev.as_deref(), options.offline)
            .map_err(|error| match error {
                GitError::Offline => Refusal::Offline,
                GitError::Failed(why) => Refusal::Failed(why),
                other => Refusal::Failed(other.to_string()),
            })?,
    };
    std::fs::create_dir_all(parent).map_err(|error| {
        Refusal::Failed(format!("{} cannot be made: {error}", parent.display()))
    })?;
    let tmp = parent.join(unique("tmp"));
    match cache.export(
        &source.git,
        &commit,
        source.path.as_deref().unwrap_or(""),
        &tmp,
    ) {
        Ok(digest) => Ok(Built {
            tmp,
            digest,
            commit: Some(commit),
        }),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(match error {
                GitError::NoPath => Refusal::NoPath { commit },
                GitError::NoDigest(why) => Refusal::NoDigest(why),
                GitError::Offline => Refusal::Offline,
                GitError::Failed(why) => Refusal::Failed(why),
            })
        }
    }
}

/// Copies the tree at `from` (directories and files only, as a tree
/// with a digest holds) to `to`, a path not yet there.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let at = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &at)?;
        } else {
            std::fs::copy(entry.path(), &at)?;
        }
    }
    Ok(())
}

/// A copy of the verified tree `from`, written into a hidden sibling in
/// `parent`, digested again: it is the pin or it is not kept.
fn copy_built(from: &Path, pin: &str, parent: &Path) -> Result<Built, Refusal> {
    std::fs::create_dir_all(parent).map_err(|error| {
        Refusal::Failed(format!("{} cannot be made: {error}", parent.display()))
    })?;
    let tmp = parent.join(unique("tmp"));
    let built = Built {
        tmp: tmp.clone(),
        digest: String::new(),
        commit: None,
    };
    if let Err(error) = copy_tree(from, &tmp) {
        built.discard();
        return Err(Refusal::Failed(format!(
            "{} cannot be copied: {error}",
            from.display()
        )));
    }
    match tree_digest(&tmp) {
        Ok(digest) if digest == pin => Ok(Built { digest, ..built }),
        other => {
            built.discard();
            Err(Refusal::Failed(format!(
                "the copy of {} digests to {}, not the pin",
                from.display(),
                describe(&other)
            )))
        }
    }
}

/// What renaming a built tree into its place came to.
enum Installed {
    Placed,
    Replaced,
    /// A concurrent placer put a tree there first; the built one is gone.
    Raced,
}

/// Renames the built tree to `full`. When `full` exists and `replace`,
/// the old tree is renamed away to a hidden sibling, the new one is
/// renamed in and the old one removed; a reading between the two
/// renames sees no tree and is run again.
fn install(built: &Built, full: &Path, replace: bool) -> Result<Installed, Refusal> {
    let parent = full.parent().unwrap_or(Path::new("."));
    if !exists(full) {
        return match std::fs::rename(&built.tmp, full) {
            Ok(()) => Ok(Installed::Placed),
            Err(_) if exists(full) => {
                built.discard();
                Ok(Installed::Raced)
            }
            Err(error) => {
                built.discard();
                Err(Refusal::Failed(format!(
                    "{} cannot be placed: {error}",
                    full.display()
                )))
            }
        };
    }
    if !replace {
        built.discard();
        return Ok(Installed::Raced);
    }
    let old = parent.join(unique("old"));
    if let Err(error) = std::fs::rename(full, &old) {
        built.discard();
        return Err(Refusal::Failed(format!(
            "{} cannot be moved aside: {error}",
            full.display()
        )));
    }
    if let Err(error) = std::fs::rename(&built.tmp, full) {
        let _ = std::fs::rename(&old, full);
        built.discard();
        return Err(Refusal::Failed(format!(
            "{} cannot be placed: {error}",
            full.display()
        )));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(Installed::Replaced)
}

fn place_pinned(
    source: &LockedSource,
    pin: &str,
    options: &Options<'_>,
) -> Result<Placement, Refusal> {
    let name = target(
        &source.git,
        source.path.as_deref(),
        source.rev.as_deref(),
        Some(pin),
    );
    let full = options.store.join(&name);
    let parent = full.parent().unwrap_or(options.store);
    let mut found = None;
    if exists(&full) {
        let digest = tree_digest(&full);
        if digest.as_deref().ok() == Some(pin) {
            return Ok(Placement {
                target: name,
                status: Status::Present,
                digest: pin.to_owned(),
                commit: None,
                found: None,
            });
        }
        let seen = describe(&digest);
        if !options.repair {
            return Err(Refusal::Tampered { found: seen });
        }
        found = Some(seen);
    }
    let built = build(source, options, parent, None)?;
    if built.digest != pin {
        built.discard();
        return Err(Refusal::PinMismatch {
            digest: built.digest,
        });
    }
    let replace = found.is_some();
    match install(&built, &full, replace)? {
        Installed::Placed => Ok(Placement {
            target: name,
            status: Status::Placed,
            digest: built.digest,
            commit: built.commit,
            found: None,
        }),
        Installed::Replaced => Ok(Placement {
            target: name,
            status: Status::Replaced,
            digest: built.digest,
            commit: built.commit,
            found,
        }),
        Installed::Raced => match tree_digest(&full) {
            Ok(digest) if digest == pin => Ok(Placement {
                target: name,
                status: Status::Present,
                digest,
                commit: None,
                found: None,
            }),
            other => Err(Refusal::Failed(format!(
                "{} was placed by another run and digests to {}, not the pin",
                full.display(),
                describe(&other)
            ))),
        },
    }
}

/// Places an unpinned source at its `origin/<key>`. A target stays
/// when its `rev` is a commit, or offline or frozen; it is then read
/// unchecked, its digest whatever it holds.
fn place_origin(source: &LockedSource, options: &Options<'_>) -> Result<Placement, Refusal> {
    let name = target(
        &source.git,
        source.path.as_deref(),
        source.rev.as_deref(),
        None,
    );
    let full = options.store.join(&name);
    let parent = full.parent().unwrap_or(options.store);
    let moving = !source.rev.as_deref().is_some_and(is_commit);
    let present = |digest: String| Placement {
        target: name.clone(),
        status: Status::Present,
        digest,
        commit: None,
        found: None,
    };
    if exists(&full) && (!moving || options.offline || options.frozen) {
        return tree_digest(&full)
            .map(present)
            .map_err(|why| Refusal::HeldNoDigest(why.0));
    }
    let built = build(source, options, parent, None)?;
    let held = exists(&full);
    if held {
        let digest = tree_digest(&full);
        if digest.as_deref().ok() == Some(built.digest.as_str()) {
            built.discard();
            return Ok(present(built.digest));
        }
    }
    match install(&built, &full, held)? {
        Installed::Placed => Ok(Placement {
            target: name,
            status: Status::Placed,
            digest: built.digest,
            commit: built.commit,
            found: None,
        }),
        Installed::Replaced => Ok(Placement {
            target: name,
            status: Status::Replaced,
            digest: built.digest.clone(),
            commit: built.commit,
            found: None,
        }),
        Installed::Raced => tree_digest(&full)
            .map(present)
            .map_err(|why| Refusal::HeldNoDigest(why.0)),
    }
}

/// Places the `origin/<key>` copy of a pinned entry from `verified`,
/// its `sha256/<hex>` tree, never fetched again. A copy that digests
/// to the pin stays; any other is renamed away for a fresh one.
fn place_origin_copy(
    source: &LockedSource,
    pin: &str,
    verified: &Path,
    options: &Options<'_>,
) -> Result<Placement, Refusal> {
    let name = target(
        &source.git,
        source.path.as_deref(),
        source.rev.as_deref(),
        None,
    );
    let full = options.store.join(&name);
    let parent = full.parent().unwrap_or(options.store);
    let held = exists(&full);
    let mut found = None;
    if held {
        let digest = tree_digest(&full);
        if digest.as_deref().ok() == Some(pin) {
            return Ok(Placement {
                target: name,
                status: Status::Present,
                digest: pin.to_owned(),
                commit: None,
                found: None,
            });
        }
        found = Some(describe(&digest));
    }
    let built = copy_built(verified, pin, parent)?;
    match install(&built, &full, held)? {
        Installed::Placed => Ok(Placement {
            target: name,
            status: Status::Placed,
            digest: built.digest,
            commit: None,
            found: None,
        }),
        Installed::Replaced => Ok(Placement {
            target: name,
            status: Status::Replaced,
            digest: built.digest,
            commit: None,
            found,
        }),
        Installed::Raced => match tree_digest(&full) {
            Ok(digest) if digest == pin => Ok(Placement {
                target: name,
                status: Status::Present,
                digest,
                commit: None,
                found: None,
            }),
            other => Err(Refusal::Failed(format!(
                "{} was placed by another run and digests to {}, not the pin",
                full.display(),
                describe(&other)
            ))),
        },
    }
}

/// Places one source of a lock: its tree at `sha256/<hex>` when pinned
/// (and at `origin/<key>` too with `origins`, copied from the first),
/// at `origin/<key>` when not. Each target has its own result: a copy
/// that fails leaves the `sha256/<hex>` placement standing.
pub fn place_source(source: &LockedSource, options: &Options<'_>) -> Vec<Item> {
    let named = |pinned: Option<&str>| {
        target(
            &source.git,
            source.path.as_deref(),
            source.rev.as_deref(),
            pinned,
        )
    };
    let Some(pin) = source.pinned.as_deref() else {
        return vec![Item {
            target: named(None),
            result: if options.frozen {
                Err(Refusal::Frozen)
            } else {
                place_origin(source, options)
            },
        }];
    };
    let first = place_pinned(source, pin, options);
    let ok = first.is_ok();
    let mut items = vec![Item {
        target: named(Some(pin)),
        result: first,
    }];
    if options.origins && ok {
        let verified = options.store.join(named(Some(pin)));
        items.push(Item {
            target: named(None),
            result: place_origin_copy(source, pin, &verified, options),
        });
    }
    items
}

/// How a target stands against its pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Verified,
    Unpinned,
    Absent,
    Mismatch,
}

/// What `verify` found at a source's target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub target: String,
    pub standing: Standing,
    /// The digest found; `None` for an absent target, or a tree with none.
    pub digest: Option<String>,
    /// Why a present tree has no digest.
    pub why: Option<String>,
}

/// Re-digests the tree at a source's target and compares it with the
/// pin. Reads only.
pub fn verify_source(source: &LockedSource, store: &Path) -> Verified {
    let name = target(
        &source.git,
        source.path.as_deref(),
        source.rev.as_deref(),
        source.pinned.as_deref(),
    );
    let full = store.join(&name);
    if !exists(&full) {
        return Verified {
            target: name,
            standing: Standing::Absent,
            digest: None,
            why: None,
        };
    }
    let (digest, why) = match tree_digest(&full) {
        Ok(digest) => (Some(digest), None),
        Err(why) => (None, Some(why.0)),
    };
    let standing = match (&source.pinned, &digest) {
        (None, _) => Standing::Unpinned,
        (Some(pin), Some(found)) if pin == found => Standing::Verified,
        _ => Standing::Mismatch,
    };
    Verified {
        target: name,
        standing,
        digest,
        why,
    }
}

/// Removes the hidden siblings (`.tmp-*`, `.old-*`) in `sha256/` and
/// `origin/` that an interrupted placer left more than a day ago. These
/// names are never targets: kdlith reads only exact names.
pub fn sweep(store: &Path) {
    let day = Duration::from_secs(24 * 60 * 60);
    for parent in ["sha256", "origin"] {
        let Ok(entries) = std::fs::read_dir(store.join(parent)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !(name.starts_with(".tmp-") || name.starts_with(".old-")) {
                continue;
            }
            let old = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > day);
            if old {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}
