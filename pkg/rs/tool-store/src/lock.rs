//! The local tool lock: what this host resolved, per tool and platform.
//!
//! The file is KDL of one fixed shape, never committed:
//!
//! ```kdl
//! lock {
//!     tool "core.fmt" platform="linux-x64-gnu" version="0.10.0" pin="0.10.0" provenance="store:5f0c…" recipe="9a41…" {
//!         fetch "https://upstream/asset.gz" from="https://mirror/asset.gz" digest="blake3:…" origin=tofu bytes=4521984
//!     }
//!     tool "core.node" platform="linux-x64-gnu" version="22.1.0" provenance="host:/usr/bin/node"
//! }
//! ```
//!
//! The store writes it; reading it back is the caller's, through the
//! reader the store is opened with, so that the document is read by
//! its schema like every other.
//!
//! - `version` is the resolved version (for a moving pin such as
//!   `stable`, what it resolved to); `pin` is the pin as declared and is
//!   absent for an unpinned tool.
//! - `provenance` is `host:<path>`, `env:<VAR>` or `store:<key>`.
//! - `recipe` is the hash of the normalised recipe (store entries only).
//! - `listed` is what a moving pin or a range resolved to among the
//!   versions the tool lists, `raw` that version as the upstream
//!   publishes it, `size` what the download weighs, and each `value` a
//!   value a recipe looked up for the version (`{resolved.NAME}`);
//!   later runs reuse them until `--refresh`.
//! - each `fetch` names the upstream URL, the URL actually fetched
//!   (`from`, written only when a mirror rule made it differ), the
//!   digest with its algorithm, and the digest's origin: `pinned`,
//!   `upstream`, `tofu`, `signed`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::kdl;

/// Where a fetch's digest came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Written in the declaration.
    Pinned,
    /// Published by the upstream beside the asset.
    Upstream,
    /// Trusted on first use.
    Tofu,
    /// Its upstream signature verified on first use.
    Signed,
}

impl Origin {
    /// The lock's spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Upstream => "upstream",
            Self::Tofu => "tofu",
            Self::Signed => "signed",
        }
    }

    /// The origin a lock's spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Pinned, Self::Upstream, Self::Tofu, Self::Signed]
            .into_iter()
            .find(|origin| origin.name() == name)
    }
}

/// One verified download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchRecord {
    /// The upstream URL, as declared.
    pub url: String,
    /// The URL the bytes came from (the same, unless a mirror rewrote it).
    pub from: String,
    /// `sha256:<hex>` or `blake3:<hex>`.
    pub digest: String,
    /// Where the digest came from.
    pub origin: Origin,
    /// Size of the file.
    pub bytes: u64,
}

/// What was resolved for one tool on one platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    /// The tool's full name.
    pub tool: String,
    /// The platform id.
    pub platform: String,
    /// The resolved version; empty when the tool has no probe and no pin.
    pub version: String,
    /// The pin as declared.
    pub pin: Option<String>,
    /// `host:<path>`, `env:<VAR>` or `store:<key>`.
    pub provenance: String,
    /// The hash of the normalised recipe, for store entries.
    pub recipe: Option<String>,
    /// The downloads the entry was built from.
    pub fetches: Vec<FetchRecord>,
    /// The version a moving pin or a range resolved to, as listed.
    pub listed: Option<String>,
    /// The version as its upstream publishes it, where it differs.
    pub raw: Option<String>,
    /// What the download weighs, in bytes.
    pub size: Option<u64>,
    /// Values a recipe looked up for this version.
    pub resolved: Vec<(String, String)>,
}

/// The lock file's content.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    entries: BTreeMap<(String, String), LockEntry>,
}

impl LockFile {
    /// A lock holding `entries`; a later entry of one tool and
    /// platform replaces an earlier one.
    pub fn from_entries(entries: impl IntoIterator<Item = LockEntry>) -> Self {
        let mut lock = Self::default();
        for entry in entries {
            lock.insert(entry);
        }
        lock
    }

    /// The lock as text, entries sorted by tool then platform.
    pub fn render(&self) -> String {
        let mut out = String::from(
            "// Local tool lock: what this host resolved. Not committed; the map holds the pins.\n",
        );
        out.push_str("lock {\n");
        for entry in self.entries.values() {
            let _ = write!(
                out,
                "    tool {} platform={} version={}",
                kdl::quote(&entry.tool),
                kdl::quote(&entry.platform),
                kdl::quote(&entry.version)
            );
            if let Some(pin) = &entry.pin {
                let _ = write!(out, " pin={}", kdl::quote(pin));
            }
            let _ = write!(out, " provenance={}", kdl::quote(&entry.provenance));
            if let Some(recipe) = &entry.recipe {
                let _ = write!(out, " recipe={}", kdl::quote(recipe));
            }
            if let Some(listed) = &entry.listed {
                let _ = write!(out, " listed={}", kdl::quote(listed));
            }
            if let Some(raw) = &entry.raw {
                let _ = write!(out, " raw={}", kdl::quote(raw));
            }
            if let Some(size) = entry.size {
                let _ = write!(out, " size={size}");
            }
            if entry.fetches.is_empty() && entry.resolved.is_empty() {
                out.push('\n');
                continue;
            }
            out.push_str(" {\n");
            for (name, value) in &entry.resolved {
                let _ = writeln!(
                    out,
                    "        value {} {}",
                    kdl::quote(name),
                    kdl::quote(value)
                );
            }
            for fetch in &entry.fetches {
                let _ = write!(out, "        fetch {}", kdl::quote(&fetch.url));
                if fetch.from != fetch.url {
                    let _ = write!(out, " from={}", kdl::quote(&fetch.from));
                }
                let _ = writeln!(
                    out,
                    " digest={} origin={} bytes={}",
                    kdl::quote(&fetch.digest),
                    fetch.origin.name(),
                    fetch.bytes
                );
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n");
        out
    }

    /// The entry of `tool` on `platform`.
    pub fn get(&self, tool: &str, platform: &str) -> Option<&LockEntry> {
        self.entries.get(&(tool.to_owned(), platform.to_owned()))
    }

    /// Every entry, sorted by tool then platform.
    pub fn entries(&self) -> impl Iterator<Item = &LockEntry> {
        self.entries.values()
    }

    pub(crate) fn insert(&mut self, entry: LockEntry) {
        self.entries
            .insert((entry.tool.clone(), entry.platform.clone()), entry);
    }
}
