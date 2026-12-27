//! The declarations the store reads, as plain data and its whole input
//! vocabulary. "Template" strings take `{name}` placeholders; a literal
//! brace is doubled.

/// A named executable and how to get it.
#[derive(Clone, Debug, Default)]
pub struct ToolDecl {
    /// The tool's full name (`NS.NAME`). `needs` and a recipe's
    /// `requires` refer to tools by this name.
    pub name: String,
    /// How the version (and other facts) are probed; without it a pin
    /// cannot be checked against a host or environment executable.
    pub version: Option<VersionProbe>,
    /// Variables set for the probe and for every task that uses the
    /// tool (for instance one that stops a probe from installing).
    pub env: Vec<(String, String)>,
    /// Variables of the caller that would run something else than the
    /// resolved tool: neither a task using the tool nor the tool run in
    /// the caller's place (`tools exec`) sees them.
    pub env_drop: Vec<String>,
    /// Variables of the caller that a task using the tool never sees,
    /// and the tool run in the caller's place keeps.
    pub task_env_drop: Vec<String>,
    /// Pin sources, tried in order; the first that yields a value wins.
    pub pins: Vec<PinSource>,
    /// Providers, tried in order. Empty means `host`.
    pub provides: Vec<Provide>,
    /// Preconditions on probed facts; unmet, the tool is unusable.
    pub requires: Vec<Require>,
    /// Tools put on the PATH of a task that uses this one.
    pub needs: Vec<String>,
    /// Tool-native caches pointed somewhere deliberate.
    pub caches: Vec<CacheDecl>,
    /// Where the versions a moving pin or a range is resolved against
    /// are listed.
    pub versions: Option<VersionSource>,
    /// The version used when no pin source yields one.
    pub default_version: Option<String>,
    /// The versions the declaring program accepts (`accept`), in the
    /// range syntax pins use: what a request is intersected with.
    pub accept: Option<String>,
    /// The repository wrote the pin sources and no default version of
    /// its own: where no source yields a value, the pin is unresolved
    /// (`tool-pin-unresolved`) and `default_version` is not used.
    pub pins_required: bool,
    /// The tool's licence, when installing it needs the repository to
    /// accept it.
    pub licence: Option<Licence>,
    /// Commands that make the host provide the tool, in the order
    /// written. The store shows them and never runs one.
    pub hints: Vec<Hint>,
    /// A tool of a carried library that a map reaches through
    /// `carries-library`: it resolves as a served request does.
    pub carried: Option<crate::Library>,
    /// The pin a map writes for a carried tool, and where it is written:
    /// a range every request for it is narrowed by, never widened.
    pub narrow: Option<(String, String)>,
}

/// `hint "COMMAND" [when=COND]`: a command a person or a provisioner
/// runs to make the host provide a tool.
#[derive(Clone, Debug, Default)]
pub struct Hint {
    /// Template; takes `{version}` (the pin) and `{exe}` (the name the
    /// tool's own executable is called by).
    pub command: String,
    /// In effect only where the condition holds, as a provider's is.
    pub when: Option<String>,
}

/// A tool's licence.
#[derive(Clone, Debug, Default)]
pub struct Licence {
    /// Its name.
    pub name: String,
    /// Where it is published.
    pub url: Option<String>,
    /// Installing from a recipe needs the repository's `accept-licence`.
    pub required: bool,
}

/// How a tool's versions are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionMethod {
    /// `git ls-remote --tags --refs` of a repository.
    Git,
    /// Values of a JSON document.
    Json,
    /// The versions the tool's recipes name with `version = V`: a closed
    /// set, listed with no network.
    Recipes,
}

/// A condition on a JSON record: the values at `path`, as text.
#[derive(Clone, Debug, Default)]
pub struct ValueWhere {
    /// Where the values are.
    pub path: String,
    /// Some value equals this.
    pub equals: Option<String>,
    /// No value equals this.
    pub differs: Option<String>,
    /// The path yields a value, or yields none.
    pub exists: Option<bool>,
}

/// Where a tool's versions are listed.
#[derive(Clone, Debug)]
pub struct VersionSource {
    /// How.
    pub method: VersionMethod,
    /// Template (`{repo}`): a repository URL (git), or a document URL
    /// (json); empty for `recipes`.
    pub location: String,
    /// Reads a version out of a tag or a value: its `version` group,
    /// else the whole match; its `raw` group, else the whole text, is
    /// the version as published. Absent: an optional `v`, then a
    /// version.
    pub tag: Option<String>,
    /// json: where the version values lie. The part through the last
    /// `[*]` names the records, the rest the value inside each. With
    /// `keys`, the objects whose keys are the versions.
    pub path: Option<String>,
    /// json: the versions are the keys of the objects at `path` (absent,
    /// the document), and each key's value is its record.
    pub keys: bool,
    /// json: an object whose keys are aliases and whose values are the
    /// versions they name (a registry's dist-tags).
    pub alias_path: Option<String>,
    /// Accept a version only when the recipe's first download exists.
    pub require_asset: bool,
    /// json: conditions every record must hold.
    pub wheres: Vec<ValueWhere>,
    /// json: named versions, the newest record holding the conditions.
    pub aliases: Vec<(String, Vec<ValueWhere>)>,
}

/// The version probe: a command and the pattern its output must match.
#[derive(Clone, Debug, Default)]
pub struct VersionProbe {
    /// The command. `argv[0]` is one of the tool's executables by name.
    pub argv: Vec<String>,
    /// A regular expression searched in stdout then stderr. Every named
    /// group that matched becomes a fact; `version` is the version.
    /// `None` reads the first `N.N[.N]`.
    pub pattern: Option<String>,
}

/// Where a pin comes from.
#[derive(Clone, Debug)]
pub enum PinSource {
    /// A version written in the declaration.
    Literal(String),
    /// A value read from a file of the repository. A missing file, a
    /// missing key and a `pattern` that does not match all mean "this
    /// source yields nothing"; a file that does not parse is an error.
    File {
        /// Path relative to the repository root.
        path: String,
        /// Where in the file the value is.
        select: PinSelect,
        /// Applied to the selected value: its `version` group (or the
        /// whole match) is the pin.
        pattern: Option<String>,
        /// The value is a range of versions even where it reads like
        /// one version (`20` then means `20.x`).
        range: bool,
    },
}

/// How a pin is found in a file.
#[derive(Clone, Debug)]
pub enum PinSelect {
    /// A dotted key path in a TOML document (`toolchain.channel`).
    Toml(String),
    /// A JSON pointer (`/engines/node`).
    Json(String),
    /// A JSON pointer into a YAML stream: the first document that
    /// holds it.
    Yaml(String),
    /// A regular expression searched in the text: the group `capture`
    /// names, else its `version` group, else the whole match.
    Line {
        /// The expression.
        pattern: String,
        /// The group whose text is the value.
        capture: Option<String>,
    },
    /// The whole file, trimmed.
    Text,
}

/// One way to obtain the tool.
#[derive(Clone, Debug)]
pub enum Provide {
    /// Found on the invoking PATH. Used only when the probed version
    /// satisfies the pin. Never installs.
    Host {
        /// Executables that must all be on PATH; empty means the probe's
        /// `argv[0]`, or the tool's short name.
        names: Vec<String>,
        /// `names=#false`: the tool's own executable is found and probed
        /// but is no executable name the tool provides outside a run.
        unnamed: bool,
        /// Tried only where the condition holds.
        when: Option<String>,
        /// Variables set for the tool's tasks, and the tool run in the
        /// caller's place, from the host: templates that may name
        /// `{version}`, the version answered. One `env_drop` names too is
        /// for tasks alone, `{version}` the pin a file writes.
        env: Vec<(String, String)>,
    },
    /// The executable an environment variable names. A set variable
    /// whose executable does not satisfy the pin is a pin mismatch and
    /// ends the search.
    Env {
        /// The variable's name.
        var: String,
        /// `names=#false`, as for `Host`.
        unnamed: bool,
        /// Tried only where the condition holds.
        when: Option<String>,
    },
    /// Built into the store.
    Recipe(Recipe),
    /// Built in the checkout by a build action of the map on each
    /// resolution, through the store's builder: the path it captures
    /// under `capture`. A failed build ends the search.
    Build {
        /// The action, `NS.NAME`.
        action: String,
        /// The key of its capture that holds the executable's path.
        capture: String,
        /// Tried only where the condition holds.
        when: Option<String>,
    },
}

/// Steps that fill an empty store prefix.
#[derive(Clone, Debug)]
pub struct Recipe {
    /// `false`: the installer writes absolute paths, so the entry is
    /// built at its final place under the entry lock instead of being
    /// staged and renamed.
    pub relocatable: bool,
    /// Spellings of `{os}`: canonical name (`linux`, `macos`) to the
    /// upstream's. Empty keeps the canonical names.
    pub os: Vec<(String, String)>,
    /// Spellings of `{arch}`: canonical name (`x64`, `arm64`) to the
    /// upstream's. Empty keeps the canonical names.
    pub arch: Vec<(String, String)>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// The executables the recipe produces. Each must exist and be
    /// executable once the steps have run.
    pub bins: Vec<Bin>,
    /// Globs (relative to the repository root, `*`, `?`, `**`) of files
    /// whose content is part of the entry key.
    pub inputs: Vec<String>,
    /// Tools the recipe runs. They are resolved first, put on the
    /// installer's PATH, and their versions are part of the entry key.
    pub requires: Vec<String>,
    /// Template (`{prefix}`, `{work}`, `{repo}`): the Makefile-style
    /// dep-info file the steps write. Once they ran, every repository
    /// file it names must be one `inputs` select, or the install fails
    /// and the entry is not completed.
    pub inputs_check: Option<String>,
    /// Some of `inputs` were derived from units of the map: the files
    /// the required tools read their pins from key the entry too.
    pub units: bool,
    /// Why the recipe cannot be carried out as the map writes it (an
    /// input unit that names no unit): planning it is a declaration
    /// failure.
    pub refused: Option<String>,
    /// Tried only where the condition holds: conditions joined by
    /// ` and `, each `version OP V`, `os NAME [OP V]` (macOS's release
    /// compared), `arch NAME`, `libc NAME [OP V]` (GNU libc's version
    /// compared), `distro VALUE`, `cpu FEATURE` or `file PATH`.
    pub when: Option<String>,
    /// What the download weighs, in bytes, as declared.
    pub size: Option<u64>,
    /// Variables set for every task of the tool, and the tool run in the
    /// caller's place, where the tool comes from this recipe: templates
    /// that may name `{prefix}` beside the recipe's own placeholders.
    /// Not part of the entry key: they change what runs, not what is
    /// installed.
    pub env: Vec<(String, String)>,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            relocatable: true,
            os: Vec::new(),
            arch: Vec::new(),
            steps: Vec::new(),
            bins: Vec::new(),
            inputs: Vec::new(),
            requires: Vec::new(),
            inputs_check: None,
            units: false,
            refused: None,
            when: None,
            size: None,
            env: Vec::new(),
        }
    }
}

/// An executable a recipe produces.
#[derive(Clone, Debug)]
pub struct Bin {
    /// The name it is called by. It must be the file name of `path`,
    /// unless `glob` or `via` is set: then relmap puts a link or a
    /// launcher of that name in the entry.
    pub name: String,
    /// Template; path relative to the prefix.
    pub path: String,
    /// `path` is a pattern (`*`, `?`) that matches exactly one file.
    pub glob: bool,
    /// The file is run by this tool's executable through a launcher;
    /// the tool is a requirement of the recipe.
    pub via: Option<String>,
}

/// One recipe step.
#[derive(Clone, Debug)]
pub enum Step {
    /// Download a file and verify it.
    Fetch(Box<Fetch>),
    /// Unpack the file the latest `fetch` produced.
    Unpack(Unpack),
    /// Run an installer.
    Run(Run),
    /// Look values up once per version, before anything is fetched.
    Resolve(Resolve),
}

/// How a lookup reads its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveMethod {
    /// Values at paths of a JSON document.
    Json,
    /// The named groups an expression captures in the text.
    Text,
}

/// A lookup step: `{resolved.NAME}` for the steps after it.
#[derive(Clone, Debug)]
pub struct Resolve {
    /// How the document is read.
    pub method: ResolveMethod,
    /// Template; the document.
    pub url: String,
    /// json: names and the paths (templates) of their values.
    pub values: Vec<(String, String)>,
    /// text: the expression whose named groups are the values.
    pub pattern: Option<String>,
}

/// How a published digest file is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestFormat {
    /// One digest.
    Single,
    /// One line per file: a digest and the file's name.
    List,
    /// A JSON document.
    Json,
}

/// Where upstream publishes a digest of a fetched file.
#[derive(Clone, Debug)]
pub struct DigestFrom {
    /// Template; `{url}` is the fetch URL.
    pub url: String,
    /// The layout.
    pub format: DigestFormat,
    /// list: the name of the line to read (template, `{file}` the
    /// fetched file's name); absent, the fetched file's name.
    pub name: Option<String>,
    /// list: the word of the line that is the digest, from 1.
    pub column: Option<u32>,
    /// json: where the digest lies (template).
    pub path: Option<String>,
    /// The digest is `ALGORITHM-BASE64` rather than hexadecimal.
    pub sri: bool,
}

/// Which program checks a signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureKind {
    /// `minisign` with a public key.
    Minisign,
    /// `gpg` with a keyring.
    Pgp,
}

/// A detached signature of a fetched file.
#[derive(Clone, Debug)]
pub struct Signature {
    /// The checking program.
    pub kind: SignatureKind,
    /// Template; `{url}` is the fetch URL.
    pub url: String,
    /// minisign: the public key.
    pub key: Option<String>,
    /// pgp: a keyring file, relative to the repository root.
    pub keyring: Option<String>,
    /// pgp: the keyring's text, where the declaration carries it.
    pub keyring_text: Option<String>,
}

/// A download. Placeholders: `{version}` and its parts, `{os}`,
/// `{arch}`, `{triple}`, `{libc}`, `{platform}`, `{host.distro}`,
/// `{resolved.NAME}`.
#[derive(Clone, Debug, Default)]
pub struct Fetch {
    /// Template; the upstream URL. Empty when `urls` gives one per
    /// operating system.
    pub url: String,
    /// One URL per operating system (`linux`, `macos`).
    pub urls: Vec<(String, String)>,
    /// `{triple}` spellings by platform (`linux-x64`, `linux-x64-musl`,
    /// `macos-arm64`); empty uses the canonical triple.
    pub triple: Vec<(String, String)>,
    /// `{libc}` spellings (`gnu`, `musl`); empty keeps the names.
    pub libc: Vec<(String, String)>,
    /// SHA-512 sums the upstream publishes.
    pub sha512_from: Option<DigestFrom>,
    /// A signature to check the file with.
    pub signature: Option<Signature>,
    /// `{os}` spellings for this URL; empty uses the recipe's.
    pub os: Vec<(String, String)>,
    /// `{arch}` spellings for this URL; empty uses the recipe's.
    pub arch: Vec<(String, String)>,
    /// Checksums written in the declaration.
    pub sha256: Vec<PinnedDigest>,
    /// Where the upstream publishes SHA-256 sums.
    pub sha256_from: Option<DigestFrom>,
    /// The exact size of the download, for every platform or per
    /// platform, as `sha256` takes them.
    pub bytes: Vec<PinnedBytes>,
}

/// A size in bytes written in the declaration.
#[derive(Clone, Debug)]
pub struct PinnedBytes {
    /// As [`PinnedDigest::platform`].
    pub platform: Option<String>,
    /// The size.
    pub bytes: u64,
}

/// A SHA-256 written in the declaration.
#[derive(Clone, Debug)]
pub struct PinnedDigest {
    /// `None` for every platform, else `linux-x64`, `macos-arm64`, or a
    /// full platform id such as `linux-x64-musl`.
    pub platform: Option<String>,
    /// Sixty-four hexadecimal digits.
    pub hex: String,
}

/// How a fetched file is unpacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnpackKind {
    /// One gzip-compressed file.
    Gunzip,
    /// A tar archive, compressed or not: `tar` tells how.
    Tar,
    /// A gzip-compressed tar archive.
    TarGz,
    /// An xz-compressed tar archive.
    TarXz,
    /// A bzip2-compressed tar archive.
    TarBz2,
    /// A zip archive.
    Zip,
    /// A macOS installer package, expanded by `pkgutil`.
    Pkg,
    /// A Debian package: the tar archive of its files, which
    /// `dpkg-deb --fsys-tarfile` reads out whatever it is compressed
    /// with, unpacked as `Tar` is.
    Deb,
    /// Chosen by the fetched file's name.
    Auto,
    /// The file itself.
    None,
}

impl UnpackKind {
    /// The declaration's spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Gunzip => "gunzip",
            Self::Tar => "tar",
            Self::TarGz => "tar-gz",
            Self::TarXz => "tar-xz",
            Self::TarBz2 => "tar-bz2",
            Self::Zip => "zip",
            Self::Pkg => "pkg",
            Self::Deb => "deb",
            Self::Auto => "auto",
            Self::None => "none",
        }
    }

    /// The kind a declaration's spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Gunzip,
            Self::Tar,
            Self::TarGz,
            Self::TarXz,
            Self::TarBz2,
            Self::Zip,
            Self::Pkg,
            Self::Deb,
            Self::Auto,
            Self::None,
        ]
        .into_iter()
        .find(|kind| kind.name() == name)
    }
}

/// An unpack step.
#[derive(Clone, Debug)]
pub struct Unpack {
    /// The archive format.
    pub kind: UnpackKind,
    /// Template. For `gunzip` and `none`: the file to write, relative to
    /// the prefix (default: the fetched file's name, less `.gz`); it is
    /// made executable. For archives: the directory to unpack into
    /// (default: the prefix).
    pub name: Option<String>,
    /// Leading path components to drop from archive members.
    pub strip: u32,
    /// Template; a directory of the archive whose content is unpacked.
    pub strip_prefix: Option<String>,
}

impl UnpackKind {
    /// The kind a file's name says it is.
    pub fn by_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let tar = [
            ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst",
            ".tzst",
        ];
        if tar.iter().any(|suffix| lower.ends_with(suffix)) {
            Self::Tar
        } else if lower.ends_with(".zip") {
            Self::Zip
        } else if lower.ends_with(".gz") {
            Self::Gunzip
        } else if lower.ends_with(".pkg") {
            Self::Pkg
        } else {
            Self::None
        }
    }
}

/// An installer step. Placeholders in `argv`, `env` values and `cwd`:
/// those of [`Fetch`], plus `{prefix}` (the entry being built), `{work}`
/// (a scratch directory holding fetched files), `{repo}` (the repository
/// root) and `{tool.NAME}` (the executable of a required tool).
#[derive(Clone, Debug)]
pub struct Run {
    /// The command; `argv[0]` is looked up on the installer's PATH.
    pub argv: Vec<String>,
    /// Variables set for this step.
    pub env: Vec<(String, String)>,
    /// Working directory; default `{work}`.
    pub cwd: Option<String>,
    /// Whether the step needs the network. Offline, a recipe with such
    /// a step is refused.
    pub network: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            argv: Vec::new(),
            env: Vec::new(),
            cwd: None,
            network: true,
        }
    }
}

/// A precondition on probed facts.
#[derive(Clone, Debug, Default)]
pub struct Require {
    /// Template over `{fact.NAME}` and `{var.NAME}`.
    pub value: String,
    /// Template; the value must be this version or newer.
    pub at_least: Option<String>,
    /// Template; the value must be this version or older.
    pub at_most: Option<String>,
    /// Template; the value must be exactly this text.
    pub equals: Option<String>,
    /// What to tell the user when it is unmet.
    pub why: String,
}

/// Where a tool-native cache lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheScope {
    /// One directory per checkout, keyed by the checkout's path.
    Checkout,
    /// A small pool of directories per repository (the git directory its
    /// worktrees share) and tool build, each lent to one checkout at a
    /// time: a new worktree takes over what another one built.
    Repository,
    /// One directory shared by every checkout of the user.
    User,
    /// A directory under the run's scratch root.
    Run,
}

/// A declared cache: `env` is exported as the directory's path.
#[derive(Clone, Debug)]
pub struct CacheDecl {
    /// The cache's name, unique within the tool.
    pub name: String,
    /// The variable the tool reads the location from.
    pub env: String,
    /// Who shares the directory.
    pub scope: CacheScope,
    /// What a repository's cache has done to it when it passes from one
    /// checkout to another.
    pub handover: Option<CacheHandover>,
}

/// What is done to a repository's cache when another checkout takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheHandover {
    /// A cargo build directory: the units built from the checkout's own
    /// sources lose their fingerprints, so they are built again from
    /// the new checkout's; what came from registries and git stays.
    Cargo,
}

/// A rewrite applied to fetch URLs and checksum URLs. Rules are tried in
/// order; the first that matches rewrites.
#[derive(Clone, Debug)]
pub struct Mirror {
    /// A URL prefix (`https://github.com/acme/`), or a bare host name
    /// (`github.com`) which matches every URL on that host.
    pub from: String,
    /// What replaces the matched prefix (for a host rule, the scheme
    /// and host).
    pub to: String,
}
