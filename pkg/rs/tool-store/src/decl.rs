//! The declarations the store reads, as plain data.
//!
//! These structs are the store's whole input vocabulary. They carry no
//! parsing: whoever reads the map builds them. Strings that say
//! "template" accept `{name}` placeholders; a literal brace is doubled.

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
    /// Variables of the caller that a task using the tool never sees.
    pub env_drop: Vec<String>,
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
    },
}

/// How a pin is found in a file.
#[derive(Clone, Debug)]
pub enum PinSelect {
    /// A dotted key path in a TOML document (`toolchain.channel`).
    Toml(String),
    /// A JSON pointer (`/engines/node`).
    Json(String),
    /// A JSON pointer into the first YAML document.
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
    },
    /// The executable an environment variable names. A set variable
    /// whose executable does not satisfy the pin is a pin mismatch and
    /// ends the search.
    Env {
        /// The variable's name.
        var: String,
    },
    /// Built into the store.
    Recipe(Recipe),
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
        }
    }
}

/// An executable a recipe produces.
#[derive(Clone, Debug)]
pub struct Bin {
    /// The name it is called by. It must be the file name of `path`.
    pub name: String,
    /// Template; path relative to the prefix.
    pub path: String,
}

/// One recipe step.
#[derive(Clone, Debug)]
pub enum Step {
    /// Download a file and verify it.
    Fetch(Fetch),
    /// Unpack the file the latest `fetch` produced.
    Unpack(Unpack),
    /// Run an installer.
    Run(Run),
}

/// A download. Placeholders: `{version}`, `{os}`, `{arch}`, `{triple}`,
/// `{platform}`.
#[derive(Clone, Debug, Default)]
pub struct Fetch {
    /// Template; the upstream URL.
    pub url: String,
    /// `{os}` spellings for this URL; empty uses the recipe's.
    pub os: Vec<(String, String)>,
    /// `{arch}` spellings for this URL; empty uses the recipe's.
    pub arch: Vec<(String, String)>,
    /// Checksums written in the declaration.
    pub sha256: Vec<PinnedDigest>,
    /// Template; a URL where the upstream publishes SHA-256 sums.
    /// `{url}` is the fetch URL.
    pub sha256_from: Option<String>,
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
