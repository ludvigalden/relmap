//! The local tool lock: what this host resolved, per tool and platform.
//!
//! The file is KDL of one fixed shape, never committed:
//!
//! ```kdl
//! tool "core.taplo" platform="linux-x64-gnu" version="0.10.0" pin="0.10.0" provenance="store:5f0c…" recipe="9a41…" {
//!     fetch "https://upstream/asset.gz" from="https://mirror/asset.gz" digest="blake3:…" origin="tofu" bytes=4521984
//! }
//! tool "core.node" platform="linux-x64-gnu" version="22.1.0" provenance="host:/usr/bin/node"
//! ```
//!
//! - `version` is the resolved version (for a moving pin such as
//!   `stable`, what it resolved to); `pin` is the pin as declared and is
//!   absent for an unpinned tool.
//! - `provenance` is `host:<path>`, `env:<VAR>` or `store:<key>`.
//! - `recipe` is the hash of the normalised recipe (store entries only).
//! - each `fetch` names the upstream URL, the URL actually fetched
//!   (`from`, written only when a mirror rule made it differ), the
//!   digest with its algorithm, and the digest's origin: `pinned`,
//!   `upstream`, `tofu`.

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
}

impl Origin {
    /// The lock's spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Upstream => "upstream",
            Self::Tofu => "tofu",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Pinned, Self::Upstream, Self::Tofu]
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
}

/// The lock file's content.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    entries: BTreeMap<(String, String), LockEntry>,
}

impl LockFile {
    /// Reads the lock's text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        for node in kdl::parse(text)? {
            if node.name != "tool" {
                return Err(format!("unknown node `{}`", node.name));
            }
            let need = |key: &str| {
                node.prop_text(key)
                    .ok_or_else(|| format!("a `tool` node lacks `{key}`"))
            };
            let tool = node.arg(0).ok_or("a `tool` node lacks its name")?;
            let mut fetches = Vec::new();
            for fetch in &node.children {
                if fetch.name != "fetch" {
                    return Err(format!("unknown node `{}` in `tool`", fetch.name));
                }
                let prop = |key: &str| {
                    fetch
                        .prop_text(key)
                        .ok_or_else(|| format!("a `fetch` node lacks `{key}`"))
                };
                let url = fetch.arg(0).ok_or("a `fetch` node lacks its URL")?;
                let origin = prop("origin")?;
                fetches.push(FetchRecord {
                    from: fetch.prop_text("from").unwrap_or_else(|| url.clone()),
                    url,
                    digest: prop("digest")?,
                    origin: Origin::from_name(&origin)
                        .ok_or_else(|| format!("unknown origin `{origin}`"))?,
                    bytes: prop("bytes")?
                        .parse()
                        .map_err(|_| "`bytes` is not a size")?,
                });
            }
            let entry = LockEntry {
                platform: need("platform")?,
                version: need("version")?,
                pin: node.prop_text("pin"),
                provenance: need("provenance")?,
                recipe: node.prop_text("recipe"),
                fetches,
                tool,
            };
            entries.insert((entry.tool.clone(), entry.platform.clone()), entry);
        }
        Ok(Self { entries })
    }

    /// The lock as text, entries sorted by tool then platform.
    pub fn render(&self) -> String {
        let mut out = String::from(
            "// Local tool lock: what this host resolved. Not committed; the map holds the pins.\n",
        );
        for entry in self.entries.values() {
            let _ = write!(
                out,
                "tool {} platform={} version={}",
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
            if entry.fetches.is_empty() {
                out.push('\n');
                continue;
            }
            out.push_str(" {\n");
            for fetch in &entry.fetches {
                let _ = write!(out, "    fetch {}", kdl::quote(&fetch.url));
                if fetch.from != fetch.url {
                    let _ = write!(out, " from={}", kdl::quote(&fetch.from));
                }
                let _ = writeln!(
                    out,
                    " digest={} origin={} bytes={}",
                    kdl::quote(&fetch.digest),
                    kdl::quote(fetch.origin.name()),
                    fetch.bytes
                );
            }
            out.push_str("}\n");
        }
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
