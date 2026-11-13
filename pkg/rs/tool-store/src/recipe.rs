//! The recipe provider: normalising a recipe, keying its entry, and
//! building the entry under its lock.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use crate::decl::{Recipe, Step, ToolDecl, UnpackKind};
use crate::lock::Origin;
use crate::pin::{self, Pin};
use crate::store::{Draft, Facts, Fail, Store, join_path, safe};
use crate::template::Template;
use crate::{Failure, FetchRecord, Provenance, Resolved, hash, proc, sys};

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

/// A step with everything known before the build substituted.
enum NStep {
    Fetch {
        url: String,
        pinned: Option<String>,
        sums: Option<String>,
    },
    Unpack {
        kind: UnpackKind,
        name: Option<String>,
        strip: u32,
    },
    Run {
        argv: Vec<Template>,
        env: Vec<(String, Template)>,
        cwd: Template,
        network: bool,
    },
}

/// A recipe ready to look up or build.
struct Plan {
    steps: Vec<NStep>,
    bins: Vec<(String, String)>,
    relocatable: bool,
    version: Option<String>,
    moving: bool,
    recipe_hash: String,
    key: String,
    input_keyed: bool,
    requires: Vec<Arc<Resolved>>,
    notes: Vec<String>,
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
        })
    }

    /// Reads a marker; `None` when it is absent or not a marker.
    pub(crate) fn read(marker: &Path) -> Option<Self> {
        let text = fs::read_to_string(marker).ok()?;
        Self::from_json(&serde_json::from_str(&text).ok()?)
    }

    /// The execution-time integrity check: every declared executable
    /// still has the content the installer left.
    pub(crate) fn intact(&self, prefix: &Path) -> bool {
        self.bins.iter().all(|(_, path, digest)| {
            fs::canonicalize(prefix.join(path))
                .and_then(|real| hash::blake3_file(&real))
                .is_ok_and(|found| &found == digest)
        })
    }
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
fn mirrored(store: &Store, url: &str) -> String {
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

/// The SHA-256 a sums file gives for `name`. Read: `<hex>  <name>`,
/// `<hex> *<name>`, `SHA256 (<name>) = <hex>`, and a file that holds a
/// single digest.
fn sum_for(text: &str, name: &str) -> Option<String> {
    let is_hex = |word: &str| word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit());
    let mut all = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let (digest, file) = if let Some(rest) = line.strip_prefix("SHA256 (") {
            match rest.split_once(") = ") {
                Some((file, digest)) => (digest.trim(), Some(file)),
                None => continue,
            }
        } else {
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some(digest), file) => (digest, file.map(|file| file.trim_start_matches('*'))),
                _ => continue,
            }
        };
        if !is_hex(digest) {
            continue;
        }
        let digest = digest.to_ascii_lowercase();
        if file.is_some_and(|file| file == name || file.ends_with(&format!("/{name}"))) {
            return Some(digest);
        }
        all.push(digest);
    }
    match all.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

impl Store {
    /// Normalises the recipe and derives its key.
    fn plan(&self, decl: &ToolDecl, recipe: &Recipe, pin: Option<&Pin>) -> Result<Plan, Fail> {
        let declaration = |cause: String| Fail::hard(Failure::Declaration, cause);
        let version = pin.map(|pin| pin.value.clone());
        let platform = self.platform;
        // `{os}` and `{arch}` go through the spelling maps; a map without
        // the host's entry means the upstream has no such variant.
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
                    os: &[(String, String)],
                    arch: &[(String, String)],
                    url: Option<&str>,
                    deferred: bool|
         -> Result<Template, Fail> {
            let missing = std::cell::RefCell::new(None);
            let lookup = |name: &str| -> Option<String> {
                let spelled = match name {
                    "version" => return version.clone(),
                    "triple" => return Some(platform.triple()),
                    "platform" => return Some(platform.id()),
                    "url" => return url.map(str::to_owned),
                    // A fetch may name a file of the repository; a step
                    // that runs binds it when it runs.
                    "repo" if !deferred => {
                        return Some(self.repo.to_string_lossy().into_owned());
                    }
                    "os" => spell(os, platform.os_name(), "operating-system"),
                    "arch" => spell(arch, platform.arch_name(), "architecture"),
                    _ => return None,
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
                if name == "version" {
                    return Err(declaration(
                        "the recipe uses {version} and the tool has no pin".to_owned(),
                    ));
                }
                if !(deferred && late) {
                    return Err(declaration(format!(
                        "`{text}`: unknown placeholder `{{{name}}}`"
                    )));
                }
            }
            Ok(template)
        };
        let plain = |template: Template| template.canonical().replace("{{", "{").replace("}}", "}");

        let mut steps = Vec::new();
        let mut canon = Vec::new();
        for step in &recipe.steps {
            match step {
                Step::Fetch(fetch) => {
                    let os = if fetch.os.is_empty() {
                        &recipe.os
                    } else {
                        &fetch.os
                    };
                    let arch = if fetch.arch.is_empty() {
                        &recipe.arch
                    } else {
                        &fetch.arch
                    };
                    let url = plain(bind(&fetch.url, os, arch, None, false)?);
                    let pinned = [Some(platform.id()), Some(platform.os_arch()), None]
                        .iter()
                        .find_map(|want| {
                            fetch.sha256.iter().find(|digest| &digest.platform == want)
                        })
                        .map(|digest| digest.hex.to_ascii_lowercase());
                    if let Some(hex) = &pinned
                        && !(hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    {
                        return Err(declaration(format!("`{hex}` is not a SHA-256")));
                    }
                    let sums = match &fetch.sha256_from {
                        Some(from) => Some(plain(bind(from, os, arch, Some(&url), false)?)),
                        None => None,
                    };
                    canon.push(json!(["fetch", url, pinned, sums]));
                    steps.push(NStep::Fetch { url, pinned, sums });
                }
                Step::Unpack(unpack) => {
                    let name = match &unpack.name {
                        Some(name) => {
                            let name = plain(bind(name, &recipe.os, &recipe.arch, None, false)?);
                            if !contained(&name) {
                                return Err(declaration(format!(
                                    "unpack as=`{name}` must stay inside the prefix"
                                )));
                            }
                            Some(name)
                        }
                        None => None,
                    };
                    canon.push(json!(["unpack", unpack.kind.name(), name, unpack.strip]));
                    steps.push(NStep::Unpack {
                        kind: unpack.kind,
                        name,
                        strip: unpack.strip,
                    });
                }
                Step::Run(run) => {
                    if run.argv.is_empty() {
                        return Err(declaration("a run step has no command".to_owned()));
                    }
                    let late = |text: &str| bind(text, &recipe.os, &recipe.arch, None, true);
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
        let mut bins = Vec::new();
        for bin in &recipe.bins {
            let path = plain(bind(&bin.path, &recipe.os, &recipe.arch, None, false)?);
            if !contained(&path) {
                return Err(declaration(format!(
                    "bin {} `{path}` must be a path inside the prefix",
                    bin.name
                )));
            }
            if Path::new(&path).file_name().and_then(|name| name.to_str()) != Some(&bin.name) {
                return Err(declaration(format!(
                    "bin {} must be the file name of its path `{path}`",
                    bin.name
                )));
            }
            bins.push((bin.name.clone(), path));
        }
        if bins.is_empty() {
            return Err(declaration("the recipe declares no bin".to_owned()));
        }
        let normalised = json!([recipe.relocatable, canon, bins]).to_string();
        let recipe_hash = hash::blake3_text(&normalised);

        let mut requires = Vec::new();
        let mut required_versions = Vec::new();
        for name in &recipe.requires {
            let resolved = self.resolve(name).map_err(|error| {
                Fail::soft(error.kind, format!("requires {name}: {}", error.cause))
                    .detail(error.detail)
            })?;
            required_versions.push(json!([name, resolved.version]));
            requires.push(resolved);
        }
        required_versions.sort_by_key(Value::to_string);

        let mut notes = Vec::new();
        let inputs = if recipe.inputs.is_empty() {
            None
        } else {
            let (digest, count) =
                hash::inputs_hash(&self.repo, &recipe.inputs, self.opts.files.as_deref())
                    .map_err(declaration)?;
            notes.push(format!("{count} input file(s) hashed"));
            Some(digest)
        };
        let identity = json!([
            SCHEMA,
            decl.name,
            version,
            platform.id(),
            recipe_hash,
            required_versions,
            inputs,
        ]);
        let key = hash::blake3_text(&identity.to_string())[..32].to_owned();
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
        })
    }

    /// The entry directory of a plan: `(prefix, marker)`.
    fn entry_paths(&self, tool: &str, plan: &Plan) -> (PathBuf, PathBuf) {
        let dir = self
            .root
            .join("entries")
            .join(safe(tool))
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
    ) -> Result<Draft, Fail> {
        let tool = decl.name.as_str();
        let plan = self.plan(decl, recipe, pin)?;
        let (prefix, marker) = self.entry_paths(tool, &plan);
        let mut notes = plan.notes.clone();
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
            Draft {
                version: meta.resolved.clone().or_else(|| plan.version.clone()),
                provenance: Provenance::Store(plan.key.clone()),
                bins: plan
                    .bins
                    .iter()
                    .map(|(name, path)| (name.clone(), prefix.join(path)))
                    .collect(),
                facts: meta.facts,
                prefix: Some(prefix.clone()),
                recipe: Some(plan.recipe_hash.clone()),
                installed,
                fetches: meta.fetches,
                notes,
            }
        };

        let present = Meta::read(&marker).filter(|_| prefix.is_dir());
        if !force
            && let Some(meta) = &present
            && meta.intact(&prefix)
        {
            return Ok(adopt(meta.clone(), false, notes));
        }
        if self.opts.no_install {
            return Err(Fail::soft(
                Failure::Missing,
                if present.is_some() {
                    "the store entry is damaged (no-install)"
                } else {
                    "not in the store (no-install)"
                },
            ));
        }
        let locked = self.locked(tool);
        if self.opts.frozen {
            let pin_value = pin.map(|pin| pin.value.as_str());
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
                None => {
                    return Err(Fail::hard(
                        Failure::LockMismatch,
                        "the frozen lock has no entry for this tool; nothing was installed",
                    ));
                }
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
                sys::lock_exclusive(&lock, true).map_err(|e| io_failed("entry lock", e))?;
            }
            let present = Meta::read(&marker).filter(|_| prefix.is_dir());
            if !force
                && let Some(meta) = &present
                && meta.intact(&prefix)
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
                && let Some((_, path)) = plan.bins.first()
                && let Ok(real) = fs::canonicalize(prefix.join(path))
                && let Ok(mut file) = fs::OpenOptions::new().append(true).open(real)
            {
                let _ = file.write_all(b"\0fault");
            }
            if meta.intact(&prefix) {
                return Ok(adopt(meta, true, notes));
            }
            drop(lock);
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
            for (name, path) in &plan.bins {
                let file = build.join(path);
                if !file.is_file() {
                    return Err(install_failed(format!(
                        "the recipe did not produce {name} at {path}"
                    )));
                }
                if !sys::is_executable(&file) {
                    return Err(install_failed(format!(
                        "{path} is not executable after the recipe's steps"
                    )));
                }
            }
            if plan.relocatable {
                if let Some(parent) = prefix.parent() {
                    fs::create_dir_all(parent).map_err(|e| io_failed("entry directory", e))?;
                }
                fs::rename(&build, prefix).map_err(|e| io_failed("placing the entry", e))?;
            }
            let root = fs::canonicalize(prefix).map_err(|e| io_failed("entry", e))?;
            let mut bins = Vec::new();
            for (name, path) in &plan.bins {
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
            let placed: Vec<(String, PathBuf)> = plan
                .bins
                .iter()
                .map(|(name, path)| (name.clone(), prefix.join(path)))
                .collect();
            let mut extra = self.needs_dirs(decl);
            for required in &plan.requires {
                extra.extend(required.path_dirs());
            }
            let facts = self
                .probe(decl, &placed, &extra, true)
                .map_err(|e| install_failed(format!("the installed tool does not run: {e}")))?;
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
                NStep::Fetch { url, pinned, sums } => {
                    let (record, file) = self.fetch(
                        tool,
                        url,
                        pinned.as_deref(),
                        sums.as_deref(),
                        work,
                        known,
                        notes,
                    )?;
                    fetches.push(record);
                    fetched = Some(file);
                }
                NStep::Unpack { kind, name, strip } => {
                    let Some(source) = &fetched else {
                        return Err(Fail::hard(
                            Failure::Declaration,
                            "an unpack step has no fetch before it",
                        ));
                    };
                    self.unpack(*kind, name.as_deref(), *strip, source, build, work, &env)?;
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
                    let mut command = Command::new(exe);
                    command
                        .args(&argv[1..])
                        .env_clear()
                        .envs(&env)
                        .current_dir(finish(cwd)?)
                        .stdin(Stdio::from(stdin));
                    let done = proc::run(command, None).map_err(|e| io_failed(&argv[0], e))?;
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

    fn download(&self, tool: &str, url: &str, out: &Path) -> Result<(), Fail> {
        let default: Vec<String> = FETCHER.iter().map(|&arg| arg.to_owned()).collect();
        let argv = self.opts.fetcher.as_ref().unwrap_or(&default);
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
        let done = proc::run(command, None).map_err(|e| io_failed("fetcher", e))?;
        if !done.ok() || !out.is_file() {
            return Err(
                install_failed(format!("fetching {url} failed: {}", done.status()))
                    .detail(done.tail(600)),
            );
        }
        Ok(())
    }

    /// Fetches and verifies one file into `work`.
    #[allow(clippy::too_many_arguments)]
    fn fetch(
        &self,
        tool: &str,
        url: &str,
        pinned: Option<&str>,
        sums: Option<&str>,
        work: &Path,
        known: &[FetchRecord],
        notes: &mut Vec<String>,
    ) -> Result<(FetchRecord, PathBuf), Fail> {
        let name = url
            .rsplit('/')
            .next()
            .map(|name| name.split(['?', '#']).next().unwrap_or(name))
            .filter(|name| contained(name))
            .unwrap_or("download");
        let dest = work.join(name);
        let from = mirrored(self, url);
        let downloads = self.root.join("downloads");
        fs::create_dir_all(&downloads).map_err(|e| io_failed("download cache", e))?;
        let recorded = known.iter().find(|record| record.url == url);

        // The digest to hold the file to, and where it comes from.
        let mut want: Option<(String, Origin)> = None;
        if let Some(hex) = pinned {
            let digest = format!("sha256:{hex}");
            if let Some(record) = recorded
                && record.digest.starts_with("sha256:")
                && record.digest != digest
            {
                return Err(Fail::hard(
                    Failure::LockMismatch,
                    format!(
                        "{url}: the declaration pins {digest}, the local lock recorded {}",
                        record.digest
                    ),
                ));
            }
            want = Some((digest, Origin::Pinned));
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
            self.download(tool, &mirrored(self, sums), &side)?;
            let text = fs::read_to_string(&side).unwrap_or_default();
            let Some(hex) = sum_for(&text, name) else {
                return Err(Fail::hard(
                    Failure::ChecksumMismatch,
                    format!("{sums} gives no SHA-256 for {name}"),
                ));
            };
            want = Some((format!("sha256:{hex}"), Origin::Upstream));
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
            let hex = if algorithm == "sha256" {
                found.sha256
            } else {
                found.blake3
            };
            Ok((format!("{algorithm}:{hex}"), found.bytes))
        };
        let algorithm = |digest: &str| digest.split(':').next().unwrap_or("blake3").to_owned();
        let cache_path = |digest: &str| downloads.join(digest.replace(':', "-"));

        if let Some((digest, origin)) = &want {
            let cached = cache_path(digest);
            if cached.is_file() {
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
            None => {
                let (found, bytes) = digest_of(&dest, "blake3")?;
                (found, Origin::Tofu, bytes)
            }
        };
        let cached = cache_path(&digest);
        let staged = downloads.join(format!(".{}.{name}", std::process::id()));
        fs::copy(&dest, &staged)
            .and_then(|_| fs::rename(&staged, &cached))
            .map_err(|e| io_failed("download cache", e))?;
        Ok((record(digest, origin, bytes), dest))
    }

    #[allow(clippy::too_many_arguments)]
    fn unpack(
        &self,
        kind: UnpackKind,
        name: Option<&str>,
        strip: u32,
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
        match kind {
            UnpackKind::Gunzip | UnpackKind::None => {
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
                    proc::prepared(&mut command);
                    // stdout goes to the file; only stderr is captured.
                    let done = command
                        .stdout(Stdio::from(out))
                        .stderr(Stdio::piped())
                        .output()
                        .map_err(io)?;
                    if !done.status.success() {
                        return Err(install_failed("gzip failed")
                            .detail(String::from_utf8_lossy(&done.stderr).into_owned()));
                    }
                } else {
                    fs::copy(source, &target).map_err(io)?;
                }
                sys::set_mode(&target, 0o755).map_err(io)?;
            }
            UnpackKind::Tar | UnpackKind::TarGz | UnpackKind::TarXz | UnpackKind::TarBz2 => {
                let target = match name {
                    Some(name) => build.join(name),
                    None => build.to_path_buf(),
                };
                fs::create_dir_all(&target).map_err(io)?;
                let flag = match kind {
                    UnpackKind::Tar => "-xf",
                    UnpackKind::TarGz => "-xzf",
                    UnpackKind::TarXz => "-xJf",
                    _ => "-xjf",
                };
                let mut command = tool("tar")?;
                command
                    .arg(flag)
                    .arg(source)
                    .arg("-C")
                    .arg(&target)
                    .arg(format!("--strip-components={strip}"))
                    .arg("--no-same-owner");
                check(proc::run(command, None).map_err(io)?, "tar")?;
            }
            UnpackKind::Zip => {
                let target = match name {
                    Some(name) => build.join(name),
                    None => build.to_path_buf(),
                };
                fs::create_dir_all(&target).map_err(io)?;
                let out = if strip == 0 {
                    target.clone()
                } else {
                    work.join(format!("{fetched_name}.unzipped"))
                };
                let mut command = tool("unzip")?;
                command.arg("-q").arg("-o").arg(source).arg("-d").arg(&out);
                check(proc::run(command, None).map_err(io)?, "unzip")?;
                if strip > 0 {
                    // Members `strip` levels down move into the target.
                    let mut level = vec![out.clone()];
                    for _ in 0..strip {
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
                    for dir in &level {
                        for entry in fs::read_dir(dir).map_err(io)?.flatten() {
                            fs::rename(entry.path(), target.join(entry.file_name())).map_err(io)?;
                        }
                    }
                    let _ = sys::remove_tree(&out);
                }
            }
        }
        links_stay_inside(build)
    }
}

/// Refuses an unpacked tree with a symbolic link that leads out of it.
fn links_stay_inside(build: &Path) -> Result<(), Fail> {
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
                let mut resolved = dir.clone();
                let mut inside = true;
                for part in target.components() {
                    match part {
                        Component::Normal(name) => resolved.push(name),
                        Component::CurDir => {}
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        Component::RootDir | Component::Prefix(_) => inside = false,
                    }
                }
                if !inside || !resolved.starts_with(build) {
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
