//! Tools for a run, probed, pinned and provided from the host, an env
//! variable, or a store of recipe builds. Fetches are pinned,
//! upstream-checked or trusted on first use.

mod decl;
mod github;
mod hash;
mod kdl;
mod lock;
mod maint;
mod moving;
mod pin;
mod platform;
mod pool;
mod proc;
mod recipe;
mod serve;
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
    Bin, CacheDecl, CacheHandover, CacheScope, DigestFormat, DigestFrom, Fetch, Hint, Licence,
    Mirror, PinSelect, PinSource, PinnedBytes, PinnedDigest, Provide, Recipe, Require, Resolve,
    ResolveMethod, Run, Signature, SignatureKind, Step, ToolDecl, Unpack, UnpackKind, ValueWhere,
    VersionMethod, VersionProbe, VersionSource,
};
pub use hash::unmatched_inputs;
pub use lock::{FetchRecord, LockEntry, LockFile, Origin};
pub use maint::{
    DEFAULT_MAX_SIZE, Entry, GcOptions, GcReport, MAX_SIZE_VAR, WORK_CHECKOUT_MARKER, parse_size,
    work_copies_dir,
};
pub use moving::{DEFAULT_RECHECK, RECHECK_VAR};
pub use platform::{Arch, Distro, Libc, Os, Platform};
pub use pool::{InUse, Lent, SLOTS_VAR, lend_again, pool_size, repository_of};
pub use proc::{prepare_children, stop_when};
pub use recipe::Verified;
pub use serve::{Chosen, Library, Served};
pub use store::{
    CALLERS_REPOSITORY, EXEC_ANSWERS_KEPT, SHIM_MARKER, SHIM_ROOT, SHIM_TOOL, Store, TaskEnv,
    checkout_cache, exec_answers, hold_cache, hold_entry, is_shim, keep_across_exec, location,
    mark_entry_used, record_checkout, trim_exec_answers, which_without_shims, without_shims,
};
pub use versions::{Listed, Listing, Outdated};

/// Why a tool's pin could not be had.
#[derive(Clone, Debug)]
pub struct PinError {
    /// `Declaration` for a source that cannot be read as written,
    /// `PinUnresolved` for sources that yield nothing.
    pub kind: Failure,
    /// What happened.
    pub cause: String,
}

impl fmt::Display for PinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.cause)
    }
}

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

/// Runs a build action of the map for a tool that `provide build`s:
/// the store, the action and the key of its capture in; the path of
/// the executable it built out, or why it built none.
pub type Builder = Arc<dyn Fn(&Store, &str, &str) -> Result<PathBuf, String> + Send + Sync>;

/// The files of the repository a recipe's `inputs` globs can select,
/// and what a stat tells that they are the same still.
#[derive(Clone, Debug, Default)]
pub struct InputFiles {
    /// The files, relative and `/`-separated; more than the globs
    /// select, never fewer.
    pub files: Vec<String>,
    /// The directories looked in and the ignore files read: while none
    /// changes, no file came or went.
    pub looked: Vec<String>,
}

/// Lists the repository's files for globs, looking only where they
/// name; why it cannot be listed otherwise.
pub type Lister = Arc<dyn Fn(&[String]) -> Result<InputFiles, String> + Send + Sync>;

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
    /// The request's options that carry a value, by name: what
    /// `{option.NAME}` stands for in a recipe's `run` step. A step that
    /// names an option not given here is not run, and a tool whose
    /// recipe runs such a step comes from that recipe alone, in an
    /// entry of its own that the lock does not record.
    pub options: BTreeMap<String, String>,
    /// Rewrites of fetch and checksum URLs, tried in order.
    pub mirrors: Vec<Mirror>,
    /// The platform to provision for. `None` detects the host's.
    pub platform: Option<Platform>,
    /// The download command, with `{url}` and `{out}`. `None`: `curl`,
    /// following redirects, `https` and `file` URLs only.
    pub fetcher: Option<Vec<String>>,
    /// What lists the repository's files. When given, recipe `inputs`
    /// globs select among them instead of walking the tree.
    pub files: Option<Lister>,
    /// Told when something slow happens.
    pub progress: Option<Progress>,
    /// The tools whose licence the repository accepts.
    pub accepted_licences: Vec<String>,
    /// Fault injection for the failure scenarios:
    /// `corrupt-after-install:<tool>` damages each freshly installed
    /// entry of that tool.
    pub fault: Option<String>,
    /// What runs the build of a `provide build`; without it such a
    /// provider cannot be had.
    pub builder: Option<Builder>,
    /// The tools are served to a program that asked for them: each entry
    /// is keyed by its downloads' digests, marks every file, is checked
    /// at every serve, and no download is trusted on first use.
    pub served: bool,
    /// Served: rehash every file of an entry at a serve, not only the
    /// executables served.
    pub verify_full: bool,
    /// The tokens the store sends GitHub's API itself, by the variable
    /// each was read from: a release asset of a private repository is
    /// served only there. [`Options::new`] reads `GH_TOKEN` and
    /// `GITHUB_TOKEN` from the process's environment. They stay out of
    /// `env` like any other credential a run withholds: nothing the
    /// store runs sees them, and curl reads the header that carries one
    /// from a file only for a request to the API.
    pub github_tokens: Vec<(String, String)>,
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
            options: BTreeMap::new(),
            mirrors: Vec::new(),
            platform: None,
            fetcher: None,
            files: None,
            progress: None,
            accepted_licences: Vec::new(),
            fault: None,
            builder: None,
            served: false,
            verify_full: false,
            github_tokens: github::TOKEN_VARIABLES
                .iter()
                .filter_map(|name| Some(((*name).to_owned(), std::env::var(name).ok()?)))
                .collect(),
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
    /// Built in the checkout by this build action.
    Build(String),
}

impl fmt::Display for Provenance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(path) => write!(f, "host:{}", path.display()),
            Self::Env(var) => write!(f, "env:{var}"),
            Self::Store(key) => write!(f, "store:{key}"),
            Self::Build(action) => write!(f, "build:{action}"),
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
    /// The variables its recipe sets for the tool's tasks, for a store
    /// entry: set after the tool's own `env`.
    pub env: Vec<(String, String)>,
    /// The host provider's variables that steer the tool to a version, set
    /// after `env` for its tasks alone.
    pub task_env: Vec<(String, String)>,
    /// The hash of the normalised recipe, for a store entry.
    pub recipe: Option<String>,
    /// Whether this process ran the recipe.
    pub installed: bool,
    /// The verified downloads behind a store entry.
    pub fetches: Vec<FetchRecord>,
    /// Remarks: what was waited for, rebuilt, or skipped.
    pub notes: Vec<String>,
    /// What stands for the newest version the pin asks for, and why it
    /// was not looked up: said by whatever uses the tool.
    pub unlooked: Option<String>,
    /// What the download weighs, in bytes: declared, else downloaded.
    pub size: Option<u64>,
    /// How long resolving took.
    pub seconds: f64,
    /// The repository files that keyed a store entry built from them:
    /// how many, and the digest over their paths and content.
    pub inputs: Option<InputsKey>,
}

/// The repository files a recipe's entry is keyed by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputsKey {
    /// How many files the inputs select.
    pub files: usize,
    /// BLAKE3 over each file's path and content, in path order.
    pub digest: String,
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
    /// A pin source the repository declares yields no value, and the
    /// repository gives no default version to fall back to.
    PinUnresolved,
    /// A recipe's build read a repository file its `inputs` do not
    /// select: the entry key would not change when that file does.
    InputUndeclared,
    /// The build action a `provide build` names did not build the
    /// executable.
    BuildFailed,
    /// A download to be served has no digest that is pinned, published
    /// by its upstream or signed: it would be trusted on first use.
    DigestUntrusted,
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
            Self::PinUnresolved => "tool-pin-unresolved",
            Self::InputUndeclared => "tool-input-undeclared",
            Self::BuildFailed => "tool-build-failed",
            Self::DigestUntrusted => "tool-digest-untrusted",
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
    /// A provider would have installed it, had installing been allowed
    /// (`no_install`): a run that may install has it.
    pub installable: bool,
    /// Another process holds the tool's store entry (installing it, or
    /// collecting it) while `no_install` kept this one from waiting for
    /// it: the tool is being had, not missing.
    pub busy: bool,
    /// The hints in effect of the tool the failure is about: commands
    /// that would make the host provide it.
    pub hints: Vec<String>,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.kind.code(), self.tool, self.cause)
    }
}

impl std::error::Error for Unresolved {}
