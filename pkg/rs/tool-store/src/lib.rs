//! Tools for a run: probe, pin, provide, and a shared store of installed
//! entries.
//!
//! A tool declaration ([`ToolDecl`]) names an executable, how its
//! version is probed, where its pin comes from and an ordered list of
//! providers. [`Store::resolve`] walks that list and answers with a
//! [`Resolved`] tool (its executables, version, facts and provenance) or
//! an [`Unresolved`] one whose [`Failure`] says why.
//!
//! # Providers
//!
//! - `host`: every named executable is on the invoking PATH and the
//!   probed version satisfies the pin. Never installs.
//! - `env VAR`: the executable `VAR` names. Unset, the next provider is
//!   tried; set but wrong (no executable, no pin match) ends the search.
//! - `recipe`: an entry in the store, built on demand.
//!
//! # Pins
//!
//! The first pin source that yields a value wins; [`Options::pins`]
//! overrides them all. A version satisfies a pin when it equals it or
//! extends it by a dot component. A pin that is not a version (`stable`)
//! is *moving*: it cannot be compared, only resolved. A recipe resolves
//! it by installing with `{version}` set to the pin and probing the
//! result; the resolved version is recorded in the local lock. A host or
//! environment executable satisfies a moving pin only when its probed
//! version equals the lock's resolved version. With no resolution
//! recorded, it is refused if the tool has a recipe (the recipe resolves
//! first), and defines the resolution if it has none.
//! [`Options::refresh`] forgets recorded resolutions and rebuilds the
//! entries of moving pins.
//!
//! # Store
//!
//! ```text
//! <store>/v1/entries/<tool>/<version>/<platform>/<key>/     the prefix a recipe filled
//! <store>/v1/entries/<tool>/<version>/<platform>/<key>.ok   completion marker (JSON)
//! <store>/v1/downloads/<algorithm>-<hex>                    verified fetches
//! <store>/v1/locks/<key>.lock                               one advisory lock per entry
//! <store>/v1/tmp/<key>.<pid>/{prefix,work}                  staging
//! <store>/v1/cache/<tool>/<name>/{shared,co-<hash>}         declared tool caches
//! <store>/v1/log/events.log                                 what was fetched and built
//! ```
//!
//! An entry is addressed by its key: BLAKE3 over the tool, the version,
//! the platform (with the C library on Linux), the normalised recipe,
//! the versions of the recipe's required tools, and the content of its
//! input files. An entry without a marker does not exist. An installer
//! takes the entry lock, runs the steps (staged and renamed, or in place
//! for a recipe that is not relocatable), verifies the declared
//! executables, probes the version, and only then writes the marker. The
//! lock is handed to installer sub-processes as their standard input, so
//! it stays held while an orphaned installer still writes. The marker
//! records the BLAKE3 of each executable; an entry that fails that check
//! is rebuilt once, and a second failure is an error. A checksum
//! mismatch installs nothing.
//!
//! # Fetch integrity
//!
//! A fetched file is checked against, in order: a SHA-256 written in the
//! declaration (`pinned`); the digest the local lock recorded for the
//! URL; SHA-256 sums the upstream publishes (`upstream`); else it is
//! trusted on first use and its BLAKE3 recorded (`tofu`).
//!
//! # Modes
//!
//! - offline: nothing is fetched and no installer step that declares
//!   network use runs. A recipe is still built when every file it
//!   fetches is in the download cache under a digest already known.
//!   A host tool of another version is never used instead.
//! - no-install: recipes only adopt entries that exist.
//! - frozen: the lock is not rewritten; a resolution that differs from
//!   what it records is a lock mismatch, found before anything is
//!   installed. A tool it does not record resolves as usual.

mod decl;
mod hash;
mod kdl;
mod lock;
mod maint;
mod pin;
mod platform;
mod proc;
mod recipe;
mod store;
mod sys;
mod template;
mod values;
mod versions;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

pub use decl::{
    Bin, CacheDecl, CacheScope, DigestFormat, DigestFrom, Fetch, Licence, Mirror, PinSelect,
    PinSource, PinnedDigest, Provide, Recipe, Require, Resolve, ResolveMethod, Run, Signature,
    SignatureKind, Step, ToolDecl, Unpack, UnpackKind, ValueWhere, VersionMethod, VersionProbe,
    VersionSource,
};
pub use hash::unmatched_inputs;
pub use lock::{FetchRecord, LockEntry, LockFile, Origin};
pub use maint::{Entry, GcOptions, GcReport, WORK_CHECKOUT_MARKER};
pub use platform::{Arch, Distro, Libc, Os, Platform};
pub use proc::prepare_children;
pub use store::{Store, TaskEnv, record_checkout};
pub use versions::{Listed, Listing, Outdated};

/// An error of the store itself (not of one tool).
#[derive(Clone, Debug)]
pub struct StoreError {
    /// A stable kebab-case code.
    pub code: &'static str,
    /// What happened.
    pub message: String,
}

impl StoreError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StoreError {}

/// Reads the local lock: the path of the document and its text in, its
/// entries out, or why the document does not read.
pub type LockReader = Arc<dyn Fn(&std::path::Path, &str) -> Result<LockFile, String> + Send + Sync>;

/// A line of progress, such as waiting for another installer.
pub type Progress = Arc<dyn Fn(&str) + Send + Sync>;

/// How a store is opened and how it behaves.
#[derive(Clone)]
pub struct Options {
    /// The repository root: pin files, `inputs`, `{repo}`, the checkout
    /// cache key and the default lock location are relative to it.
    pub repo: PathBuf,
    /// The store directory. `None`: `RELMAP_STORE`, else
    /// `$XDG_CACHE_HOME/relmap/store`, else `$HOME/.cache/relmap/store`;
    /// with none of them set, opening fails.
    pub store: Option<PathBuf>,
    /// The local lock. `None`: `<repo>/map.local/tools.lock.kdl`.
    pub lock: Option<PathBuf>,
    /// How the local lock is read back.
    pub read_lock: LockReader,
    /// The environment everything is read from and sub-processes
    /// inherit: PATH, HOME, the variables `provide env` names.
    pub env: BTreeMap<String, String>,
    /// Never fetch; refuse recipes that would need the network.
    pub offline: bool,
    /// Never run a recipe.
    pub no_install: bool,
    /// Never rewrite the lock; differing from it is a failure.
    pub frozen: bool,
    /// Resolve moving pins again.
    pub refresh: bool,
    /// Repository-level pins by tool name; they override the tool's own
    /// pin sources.
    pub pins: BTreeMap<String, String>,
    /// Values of `{var.NAME}` in `require` nodes.
    pub vars: BTreeMap<String, String>,
    /// Rewrites of fetch and checksum URLs, tried in order.
    pub mirrors: Vec<Mirror>,
    /// The platform to provision for. `None` detects the host's.
    pub platform: Option<Platform>,
    /// The download command, with `{url}` and `{out}`. `None`: `curl`,
    /// following redirects, `https` and `file` URLs only.
    pub fetcher: Option<Vec<String>>,
    /// The repository's files (relative, `/`-separated). When given,
    /// recipe `inputs` globs select among them instead of walking the
    /// tree.
    pub files: Option<Vec<String>>,
    /// Told when something slow happens.
    pub progress: Option<Progress>,
    /// The tools whose licence the repository accepts.
    pub accepted_licences: Vec<String>,
    /// Fault injection for the failure scenarios:
    /// `corrupt-after-install:<tool>` damages each freshly installed
    /// entry of that tool.
    pub fault: Option<String>,
}

impl Options {
    /// Options for `repo` with the process's environment and every mode
    /// off; the local lock is read by `read_lock`.
    pub fn new(repo: impl Into<PathBuf>, read_lock: LockReader) -> Self {
        Self {
            repo: repo.into(),
            store: None,
            lock: None,
            read_lock,
            env: std::env::vars_os()
                .filter_map(|(key, value)| {
                    Some((key.into_string().ok()?, value.into_string().ok()?))
                })
                .collect(),
            offline: false,
            no_install: false,
            frozen: false,
            refresh: false,
            pins: BTreeMap::new(),
            vars: BTreeMap::new(),
            mirrors: Vec::new(),
            platform: None,
            fetcher: None,
            files: None,
            progress: None,
            accepted_licences: Vec::new(),
            fault: None,
        }
    }
}

/// Where a resolved tool comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Found on the invoking PATH, at this path.
    Host(PathBuf),
    /// Named by this environment variable.
    Env(String),
    /// The store entry with this key.
    Store(String),
}

impl fmt::Display for Provenance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(path) => write!(f, "host:{}", path.display()),
            Self::Env(var) => write!(f, "env:{var}"),
            Self::Store(key) => write!(f, "store:{key}"),
        }
    }
}

/// A tool ready to run.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The tool's full name.
    pub tool: String,
    /// The probed version; for an unprobed store entry, the pin.
    pub version: Option<String>,
    /// The pin it satisfies.
    pub pin: Option<String>,
    /// Where it comes from.
    pub provenance: Provenance,
    /// The executables by name; the first is the tool's own.
    pub bins: Vec<(String, PathBuf)>,
    /// What the version probe captured (`{fact.NAME}`).
    pub facts: BTreeMap<String, String>,
    /// The store prefix, for a store entry.
    pub prefix: Option<PathBuf>,
    /// The hash of the normalised recipe, for a store entry.
    pub recipe: Option<String>,
    /// Whether this process ran the recipe.
    pub installed: bool,
    /// The verified downloads behind a store entry.
    pub fetches: Vec<FetchRecord>,
    /// Remarks: what was waited for, rebuilt, or skipped.
    pub notes: Vec<String>,
    /// What the download weighs, in bytes: declared, else downloaded.
    pub size: Option<u64>,
    /// How long resolving took.
    pub seconds: f64,
}

impl Resolved {
    /// The tool's own executable (`{tool.NAME}`).
    pub fn exe(&self) -> Option<&PathBuf> {
        self.bins.first().map(|(_, path)| path)
    }

    /// The directories this tool adds to a PATH: those of a store entry
    /// or of an environment-named executable. A host tool adds none; it
    /// is where the PATH already finds it.
    pub fn path_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if matches!(self.provenance, Provenance::Host(_)) {
            return dirs;
        }
        for (_, path) in &self.bins {
            if let Some(dir) = path.parent()
                && !dirs.iter().any(|known| known == dir)
            {
                dirs.push(dir.to_path_buf());
            }
        }
        dirs
    }
}

/// Why a tool did not resolve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No provider has it.
    Missing,
    /// It exists, at a version the pin does not allow.
    PinMismatch,
    /// A `require` on its facts is unmet.
    Unusable,
    /// Getting it needs the network, and the run is offline.
    OfflineRefused,
    /// The resolution differs from the lock, and the lock is frozen.
    LockMismatch,
    /// A fetched file does not have the expected digest.
    ChecksumMismatch,
    /// A store entry failed its integrity check again after a rebuild.
    StoreCorrupt,
    /// A recipe step failed, or its result does not run.
    InstallFailed,
    /// The declaration cannot be carried out as written.
    Declaration,
    /// Installing it needs the repository to accept its licence.
    LicenceRefused,
    /// A fetched file's signature does not verify.
    SignatureInvalid,
    /// The program that checks a signature is not on PATH.
    VerifierMissing,
    /// No listed version satisfies the pin, or the versions cannot be
    /// listed.
    NoVersion,
}

impl Failure {
    /// The stable code of the failure.
    pub fn code(self) -> &'static str {
        match self {
            Self::Missing => "tool-missing",
            Self::PinMismatch => "tool-pin-mismatch",
            Self::Unusable => "tool-unusable",
            Self::OfflineRefused => "tool-offline-refused",
            Self::LockMismatch => "tool-lock-mismatch",
            Self::ChecksumMismatch => "tool-checksum-mismatch",
            Self::StoreCorrupt => "tool-store-corrupt",
            Self::InstallFailed => "tool-install-failed",
            Self::Declaration => "tool-declaration",
            Self::LicenceRefused => "tool-licence-refused",
            Self::SignatureInvalid => "tool-signature-invalid",
            Self::VerifierMissing => "tool-verifier-missing",
            Self::NoVersion => "tool-no-version",
        }
    }
}

/// A tool that did not resolve.
#[derive(Clone, Debug)]
pub struct Unresolved {
    /// The tool's full name.
    pub tool: String,
    /// The kind of failure.
    pub kind: Failure,
    /// One line: what each provider said, or the `why` of a `require`.
    pub cause: String,
    /// More, when there is more: the end of an installer's output.
    pub detail: String,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.kind.code(), self.tool, self.cause)
    }
}

impl std::error::Error for Unresolved {}
