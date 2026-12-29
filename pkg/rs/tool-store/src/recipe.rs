//! The recipe provider: normalising a recipe, keying its entry, and
//! building the entry under its lock.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use crate::decl::{
    DigestFormat, Provide, Recipe, Resolve, ResolveMethod, Run, SignatureKind, Step, ToolDecl,
    UnpackKind,
};
use crate::lock::Origin;
use crate::pin::{self, Pin};
use crate::store::{Draft, Facts, Fail, Store, join_path, safe};
use crate::template::Template;
use crate::{
    Failure, FetchRecord, Provenance, Resolved, github, hash, proc, sys, values, versions,
};

/// Names the entry key's schema; changing what a key covers changes it.
const SCHEMA: &str = "relmap tool store v1";

/// The default download command.
const FETCHER: &[&str] = &[
    "curl",
    "--fail",
    "--silent",
    "--show-error",
    "--location",
    "--proto",
    "=https,file",
    "--proto-redir",
    "=https",
    "--connect-timeout",
    "30",
    "--retry",
    "2",
    "--output",
    "{out}",
    "{url}",
];

/// A published digest to check a download against, as planned.
#[derive(Clone, Debug)]
pub(crate) struct Sums {
    pub(crate) url: String,
    /// `sha256` or `sha512`.
    pub(crate) algorithm: &'static str,
    pub(crate) format: DigestFormat,
    /// list: the name of the line.
    pub(crate) name: String,
    pub(crate) column: Option<u32>,
    /// json: the path's segments.
    pub(crate) path: Vec<String>,
    pub(crate) sri: bool,
}

/// A signature to check a download with, as planned.
#[derive(Clone, Debug)]
pub(crate) struct Sig {
    pub(crate) kind: SignatureKind,
    pub(crate) url: String,
    pub(crate) key: Option<String>,
    pub(crate) keyring: Option<PathBuf>,
    pub(crate) keyring_text: Option<String>,
}

/// A step with everything known before the build substituted.
enum NStep {
    Fetch {
        url: String,
        pinned: Option<String>,
        /// The pinned digest came from a resolve step.
        looked_up: bool,
        sums: Option<Sums>,
        signature: Option<Sig>,
        /// The exact size the declaration writes for this platform.
        bytes: Option<u64>,
    },
    Unpack {
        kind: UnpackKind,
        name: Option<String>,
        strip: u32,
        strip_prefix: Option<String>,
    },
    Run {
        argv: Vec<Template>,
        env: Vec<(String, Template)>,
        cwd: Template,
        network: bool,
    },
}

/// An executable of a plan.
#[derive(Clone, Debug)]
struct PlanBin {
    name: String,
    /// The path, or with `glob` the pattern, relative to the prefix.
    path: String,
    glob: bool,
    /// The tool whose executable runs the file.
    via: Option<String>,
}

/// Where relmap puts the links and launchers it writes into an entry.
const LAUNCHERS: &str = ".relmap-bin";

/// A recipe ready to look up or build.
struct Plan {
    steps: Vec<NStep>,
    bins: Vec<PlanBin>,
    relocatable: bool,
    version: Option<String>,
    moving: bool,
    recipe_hash: String,
    key: String,
    input_keyed: bool,
    requires: Vec<Arc<Resolved>>,
    notes: Vec<String>,
    /// What the resolve steps looked up.
    resolved: Vec<(String, String)>,
    /// The declared size.
    size: Option<u64>,
    /// The repository files the inputs select, and how they key it.
    input_files: std::collections::BTreeSet<String>,
    inputs: Option<crate::InputsKey>,
    /// The dep-info file the steps write, checked against the inputs.
    inputs_check: Option<Template>,
    /// A served entry: keyed by what it holds (see [`Store::plan`]).
    served: bool,
    /// A map's entry keyed by what it holds: its downloads' digests, its
    /// unpacking, its bins and its probe; no tool name and no address.
    content: bool,
    /// The key the entry had before map entries were keyed by what they
    /// hold: read too, so an entry installed then is still used.
    legacy: Option<String>,
    /// The content key needs a digest list that is neither kept nor
    /// recorded by the lock: read only when the entry is installed.
    pending: bool,
    /// The version as its upstream spells it, where that differs.
    raw: Option<String>,
    /// The bins and the probe, as the content key covers them.
    layout: Value,
    /// The recipe's task variables, bound but for the prefix, which
    /// stands as [`PREFIX_MARK`] until the entry's place is known.
    env: Vec<(String, String)>,
}

/// Where a recipe's task variable names `{prefix}`, until the entry's
/// place is known.
const PREFIX_MARK: &str = "\u{1}prefix\u{1}";

/// What a map's recipe is keyed by besides its steps.
struct ContentShape<'a> {
    tool: &'a str,
    version: Option<&'a str>,
    /// The bins and the probe: what installing writes into the entry
    /// and records in its mark beyond the downloads.
    layout: &'a Value,
    /// Whose lock record may give a published digest.
    recipe_hash: &'a str,
}

/// What keying a map's recipe by what it holds came to.
enum ContentKey {
    Keyed(String),
    /// A digest list must be read first.
    Pending,
    /// Not determined by digests known before the download (a file
    /// trusted on first use, a list that does not name it): keyed by
    /// the declaration, as before.
    Declared,
}

/// The completion marker of an entry.
#[derive(Clone)]
pub(crate) struct Meta {
    pub(crate) tool: String,
    pub(crate) version: Option<String>,
    pub(crate) resolved: Option<String>,
    pub(crate) platform: String,
    pub(crate) key: String,
    pub(crate) recipe: String,
    /// name, path relative to the prefix, BLAKE3 of the file.
    pub(crate) bins: Vec<(String, String, String)>,
    pub(crate) fetches: Vec<FetchRecord>,
    pub(crate) facts: Facts,
    pub(crate) bytes: u64,
    pub(crate) files: u64,
    pub(crate) seconds: f64,
    pub(crate) installed_at: u64,
    pub(crate) inputs: bool,
    /// A served entry: keyed by what it holds, every file marked.
    pub(crate) served: bool,
    /// A map's entry keyed by what it holds (its downloads' digests),
    /// every file marked; it is checked at a run as any map entry is.
    pub(crate) content: bool,
    /// The version as its upstream spells it, where that differs.
    pub(crate) raw: Option<String>,
    /// Keyed by what it holds: every regular file of the entry.
    pub(crate) tree: Vec<TreeFile>,
}

/// A regular file of an entry keyed by what it holds, as installed.
#[derive(Clone, Debug)]
pub(crate) struct TreeFile {
    /// Relative to the prefix, `/`-separated.
    pub(crate) path: String,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
    /// The inode and times it was installed with; absent in a mark
    /// written before they were recorded, which is then rehashed.
    pub(crate) stat: Option<sys::Stat>,
}

/// What a serve-time check of a served entry did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Verified {
    /// The paths rehashed in full.
    pub paths: u64,
    /// The files compared with the mark.
    pub files: u64,
    /// The bytes hashed.
    pub bytes: u64,
    /// The files not served whose size, inode, modification or change
    /// time moved, and that were rehashed for it.
    pub rehashed: u64,
    /// How long the check took.
    pub seconds: f64,
}

impl Meta {
    fn to_json(&self) -> Value {
        json!({
            "schema": SCHEMA,
            "tool": self.tool,
            "version": self.version,
            "resolved": self.resolved,
            "platform": self.platform,
            "key": self.key,
            "recipe": self.recipe,
            "bins": self.bins.iter().map(|(name, path, digest)| {
                json!({"name": name, "path": path, "blake3": digest})
            }).collect::<Vec<_>>(),
            "fetches": self.fetches.iter().map(|fetch| json!({
                "url": fetch.url,
                "from": fetch.from,
                "digest": fetch.digest,
                "origin": fetch.origin.name(),
                "bytes": fetch.bytes,
            })).collect::<Vec<_>>(),
            "facts": self.facts,
            "bytes": self.bytes,
            "files": self.files,
            "seconds": self.seconds,
            "installed_at": self.installed_at,
            "inputs": self.inputs,
            "served": self.served,
            "content": self.content,
            "raw": self.raw,
            "tree": self.tree.iter().map(|file| {
                let mut value = json!({"path": file.path, "bytes": file.bytes, "sha256": file.sha256});
                if let Some(stat) = file.stat {
                    value["inode"] = json!(stat.inode);
                    value["mtime_ns"] = json!(stat.mtime_ns);
                    value["ctime_ns"] = json!(stat.ctime_ns);
                }
                value
            }).collect::<Vec<_>>(),
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |value: &Value, key: &str| Some(value.get(key)?.as_str()?.to_owned());
        let optional = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        if value.get("schema")?.as_str()? != SCHEMA {
            return None;
        }
        let mut bins = Vec::new();
        for bin in value.get("bins")?.as_array()? {
            bins.push((text(bin, "name")?, text(bin, "path")?, text(bin, "blake3")?));
        }
        let mut fetches = Vec::new();
        for fetch in value.get("fetches")?.as_array()? {
            fetches.push(FetchRecord {
                url: text(fetch, "url")?,
                from: text(fetch, "from")?,
                digest: text(fetch, "digest")?,
                origin: match fetch.get("origin")?.as_str()? {
                    "pinned" => Origin::Pinned,
                    "upstream" => Origin::Upstream,
                    "tofu" => Origin::Tofu,
                    "signed" => Origin::Signed,
                    _ => return None,
                },
                bytes: fetch.get("bytes")?.as_u64()?,
            });
        }
        let mut facts = Facts::new();
        for (name, fact) in value.get("facts")?.as_object()? {
            facts.insert(name.clone(), fact.as_str()?.to_owned());
        }
        Some(Self {
            tool: text(value, "tool")?,
            version: optional("version"),
            resolved: optional("resolved"),
            platform: text(value, "platform")?,
            key: text(value, "key")?,
            recipe: text(value, "recipe")?,
            bins,
            fetches,
            facts,
            bytes: value.get("bytes")?.as_u64()?,
            files: value.get("files")?.as_u64()?,
            seconds: value.get("seconds")?.as_f64()?,
            installed_at: value.get("installed_at")?.as_u64()?,
            inputs: value.get("inputs")?.as_bool()?,
            served: value
                .get("served")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            content: value
                .get("content")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            raw: optional("raw"),
            tree: match value.get("tree").and_then(Value::as_array) {
                Some(files) => {
                    let mut tree = Vec::new();
                    for file in files {
                        let stat = (|| {
                            Some(sys::Stat {
                                inode: file.get("inode")?.as_u64()?,
                                mtime_ns: file.get("mtime_ns")?.as_i64()?,
                                ctime_ns: file.get("ctime_ns")?.as_i64()?,
                            })
                        })();
                        tree.push(TreeFile {
                            path: text(file, "path")?,
                            bytes: file.get("bytes")?.as_u64()?,
                            sha256: text(file, "sha256")?,
                            stat,
                        });
                    }
                    tree
                }
                None => Vec::new(),
            },
        })
    }

    /// Reads a marker; `None` when it is absent or not a marker.
    pub(crate) fn read(marker: &Path) -> Option<Self> {
        let text = fs::read_to_string(marker).ok()?;
        Self::from_json(&serde_json::from_str(&text).ok()?)
    }

    /// The execution-time integrity check: every declared executable
    /// still has the content the installer left. A served entry is held
    /// to [`Meta::check`].
    pub(crate) fn intact(&self, prefix: &Path) -> bool {
        if self.served {
            return self.check(prefix, false).is_some();
        }
        self.bins.iter().all(|(_, path, digest)| {
            fs::canonicalize(prefix.join(path))
                .and_then(|real| hash::blake3_file(&real))
                .is_ok_and(|found| &found == digest)
        })
    }
}

impl Meta {
    /// The serve-time check of a served entry: each executable rehashed
    /// in full and compared with the mark by size and SHA-256; every
    /// other file compared by size, inode, modification and change time,
    /// and rehashed in full when any of them moved (`full`: every file
    /// rehashed); no file missing or added. `None` when anything differs.
    pub(crate) fn check(&self, prefix: &Path, full: bool) -> Option<Verified> {
        let started = Instant::now();
        let mut verified = Verified::default();
        let mut found = std::collections::BTreeSet::new();
        walk_files(prefix, prefix, &mut found);
        // Links relmap put in the entry name a file the tree holds.
        found.retain(|path| {
            fs::symlink_metadata(prefix.join(path)).is_ok_and(|meta| meta.file_type().is_file())
        });
        let marked: std::collections::BTreeSet<&str> =
            self.tree.iter().map(|file| file.path.as_str()).collect();
        if found.len() != marked.len() || found.iter().any(|path| !marked.contains(path.as_str())) {
            return None;
        }
        let root = fs::canonicalize(prefix).ok()?;
        let served: std::collections::BTreeSet<String> = self
            .bins
            .iter()
            .filter_map(|(_, path, _)| {
                let real = fs::canonicalize(prefix.join(path)).ok()?;
                Some(
                    real.strip_prefix(&root)
                        .ok()?
                        .to_string_lossy()
                        .replace('\\', "/"),
                )
            })
            .collect();
        if served.len() != self.bins.len() {
            return None;
        }
        for file in &self.tree {
            let path = prefix.join(&file.path);
            let meta = fs::symlink_metadata(&path).ok()?;
            if meta.len() != file.bytes {
                return None;
            }
            verified.files += 1;
            let handed_out = served.contains(&file.path);
            // A mark without the times is rehashed, as is a file whose
            // metadata moved: the bytes decide, never the times alone.
            let moved = file.stat.is_none() || sys::stat(&meta) != file.stat;
            if full || handed_out || moved {
                let (hex, read) = hash::sha256_file(&path).ok()?;
                if hex != file.sha256 || read != file.bytes {
                    return None;
                }
                verified.paths += u64::from(handed_out);
                verified.rehashed += u64::from(moved && !handed_out);
                verified.bytes += read;
            }
        }
        verified.seconds = (started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
        Some(verified)
    }

    /// The SHA-256 the mark records for the file at `path` of the
    /// entry, relative to the prefix, through links relmap put there.
    pub(crate) fn sha256_of(&self, prefix: &Path, path: &str) -> Option<String> {
        let root = fs::canonicalize(prefix).ok()?;
        let real = fs::canonicalize(prefix.join(path)).ok()?;
        let relative = real
            .strip_prefix(&root)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        self.tree
            .iter()
            .find(|file| file.path == relative)
            .map(|file| file.sha256.clone())
    }
}

/// The prerequisites a Makefile-style dep-info file names: every word
/// after a rule's colon, a backslash-newline continuing the line, `\ `
/// an escaped space. Lines without a colon, and comments, add nothing.
pub(crate) fn depfile_deps(text: &str) -> Vec<String> {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut deps = Vec::new();
    for line in joined.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // The rule's colon is the first one followed by white space or
        // the end of the line, so a Windows drive letter stays.
        let Some(colon) = line
            .char_indices()
            .find(|&(at, c)| {
                c == ':'
                    && line[at + 1..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace)
            })
            .map(|(at, _)| at)
        else {
            continue;
        };
        let mut word = String::new();
        let mut chars = line[colon + 1..].chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&' ') => {
                    word.push(' ');
                    chars.next();
                }
                c if c.is_whitespace() => {
                    if !word.is_empty() {
                        deps.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        if !word.is_empty() {
            deps.push(word);
        }
    }
    deps
}

fn install_failed(cause: impl Into<String>) -> Fail {
    Fail::hard(Failure::InstallFailed, cause)
}

fn io_failed(what: &str, error: std::io::Error) -> Fail {
    install_failed(format!("{what}: {error}"))
}

/// A relative path with no way out of the directory it is joined to.
fn contained(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// Applies the first mirror rule that matches.
pub(crate) fn mirrored(store: &Store, url: &str) -> String {
    for rule in &store.opts.mirrors {
        if rule.from.contains("://") {
            if let Some(rest) = url.strip_prefix(&rule.from) {
                return format!("{}{rest}", rule.to);
            }
        } else if let Some((scheme, rest)) = url.split_once("://") {
            let (host, path) = match rest.find('/') {
                Some(at) => rest.split_at(at),
                None => (rest, ""),
            };
            if host == rule.from {
                let to = rule.to.trim_end_matches('/');
                return if to.contains("://") {
                    format!("{to}{path}")
                } else {
                    format!("{scheme}://{to}{path}")
                };
            }
        }
    }
    url.to_owned()
}

/// The name a URL's file is saved under.
pub(crate) fn file_name(url: &str) -> String {
    url.rsplit('/')
        .next()
        .map(|name| name.split(['?', '#']).next().unwrap_or(name))
        .filter(|name| contained(name))
        .unwrap_or("download")
        .to_owned()
}

fn is_hex(word: &str, len: usize) -> bool {
    word.len() == len && word.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A digest written as `ALGORITHM-BASE64`, in hexadecimal.
fn sri_hex(text: &str, algorithm: &str) -> Option<String> {
    let (named, encoded) = text.trim().split_once('-')?;
    if named != algorithm {
        return None;
    }
    Some(hash::hex(&hash::base64(encoded)?))
}

/// The digest a published sums document gives for a file.
///
/// - single: the first word of the document that is a digest.
/// - list: the line naming the file (`<hex>  <name>`, `<hex> *<name>`,
///   `SHA256 (<name>) = <hex>`, or with `column` the given word of the
///   line holding the name as a word); a document of one digest and no
///   name is read as single.
/// - json: the text at the path, hexadecimal or `ALGORITHM-BASE64`.
pub(crate) fn digest_in(text: &str, sums: &Sums) -> Option<String> {
    let len = if sums.algorithm == "sha512" { 128 } else { 64 };
    let decode = |word: &str| -> Option<String> {
        if sums.sri {
            sri_hex(word, sums.algorithm)
        } else {
            is_hex(word, len).then(|| word.to_ascii_lowercase())
        }
    };
    match sums.format {
        DigestFormat::Json => {
            let document: Value = serde_json::from_str(text).ok()?;
            let found = values::eval(&document, &sums.path);
            decode(&values::text(found.first()?))
        }
        DigestFormat::Single => text.split_whitespace().find_map(decode),
        DigestFormat::List => {
            let name = sums.name.as_str();
            let names = |word: &str| {
                let word = word.trim_start_matches('*');
                word == name || word.ends_with(&format!("/{name}"))
            };
            let mut all = Vec::new();
            for line in text.lines() {
                let line = line.trim();
                let upper = sums.algorithm.to_ascii_uppercase();
                if let Some(rest) = line.strip_prefix(&format!("{upper} (")) {
                    if let Some((file, digest)) = rest.split_once(") = ")
                        && names(file)
                    {
                        return decode(digest.trim());
                    }
                    continue;
                }
                let words: Vec<&str> = line.split_whitespace().collect();
                if let Some(column) = sums.column {
                    if words.iter().any(|word| names(word))
                        && let Some(word) = words.get(column as usize - 1)
                    {
                        return decode(word);
                    }
                    continue;
                }
                let Some(digest) = words.iter().find_map(|word| decode(word)) else {
                    continue;
                };
                if words.iter().any(|word| names(word)) {
                    return Some(digest);
                }
                if words.len() == 1 {
                    all.push(digest);
                }
            }
            match all.as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            }
        }
    }
}

/// The spellings a URL is bound with.
#[derive(Clone, Copy)]
struct Spell<'a> {
    os: &'a [(String, String)],
    arch: &'a [(String, String)],
    triple: &'a [(String, String)],
    libc: &'a [(String, String)],
}

/// The options a run step names, as `{option.NAME}`.
pub(crate) fn run_options(run: &Run) -> Vec<String> {
    let mut names: Vec<String> = run
        .argv
        .iter()
        .chain(run.env.iter().map(|(_, value)| value))
        .chain(run.cwd.iter())
        .filter_map(|text| Template::parse(text).ok())
        .flat_map(|template| {
            template
                .vars()
                .filter_map(|name| name.strip_prefix("option."))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

impl Store {
    /// The options given (`options`) that a recipe of the tool runs a
    /// step for: where there is one, the tool comes from that recipe
    /// alone, as an entry the lock does not record.
    pub(crate) fn recipe_options(
        &self,
        decl: &ToolDecl,
        options: &BTreeMap<String, String>,
    ) -> Vec<String> {
        let mut names: Vec<String> = decl
            .provides
            .iter()
            .filter_map(|provide| match provide {
                Provide::Recipe(recipe) => Some(recipe),
                _ => None,
            })
            .flat_map(|recipe| &recipe.steps)
            .filter_map(|step| match step {
                Step::Run(run) => Some(run_options(run)),
                _ => None,
            })
            .filter(|named| {
                !named.is_empty() && named.iter().all(|name| options.contains_key(name))
            })
            .flatten()
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Whether a provider's condition holds for `version` on this
    /// platform; conditions are joined by ` and `.
    pub(crate) fn holds(&self, when: &str, version: Option<&str>) -> Result<bool, String> {
        for condition in when.split(" and ") {
            let condition = condition.trim();
            let (negated, condition) = match condition.strip_prefix("not ") {
                Some(rest) => (true, rest.trim()),
                None => (false, condition),
            };
            let (what, value) = condition
                .split_once(' ')
                .ok_or_else(|| format!("`{condition}` is not a condition"))?;
            let value = value.trim();
            // `os macos >= 15`, `libc gnu >= 2.39`: the name, and the
            // host's version of it compared, where one is given.
            let named = |name: &str, have: Option<&str>| -> Result<bool, String> {
                let (written, bound) = match value.split_once(' ') {
                    Some((written, bound)) => (written, Some(bound.trim())),
                    None => (value, None),
                };
                if written != name {
                    return Ok(false);
                }
                match (bound, have) {
                    (None, _) => Ok(true),
                    (Some(_), None) => Ok(false),
                    (Some(bound), Some(have)) => compare(have, bound, condition),
                }
            };
            let held = match what {
                "cpu" => self.cpu_features().contains(&value.to_ascii_lowercase()),
                "os" => named(self.platform.os_name(), self.macos_version())?,
                "arch" => self.platform.arch_name() == value,
                "libc" => match self.platform.libc_name() {
                    Some(libc) => named(libc, self.libc_version())?,
                    None => false,
                },
                "distro" => self
                    .distro
                    .as_ref()
                    .is_some_and(|distro| distro.full() == value || distro.id == value),
                "file" => self.repo.join(value).exists(),
                "version" => {
                    let Some(version) = version else {
                        return Ok(false);
                    };
                    compare(version, value, condition)?
                }
                other => return Err(format!("`{other}` is not a condition")),
            };
            if held == negated {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Normalises the recipe and derives its key. `known` are the values
    /// the lock recorded for this version; resolve steps look up the
    /// rest.
    fn plan(
        &self,
        decl: &ToolDecl,
        recipe: &Recipe,
        pin: Option<&Pin>,
        known: &[(String, String)],
        options: &BTreeMap<String, String>,
    ) -> Result<Plan, Fail> {
        let declaration = |cause: String| Fail::hard(Failure::Declaration, cause);
        if let Some(refused) = &recipe.refused {
            return Err(declaration(refused.clone()));
        }
        // A served tool is fetched and unpacked, nothing else: the same
        // bytes for every caller.
        let served = self.served(decl);
        if served {
            let refused = if recipe.steps.iter().any(|step| matches!(step, Step::Run(_))) {
                Some("runs a step")
            } else if !recipe.requires.is_empty() {
                Some("requires a tool")
            } else if !recipe.inputs.is_empty() || recipe.inputs_check.is_some() {
                Some("is keyed by repository files")
            } else if recipe.bins.iter().any(|bin| bin.via.is_some()) {
                Some("runs a bin through another tool")
            } else {
                None
            };
            if let Some(refused) = refused {
                return Err(declaration(format!(
                    "a served tool's recipe {refused}; it may only fetch and unpack"
                )));
            }
        }
        let version = pin.map(|pin| pin.value.clone());
        let raw = pin
            .and_then(|pin| pin.raw.clone())
            .or_else(|| version.clone());
        let parts = version.as_deref().map(versions::Parts::parse);
        let platform = self.platform;
        let resolved: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
        // `{os}`, `{arch}`, `{triple}` and `{libc}` go through the
        // spelling maps; an os or arch map without the host's entry
        // means the upstream has no such variant.
        let spell = |map: &[(String, String)], canonical: &str, what: &str| {
            if map.is_empty() {
                return Ok(canonical.to_owned());
            }
            map.iter()
                .find(|(name, _)| name == canonical)
                .map(|(_, spelling)| spelling.clone())
                .ok_or_else(|| format!("the recipe has no {what} variant for {canonical}"))
        };
        let bind = |text: &str,
                    spelling: Spell<'_>,
                    extra: &dyn Fn(&str) -> Option<String>,
                    deferred: bool|
         -> Result<Template, Fail> {
            let missing = RefCell::new(None);
            let lookup = |name: &str| -> Option<String> {
                if let Some(value) = extra(name) {
                    return Some(value);
                }
                let spelled = match name {
                    "version" => return version.clone(),
                    "version.raw" => return raw.clone(),
                    "version.major" | "version.minor" | "version.patch" => {
                        let index = ["version.major", "version.minor", "version.patch"]
                            .iter()
                            .position(|known| *known == name)?;
                        return parts.as_ref().map(|parts| parts.number(index).to_string());
                    }
                    "version.pre" => return parts.as_ref().map(|parts| parts.pre.clone()),
                    "version.build" => return parts.as_ref().map(|parts| parts.build.clone()),
                    "platform" => return Some(platform.id()),
                    "host.distro"
                    | "host.distro.id"
                    | "host.distro.version"
                    | "host.distro.compact" => match &self.distro {
                        Some(distro) => {
                            return Some(match name {
                                "host.distro" => distro.full(),
                                "host.distro.id" => distro.id.clone(),
                                "host.distro.version" => distro.version.clone(),
                                _ => distro.compact(),
                            });
                        }
                        None => Err("the host names no distribution in its os-release".to_owned()),
                    },
                    // A fetch may name a file of the repository; a step
                    // that runs binds it when it runs.
                    "repo" if !deferred => {
                        return Some(self.repo.to_string_lossy().into_owned());
                    }
                    "os" => spell(spelling.os, platform.os_name(), "operating-system"),
                    "arch" => spell(spelling.arch, platform.arch_name(), "architecture"),
                    "triple" => {
                        let keys = [platform.id(), platform.os_arch()];
                        let written = keys
                            .iter()
                            .find_map(|key| {
                                spelling.triple.iter().find(|(name, _)| {
                                    name == key
                                        || platform.libc_name() == Some("gnu")
                                            && *name == format!("{key}-gnu")
                                })
                            })
                            .map_or_else(|| platform.triple(), |(_, value)| value.clone());
                        // A spelling may name the C library it is built for.
                        if written.contains("{libc}") {
                            match platform.libc_name() {
                                Some(libc) => spell(spelling.libc, libc, "C library")
                                    .map(|libc| written.replace("{libc}", &libc)),
                                None => Ok(written.replace("{libc}", "")),
                            }
                        } else {
                            Ok(written)
                        }
                    }
                    "libc" => match platform.libc_name() {
                        Some(libc) => spell(spelling.libc, libc, "C library"),
                        None => Err(format!("{{libc}} names nothing on {}", platform.os_name())),
                    },
                    _ => {
                        let name = name.strip_prefix("resolved.")?;
                        return resolved
                            .borrow()
                            .iter()
                            .find(|(known, _)| known == name)
                            .map(|(_, value)| value.clone());
                    }
                };
                match spelled {
                    Ok(value) => Some(value),
                    Err(cause) => {
                        missing.replace(Some(cause));
                        None
                    }
                }
            };
            let template = Template::parse(text).map_err(declaration)?.bind(&lookup);
            if let Some(cause) = missing.take() {
                return Err(Fail::soft(Failure::Missing, cause));
            }
            for name in template.vars() {
                let late = matches!(name, "prefix" | "work" | "repo") || name.starts_with("tool.");
                if name.starts_with("version") && version.is_none() {
                    return Err(declaration(format!(
                        "the recipe uses {{{name}}} and the tool has no pin"
                    )));
                }
                if !(deferred && late) {
                    return Err(declaration(format!(
                        "`{text}`: unknown placeholder `{{{name}}}`"
                    )));
                }
            }
            Ok(template)
        };
        let none = |_: &str| None;
        let plain = |template: Template| template.canonical().replace("{{", "{").replace("}}", "}");
        let recipe_spelling = Spell {
            os: &recipe.os,
            arch: &recipe.arch,
            triple: &[],
            libc: &[],
        };

        let mut steps = Vec::new();
        let mut canon = Vec::new();
        for step in &recipe.steps {
            match step {
                Step::Resolve(resolve) => {
                    let url = plain(bind(&resolve.url, recipe_spelling, &none, false)?);
                    let mut names: Vec<&str> = resolve
                        .values
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .collect();
                    let mut captured: Vec<String> = Vec::new();
                    if let Some(pattern) = &resolve.pattern {
                        let regex = regex::Regex::new(pattern)
                            .map_err(|e| declaration(format!("resolve match: {e}")))?;
                        let groups: Vec<String> =
                            regex.capture_names().flatten().map(str::to_owned).collect();
                        captured = groups;
                    }
                    names.extend(captured.iter().map(String::as_str));
                    let recorded: Vec<(String, String)> = names
                        .iter()
                        .filter_map(|name| known.iter().find(|(known, _)| known == name).cloned())
                        .collect();
                    // A local document, such as a pin file of the repository,
                    // is read each time: an edit to it is never hidden by
                    // what the lock recorded.
                    let local = url.starts_with("file://");
                    let found = if !local && !names.is_empty() && recorded.len() == names.len() {
                        recorded
                    } else {
                        self.resolve_values(&decl.name, resolve, &url, &|name: &str| {
                            bind(&format!("{{{name}}}"), recipe_spelling, &none, false)
                                .ok()
                                .map(plain)
                        })?
                    };
                    canon.push(json!(["resolve", url, found]));
                    resolved.borrow_mut().extend(found);
                }
                Step::Fetch(fetch) => {
                    let spelling = Spell {
                        os: if fetch.os.is_empty() {
                            &recipe.os
                        } else {
                            &fetch.os
                        },
                        arch: if fetch.arch.is_empty() {
                            &recipe.arch
                        } else {
                            &fetch.arch
                        },
                        triple: &fetch.triple,
                        libc: &fetch.libc,
                    };
                    let template = if fetch.urls.is_empty() {
                        fetch.url.clone()
                    } else {
                        match fetch.urls.iter().find(|(os, _)| os == platform.os_name()) {
                            Some((_, url)) => url.clone(),
                            None => {
                                return Err(Fail::soft(
                                    Failure::Missing,
                                    format!(
                                        "the recipe has no download for {}",
                                        platform.os_name()
                                    ),
                                ));
                            }
                        }
                    };
                    let url = plain(bind(&template, spelling, &none, false)?);
                    let file = file_name(&url);
                    let with_url = |name: &str| match name {
                        "url" => Some(url.clone()),
                        "file" => Some(file.clone()),
                        _ => None,
                    };
                    let written = [Some(platform.id()), Some(platform.os_arch()), None]
                        .iter()
                        .find_map(|want| {
                            fetch.sha256.iter().find(|digest| &digest.platform == want)
                        })
                        .map(|digest| digest.hex.clone());
                    // A digest a resolve step looked up is the upstream's.
                    let (pinned, looked_up) = match written {
                        Some(text) if text.contains('{') => {
                            let hex = plain(bind(&text, spelling, &none, false)?);
                            (Some(hex.to_ascii_lowercase()), true)
                        }
                        other => (other.map(|hex| hex.to_ascii_lowercase()), false),
                    };
                    if let Some(hex) = &pinned
                        && !is_hex(hex, 64)
                    {
                        return Err(declaration(format!("`{hex}` is not a SHA-256")));
                    }
                    let bytes = [Some(platform.id()), Some(platform.os_arch()), None]
                        .iter()
                        .find_map(|want| {
                            fetch.bytes.iter().find(|written| &written.platform == want)
                        })
                        .map(|written| written.bytes);
                    let source = match (&fetch.sha256_from, &fetch.sha512_from) {
                        (Some(_), Some(_)) => {
                            return Err(declaration(
                                "a fetch names both sha256-from and sha512-from".to_owned(),
                            ));
                        }
                        (Some(from), None) => Some(("sha256", from)),
                        (None, Some(from)) => Some(("sha512", from)),
                        (None, None) => None,
                    };
                    let sums = match source {
                        Some((algorithm, from)) => {
                            let name = match &from.name {
                                Some(name) => plain(bind(name, spelling, &with_url, false)?),
                                None => file.clone(),
                            };
                            let path = match &from.path {
                                Some(path) => values::bound(path, &|name: &str| {
                                    bind(&format!("{{{name}}}"), spelling, &with_url, false)
                                        .ok()
                                        .map(plain)
                                })
                                .map_err(declaration)?,
                                None => Vec::new(),
                            };
                            if from.format == DigestFormat::Json && path.is_empty() {
                                return Err(declaration(
                                    "a digest read from JSON needs path=".to_owned(),
                                ));
                            }
                            Some(Sums {
                                url: plain(bind(&from.url, spelling, &with_url, false)?),
                                algorithm,
                                format: from.format,
                                name,
                                column: from.column,
                                path,
                                sri: from.sri,
                            })
                        }
                        None => None,
                    };
                    let signature = match &fetch.signature {
                        Some(signature) => Some(Sig {
                            kind: signature.kind,
                            url: plain(bind(&signature.url, spelling, &with_url, false)?),
                            key: signature.key.clone(),
                            keyring: signature.keyring.as_ref().map(|path| self.repo.join(path)),
                            keyring_text: signature.keyring_text.clone(),
                        }),
                        None => None,
                    };
                    if bytes.is_some() {
                        canon.push(json!(["bytes", bytes]));
                    }
                    canon.push(json!([
                        "fetch",
                        url,
                        pinned,
                        sums.as_ref().map(|sums| json!([
                            sums.url,
                            sums.algorithm,
                            format!("{:?}", sums.format),
                            sums.name,
                            sums.column,
                            sums.path,
                            sums.sri
                        ])),
                        signature.as_ref().map(|sig| json!([
                            format!("{:?}", sig.kind),
                            sig.url,
                            sig.key,
                            sig.keyring_text
                                .as_ref()
                                .map(|text| hash::blake3_text(text))
                        ])),
                    ]));
                    steps.push(NStep::Fetch {
                        url,
                        pinned,
                        looked_up,
                        sums,
                        signature,
                        bytes,
                    });
                }
                Step::Unpack(unpack) => {
                    let inside = |what: &str,
                                  text: &Option<String>|
                     -> Result<Option<String>, Fail> {
                        match text {
                            Some(text) => {
                                let value = plain(bind(text, recipe_spelling, &none, false)?);
                                let value = value.trim_end_matches('/').to_owned();
                                if !contained(&value) {
                                    return Err(declaration(format!(
                                        "unpack {what}=`{value}` must stay inside the archive and the prefix"
                                    )));
                                }
                                Ok(Some(value))
                            }
                            None => Ok(None),
                        }
                    };
                    let name = inside("as", &unpack.name)?;
                    let strip_prefix = inside("strip-prefix", &unpack.strip_prefix)?;
                    canon.push(json!([
                        "unpack",
                        unpack.kind.name(),
                        name,
                        unpack.strip,
                        strip_prefix
                    ]));
                    steps.push(NStep::Unpack {
                        kind: unpack.kind,
                        name,
                        strip: unpack.strip,
                        strip_prefix,
                    });
                }
                Step::Run(run) => {
                    if run.argv.is_empty() {
                        return Err(declaration("a run step has no command".to_owned()));
                    }
                    // A step that names an option not given is not run,
                    // and keys nothing; one given is bound here, so its
                    // value keys the entry.
                    if run_options(run)
                        .iter()
                        .any(|name| !options.contains_key(name))
                    {
                        continue;
                    }
                    let given = |name: &str| {
                        name.strip_prefix("option.")
                            .and_then(|option| options.get(option).cloned())
                    };
                    let late = |text: &str| bind(text, recipe_spelling, &given, true);
                    let argv = run
                        .argv
                        .iter()
                        .map(|arg| late(arg))
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut env = Vec::new();
                    for (key, value) in &run.env {
                        env.push((key.clone(), late(value)?));
                    }
                    let cwd = late(run.cwd.as_deref().unwrap_or("{work}"))?;
                    canon.push(json!([
                        "run",
                        argv.iter().map(Template::canonical).collect::<Vec<_>>(),
                        env.iter()
                            .map(|(key, value)| json!([key, value.canonical()]))
                            .collect::<Vec<_>>(),
                        cwd.canonical(),
                        run.network,
                    ]));
                    steps.push(NStep::Run {
                        argv,
                        env,
                        cwd,
                        network: run.network,
                    });
                }
            }
        }
        let at_prefix = |name: &str| (name == "prefix").then(|| PREFIX_MARK.to_owned());
        let mut env = Vec::new();
        for (name, value) in &recipe.env {
            env.push((
                name.clone(),
                plain(bind(value, recipe_spelling, &at_prefix, false)?),
            ));
        }
        let mut bins = Vec::new();
        let mut wanted: Vec<String> = recipe.requires.clone();
        for bin in &recipe.bins {
            let path = plain(bind(&bin.path, recipe_spelling, &none, false)?);
            if !contained(&path) {
                return Err(declaration(format!(
                    "bin {} `{path}` must be a path inside the prefix",
                    bin.name
                )));
            }
            if !bin.glob
                && bin.via.is_none()
                && Path::new(&path).file_name().and_then(|name| name.to_str()) != Some(&bin.name)
            {
                return Err(declaration(format!(
                    "bin {} must be the file name of its path `{path}`",
                    bin.name
                )));
            }
            if let Some(via) = &bin.via
                && !wanted.contains(via)
            {
                wanted.push(via.clone());
            }
            bins.push(PlanBin {
                name: bin.name.clone(),
                path,
                glob: bin.glob,
                via: bin.via.clone(),
            });
        }
        if bins.is_empty() {
            return Err(declaration("the recipe declares no bin".to_owned()));
        }
        let canon_bins: Vec<Value> = bins
            .iter()
            .map(|bin| {
                if bin.glob || bin.via.is_some() {
                    json!([bin.name, bin.path, bin.glob, bin.via])
                } else {
                    json!([bin.name, bin.path])
                }
            })
            .collect();
        let inputs_check = recipe
            .inputs_check
            .as_deref()
            .map(Template::parse)
            .transpose()
            .map_err(|e| declaration(format!("inputs-check depfile: {e}")))?;
        // A recipe that checks what its build read is another recipe:
        // an entry built without the check is not taken for it.
        let normalised = match &inputs_check {
            Some(check) => json!([recipe.relocatable, canon, canon_bins, check.canonical()]),
            None => json!([recipe.relocatable, canon, canon_bins]),
        }
        .to_string();
        let recipe_hash = hash::blake3_text(&normalised);

        let mut requires = Vec::new();
        let mut required_versions = Vec::new();
        for name in &wanted {
            let resolved = self.resolve_with(name, options).map_err(|error| {
                Fail::soft(error.kind, format!("requires {name}: {}", error.cause))
                    .detail(error.detail)
            })?;
            required_versions.push(json!([name, resolved.version]));
            requires.push(resolved);
        }
        required_versions.sort_by_key(Value::to_string);

        let mut notes = Vec::new();
        let mut input_files = std::collections::BTreeSet::new();
        let inputs = if recipe.inputs.is_empty() {
            None
        } else {
            let listing = match &self.opts.files {
                Some(list) => Some(list(&recipe.inputs).map_err(declaration)?),
                None => None,
            };
            let listed = listing.as_ref().map(|listing| listing.files.as_slice());
            let (digest, files) =
                hash::inputs_hash(&self.repo, &recipe.inputs, listed).map_err(declaration)?;
            notes.push(format!(
                "{} input file(s) hashed, digest {digest}",
                files.len()
            ));
            let key = crate::InputsKey {
                files: files.len(),
                digest,
            };
            input_files = files;
            Some(key)
        };
        let identity = json!([
            SCHEMA,
            decl.name,
            version,
            platform.id(),
            recipe_hash,
            required_versions,
            inputs.as_ref().map(|key| key.digest.clone()),
        ]);
        let mut key = hash::blake3_text(&identity.to_string())[..32].to_owned();
        let (mut content, mut legacy, mut pending) = (false, None, false);
        let layout = json!([
            canon_bins,
            decl.version
                .as_ref()
                .map(|probe| json!([probe.argv, probe.pattern])),
            decl.env,
            decl.needs,
        ]);
        // A recipe that only fetches and unpacks holds what its downloads
        // hold: keyed by their digests, it is one entry for every
        // declaration of the same bytes laid out alike.
        let download_only = !steps.iter().any(|step| matches!(step, NStep::Run { .. }))
            && requires.is_empty()
            && inputs.is_none()
            && inputs_check.is_none()
            && bins.iter().all(|bin| bin.via.is_none());
        if served {
            key = self.served_key(&decl.name, version.as_deref(), &mut steps)?;
        } else if download_only
            && version.is_some()
            && !pin.is_some_and(Pin::moving)
            // What an earlier relmap installed, for a case to start from.
            && self.opts.fault.as_deref() != Some("declared-keys")
        {
            let shape = ContentShape {
                tool: &decl.name,
                version: version.as_deref(),
                layout: &layout,
                recipe_hash: &recipe_hash,
            };
            match self.content_key(&shape, &mut steps, false) {
                ContentKey::Keyed(found) => {
                    legacy = Some(std::mem::replace(&mut key, found));
                    content = true;
                }
                ContentKey::Pending => {
                    legacy = Some(key.clone());
                    pending = true;
                }
                ContentKey::Declared => {}
            }
        }
        let raw = raw.filter(|raw| Some(raw) != version.as_ref());
        Ok(Plan {
            steps,
            bins,
            relocatable: recipe.relocatable,
            moving: pin.is_some_and(Pin::moving),
            version,
            recipe_hash,
            key,
            input_keyed: inputs.is_some(),
            requires,
            notes,
            resolved: resolved.into_inner(),
            size: recipe.size,
            input_files,
            inputs,
            inputs_check,
            served,
            content,
            legacy,
            pending,
            raw,
            layout,
            env,
        })
    }

    /// The content key of a map's download-only recipe: platform,
    /// version, each download's digest and unpacking, the bins and probe.
    /// A published digest is the lock's, else the kept list's, else
    /// (`network`) the list, read now and kept.
    fn content_key(
        &self,
        shape: &ContentShape<'_>,
        steps: &mut [NStep],
        network: bool,
    ) -> ContentKey {
        let recorded: Vec<FetchRecord> = self
            .locked(shape.tool)
            .filter(|entry| entry.recipe.as_deref() == Some(shape.recipe_hash))
            .map(|entry| entry.fetches)
            .unwrap_or_default();
        let mut canon = Vec::new();
        for step in steps.iter_mut() {
            match step {
                NStep::Fetch {
                    url,
                    pinned,
                    looked_up,
                    sums,
                    signature,
                    bytes,
                } => match (pinned.as_ref(), sums.as_ref(), signature.as_ref()) {
                    (Some(hex), _, _) => canon.push(json!(["fetch", format!("sha256:{hex}")])),
                    (None, Some(published), _) => {
                        let algorithm = published.algorithm;
                        if let Some(record) = recorded.iter().find(|record| {
                            record.url == *url
                                && record.origin != Origin::Tofu
                                && record.digest.starts_with(&format!("{algorithm}:"))
                        }) {
                            canon.push(json!(["fetch", record.digest]));
                            continue;
                        }
                        let kept = self.kept_list(&published.url);
                        if !kept.is_file() && !network {
                            return ContentKey::Pending;
                        }
                        let Ok(hex) = self.published_digest(shape.tool, url, published) else {
                            return ContentKey::Declared;
                        };
                        if algorithm == "sha256" {
                            *pinned = Some(hex.clone());
                            *looked_up = true;
                        }
                        canon.push(json!(["fetch", format!("{algorithm}:{hex}")]));
                    }
                    (None, None, Some(sig)) => canon.push(json!([
                        "fetch-signed",
                        format!("{:?}", sig.kind),
                        sig.url,
                        sig.key,
                        sig.keyring_text
                            .as_ref()
                            .map(|text| hash::blake3_text(text)),
                        bytes
                    ])),
                    (None, None, None) => return ContentKey::Declared,
                },
                NStep::Unpack {
                    kind,
                    name,
                    strip,
                    strip_prefix,
                } => canon.push(json!(["unpack", kind.name(), name, strip, strip_prefix])),
                NStep::Run { .. } => return ContentKey::Declared,
            }
        }
        let identity = json!([
            SCHEMA,
            "content",
            self.platform.id(),
            shape.version,
            canon,
            shape.layout
        ]);
        ContentKey::Keyed(hash::blake3_text(&identity.to_string())[..32].to_owned())
    }

    /// The newest version in `range` of which the store holds a complete
    /// entry this declaration would make, keyed as it is now or as it
    /// was before map entries were keyed by what they hold; with the
    /// upstream's spelling of it where the mark records one. Nothing is
    /// fetched: a recipe that looks values up, or whose key needs a
    /// digest list not at hand, is passed over.
    pub(crate) fn installed_in_range(
        &self,
        decl: &ToolDecl,
        range: &str,
    ) -> Option<(String, Option<String>)> {
        let range = versions::Range::parse(range).ok()?;
        let platform = self.platform.id();
        let owners = [safe(&decl.name), "shared".to_owned()];
        let mut found: Vec<String> = Vec::new();
        for owner in &owners {
            let dir = self.root.join("entries").join(owner);
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let version = entry.file_name().to_string_lossy().into_owned();
                if safe(&version) == version
                    && !found.contains(&version)
                    && entry.path().join(&platform).is_dir()
                    && range.allows(&version, versions::is_pre(&version))
                {
                    found.push(version);
                }
            }
        }
        found.sort_by(|a, b| versions::compare(b, a));
        for version in found {
            let Some(recipe) = self.recipe_for(decl, &version) else {
                continue;
            };
            if recipe
                .steps
                .iter()
                .any(|step| matches!(step, Step::Resolve(_)))
            {
                continue;
            }
            // The spellings the marks of this version record, then none.
            let mut raws: Vec<Option<String>> = owners
                .iter()
                .flat_map(|owner| {
                    let dir = self
                        .root
                        .join("entries")
                        .join(owner)
                        .join(&version)
                        .join(&platform);
                    fs::read_dir(dir).into_iter().flatten().flatten()
                })
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".ok"))
                .filter_map(|entry| Meta::read(&entry.path()))
                .filter_map(|meta| meta.raw)
                .map(Some)
                .collect();
            raws.dedup();
            raws.push(None);
            for raw in raws {
                let pin = Pin {
                    raw: raw.clone(),
                    ..Pin::new(version.clone(), "installed")
                };
                let Ok(mut plan) = self.plan(decl, recipe, Some(&pin), &[], &self.opts.options)
                else {
                    continue;
                };
                let mut keys = vec![(plan.key.clone(), plan.content && !plan.pending)];
                keys.extend(plan.legacy.clone().map(|legacy| (legacy, false)));
                for (key, content) in keys {
                    plan.key = key;
                    plan.content = content;
                    let (prefix, marker) = self.entry_paths(&decl.name, &plan);
                    if prefix.is_dir() && Meta::read(&marker).is_some() {
                        return Some((version, raw));
                    }
                }
            }
        }
        None
    }

    /// Where the digest list at `url` is kept in the download cache.
    fn kept_list(&self, url: &str) -> PathBuf {
        self.root
            .join("downloads")
            .join("lists")
            .join(&hash::blake3_text(url)[..32])
    }

    /// Whether a tool is served: every tool of a request, and a tool of a
    /// carried library a map reaches.
    pub(crate) fn served(&self, decl: &ToolDecl) -> bool {
        self.opts.served || decl.carried.is_some()
    }

    /// The key of a served entry: platform, version, and each step's
    /// download digest or unpacking; no tool name, URL, `bin` or `bytes`.
    /// A published digest is read here; a signed-only download keys by
    /// its signature.
    fn served_key(
        &self,
        tool: &str,
        version: Option<&str>,
        steps: &mut [NStep],
    ) -> Result<String, Fail> {
        let mut canon = Vec::new();
        for step in steps.iter_mut() {
            match step {
                NStep::Fetch {
                    url,
                    pinned,
                    looked_up,
                    sums,
                    signature,
                    bytes,
                } => {
                    if pinned.is_none()
                        && let Some(published) = sums
                    {
                        let hex = self.published_digest(tool, url, published)?;
                        if published.algorithm == "sha256" {
                            *pinned = Some(hex.clone());
                            *looked_up = true;
                        }
                        canon.push(json!(["fetch", format!("{}:{hex}", published.algorithm)]));
                        continue;
                    }
                    match (pinned.as_ref(), signature.as_ref()) {
                        (Some(hex), _) => canon.push(json!(["fetch", format!("sha256:{hex}")])),
                        (None, Some(sig)) => canon.push(json!([
                            "fetch-signed",
                            format!("{:?}", sig.kind),
                            sig.url,
                            sig.key,
                            sig.keyring_text
                                .as_ref()
                                .map(|text| hash::blake3_text(text)),
                            bytes
                        ])),
                        (None, None) => {
                            return Err(Fail::hard(
                                Failure::DigestUntrusted,
                                format!(
                                    "{url} has no digest that is pinned, published by its upstream or signed; a served download is never trusted on first use"
                                ),
                            ));
                        }
                    }
                }
                NStep::Unpack {
                    kind,
                    name,
                    strip,
                    strip_prefix,
                } => canon.push(json!(["unpack", kind.name(), name, strip, strip_prefix])),
                NStep::Run { .. } => {
                    return Err(Fail::hard(
                        Failure::Declaration,
                        "a served tool's recipe runs a step; it may only fetch and unpack",
                    ));
                }
            }
        }
        let identity = json!([SCHEMA, "served", self.platform.id(), version, canon]);
        Ok(hash::blake3_text(&identity.to_string())[..32].to_owned())
    }

    /// The digest an upstream publishes for `url`, read from its list.
    /// The list is kept in the download cache by its address, so the key
    /// of an entry built from it is known again offline.
    fn published_digest(&self, tool: &str, url: &str, sums: &Sums) -> Result<String, Fail> {
        let kept = self.kept_list(&sums.url);
        let lists = kept.parent().unwrap_or(&self.root).to_path_buf();
        fs::create_dir_all(&lists).map_err(|e| io_failed("download cache", e))?;
        if !kept.is_file() && KEPT_LISTS_ONLY.with(Cell::get) {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                format!("the digest list {} of {url} was never read", sums.url),
            ));
        }
        if !kept.is_file() {
            if self.opts.offline {
                return Err(Fail::soft(
                    Failure::OfflineRefused,
                    format!(
                        "offline, and the digest list {} of {url} was never read",
                        sums.url
                    ),
                ));
            }
            let staged = lists.join(format!(".{}", crate::store::writer()));
            self.download(tool, &mirrored(self, &sums.url), &staged)?;
            fs::rename(&staged, &kept).map_err(|e| io_failed("download cache", e))?;
        }
        let text = fs::read_to_string(&kept).unwrap_or_default();
        digest_in(&text, sums).ok_or_else(|| {
            Fail::hard(
                Failure::DigestUntrusted,
                format!(
                    "{} gives no {} for {}, so {url} has no trusted digest",
                    sums.url,
                    sums.algorithm.to_ascii_uppercase(),
                    sums.name
                ),
            )
        })
    }

    /// Looks a resolve step's values up.
    fn resolve_values(
        &self,
        tool: &str,
        resolve: &Resolve,
        url: &str,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<(String, String)>, Fail> {
        let mut found = Vec::new();
        match resolve.method {
            ResolveMethod::Json => {
                let document = self.document(tool, url)?;
                for (name, path) in &resolve.values {
                    let segments = values::bound(path, lookup)
                        .map_err(|e| Fail::hard(Failure::Declaration, e))?;
                    let Some(value) = values::eval(&document, &segments).into_iter().next() else {
                        return Err(Fail::hard(
                            Failure::NoVersion,
                            format!("{url} holds nothing at {}", segments.join(".")),
                        ));
                    };
                    found.push((name.clone(), values::text(value)));
                }
            }
            ResolveMethod::Text => {
                let text = self.text(tool, url)?;
                let pattern = resolve.pattern.as_deref().unwrap_or(r"(?<value>\S+)");
                let regex = regex::Regex::new(pattern)
                    .map_err(|e| Fail::hard(Failure::Declaration, format!("resolve: {e}")))?;
                let Some(captures) = regex.captures(&text) else {
                    return Err(Fail::hard(
                        Failure::NoVersion,
                        format!("{url} does not match `{pattern}`"),
                    ));
                };
                for name in regex.capture_names().flatten() {
                    if let Some(hit) = captures.name(name) {
                        found.push((name.to_owned(), hit.as_str().to_owned()));
                    }
                }
            }
        }
        self.event(
            "resolve",
            tool,
            &found
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        Ok(found)
    }

    /// The URL of the first download of a recipe for a version, for the
    /// probe that it exists.
    pub(crate) fn first_download(
        &self,
        decl: &ToolDecl,
        recipe: &Recipe,
        pin: &Pin,
    ) -> Result<Option<String>, Fail> {
        let plan = self.plan(decl, recipe, Some(pin), &[], &self.opts.options)?;
        Ok(plan.steps.iter().find_map(|step| match step {
            NStep::Fetch { url, .. } => Some(url.clone()),
            _ => None,
        }))
    }

    /// The key of the entry a recipe makes for a pin, and whether the
    /// store holds it complete; nothing is fetched but a digest list.
    pub(crate) fn served_key_of(
        &self,
        decl: &ToolDecl,
        recipe: &Recipe,
        pin: &Pin,
    ) -> Result<(String, bool), Fail> {
        let plan = self.plan(decl, recipe, Some(pin), &[], &self.opts.options)?;
        let (prefix, marker) = self.entry_paths(&decl.name, &plan);
        let complete = prefix.is_dir() && Meta::read(&marker).is_some();
        Ok((plan.key, complete))
    }

    /// The entry directory of a plan: `(prefix, marker)`.
    fn entry_paths(&self, tool: &str, plan: &Plan) -> (PathBuf, PathBuf) {
        // An entry keyed by what it holds is shared by every declaration
        // of it, so it lies under no tool's name.
        let owner = if plan.served {
            "served"
        } else if plan.content {
            "shared"
        } else {
            tool
        };
        let dir = self
            .root
            .join("entries")
            .join(safe(owner))
            .join(safe(plan.version.as_deref().unwrap_or("src")))
            .join(self.platform.id());
        (dir.join(&plan.key), dir.join(format!("{}.ok", plan.key)))
    }

    /// The recipe provider.
    pub(crate) fn recipe(
        &self,
        decl: &ToolDecl,
        recipe: &Recipe,
        pin: Option<&Pin>,
        options: &BTreeMap<String, String>,
    ) -> Result<Draft, Fail> {
        let tool = decl.name.as_str();
        if let Some(licence) = &decl.licence
            && licence.required
            && !self.opts.accepted_licences.iter().any(|name| name == tool)
        {
            return Err(Fail::hard(
                Failure::LicenceRefused,
                format!(
                    "installing it needs its licence, {}{}, accepted: write accept-licence {tool} in the map",
                    licence.name,
                    licence
                        .url
                        .as_ref()
                        .map(|url| format!(" ({url})"))
                        .unwrap_or_default()
                ),
            ));
        }
        // Values the lock recorded for this version, reused until a
        // refresh.
        let known: Vec<(String, String)> = self
            .locked(tool)
            .filter(|_| !self.opts.refresh)
            .filter(|entry| {
                let version = pin.map(|pin| pin.value.as_str());
                entry.listed.as_deref().or(entry.pin.as_deref()) == version
                    || Some(entry.version.as_str()) == version
            })
            .map(|entry| entry.resolved)
            .unwrap_or_default();
        let mut plan = self.plan(decl, recipe, pin, &known, options)?;
        let (mut prefix, mut marker) = self.entry_paths(tool, &plan);
        let mut notes = plan.notes.clone();
        // An entry installed before map entries were keyed by what they
        // hold is read too, and used while it is intact; else the entry
        // is installed under its content key.
        if let Some(legacy) = plan.legacy.clone()
            && !(plan.content && prefix.is_dir() && Meta::read(&marker).is_some())
        {
            let content = (plan.key.clone(), plan.content);
            plan.key = legacy;
            plan.content = false;
            let (old_prefix, old_marker) = self.entry_paths(tool, &plan);
            let intact = Meta::read(&old_marker)
                .filter(|_| old_prefix.is_dir())
                .is_some_and(|meta| meta.intact(&old_prefix));
            if intact {
                notes.push(
                    "the entry installed before entries were keyed by their downloads' digests"
                        .to_owned(),
                );
                plan.pending = false;
            } else {
                (plan.key, plan.content) = content;
                if plan.pending && !self.opts.offline && !self.opts.no_install {
                    let layout = plan.layout.clone();
                    let shape = ContentShape {
                        tool,
                        version: plan.version.as_deref(),
                        layout: &layout,
                        recipe_hash: &plan.recipe_hash,
                    };
                    if let ContentKey::Keyed(found) =
                        self.content_key(&shape, &mut plan.steps, true)
                    {
                        plan.key = found;
                        plan.content = true;
                    }
                    plan.pending = false;
                }
            }
            (prefix, marker) = self.entry_paths(tool, &plan);
        }
        let mut force = self.opts.refresh && plan.moving;

        let adopt = |meta: Meta, installed: bool, mut notes: Vec<String>| -> Draft {
            // Age for collection is time since last use, to the day.
            if !installed
                && let Ok(file) = File::open(&marker)
                && file
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age.as_secs() > 86_400))
            {
                let _ = file.set_modified(std::time::SystemTime::now());
            }
            if plan.moving
                && let (Some(pin), Some(resolved)) = (&plan.version, &meta.resolved)
            {
                notes.push(format!("moving pin {pin} resolved to {resolved}"));
            }
            let downloaded: u64 = meta.fetches.iter().map(|fetch| fetch.bytes).sum();
            Draft {
                version: meta.resolved.clone().or_else(|| plan.version.clone()),
                provenance: Provenance::Store(plan.key.clone()),
                // The marker says where each executable ended up: a
                // pattern's match, a launcher.
                bins: plan
                    .bins
                    .iter()
                    .map(|bin| {
                        let path = meta
                            .bins
                            .iter()
                            .find(|(name, _, _)| *name == bin.name)
                            .map_or(&bin.path, |(_, path, _)| path);
                        (bin.name.clone(), prefix.join(path))
                    })
                    .collect(),
                facts: meta.facts,
                prefix: Some(prefix.clone()),
                task_env: Vec::new(),
                env: plan
                    .env
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.clone(),
                            value.replace(PREFIX_MARK, &prefix.to_string_lossy()),
                        )
                    })
                    .collect(),
                recipe: Some(plan.recipe_hash.clone()),
                installed,
                fetches: meta.fetches,
                notes,
                size: plan.size.or((downloaded > 0).then_some(downloaded)),
                resolved: plan.resolved.clone(),
                inputs: plan.inputs.clone(),
                legacy: plan.legacy.clone().filter(|_| plan.content),
            }
        };

        let present = Meta::read(&marker).filter(|_| prefix.is_dir());
        if !force
            && let Some(meta) = &present
            && self.entry_intact(meta, &prefix, &plan.key)
        {
            return Ok(adopt(meta.clone(), false, notes));
        }
        if self.opts.no_install {
            // Another process that holds the entry is installing it, or
            // collecting it: the tool is being had, and a run that
            // installs would wait for it.
            let busy = self.entry_held(&plan.key);
            let mut fail = Fail::soft(
                Failure::Missing,
                if busy {
                    "another relmap process holds its store entry, installing or removing it; \
                     run again once it is done (no-install)"
                } else if present.is_some() {
                    "the store entry is damaged (no-install)"
                } else {
                    "not in the store (no-install)"
                },
            );
            fail.installable = true;
            fail.busy = busy;
            return Err(fail);
        }
        let locked = self.locked(tool);
        // An entry an option asked for is no lock's; a served request
        // held its lock to the request before it got here.
        if self.opts.frozen && !plan.served && self.recipe_options(decl, options).is_empty() {
            // The lock records the pin as written: a moving pin or a
            // range, not what it resolved to.
            let pin_value = pin.map(|pin| pin.requested.as_deref().unwrap_or(&pin.value));
            match &locked {
                Some(entry)
                    if entry.recipe.as_deref() == Some(&plan.recipe_hash)
                        && entry.pin.as_deref() == pin_value => {}
                Some(entry) => {
                    return Err(Fail::hard(
                        Failure::LockMismatch,
                        format!(
                            "the frozen lock records {} {} from another recipe or pin; nothing was installed",
                            entry.version, entry.provenance
                        ),
                    ));
                }
                // Not recorded: installed as usual, and left unrecorded.
                None => {}
            }
        }
        if self.opts.offline
            && plan
                .steps
                .iter()
                .any(|step| matches!(step, NStep::Run { network: true, .. }))
        {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                "offline, and the recipe has an installer step that needs the network",
            ));
        }

        let mut rebuilt = false;
        let mut waited = false;
        loop {
            let lock = self
                .lock_file(&plan.key)
                .map_err(|e| io_failed("entry lock", e))?;
            if !sys::lock_exclusive(&lock, false).map_err(|e| io_failed("entry lock", e))? {
                self.say(&format!(
                    "{tool}: waiting for another process that holds the entry lock"
                ));
                waited = true;
                // Asked again and again, so that a run told to stop does.
                while !sys::lock_exclusive(&lock, false).map_err(|e| io_failed("entry lock", e))? {
                    if crate::proc::stopping() {
                        return Err(Fail::hard(
                            Failure::InstallFailed,
                            "interrupted while another process held the entry lock",
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            let present = Meta::read(&marker).filter(|_| prefix.is_dir());
            if !force
                && let Some(meta) = &present
                && self.entry_intact(meta, &prefix, &plan.key)
            {
                if waited && !rebuilt {
                    notes.push("waited for another installer".to_owned());
                }
                return Ok(adopt(meta.clone(), false, notes));
            }
            // Digests already known for this recipe's URLs: the lock's,
            // then those the damaged entry was built from.
            let mut known: Vec<FetchRecord> = locked
                .as_ref()
                .filter(|entry| entry.recipe.as_deref() == Some(&plan.recipe_hash))
                .map(|entry| entry.fetches.clone())
                .unwrap_or_default();
            if !force && let Some(meta) = &present {
                if rebuilt {
                    let _ = fs::remove_file(&marker);
                    let _ = sys::remove_tree(&prefix);
                    self.event("store-corrupt", tool, &plan.key);
                    return Err(Fail::hard(
                        Failure::StoreCorrupt,
                        "the entry failed its integrity check again after one rebuild",
                    ));
                }
                rebuilt = true;
                self.event("store-rebuild", tool, &plan.key);
                notes.push("rebuilt: the entry failed its integrity check".to_owned());
                for fetch in &meta.fetches {
                    if !known.iter().any(|k| k.url == fetch.url) {
                        known.push(fetch.clone());
                    }
                }
            }
            force = false;
            let meta = self.install(decl, &plan, &prefix, &marker, &lock, &known, &mut notes)?;
            if self.opts.fault.as_deref() == Some(&format!("corrupt-after-install:{tool}"))
                && let Some((_, path, _)) = meta.bins.first()
                && let Ok(real) = fs::canonicalize(prefix.join(path))
                && let Ok(mut file) = fs::OpenOptions::new().append(true).open(real)
            {
                let _ = file.write_all(b"\0fault");
            }
            if self.entry_intact(&meta, &prefix, &plan.key) {
                return Ok(adopt(meta, true, notes));
            }
            drop(lock);
        }
    }

    /// Whether an entry is what was installed. A served entry is held to
    /// [`Meta::check`], and what the check did is kept by key for the
    /// served record.
    fn entry_intact(&self, meta: &Meta, prefix: &Path, key: &str) -> bool {
        if !meta.served {
            return meta.intact(prefix);
        }
        match meta.check(prefix, self.opts.verify_full) {
            Some(verified) => {
                self.verified
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(key.to_owned(), verified);
                true
            }
            None => false,
        }
    }

    /// Builds the entry. The caller holds the entry lock.
    #[allow(clippy::too_many_arguments)]
    fn install(
        &self,
        decl: &ToolDecl,
        plan: &Plan,
        prefix: &Path,
        marker: &Path,
        lock: &File,
        known: &[FetchRecord],
        notes: &mut Vec<String>,
    ) -> Result<Meta, Fail> {
        let tool = decl.name.as_str();
        self.say(&format!(
            "installing {tool}{}",
            plan.version
                .as_deref()
                .map(|version| format!(" {version}"))
                .unwrap_or_default()
        ));
        let started = Instant::now();
        let tmp = self.root.join("tmp");
        fs::create_dir_all(&tmp).map_err(|e| io_failed("staging", e))?;
        // Holding the lock, whatever is left of this key is a dead
        // installer's.
        if let Ok(entries) = fs::read_dir(&tmp) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{}.", plan.key))
                {
                    let _ = sys::remove_tree(&entry.path());
                    notes.push("removed a dead installer's staging directory".to_owned());
                }
            }
        }
        let _ = fs::remove_file(marker);
        if prefix.exists() {
            sys::remove_tree(prefix).map_err(|e| io_failed("clearing an unmarked prefix", e))?;
        }
        let stage = tmp.join(format!("{}.{}", plan.key, std::process::id()));
        let work = stage.join("work");
        let build = if plan.relocatable {
            stage.join("prefix")
        } else {
            prefix.to_path_buf()
        };
        self.event("install-start", tool, &plan.key);
        let result = (|| {
            fs::create_dir_all(&work).map_err(|e| io_failed("staging", e))?;
            fs::create_dir_all(&build).map_err(|e| io_failed("staging", e))?;
            let fetches = self.run_steps(decl, plan, &build, &work, lock, known, notes)?;
            if let Some(check) = &plan.inputs_check {
                self.check_inputs(plan, check, &build, &work)?;
            }
            let placed_bins = self.place_bins(plan, &build)?;
            if plan.relocatable {
                if let Some(parent) = prefix.parent() {
                    fs::create_dir_all(parent).map_err(|e| io_failed("entry directory", e))?;
                }
                fs::rename(&build, prefix).map_err(|e| io_failed("placing the entry", e))?;
            }
            let root = fs::canonicalize(prefix).map_err(|e| io_failed("entry", e))?;
            let mut bins = Vec::new();
            for (name, path) in &placed_bins {
                let real = fs::canonicalize(prefix.join(path)).ok();
                let Some(real) = real.filter(|real| real.starts_with(&root) && real.is_file())
                else {
                    return Err(install_failed(format!(
                        "{path} does not resolve inside the entry once it is in place; \
                         the installer wrote absolute paths (declare relocatable=#false)"
                    )));
                };
                let digest = hash::blake3_file(&real).map_err(|e| io_failed(path, e))?;
                bins.push((name.clone(), path.clone(), digest));
            }
            // The probe runs the installed tool from its final place,
            // before the marker exists.
            let placed: Vec<(String, PathBuf)> = placed_bins
                .iter()
                .map(|(name, path)| (name.clone(), prefix.join(path)))
                .collect();
            let mut extra = self.needs_dirs(decl);
            for required in &plan.requires {
                extra.extend(required.path_dirs());
            }
            // What is served is the bytes checked, at the version
            // resolved: serving never depends on what a probe says.
            let facts = if plan.served {
                None
            } else {
                self.probe(decl, &placed, &extra, true)
                    .map_err(|e| install_failed(format!("the installed tool does not run: {e}")))?
            };
            let resolved = facts
                .as_ref()
                .and_then(|facts| facts.get("version").cloned());
            if let (Some(found), Some(pin), false) = (&resolved, &plan.version, plan.moving)
                && !pin::satisfies(found, pin)
            {
                return Err(install_failed(format!(
                    "the installed tool reports {found}, the pin wants {pin}"
                )));
            }
            let (files, bytes) = sys::tree_size(prefix);
            let tree = if plan.served {
                served_tree(prefix)?
            } else if plan.content {
                // A map's entry was never held to the served tree's
                // limits: what it cannot mark it leaves out.
                served_tree(prefix).unwrap_or_default()
            } else {
                Vec::new()
            };
            let meta = Meta {
                tool: tool.to_owned(),
                version: plan.version.clone(),
                resolved,
                platform: self.platform.id(),
                key: plan.key.clone(),
                recipe: plan.recipe_hash.clone(),
                bins,
                fetches,
                facts: facts.unwrap_or_default(),
                bytes,
                files,
                seconds: (started.elapsed().as_secs_f64() * 100.0).round() / 100.0,
                installed_at: sys::now(),
                inputs: plan.input_keyed,
                served: plan.served,
                content: plan.content,
                raw: plan.raw.clone(),
                tree,
            };
            let staged = marker.with_extension(format!("{}.tmp", std::process::id()));
            let write = || -> std::io::Result<()> {
                let mut file = File::create(&staged)?;
                file.write_all(format!("{:#}\n", meta.to_json()).as_bytes())?;
                file.sync_all()?;
                fs::rename(&staged, marker)
            };
            write().map_err(|e| io_failed("completion marker", e))?;
            self.event(
                "install-done",
                tool,
                &format!("{} {bytes}B {}s", plan.key, meta.seconds),
            );
            Ok(meta)
        })();
        let _ = sys::remove_tree(&stage);
        if result.is_err() && !marker.exists() {
            let _ = sys::remove_tree(prefix);
            // Leave no empty shell of an entry behind.
            let mut dir = prefix.parent();
            while let Some(parent) = dir {
                if parent == self.root.join("entries") || fs::remove_dir(parent).is_err() {
                    break;
                }
                dir = parent.parent();
            }
        }
        result
    }

    /// Every repository file the dep-info file names is one the inputs
    /// select; the files it names outside the repository, or that the
    /// repository's listing leaves out (what git ignores), are the
    /// build's own.
    fn check_inputs(
        &self,
        plan: &Plan,
        check: &Template,
        build: &Path,
        work: &Path,
    ) -> Result<(), Fail> {
        let late = |name: &str| -> Option<String> {
            match name {
                "prefix" => Some(build.to_string_lossy().into_owned()),
                "work" => Some(work.to_string_lossy().into_owned()),
                "repo" => Some(self.repo.to_string_lossy().into_owned()),
                _ => None,
            }
        };
        let path = check
            .finish(&late)
            .map_err(|e| Fail::hard(Failure::Declaration, format!("inputs-check depfile: {e}")))?;
        let text = fs::read_to_string(&path).map_err(|e| {
            install_failed(format!(
                "inputs-check: the build wrote no dep-info file at {path}: {e}"
            ))
        })?;
        let repo = fs::canonicalize(&self.repo).unwrap_or_else(|_| self.repo.clone());
        let base = Path::new(&path).parent().unwrap_or(work).to_path_buf();
        let mut undeclared = std::collections::BTreeSet::new();
        for dep in depfile_deps(&text) {
            let full = if Path::new(&dep).is_absolute() {
                PathBuf::from(&dep)
            } else {
                base.join(&dep)
            };
            let full = fs::canonicalize(&full).unwrap_or(full);
            let Ok(relative) = full.strip_prefix(&repo) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if !relative.is_empty() && !plan.input_files.contains(&relative) {
                undeclared.insert(relative);
            }
        }
        if let Some(list) = &self.opts.files
            && !undeclared.is_empty()
        {
            // `?` for the `*` a name may hold, which a glob would read.
            let named: Vec<String> = undeclared
                .iter()
                .map(|path| path.replace('*', "?"))
                .collect();
            let listed: std::collections::BTreeSet<String> = list(&named)
                .map_err(|cause| Fail::hard(Failure::Declaration, cause))?
                .files
                .into_iter()
                .collect();
            undeclared.retain(|path| listed.contains(path));
        }
        if undeclared.is_empty() {
            return Ok(());
        }
        Err(Fail::hard(
            Failure::InputUndeclared,
            format!(
                "the build read {} repository file(s) its inputs do not select, so an edit to one would not rebuild the entry: {}; add them to inputs",
                undeclared.len(),
                undeclared.into_iter().collect::<Vec<_>>().join(", ")
            ),
        ))
    }

    /// Where each executable of a plan lies once the steps ran: a
    /// pattern's one match, a launcher for a file another tool runs, a
    /// link where a match is not called by its name. Each is made
    /// executable.
    fn place_bins(&self, plan: &Plan, build: &Path) -> Result<Vec<(String, String)>, Fail> {
        let mut placed = Vec::new();
        for bin in &plan.bins {
            let name = &bin.name;
            let path = if bin.glob {
                let regex = hash::glob_regex(&bin.path).map_err(install_failed)?;
                let mut files = std::collections::BTreeSet::new();
                walk_files(build, build, &mut files);
                let found: Vec<&String> =
                    files.iter().filter(|file| regex.is_match(file)).collect();
                match found.as_slice() {
                    [one] => (*one).clone(),
                    [] => {
                        return Err(install_failed(format!(
                            "bin {name}: no file of the entry matches `{}`",
                            bin.path
                        )));
                    }
                    many => {
                        return Err(install_failed(format!(
                            "bin {name}: {} files match `{}`, such as {} and {}; it must match one",
                            many.len(),
                            bin.path,
                            many[0],
                            many[1]
                        )));
                    }
                }
            } else {
                bin.path.clone()
            };
            let file = build.join(&path);
            if !file.is_file() {
                return Err(install_failed(format!(
                    "the recipe did not produce {name} at {path}"
                )));
            }
            let dir = build.join(LAUNCHERS);
            if let Some(via) = &bin.via {
                let runner = plan
                    .requires
                    .iter()
                    .find(|required| required.tool == *via)
                    .and_then(|required| required.exe().cloned())
                    .ok_or_else(|| {
                        install_failed(format!("bin {name}: {via} has no executable"))
                    })?;
                fs::create_dir_all(&dir).map_err(|e| io_failed("launcher", e))?;
                let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
                let script = format!(
                    "#!/bin/sh\n# Written by relmap: {path} of this entry, run by {via}.\nhere=$(CDPATH= cd -- \"$(dirname -- \"$0\")/..\" && pwd)\nexec {} \"$here\"/{} \"$@\"\n",
                    quote(&runner.to_string_lossy()),
                    quote(&path),
                );
                let launcher = dir.join(name);
                fs::write(&launcher, script).map_err(|e| io_failed("launcher", e))?;
                sys::set_mode(&launcher, 0o755).map_err(|e| io_failed("launcher", e))?;
                placed.push((name.clone(), format!("{LAUNCHERS}/{name}")));
                continue;
            }
            // A bin is executable, whatever the archive said.
            sys::set_mode(&file, 0o755).map_err(|e| io_failed(&path, e))?;
            let called = Path::new(&path).file_name().and_then(|n| n.to_str()) == Some(name);
            if called {
                placed.push((name.clone(), path));
            } else {
                fs::create_dir_all(&dir).map_err(|e| io_failed("link", e))?;
                let link = dir.join(name);
                let _ = fs::remove_file(&link);
                sys::symlink(&format!("../{path}"), &link).map_err(|e| io_failed("link", e))?;
                placed.push((name.clone(), format!("{LAUNCHERS}/{name}")));
            }
        }
        Ok(placed)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_steps(
        &self,
        decl: &ToolDecl,
        plan: &Plan,
        build: &Path,
        work: &Path,
        lock: &File,
        known: &[FetchRecord],
        notes: &mut Vec<String>,
    ) -> Result<Vec<FetchRecord>, Fail> {
        let tool = decl.name.as_str();
        let mut dirs = Vec::new();
        for required in &plan.requires {
            dirs.extend(required.path_dirs());
        }
        let path = join_path(&dirs, &self.path);
        let mut env: BTreeMap<String, String> = self.opts.env.clone();
        env.insert("PATH".to_owned(), path.clone());
        env.extend(decl.env.iter().cloned());
        let late = |name: &str| -> Option<String> {
            match name {
                "prefix" => Some(build.to_string_lossy().into_owned()),
                "work" => Some(work.to_string_lossy().into_owned()),
                "repo" => Some(self.repo.to_string_lossy().into_owned()),
                _ => {
                    // A required tool by its full name, by its name in
                    // its namespace, or by an executable it provides.
                    let wanted = name.strip_prefix("tool.")?;
                    let local = |tool: &str| tool.rsplit('.').next() == Some(wanted);
                    if let Some(required) = plan
                        .requires
                        .iter()
                        .find(|r| r.tool == wanted || local(&r.tool))
                    {
                        return Some(required.exe()?.to_string_lossy().into_owned());
                    }
                    plan.requires.iter().find_map(|required| {
                        required
                            .bins
                            .iter()
                            .find(|(bin, _)| bin == wanted)
                            .map(|(_, path)| path.to_string_lossy().into_owned())
                    })
                }
            }
        };
        let finish = |template: &Template| {
            template
                .finish(&late)
                .map_err(|e| Fail::hard(Failure::Declaration, e))
        };
        let mut fetches = Vec::new();
        let mut fetched: Option<PathBuf> = None;
        for step in &plan.steps {
            match step {
                NStep::Fetch {
                    url,
                    pinned,
                    looked_up,
                    sums,
                    signature,
                    bytes,
                } => {
                    let (record, file) = self.fetch(
                        tool,
                        url,
                        pinned.as_deref().map(|hex| (hex, *looked_up)),
                        *bytes,
                        sums.as_ref(),
                        // The checker is looked for where the installer
                        // looks: the tools the recipe requires, then PATH.
                        signature
                            .as_ref()
                            .map(|signature| (signature, path.as_str())),
                        work,
                        known,
                        notes,
                    )?;
                    fetches.push(record);
                    fetched = Some(file);
                }
                NStep::Unpack {
                    kind,
                    name,
                    strip,
                    strip_prefix,
                } => {
                    let Some(source) = &fetched else {
                        return Err(Fail::hard(
                            Failure::Declaration,
                            "an unpack step has no fetch before it",
                        ));
                    };
                    let how = Unpacking {
                        kind: *kind,
                        name: name.as_deref(),
                        strip: *strip,
                        strip_prefix: strip_prefix.as_deref(),
                    };
                    self.unpack(&how, source, build, work, &env)?;
                }
                NStep::Run {
                    argv,
                    env: step_env,
                    cwd,
                    ..
                } => {
                    let argv = argv.iter().map(&finish).collect::<Result<Vec<_>, _>>()?;
                    let mut env = env.clone();
                    for (key, value) in step_env {
                        env.insert(key.clone(), finish(value)?);
                    }
                    let search = env.get("PATH").cloned().unwrap_or_default();
                    let Some(exe) = sys::which(&argv[0], &search) else {
                        return Err(install_failed(format!(
                            "{} is not on the installer's PATH (declare the tool that has it in `requires`)",
                            argv[0]
                        )));
                    };
                    self.event("run", tool, &argv.join(" "));
                    // The installer's standard input is the entry lock: an
                    // empty file to read, and a descriptor that keeps the
                    // lock held while an orphaned installer still writes.
                    let stdin = lock.try_clone().map_err(|e| io_failed("entry lock", e))?;
                    let dir = finish(cwd)?;
                    let mut command = Command::new(exe);
                    command
                        .args(&argv[1..])
                        .env_clear()
                        .envs(&env)
                        // The step's own directory, never the caller's.
                        .env("PWD", &dir)
                        .current_dir(&dir)
                        .stdin(Stdio::from(stdin));
                    let done = proc::run(command, proc::limit::STEP)
                        .map_err(|e| io_failed(&argv[0], e))?;
                    if !done.ok() {
                        let line: String = argv.join(" ").chars().take(160).collect();
                        return Err(install_failed(format!("`{line}`: {}", done.status()))
                            .detail(done.tail(1500)));
                    }
                }
            }
        }
        Ok(fetches)
    }

    /// Downloads `url` to `out` with the fetcher. A release asset of a
    /// GitHub repository the fetcher cannot have (a private
    /// repository's, which GitHub serves only through its API) is
    /// fetched again through the API with a token, when there is one.
    pub(crate) fn download(&self, tool: &str, url: &str, out: &Path) -> Result<(), Fail> {
        let failed = match self.fetch_with(tool, None, url, out, proc::limit::FETCH) {
            Ok(()) => return Ok(()),
            Err(failed) => failed,
        };
        let Some(asset) = self
            .opts
            .fetcher
            .is_none()
            .then(|| github::Asset::of(url, &self.opts.env))
            .flatten()
        else {
            return Err(failed);
        };
        let Some((token, source)) = github::token(
            &self.opts.github_tokens,
            &self.opts.env,
            &self.path,
            &asset.host,
        ) else {
            if !failed.cause.contains("404") {
                return Err(failed);
            }
            let cause = format!(
                "{}; GitHub serves a private repository's release assets only through its API, with a token: set {} or sign gh in (`gh auth login`), or meet the pin another way",
                failed.cause,
                github::TOKEN_VARIABLES.join(" or ")
            );
            return Err(Fail { cause, ..failed });
        };
        match self.release_asset(tool, &asset, &token, out) {
            Ok(()) => Ok(()),
            Err(why) => Err(install_failed(format!(
                "{}; through GitHub's API with the token of {source}: {why}",
                failed.cause
            ))
            .detail(failed.detail)),
        }
    }

    /// Fetches `asset` through GitHub's API with `token`: the release by
    /// its tag, then the asset by its id. `Err` says which failed.
    fn release_asset(
        &self,
        tool: &str,
        asset: &github::Asset,
        token: &str,
        out: &Path,
    ) -> Result<(), String> {
        let mut header = out.as_os_str().to_owned();
        header.push(".relmap-auth");
        let header = PathBuf::from(header);
        let _ = fs::remove_file(&header);
        github::write_header(&header, token)
            .map_err(|error| format!("cannot write the request's header: {error}"))?;
        let mut release = out.as_os_str().to_owned();
        release.push(".release.json");
        let release = PathBuf::from(release);
        let fetched = (|| {
            let auth = format!("@{}", header.to_string_lossy());
            let api = [
                "--header",
                &auth,
                "--header",
                "X-GitHub-Api-Version: 2022-11-28",
            ];
            let mut extra: Vec<&str> = api.to_vec();
            extra.extend(["--header", "Accept: application/vnd.github+json"]);
            self.fetch_with(
                tool,
                Some(&extra),
                &asset.release_url(),
                &release,
                proc::limit::FETCH,
            )
            .map_err(|failed| failed.cause)?;
            let text = fs::read_to_string(&release)
                .map_err(|error| format!("the release of {}: {error}", asset.tag))?;
            let id = asset.id_in(&text)?;
            let mut extra: Vec<&str> = api.to_vec();
            extra.extend(["--header", "Accept: application/octet-stream"]);
            self.fetch_with(
                tool,
                Some(&extra),
                &asset.asset_url(id),
                out,
                proc::limit::FETCH,
            )
            .map_err(|failed| failed.cause)
        })();
        let _ = fs::remove_file(&header);
        let _ = fs::remove_file(&release);
        fetched
    }

    /// Every tag of `repo`, listed through GitHub's API with `token`, a
    /// page at a time; `out` names the scratch files. `Err` says what
    /// failed.
    pub(crate) fn github_tags(
        &self,
        tool: &str,
        repo: &github::Repo,
        token: &str,
        out: &Path,
        limit: std::time::Duration,
    ) -> Result<Vec<String>, String> {
        /// The pages read at most: 10,000 tags.
        const PAGES: u32 = 100;
        let mut header = out.as_os_str().to_owned();
        header.push(".relmap-auth");
        let header = PathBuf::from(header);
        let _ = fs::remove_file(&header);
        github::write_header(&header, token)
            .map_err(|error| format!("cannot write the request's header: {error}"))?;
        let listed = (|| {
            let auth = format!("@{}", header.to_string_lossy());
            let extra = [
                "--header",
                &auth,
                "--header",
                "X-GitHub-Api-Version: 2022-11-28",
                "--header",
                "Accept: application/vnd.github+json",
            ];
            let mut names = Vec::new();
            for page in 1..=PAGES {
                self.fetch_with(tool, Some(&extra), &repo.tags_url(page), out, limit)
                    .map_err(|failed| failed.cause)?;
                let text = fs::read_to_string(out).map_err(|error| {
                    format!("the tags of {}/{}: {error}", repo.owner, repo.repo)
                })?;
                let found = github::tag_names(&text)?;
                let last = found.len() < github::TAGS_PER_PAGE;
                names.extend(found);
                if last {
                    return Ok(names);
                }
            }
            Err(format!(
                "{}/{} lists more than {} tags",
                repo.owner,
                repo.repo,
                PAGES as usize * github::TAGS_PER_PAGE
            ))
        })();
        let _ = fs::remove_file(&header);
        let _ = fs::remove_file(out);
        listed
    }

    /// Runs the fetcher for `url` into `out`. `extra`: arguments for the
    /// default fetcher, curl, placed before its `--output`; the fetcher
    /// is then curl whatever the store's options name.
    fn fetch_with(
        &self,
        tool: &str,
        extra: Option<&[&str]>,
        url: &str,
        out: &Path,
        limit: std::time::Duration,
    ) -> Result<(), Fail> {
        let default: Vec<String> = FETCHER.iter().map(|&arg| arg.to_owned()).collect();
        let argv = match extra {
            Some(extra) => {
                let at = default.len() - 3;
                let mut argv = default[..at].to_vec();
                argv.extend(extra.iter().map(|&arg| arg.to_owned()));
                argv.extend(default[at..].iter().cloned());
                argv
            }
            None => self.opts.fetcher.clone().unwrap_or(default),
        };
        let argv: Vec<String> = argv
            .iter()
            .map(|arg| {
                arg.replace("{url}", url)
                    .replace("{out}", &out.to_string_lossy())
            })
            .collect();
        let Some(exe) = argv.first().and_then(|name| sys::which(name, &self.path)) else {
            return Err(install_failed(format!(
                "the fetcher {} is not on PATH",
                argv.first().map_or("", String::as_str)
            )));
        };
        self.event("fetch", tool, url);
        let mut command = Command::new(exe);
        command
            .args(&argv[1..])
            .env_clear()
            .envs(&self.opts.env)
            .stdin(Stdio::null());
        let done = proc::run(command, limit).map_err(|e| io_failed("fetcher", e))?;
        if !done.ok() || !out.is_file() {
            // What the fetcher said is the cause (curl: `The requested
            // URL returned error: 404`); its exit status alone reads as
            // a network fault.
            let said = done.gist(300);
            let cause = if said.is_empty() {
                format!("fetching {url} failed: {}", done.status())
            } else {
                format!("fetching {url} failed: {}: {said}", done.status())
            };
            return Err(install_failed(cause).detail(done.tail(600)));
        }
        Ok(())
    }

    /// Fetches and verifies one file into `work`.
    #[allow(clippy::too_many_arguments)]
    fn fetch(
        &self,
        tool: &str,
        url: &str,
        pinned: Option<(&str, bool)>,
        bytes: Option<u64>,
        sums: Option<&Sums>,
        signature: Option<(&Sig, &str)>,
        work: &Path,
        known: &[FetchRecord],
        notes: &mut Vec<String>,
    ) -> Result<(FetchRecord, PathBuf), Fail> {
        let name = file_name(url);
        let dest = work.join(&name);
        let from = mirrored(self, url);
        let downloads = self.root.join("downloads");
        fs::create_dir_all(&downloads).map_err(|e| io_failed("download cache", e))?;
        let served = self.tools.get(tool).is_some_and(|decl| self.served(decl));
        // A digest trusted on first use is none a served entry rests on.
        let recorded = known
            .iter()
            .find(|record| record.url == url)
            .filter(|record| !(served && record.origin == Origin::Tofu));
        if served && pinned.is_none() && sums.is_none() && signature.is_none() {
            return Err(Fail::hard(
                Failure::DigestUntrusted,
                format!(
                    "{url} has no digest that is pinned, published by its upstream or signed; nothing was fetched"
                ),
            ));
        }
        // The size written, else the one first seen, is held before the
        // file is hashed; a larger body is a mismatch, never cut off.
        let size = bytes.or_else(|| {
            recorded
                .map(|record| record.bytes)
                .filter(|_| bytes.is_none())
        });
        let sized = |path: &Path| -> Result<(), Fail> {
            let Some(want) = size else {
                return Ok(());
            };
            let got = fs::metadata(path)
                .map_err(|e| io_failed("download", e))?
                .len();
            if got == want {
                return Ok(());
            }
            Err(Fail::hard(
                Failure::ChecksumMismatch,
                format!(
                    "{from}: size: got {got} bytes, {} {want}; nothing was installed",
                    if bytes.is_some() {
                        "the declaration writes"
                    } else {
                        "the first verified fetch saw"
                    }
                ),
            ))
        };

        // The digest to hold the file to, and where it comes from.
        let mut want: Option<(String, Origin)> = None;
        if let Some((hex, looked_up)) = pinned {
            let digest = format!("sha256:{hex}");
            if let Some(record) = recorded
                && record.digest.starts_with("sha256:")
                && record.digest != digest
            {
                // Served, two digests for one URL are a conflict of
                // what is trusted, not of what was resolved.
                let kind = if served {
                    Failure::ChecksumMismatch
                } else {
                    Failure::LockMismatch
                };
                return Err(Fail::hard(
                    kind,
                    format!(
                        "{url}: the declaration pins {digest}, the local lock recorded {}",
                        record.digest
                    ),
                ));
            }
            let origin = if looked_up {
                Origin::Upstream
            } else {
                Origin::Pinned
            };
            want = Some((digest, origin));
        } else if let Some(record) = recorded {
            want = Some((record.digest.clone(), record.origin));
        } else if let Some(sums) = sums {
            if self.opts.offline {
                return Err(Fail::soft(
                    Failure::OfflineRefused,
                    format!("offline, and the checksum of {url} is not known yet"),
                ));
            }
            let side = work.join(format!("{name}.sums"));
            self.download(tool, &mirrored(self, &sums.url), &side)?;
            let text = fs::read_to_string(&side).unwrap_or_default();
            let Some(hex) = digest_in(&text, sums) else {
                return Err(Fail::hard(
                    Failure::ChecksumMismatch,
                    format!(
                        "{} gives no {} for {}",
                        sums.url,
                        sums.algorithm.to_ascii_uppercase(),
                        sums.name
                    ),
                ));
            };
            want = Some((format!("{}:{hex}", sums.algorithm), Origin::Upstream));
        }

        let record = |digest: String, origin: Origin, bytes: u64| FetchRecord {
            url: url.to_owned(),
            from: from.clone(),
            digest,
            origin,
            bytes,
        };
        let digest_of = |path: &Path, algorithm: &str| -> Result<(String, u64), Fail> {
            let found = hash::digest_file(path).map_err(|e| io_failed("hashing", e))?;
            let hex = match algorithm {
                "sha256" => found.sha256,
                "sha512" => found.sha512,
                _ => found.blake3,
            };
            Ok((format!("{algorithm}:{hex}"), found.bytes))
        };
        let algorithm = |digest: &str| digest.split(':').next().unwrap_or("blake3").to_owned();
        let cache_path = |digest: &str| downloads.join(digest.replace(':', "-"));

        if let Some((digest, origin)) = &want {
            let cached = cache_path(digest);
            if cached.is_file() {
                sized(&cached)?;
                let (found, bytes) = digest_of(&cached, &algorithm(digest))?;
                if &found == digest {
                    fs::copy(&cached, &dest).map_err(|e| io_failed("download cache", e))?;
                    self.event("download-cache-hit", tool, url);
                    return Ok((record(found, *origin, bytes), dest));
                }
                // A damaged cached file is fetched again, once.
                let _ = fs::remove_file(&cached);
                self.event("download-cache-corrupt", tool, url);
                notes.push("a cached download was damaged; fetched again".to_owned());
            }
        }
        if self.opts.offline {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                format!("offline, and {url} is not in the download cache"),
            ));
        }
        self.download(tool, &from, &dest)?;
        if let Err(fail) = sized(&dest) {
            let _ = fs::remove_file(&dest);
            self.event("size-mismatch", tool, url);
            return Err(fail);
        }
        // A signature is checked when the file is first seen; once its
        // digest is recorded, the digest is what holds it.
        let signed = match (signature, recorded) {
            (Some((signature, search)), None) => {
                self.verify_signature(tool, signature, &dest, work, search)?;
                true
            }
            _ => false,
        };
        let (digest, origin, bytes) = match want {
            Some((digest, origin)) => {
                let (found, bytes) = digest_of(&dest, &algorithm(&digest))?;
                if found != digest {
                    let _ = fs::remove_file(&dest);
                    self.event("checksum-mismatch", tool, url);
                    return Err(Fail::hard(
                        Failure::ChecksumMismatch,
                        format!(
                            "{from}: got {found}, the {} digest is {digest}; nothing was installed",
                            origin.name()
                        ),
                    ));
                }
                (digest, origin, bytes)
            }
            None if signed => {
                let (found, bytes) = digest_of(&dest, "sha256")?;
                (found, Origin::Signed, bytes)
            }
            None => {
                let (found, bytes) = digest_of(&dest, "blake3")?;
                (found, Origin::Tofu, bytes)
            }
        };
        let cached = cache_path(&digest);
        let staged = downloads.join(format!(".{}.{name}", crate::store::writer()));
        fs::copy(&dest, &staged)
            .and_then(|_| fs::rename(&staged, &cached))
            .map_err(|e| io_failed("download cache", e))?;
        Ok((record(digest, origin, bytes), dest))
    }

    /// Checks a download against its detached signature with `minisign`
    /// and the declared key, or `gpg` and the declared keyring in a
    /// scratch home, found on the installer's PATH.
    fn verify_signature(
        &self,
        tool: &str,
        signature: &Sig,
        file: &Path,
        work: &Path,
        search: &str,
    ) -> Result<(), Fail> {
        let program = match signature.kind {
            SignatureKind::Minisign => "minisign",
            SignatureKind::Pgp => "gpg",
        };
        let Some(exe) = sys::which(program, search) else {
            return Err(Fail::hard(
                Failure::VerifierMissing,
                format!(
                    "{} is signed and {program} is not on PATH to check it; install {program}",
                    file_name(&signature.url)
                ),
            ));
        };
        let sig_file = work.join(format!(
            "{}.signature",
            file.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        self.download(tool, &mirrored(self, &signature.url), &sig_file)?;
        let command = |args: &[&std::ffi::OsStr]| {
            let mut command = Command::new(&exe);
            command
                .args(args)
                .env_clear()
                .envs(&self.opts.env)
                .stdin(Stdio::null());
            command
        };
        let invalid = |done: &proc::Captured| {
            Fail::hard(
                Failure::SignatureInvalid,
                format!(
                    "{program} does not accept the signature of {}: {}",
                    file.display(),
                    done.status()
                ),
            )
            .detail(done.tail(600))
        };
        match signature.kind {
            SignatureKind::Minisign => {
                let Some(key) = &signature.key else {
                    return Err(Fail::hard(
                        Failure::Declaration,
                        "a minisign signature needs key=",
                    ));
                };
                let done = proc::run(
                    command(&[
                        "-V".as_ref(),
                        "-q".as_ref(),
                        "-m".as_ref(),
                        file.as_os_str(),
                        "-x".as_ref(),
                        sig_file.as_os_str(),
                        "-P".as_ref(),
                        key.as_ref(),
                    ]),
                    proc::limit::VERIFY,
                )
                .map_err(|e| io_failed(program, e))?;
                if !done.ok() {
                    return Err(invalid(&done));
                }
            }
            SignatureKind::Pgp => {
                let home = work.join("gnupg");
                fs::create_dir_all(&home).map_err(|e| io_failed("gpg home", e))?;
                let _ = sys::set_mode(&home, 0o700);
                let keyring = match (&signature.keyring_text, &signature.keyring) {
                    (Some(text), _) => {
                        let path = work.join("keyring.asc");
                        fs::write(&path, text).map_err(|e| io_failed("keyring", e))?;
                        path
                    }
                    (None, Some(path)) => path.clone(),
                    (None, None) => {
                        return Err(Fail::hard(
                            Failure::Declaration,
                            "a pgp signature needs keyring=",
                        ));
                    }
                };
                // The keyring is made a plain key file, which needs no
                // agent, and the signature checked against it alone.
                let ring = work.join("keyring.gpg");
                let import = proc::run(
                    command(&[
                        "--batch".as_ref(),
                        "--yes".as_ref(),
                        "--homedir".as_ref(),
                        home.as_os_str(),
                        "--output".as_ref(),
                        ring.as_os_str(),
                        "--dearmor".as_ref(),
                        keyring.as_os_str(),
                    ]),
                    proc::limit::VERIFY,
                )
                .map_err(|e| io_failed(program, e))?;
                if !import.ok() {
                    return Err(Fail::hard(
                        Failure::Declaration,
                        format!("the keyring {} does not read", keyring.display()),
                    )
                    .detail(import.tail(600)));
                }
                let done = proc::run(
                    command(&[
                        "--batch".as_ref(),
                        "--homedir".as_ref(),
                        home.as_os_str(),
                        "--no-default-keyring".as_ref(),
                        "--keyring".as_ref(),
                        ring.as_os_str(),
                        "--trust-model".as_ref(),
                        "always".as_ref(),
                        "--verify".as_ref(),
                        sig_file.as_os_str(),
                        file.as_os_str(),
                    ]),
                    proc::limit::VERIFY,
                )
                .map_err(|e| io_failed(program, e))?;
                if !done.ok() {
                    return Err(invalid(&done));
                }
            }
        }
        self.event("signature-verified", tool, &signature.url);
        Ok(())
    }

    fn unpack(
        &self,
        how: &Unpacking<'_>,
        source: &Path,
        build: &Path,
        work: &Path,
        env: &BTreeMap<String, String>,
    ) -> Result<(), Fail> {
        let io = |e: std::io::Error| io_failed("unpack", e);
        let path = env.get("PATH").cloned().unwrap_or_default();
        let tool = |name: &str| -> Result<Command, Fail> {
            let exe = sys::which(name, &path)
                .ok_or_else(|| install_failed(format!("{name} is not on PATH")))?;
            let mut command = Command::new(exe);
            command.env_clear().envs(env).stdin(Stdio::null());
            Ok(command)
        };
        let check = |done: proc::Captured, what: &str| {
            if done.ok() {
                Ok(())
            } else {
                Err(install_failed(format!("{what} failed: {}", done.status()))
                    .detail(done.tail(600)))
            }
        };
        let fetched_name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = match how.kind {
            UnpackKind::Auto => UnpackKind::by_name(&fetched_name),
            kind => kind,
        };
        let name = how.name;
        if kind == UnpackKind::Deb {
            // The package's files are a tar archive inside it, compressed
            // as the package chose (zstd in Ubuntu's): dpkg-deb reads it
            // out uncompressed, and it is unpacked as any tar is, its
            // links judged the same way.
            let tar = work.join(format!("{fetched_name}.tar"));
            let out = File::create(&tar).map_err(io)?;
            let mut command = tool("dpkg-deb")?;
            command.arg("--fsys-tarfile").arg(source);
            let done = proc::run_into(command, proc::limit::UNPACK, Some(out)).map_err(io)?;
            if !done.ok() {
                return Err(
                    install_failed(format!("dpkg-deb failed: {}", done.status()))
                        .detail(done.tail(600)),
                );
            }
            let inner = Unpacking {
                kind: UnpackKind::Tar,
                ..*how
            };
            let unpacked = self.unpack(&inner, &tar, build, work, env);
            let _ = fs::remove_file(&tar);
            return unpacked;
        }
        match kind {
            UnpackKind::Gunzip | UnpackKind::None | UnpackKind::Auto | UnpackKind::Deb => {
                let default = match kind {
                    UnpackKind::Gunzip => fetched_name
                        .strip_suffix(".gz")
                        .unwrap_or(&fetched_name)
                        .to_owned(),
                    _ => fetched_name,
                };
                let target = build.join(name.unwrap_or(&default));
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(io)?;
                }
                if kind == UnpackKind::Gunzip {
                    let out = File::create(&target).map_err(io)?;
                    let mut command = tool("gzip")?;
                    command.arg("-dc").arg(source);
                    // stdout goes to the file; only stderr is captured.
                    let done =
                        proc::run_into(command, proc::limit::UNPACK, Some(out)).map_err(io)?;
                    if !done.ok() {
                        return Err(install_failed(format!("gzip failed: {}", done.status()))
                            .detail(done.tail(600)));
                    }
                } else {
                    fs::copy(source, &target).map_err(io)?;
                }
                sys::set_mode(&target, 0o755).map_err(io)?;
            }
            UnpackKind::Tar
            | UnpackKind::TarGz
            | UnpackKind::TarXz
            | UnpackKind::TarBz2
            | UnpackKind::Zip
            | UnpackKind::Pkg => {
                let target = match name {
                    Some(name) => build.join(name),
                    None => build.to_path_buf(),
                };
                fs::create_dir_all(&target).map_err(io)?;
                // Straight into the target when nothing is dropped and
                // tar can drop it itself; else into a scratch directory
                // whose wanted part is moved over.
                let direct = how.strip_prefix.is_none()
                    && (how.strip == 0 || kind != UnpackKind::Zip && kind != UnpackKind::Pkg);
                let out = if direct {
                    target.clone()
                } else {
                    work.join(format!("{fetched_name}.unpacked"))
                };
                if !direct {
                    let _ = sys::remove_tree(&out);
                    if kind != UnpackKind::Pkg {
                        fs::create_dir_all(&out).map_err(io)?;
                    }
                }
                match kind {
                    UnpackKind::Zip => {
                        let mut command = tool("unzip")?;
                        command.arg("-q").arg("-o").arg(source).arg("-d").arg(&out);
                        check(
                            proc::run(command, proc::limit::UNPACK).map_err(io)?,
                            "unzip",
                        )?;
                    }
                    UnpackKind::Pkg => {
                        // pkgutil writes the directory itself.
                        let into = if direct {
                            work.join("pkg.expanded")
                        } else {
                            out.clone()
                        };
                        let _ = sys::remove_tree(&into);
                        let mut command = tool("pkgutil")?;
                        command.arg("--expand-full").arg(source).arg(&into);
                        check(
                            proc::run(command, proc::limit::UNPACK).map_err(io)?,
                            "pkgutil",
                        )?;
                        if direct {
                            move_children(&into, &target).map_err(io)?;
                        }
                    }
                    _ => {
                        // tar tells gzip, xz, bzip2 and zstd apart by the
                        // archive's content.
                        let flag = match kind {
                            UnpackKind::TarGz => "-xzf",
                            UnpackKind::TarXz => "-xJf",
                            UnpackKind::TarBz2 => "-xjf",
                            _ => "-xf",
                        };
                        // The links are judged from the archive's listing
                        // before anything is written: a host's tar may
                        // write a link that leads out as something else,
                        // which the walk after extraction cannot see.
                        let list = flag.replacen('x', "t", 1);
                        let mut names = tool("tar")?;
                        names.arg(&list).arg(source);
                        let names = proc::run(names, proc::limit::UNPACK).map_err(io)?;
                        check_captured(&names, "tar")?;
                        let mut verbose = tool("tar")?;
                        verbose.arg(list.replacen('t', "tv", 1)).arg(source);
                        let verbose = proc::run(verbose, proc::limit::UNPACK).map_err(io)?;
                        check_captured(&verbose, "tar")?;
                        let skip = if how.strip_prefix.is_some() {
                            how.strip_prefix
                                .map_or(0, |prefix| Path::new(prefix).components().count())
                        } else {
                            how.strip as usize
                        };
                        listed_links_stay_inside(
                            &String::from_utf8_lossy(&names.stdout),
                            &String::from_utf8_lossy(&verbose.stdout),
                            skip,
                        )?;
                        let mut command = tool("tar")?;
                        command
                            .arg(flag)
                            .arg(source)
                            .arg("-C")
                            .arg(&out)
                            .arg("--no-same-owner");
                        if direct {
                            command.arg(format!("--strip-components={}", how.strip));
                        }
                        check(proc::run(command, proc::limit::UNPACK).map_err(io)?, "tar")?;
                    }
                }
                if !direct {
                    let mut level = vec![out.clone()];
                    if let Some(prefix) = how.strip_prefix {
                        let inner = out.join(prefix);
                        if !inner.is_dir() {
                            return Err(install_failed(format!(
                                "the archive {fetched_name} holds no directory {prefix}"
                            )));
                        }
                        level = vec![inner];
                    } else {
                        // Members `strip` levels down move into the target.
                        for _ in 0..how.strip {
                            let mut next = Vec::new();
                            for dir in &level {
                                for entry in fs::read_dir(dir).map_err(io)?.flatten() {
                                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                                        next.push(entry.path());
                                    }
                                }
                            }
                            level = next;
                        }
                    }
                    for dir in &level {
                        move_children(dir, &target).map_err(io)?;
                    }
                    let _ = sys::remove_tree(&out);
                }
            }
        }
        links_stay_inside(build)
    }
}

/// How one unpack step unpacks.
#[derive(Clone, Copy)]
struct Unpacking<'a> {
    kind: UnpackKind,
    name: Option<&'a str>,
    strip: u32,
    strip_prefix: Option<&'a str>,
}

/// Moves every entry of `from` into `to`.
fn move_children(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let dest = to.join(entry.file_name());
        if dest.is_dir() && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            move_children(&entry.path(), &dest)?;
        } else {
            fs::rename(entry.path(), dest)?;
        }
    }
    Ok(())
}

/// Where `target`, a link's text in `dir`, leads as the kernel resolves
/// it: a component that is a link is followed before the next is read
/// (`s/..` is the parent of what `s` names). `None` past 40 links.
fn resolve_link(dir: &Path, target: &Path, hops: &mut u32) -> Option<PathBuf> {
    let mut at = if target.is_absolute() {
        PathBuf::from("/")
    } else {
        dir.to_path_buf()
    };
    for part in target.components() {
        match part {
            Component::Normal(name) => {
                let next = at.join(name);
                match fs::symlink_metadata(&next) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        *hops += 1;
                        if *hops > 40 {
                            return None;
                        }
                        let inner = fs::read_link(&next).ok()?;
                        at = resolve_link(&at, &inner, hops)?;
                    }
                    _ => at = next,
                }
            }
            Component::ParentDir => {
                at.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => at = PathBuf::from("/"),
        }
    }
    Some(at)
}

/// Refuses an unpacked tree with a symbolic link that leads out of it,
/// followed as the kernel follows it (through the links on its way).
fn links_stay_inside(build: &Path) -> Result<(), Fail> {
    let build = &fs::canonicalize(build).unwrap_or_else(|_| build.to_path_buf());
    let mut pending = vec![build.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_symlink() {
                let target = fs::read_link(entry.path()).unwrap_or_default();
                let resolved = resolve_link(&dir, &target, &mut 0);
                if !resolved.is_some_and(|resolved| resolved.starts_with(build)) {
                    return Err(install_failed(format!(
                        "the archive has a link that leads out of the entry: {}",
                        entry.path().display()
                    )));
                }
            }
        }
    }
    Ok(())
}

fn check_captured(done: &proc::Captured, what: &str) -> Result<(), Fail> {
    if done.ok() {
        Ok(())
    } else {
        Err(install_failed(format!("{what} failed: {}", done.status())).detail(done.tail(600)))
    }
}

/// Refuses a tar listing (`tar -t` beside `tar -tv`) with a link that
/// leaves the entry once `skip` components are dropped, followed through
/// the archive's other links; a listing that does not pair is refused.
fn listed_links_stay_inside(names: &str, verbose: &str, skip: usize) -> Result<(), Fail> {
    let names: Vec<&str> = names.lines().collect();
    let verbose: Vec<&str> = verbose.lines().collect();
    if names.len() != verbose.len() {
        return Err(install_failed(
            "the archive's listing could not be read: tar -t and tar -tv list different members",
        ));
    }
    let mut links: BTreeMap<Vec<String>, String> = BTreeMap::new();
    for (name, line) in names.iter().zip(&verbose) {
        if !line.starts_with('l') {
            continue;
        }
        let marker = format!("{} -> ", name.trim_end_matches('/'));
        let Some(at) = line.find(&marker) else {
            return Err(install_failed(format!(
                "the archive's listing could not be read: no link target for {name}"
            )));
        };
        let parts: Vec<String> = Path::new(name)
            .components()
            .filter_map(|part| match part {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        if parts.len() <= skip {
            continue;
        }
        links.insert(parts[skip..].to_vec(), line[at + marker.len()..].to_owned());
    }
    for (path, target) in &links {
        let dir = &path[..path.len() - 1];
        if listed_resolve(&links, dir, target, &mut 0).is_none() {
            return Err(install_failed(format!(
                "the archive has a link that leads out of the entry: {}",
                path.join("/")
            )));
        }
    }
    Ok(())
}

/// Where `target`, a link's text in `dir`, leads among the archive's
/// `links`, relative to the entry; `None` when it rises above the entry,
/// is absolute or passes 40 links.
fn listed_resolve(
    links: &BTreeMap<Vec<String>, String>,
    dir: &[String],
    target: &str,
    hops: &mut u32,
) -> Option<Vec<String>> {
    if target.starts_with('/') {
        return None;
    }
    let mut at = dir.to_vec();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                at.pop()?;
            }
            name => {
                at.push(name.to_owned());
                if let Some(inner) = links.get(&at) {
                    *hops += 1;
                    if *hops > 40 {
                        return None;
                    }
                    at.pop();
                    at = listed_resolve(links, &at, inner, hops)?;
                }
            }
        }
    }
    Some(at)
}

/// The mark of every regular file of a served entry: its path relative
/// to the prefix, its size and its SHA-256. A special file refuses the
/// entry, as a link out of it does.
fn served_tree(prefix: &Path) -> Result<Vec<TreeFile>, Fail> {
    links_stay_inside(prefix)?;
    let mut paths = std::collections::BTreeSet::new();
    walk_files(prefix, prefix, &mut paths);
    let mut tree = Vec::new();
    for path in paths {
        let file = prefix.join(&path);
        let meta = fs::symlink_metadata(&file).map_err(|e| io_failed(&path, e))?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            continue;
        }
        if !kind.is_file() {
            return Err(install_failed(format!(
                "the entry holds {path}, which is no regular file, directory or link"
            )));
        }
        let (sha256, bytes) = hash::sha256_file(&file).map_err(|e| io_failed(&path, e))?;
        tree.push(TreeFile {
            path,
            bytes,
            sha256,
            stat: sys::stat(&meta),
        });
    }
    Ok(tree)
}

/// Every file under `dir`, relative to `base`, `/`-separated.
fn walk_files(base: &Path, dir: &Path, out: &mut std::collections::BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk_files(base, &path, out),
            Ok(_) => {
                if let Ok(relative) = path.strip_prefix(base) {
                    out.insert(relative.to_string_lossy().replace('\\', "/"));
                }
            }
            Err(_) => {}
        }
    }
}

thread_local! {
    /// Set while a key is computed only to compare it with an entry the
    /// store holds: a digest list never read is then no reason to fetch
    /// one, and the key is unknown.
    static KEPT_LISTS_ONLY: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the digest lists the download cache keeps and no
/// other: a key that needs a list never read fails instead of fetching
/// it.
pub(crate) fn with_kept_lists<T>(f: impl FnOnce() -> T) -> T {
    let before = KEPT_LISTS_ONLY.with(|only| only.replace(true));
    let out = f();
    KEPT_LISTS_ONLY.with(|only| only.set(before));
    out
}

/// Whether `have` stands to `bound` as its operator says: `>=2.39`,
/// `< 15`, `=26.6`.
fn compare(have: &str, bound: &str, condition: &str) -> Result<bool, String> {
    let (op, bound) = [">=", "<=", ">", "<", "="]
        .iter()
        .find_map(|op| bound.strip_prefix(op).map(|rest| (*op, rest)))
        .ok_or_else(|| format!("`{condition}` compares with nothing"))?;
    let order = versions::compare(have, bound.trim());
    Ok(match op {
        ">=" => order.is_ge(),
        "<=" => order.is_le(),
        ">" => order.is_gt(),
        "<" => order.is_lt(),
        _ => order.is_eq(),
    })
}
