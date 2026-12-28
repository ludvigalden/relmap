//! Serving a request `NS.TOOL@RANGE` for a tool a carried library
//! declares: the locked version, else the newest the store holds, else
//! the newest listed; the entry keyed by what it holds and checked.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use crate::decl::{Provide, Recipe, Step, ToolDecl};
use crate::pin::Pin;
use crate::recipe::{Meta, Verified};
use crate::store::{Fail, Store, safe};
use crate::versions::{self, Range};
use crate::{Failure, LockEntry, Provenance, Resolved, Unresolved};

/// The carried library a request was passed with.
#[derive(Clone, Debug)]
pub struct Library {
    /// Its profile's name.
    pub name: String,
    /// `sha256:<hex>` of its bytes.
    pub digest: String,
}

/// Which step of the rule served a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The version the local lock records.
    Locked,
    /// The newest version the store holds a complete entry of.
    Installed,
    /// The newest version the tool lists, installed now.
    Listed,
    /// The executable on PATH, its probed version in range: asked for
    /// with `prefer_host`, and never checked against a digest.
    Host,
}

impl Chosen {
    /// The record's spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Installed => "installed",
            Self::Listed => "listed",
            Self::Host => "host",
        }
    }
}

/// A request served.
#[derive(Clone, Debug)]
pub struct Served {
    /// The tool as it resolved: version, entry, executables, downloads.
    pub resolved: Arc<Resolved>,
    /// The effective range: what the carried library accepts and the
    /// request asks, as one range.
    pub range: String,
    /// The step that chose the version.
    pub chosen: Chosen,
    /// What the check at this serve did.
    pub verified: Option<Verified>,
    /// The file a consumer holds a shared lock on while it uses a path;
    /// none for the host's executable, which the store does not keep.
    pub hold: Option<PathBuf>,
    /// Each executable's SHA-256, by name.
    pub sha256: Vec<(String, String)>,
}

impl Store {
    /// Serves `tool` of a carried library at `range` (absent: every
    /// version). `record`: inside a root, whose local lock holds the
    /// choice; outside one nothing is recorded and the lock is not read.
    pub fn serve(
        &self,
        tool: &str,
        range: Option<&str>,
        library: &Library,
        record: bool,
    ) -> Result<Served, Unresolved> {
        let started = Instant::now();
        let fail = |kind: Failure, cause: String| Unresolved {
            tool: tool.to_owned(),
            kind,
            cause,
            detail: String::new(),
            installable: false,
            busy: false,
            hints: Vec::new(),
        };
        let from = |error: Fail| Unresolved {
            installable: error.installable,
            busy: error.busy,
            detail: error.detail,
            ..fail(error.kind, error.cause)
        };
        let Some(decl) = self.tools.get(tool) else {
            return Err(fail(
                Failure::Declaration,
                format!("the carried library {} declares no such tool", library.name),
            ));
        };
        let Effective {
            ranges,
            accept,
            request,
            effective,
            narrowed,
            pinned,
        } = self.effective(decl, tool, range, library)?;
        let allows = |version: &str| {
            let pre = versions::is_pre(version);
            ranges.iter().all(|range| range.allows(version, pre))
        };

        // 1. Locked: the version the local lock records, still in range,
        // still accepted with the digests it recorded, entry complete.
        let locked = record.then(|| self.locked(tool)).flatten();
        // The version chosen, as the upstream publishes it where that
        // differs (a tag such as `jq-1.8.1`), and the step that chose it.
        let mut chosen: Option<(String, Option<String>, Chosen)> = None;
        if let Some(entry) = &locked {
            let why = if !allows(&entry.version) {
                Some(format!("is not in the effective range {effective}"))
            } else {
                match self
                    .served_entry(decl, &entry.version, entry.raw.as_deref())
                    .map_err(from)?
                {
                    None => Some(format!(
                        "has no recipe in the carried library for {}",
                        self.platform.id()
                    )),
                    Some(found)
                        if self.entry_key(&entry.provenance).as_deref()
                            != Some(found.key.as_str()) =>
                    {
                        Some("is no longer accepted with the digests it recorded".to_owned())
                    }
                    Some(found) if !found.complete && !self.opts.frozen => {
                        Some("is not in the store".to_owned())
                    }
                    Some(_) => None,
                }
            };
            match why {
                None if !self.opts.refresh || self.opts.frozen => {
                    chosen = Some((entry.version.clone(), entry.raw.clone(), Chosen::Locked));
                }
                None => {}
                Some(why) if self.opts.frozen => {
                    return Err(fail(
                        Failure::LockMismatch,
                        format!(
                            "the frozen lock records {} {}, which {why}; nothing was fetched",
                            entry.version, entry.provenance
                        ),
                    ));
                }
                Some(_) => {}
            }
        }

        // 2. Installed: the newest version the store holds complete,
        // confirmed by its key from this declaration; no key, no match.
        // Another tool's version is keyed offline, from kept lists and
        // never through a recipe that resolves.
        if chosen.is_none() && !self.opts.refresh {
            for (version, raw, own) in self.served_versions(tool) {
                if !allows(&version) {
                    continue;
                }
                if !own
                    && self.recipe_for(decl, &version).is_some_and(|recipe| {
                        recipe
                            .steps
                            .iter()
                            .any(|step| matches!(step, Step::Resolve(_)))
                    })
                {
                    continue;
                }
                let found = if own {
                    self.served_entry(decl, &version, raw.as_deref())
                } else {
                    crate::recipe::with_kept_lists(|| {
                        self.served_entry(decl, &version, raw.as_deref())
                    })
                };
                if let Ok(Some(found)) = found
                    && found.complete
                {
                    chosen = Some((version, raw, Chosen::Installed));
                    break;
                }
            }
        }

        // 3. Listed: the newest version listed in range with a recipe
        // for this platform, and, where the tool's versions say
        // `require-asset`, whose download exists: a tag published
        // without its assets is passed over.
        if chosen.is_none() {
            let listing = self.listing(decl).map_err(from)?;
            let require_asset = decl
                .versions
                .as_ref()
                .is_some_and(|source| source.require_asset);
            let mut in_range = Vec::new();
            let mut tried: Vec<String> = Vec::new();
            let mut first_error = None;
            for listed in &listing.versions {
                if !allows(&listed.version) {
                    continue;
                }
                in_range.push(listed.version.clone());
                if tried.len() >= 20 {
                    break;
                }
                let raw = Some(listed.raw.clone()).filter(|raw| *raw != listed.version);
                // Keying a version can read the digest list beside its
                // download; a tag without assets fails there, and with
                // `require-asset` is passed over as having no download.
                match self.served_entry(decl, &listed.version, raw.as_deref()) {
                    Ok(Some(_)) if !require_asset => {}
                    Ok(Some(_)) => {
                        match self
                            .with_asset(decl, &[listed], "request", false)
                            .map_err(from)?
                        {
                            Ok(_) => {}
                            Err(_) => {
                                tried.push(listed.version.clone());
                                continue;
                            }
                        }
                    }
                    Ok(None) => continue,
                    Err(error) if require_asset => {
                        tried.push(listed.version.clone());
                        first_error.get_or_insert(error);
                        continue;
                    }
                    Err(error) => return Err(from(error)),
                }
                chosen = Some((listed.version.clone(), raw, Chosen::Listed));
                break;
            }
            if chosen.is_none() && !tried.is_empty() {
                return Err(match first_error {
                    Some(error) => from(error),
                    None => fail(
                        Failure::NoVersion,
                        format!(
                            "no version in the effective range {effective}{narrowed} has its download yet (tried {})",
                            tried.join(", ")
                        ),
                    ),
                });
            }
            if chosen.is_none() {
                return Err(if in_range.is_empty() {
                    fail(
                        Failure::NoVersion,
                        format!(
                            "no version the tool lists is in the effective range {effective}{narrowed}"
                        ),
                    )
                } else {
                    fail(
                        Failure::Missing,
                        format!(
                            "no recipe of the carried library serves {} for {}",
                            in_range.join(", "),
                            self.platform.id()
                        ),
                    )
                });
            }
        }
        let Some((version, raw, chosen)) = chosen else {
            unreachable!("every step that yields nothing returns above");
        };
        let Some(recipe) = self.recipe_for(decl, &version) else {
            return Err(fail(
                Failure::Missing,
                format!("no recipe serves {version} for {}", self.platform.id()),
            ));
        };
        let mut pin = Pin::new(version.clone(), "request");
        pin.raw.clone_from(&raw);
        let pinned = pinned.as_str();
        let draft = self
            .recipe(decl, recipe, Some(&pin), &self.opts.options)
            .map_err(from)?;
        let prefix = draft.prefix.clone().unwrap_or_default();
        let key = match &draft.provenance {
            Provenance::Store(key) => key.clone(),
            other => other.to_string(),
        };
        let meta = Meta::read(&prefix.with_extension("ok"));
        let sha256: Vec<(String, String)> = draft
            .bins
            .iter()
            .filter_map(|(name, path)| {
                let relative = path
                    .strip_prefix(&prefix)
                    .ok()?
                    .to_string_lossy()
                    .into_owned();
                let digest = meta.as_ref()?.sha256_of(&prefix, &relative)?;
                Some((name.clone(), digest))
            })
            .collect();
        let hold = prefix.with_extension("hold");
        if let Err(error) = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&hold)
        {
            return Err(fail(
                Failure::InstallFailed,
                format!("the hold file {}: {error}", hold.display()),
            ));
        }
        let verified = self
            .verified
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .copied();
        let mut notes = draft.notes.clone();
        notes.insert(
            0,
            format!(
                "request {request} within accept {accept}{narrowed} served {version} ({})",
                chosen.name()
            ),
        );
        if record && !self.opts.frozen {
            let mut state = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            let platform = self.platform.id();
            let recorded = state.file.get(tool, &platform).cloned();
            // A version the lock already chose keeps the step that first
            // chose it.
            let step = match (&recorded, chosen) {
                (Some(old), Chosen::Locked) => old.chosen.clone(),
                _ => Some(chosen.name().to_owned()),
            };
            let entry = LockEntry {
                tool: tool.to_owned(),
                platform,
                version: version.clone(),
                pin: Some(pinned.to_owned()),
                provenance: draft.provenance.to_string(),
                recipe: draft.recipe.clone(),
                fetches: draft.fetches.clone(),
                listed: None,
                raw: raw.clone(),
                size: draft.size,
                resolved: draft.resolved.clone(),
                accept: Some(accept.clone()),
                library: Some(library.digest.clone()),
                chosen: step,
            };
            if recorded.as_ref() != Some(&entry) {
                state.dirty.insert(tool.to_owned(), entry);
            }
        }
        let resolved = Resolved {
            tool: tool.to_owned(),
            version: Some(version),
            pin: Some(pinned.to_owned()),
            provenance: draft.provenance,
            bins: draft.bins,
            facts: draft.facts,
            prefix: draft.prefix,
            env: draft.env,
            task_env: draft.task_env,
            recipe: draft.recipe,
            installed: draft.installed,
            fetches: draft.fetches,
            notes,
            unlooked: None,
            size: draft.size,
            seconds: started.elapsed().as_secs_f64(),
            inputs: None,
        };
        Ok(Served {
            resolved: Arc::new(resolved),
            range: effective,
            chosen,
            verified,
            hold: Some(hold),
            sha256,
        })
    }

    /// What a request for `decl` may be served at: the carried library's
    /// `accept`, the request's range and the map's narrowing pin, each
    /// read, and refused before anything is listed or fetched when no
    /// version can be in all of them.
    fn effective(
        &self,
        decl: &ToolDecl,
        tool: &str,
        range: Option<&str>,
        library: &Library,
    ) -> Result<Effective, Unresolved> {
        let fail = |kind: Failure, cause: String| Unresolved {
            tool: tool.to_owned(),
            kind,
            cause,
            detail: String::new(),
            installable: false,
            busy: false,
            hints: Vec::new(),
        };
        let accept = decl.accept.clone().unwrap_or_else(|| "*".to_owned());
        let request = range.unwrap_or("*");
        let parse = |text: &str, what: &str| {
            Range::parse(text).map_err(|why| fail(Failure::Declaration, format!("{what}: {why}")))
        };
        let mut ranges = vec![parse(&accept, "accept")?, parse(request, "the request")?];
        // A map that reaches the carried library narrows what it accepts
        // by its pin.
        let narrow = decl.narrow.as_ref();
        if let Some((pin, _)) = narrow {
            ranges.push(parse(pin, "the map's pin")?);
        }
        // An empty intersection is refused before anything is listed or
        // fetched.
        if !Range::overlap(&ranges.iter().collect::<Vec<_>>()) {
            let cause = match narrow {
                None => format!(
                    "no version is in both accept \"{accept}\" (carried library {}) and the request {request}",
                    library.name
                ),
                Some((pin, site)) => format!(
                    "no version is in accept \"{accept}\" (carried library {}), the request {request} and the pin \"{pin}\" ({site})",
                    library.name
                ),
            };
            return Err(fail(Failure::NoVersion, cause));
        }
        let mut written = vec![accept.as_str(), request];
        written.extend(narrow.map(|(pin, _)| pin.as_str()));
        let effective = versions::conjoin(&written);
        // How a note or a refusal names the map's narrowing.
        let narrowed = narrow.map_or_else(String::new, |(pin, site)| {
            format!(" and the pin \"{pin}\" ({site})")
        });
        // What the lock and the record say was pinned: the map's pin of a
        // carried tool, else the request.
        let pinned = narrow.map_or(request, |(pin, _)| pin.as_str()).to_owned();
        Ok(Effective {
            ranges,
            request: request.to_owned(),
            accept,
            effective,
            narrowed,
            pinned,
        })
    }

    /// Serves `tool` from the executable on PATH, when the tool's version
    /// probe finds it in the effective range (`prefer_host`). `Ok(None)`
    /// with why not, when the host has none to take: the request is then
    /// served from the store as ever. The executable is the one the probe
    /// runs, and `exe` too when the request names another; nothing is
    /// recorded, held or hashed, since the store does not keep it.
    pub fn serve_host(
        &self,
        tool: &str,
        range: Option<&str>,
        library: &Library,
        exe: Option<&str>,
    ) -> Result<Result<Served, String>, Unresolved> {
        let started = Instant::now();
        let Some(decl) = self.tools.get(tool) else {
            return Err(Unresolved {
                tool: tool.to_owned(),
                kind: Failure::Declaration,
                cause: format!("the carried library {} declares no such tool", library.name),
                detail: String::new(),
                installable: false,
                busy: false,
                hints: Vec::new(),
            });
        };
        let Effective {
            ranges,
            accept,
            request,
            effective,
            narrowed,
            pinned,
        } = self.effective(decl, tool, range, library)?;
        if decl.version.is_none() {
            return Ok(Err(
                "the library declares no version probe, so a host executable cannot be held to the range"
                    .to_owned(),
            ));
        }
        let mut names = vec![Self::exe_name(decl)];
        if let Some(exe) = exe
            && !names.iter().any(|name| name == exe)
        {
            names.push(exe.to_owned());
        }
        // The variables of the tool's host provider, as a resolution
        // from the host would set them.
        let env = decl
            .provides
            .iter()
            .find_map(|provide| match provide {
                Provide::Host { env, .. } => Some(env.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let draft = match self.host(decl, &names, &env, None) {
            Ok(draft) => draft,
            Err(error) => return Ok(Err(error.cause)),
        };
        let Some(version) = draft.version.clone() else {
            return Ok(Err("its version probe found no version".to_owned()));
        };
        let pre = versions::is_pre(&version);
        if !ranges.iter().all(|range| range.allows(&version, pre)) {
            return Ok(Err(format!(
                "it is {version}, not in the effective range {effective}"
            )));
        }
        let mut notes = draft.notes.clone();
        notes.insert(
            0,
            format!(
                "request {request} within accept {accept}{narrowed} served {version} from the host (host)"
            ),
        );
        let resolved = Resolved {
            tool: tool.to_owned(),
            version: Some(version),
            pin: Some(pinned),
            provenance: draft.provenance,
            bins: draft.bins,
            facts: draft.facts,
            prefix: None,
            env: draft.env,
            task_env: draft.task_env,
            recipe: None,
            installed: false,
            fetches: Vec::new(),
            notes,
            unlooked: None,
            size: None,
            seconds: started.elapsed().as_secs_f64(),
            inputs: None,
        };
        Ok(Ok(Served {
            resolved: Arc::new(resolved),
            range: effective,
            chosen: Chosen::Host,
            verified: None,
            hold: None,
            sha256: Vec::new(),
        }))
    }

    /// The recipe of a tool that holds for `version` on this platform.
    pub(crate) fn recipe_for<'a>(&self, decl: &'a ToolDecl, version: &str) -> Option<&'a Recipe> {
        decl.provides.iter().find_map(|provide| match provide {
            Provide::Recipe(recipe)
                if recipe
                    .when
                    .as_deref()
                    .is_none_or(|when| self.holds(when, Some(version)).unwrap_or(false)) =>
            {
                Some(recipe)
            }
            _ => None,
        })
    }

    /// The versions the store holds served entries of on this platform,
    /// newest first: each with whether a mark of `tool` names it and, if
    /// so, the version as that mark says the upstream spells it.
    fn served_versions(&self, tool: &str) -> Vec<(String, Option<String>, bool)> {
        let dir = self.root.join("entries").join("served");
        let mut found: Vec<(String, Option<String>, bool)> = Vec::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let version = entry.file_name().to_string_lossy().into_owned();
            if safe(&version) != version {
                continue;
            }
            let marks = entry.path().join(self.platform.id());
            if !marks.is_dir() {
                continue;
            }
            let metas: Vec<Meta> = std::fs::read_dir(&marks)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|mark| mark.path().extension().is_some_and(|ext| ext == "ok"))
                .filter_map(|mark| Meta::read(&mark.path()))
                .collect();
            // Another tool's spelling is no spelling of this one's.
            let own = metas.iter().find(|meta| meta.tool == tool);
            let raw = own.and_then(|meta| meta.raw.clone());
            found.push((version, raw, own.is_some()));
        }
        found.sort_by(|(a, ..), (b, ..)| versions::compare(b, a));
        found
    }

    /// The served entry this declaration would have at `version` on
    /// this platform: its key, and whether the store holds it complete.
    /// `None` when no recipe holds there.
    fn served_entry(
        &self,
        decl: &ToolDecl,
        version: &str,
        raw: Option<&str>,
    ) -> Result<Option<ServedEntry>, Fail> {
        let Some(recipe) = self.recipe_for(decl, version) else {
            return Ok(None);
        };
        let mut pin = Pin::new(version, "request");
        pin.raw = raw.map(str::to_owned);
        let (key, complete) = self.served_key_of(decl, recipe, &pin)?;
        Ok(Some(ServedEntry { key, complete }))
    }
}

/// The ranges a request is held to, and how notes and the lock name
/// them.
struct Effective {
    ranges: Vec<Range>,
    accept: String,
    request: String,
    /// The ranges as one.
    effective: String,
    /// ` and the pin "P" (SITE)` where a map narrows the library.
    narrowed: String,
    /// What the lock and the record say was pinned.
    pinned: String,
}

/// A served entry as a declaration would have it.
struct ServedEntry {
    key: String,
    complete: bool,
}
