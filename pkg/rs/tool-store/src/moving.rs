//! Moving pins that move by themselves: one the lock settled is listed
//! again past its re-check interval (the last listing kept under the
//! store's `versions/`), and a host at or above it stands for `latest`.

use std::cmp::Ordering;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use crate::decl::{Provide, ToolDecl};
use crate::hash;
use crate::pin::Pin;
use crate::store::Store;
use crate::sys;
use crate::versions::{self, Parts};

/// The variable that sets how often a moving pin the lock resolved is
/// listed again: a duration (`90s`, `30m`, `1h`, `1d`; a bare number is
/// seconds), `0` for every call, or `off` for never (`--refresh` only).
pub const RECHECK_VAR: &str = "RELMAP_TOOLS_RECHECK";

/// How often a moving pin is listed again where [`RECHECK_VAR`] is
/// unset: one hour.
pub const DEFAULT_RECHECK: Duration = Duration::from_secs(3600);

/// How long a listing that failed is not tried again, where the re-check
/// interval is no shorter: a run after another does not wait for a
/// network that is gone, and what stood in meanwhile does not stay.
const RETRY: Duration = Duration::from_secs(300);

/// A duration as [`RECHECK_VAR`] takes it; `None` for `off`, and for a
/// value that does not read (which is reported where it is used).
pub(crate) fn parse_interval(text: &str) -> Result<Option<Duration>, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    let at = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(at);
    let number: u64 = number.parse().map_err(|_| {
        format!("{RECHECK_VAR}={text:?} is no duration (`30m`, `1h`, `0` or `off`)")
    })?;
    let factor = match unit {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => {
            return Err(format!(
                "{RECHECK_VAR}={text:?} is no duration (`30m`, `1h`, `0` or `off`)"
            ));
        }
    };
    Ok(Some(Duration::from_secs(number.saturating_mul(factor))))
}

/// SemVer precedence: numbers, then a release above its pre-releases,
/// then the pre-releases' parts; build metadata is ignored.
pub(crate) fn precedence(a: &str, b: &str) -> Ordering {
    let strip = |version: &str| {
        let parts = Parts::parse(version);
        let core: Vec<String> = parts.numbers.iter().map(u64::to_string).collect();
        if parts.pre.is_empty() {
            core.join(".")
        } else {
            format!("{}-{}", core.join("."), parts.pre)
        }
    };
    versions::compare(&strip(a), &strip(b))
}

/// Whether a pin follows the newest version, so that a host binary at
/// or above what the lock records stands for it.
pub(crate) fn follows_newest(pin: &str) -> bool {
    pin == "latest"
}

/// The last listing of a moving pin, as kept under the store.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Checked {
    /// When it was listed, in seconds since the epoch.
    pub(crate) at: u64,
    /// The version the pin resolved to then, and as its upstream writes
    /// it; `None` where it allowed nothing, `Err` what is said of the pin
    /// where the listing failed or the version it found cannot be had.
    pub(crate) newest: Result<Option<(String, String)>, String>,
}

impl Store {
    /// The re-check interval in effect: `None` where moving pins are not
    /// listed again by themselves (`off`, offline, a frozen lock, or
    /// `--refresh`, which lists anew anyway).
    pub(crate) fn recheck_interval(&self) -> Option<Duration> {
        if self.opts.offline || self.opts.frozen || self.opts.refresh {
            return None;
        }
        match self.opts.env.get(RECHECK_VAR) {
            None => Some(DEFAULT_RECHECK),
            Some(text) => parse_interval(text).unwrap_or(Some(DEFAULT_RECHECK)),
        }
    }

    /// Where the last listing of `pin` for `decl` is kept: keyed by the
    /// tool, where its versions are listed from, and the pin.
    fn checked_path(&self, decl: &ToolDecl, pin: &str) -> Option<PathBuf> {
        let source = decl.versions.as_ref()?;
        let key = hash::blake3_text(&format!(
            "{}\0{}\0{}\0{}",
            decl.name,
            source.location,
            source.tag.as_deref().unwrap_or(""),
            pin
        ));
        Some(self.root.join("versions").join(format!(
            "{}-{}.json",
            crate::store::safe(&decl.name),
            &key[..16]
        )))
    }

    /// The last listing of `pin` for `decl`, when one is kept.
    pub(crate) fn last_checked(&self, decl: &ToolDecl, pin: &str) -> Option<Checked> {
        let text = fs::read_to_string(self.checked_path(decl, pin)?).ok()?;
        let document: serde_json::Value = serde_json::from_str(&text).ok()?;
        let at = document.get("checked")?.as_u64()?;
        let newest = document.get("version").and_then(|version| {
            let version = version.as_str()?.to_owned();
            let raw = document
                .get("raw")
                .and_then(serde_json::Value::as_str)
                .map_or_else(|| version.clone(), str::to_owned);
            Some((version, raw))
        });
        let failed = document.get("failed").and_then(serde_json::Value::as_str);
        Some(Checked {
            at,
            newest: failed.map_or(Ok(newest), |why| Err(why.to_owned())),
        })
    }

    /// Why the last listing of `pin` for `decl` failed, where it is not
    /// yet tried again.
    pub(crate) fn failed_lately(&self, decl: &ToolDecl, pin: &str) -> Option<String> {
        if self.opts.refresh {
            return None;
        }
        let checked = self.last_checked(decl, pin)?;
        let retry = self.recheck_interval().map_or(RETRY, |due| due.min(RETRY));
        let lately = sys::now().saturating_sub(checked.at) < retry.as_secs();
        checked.newest.err().filter(|_| lately)
    }

    /// Keeps a listing of `pin` for `decl`, made now, or why it failed.
    pub(crate) fn keep_checked(
        &self,
        decl: &ToolDecl,
        pin: &str,
        listed: Result<Option<(&str, &str)>, &str>,
    ) {
        let newest = listed.ok().flatten();
        let Some(path) = self.checked_path(decl, pin) else {
            return;
        };
        let Some(dir) = path.parent() else {
            return;
        };
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        let document = json!({
            "tool": decl.name,
            "pin": pin,
            "checked": sys::now(),
            "version": newest.map(|(version, _)| version),
            "raw": newest.map(|(_, raw)| raw),
            "failed": listed.err(),
        });
        let temporary = path.with_extension(format!("json.{}", std::process::id()));
        if fs::write(&temporary, document.to_string()).is_ok() {
            let _ = fs::rename(&temporary, &path);
        }
    }

    /// A version newer than `locked` that the moving `pin` resolves to
    /// now, and as its upstream writes it: listed again where the last
    /// listing is older than the re-check interval, else as that listing
    /// found it. `None` inside the interval of a listing that found
    /// nothing newer, and where moving pins are not listed again by
    /// themselves; `Err` says why the listing failed.
    pub(crate) fn newer_release(
        &self,
        decl: &ToolDecl,
        pin: &Pin,
        locked: &str,
    ) -> Result<Option<(String, String)>, String> {
        let Some(interval) = self.recheck_interval() else {
            return Ok(None);
        };
        if let Some(why) = self.failed_lately(decl, &pin.value) {
            return Err(why);
        }
        let newest = match self.last_checked(decl, &pin.value) {
            Some(Checked {
                at,
                newest: Ok(newest),
            }) if sys::now().saturating_sub(at) < interval.as_secs()
                && !self.twin_moved(decl, &pin.value, at, newest.as_ref()) =>
            {
                newest
            }
            _ => {
                let listed = self.newest_listed(decl, pin);
                self.keep_checked(
                    decl,
                    &pin.value,
                    listed
                        .as_ref()
                        .map(|newest| {
                            newest
                                .as_ref()
                                .map(|(version, raw)| (version.as_str(), raw.as_str()))
                        })
                        .map_err(String::as_str),
                );
                self.event(
                    "recheck",
                    &decl.name,
                    &format!(
                        "pin={} locked={locked} newest={}",
                        pin.value,
                        match &listed {
                            Ok(Some((version, _))) => version.as_str(),
                            _ => "none",
                        }
                    ),
                );
                listed?
            }
        };
        Ok(newest.filter(|(version, _)| precedence(version, locked) == Ordering::Greater))
    }

    /// Whether a tool with the same pin over the same versions as `decl`
    /// was listed since `at` and found more than `newest`: two tools that
    /// provide one program would else part over a release.
    fn twin_moved(
        &self,
        decl: &ToolDecl,
        pin: &str,
        at: u64,
        newest: Option<&(String, String)>,
    ) -> bool {
        let Some(source) = &decl.versions else {
            return false;
        };
        self.tools
            .values()
            .filter(|twin| {
                twin.name != decl.name
                    && twin.versions.as_ref().is_some_and(|other| {
                        other.location == source.location && other.tag == source.tag
                    })
                    && matches!(self.pin(&twin.name), Ok(Some((other, _))) if other == pin)
            })
            .filter_map(|twin| self.last_checked(twin, pin))
            .any(|twin| {
                let found_more = match (twin.newest, newest) {
                    (Ok(Some((theirs, _))), Some((ours, _))) => {
                        precedence(&theirs, ours) == Ordering::Greater
                    }
                    (Ok(Some(_)), None) => true,
                    _ => false,
                };
                twin.at >= at && found_more
            })
    }

    /// What a moving pin resolves to among the tool's listed versions,
    /// as a resolution without a lock would: the newest it allows whose
    /// download exists where the tool requires one. `Err` says why the
    /// listing gives none.
    fn newest_listed(
        &self,
        decl: &ToolDecl,
        pin: &Pin,
    ) -> Result<Option<(String, String)>, String> {
        let newest = follows_newest(&pin.value);
        let limit = match newest {
            true => crate::proc::limit::LOOKUP,
            false => crate::proc::limit::LIST,
        };
        let listing = self
            .listing_within(decl, limit)
            .map_err(|fail| unasked(&fail.cause))?;
        if !listing.names(&pin.value) {
            return Ok(None);
        }
        let Ok(candidates) = listing.matching(&pin.value) else {
            return Ok(None);
        };
        match self.with_asset(decl, &candidates, &pin.source, newest) {
            Ok(Ok(listed)) => Ok(Some((listed.version.clone(), listed.raw.clone()))),
            Ok(Err(tried)) => Err(unasked(&no_download(&pin.value, &tried))),
            Err(fail) => Err(unasked(&fail.cause)),
        }
    }

    /// The executables a host provider of `tool` looks up on PATH, where
    /// the tool's pin follows the newest version: a host that appears or
    /// changes there may stand for it now, so an answer kept for the
    /// tool holds only while what they name is unchanged. Empty for any
    /// other tool, and under a frozen lock.
    pub fn newest_hosts(&self, tool: &str) -> Vec<String> {
        if self.opts.frozen {
            return Vec::new();
        }
        let Some(decl) = self.tools.get(tool) else {
            return Vec::new();
        };
        if !matches!(self.pin(tool), Ok(Some((pin, _))) if follows_newest(&pin)) {
            return Vec::new();
        }
        decl.provides
            .iter()
            .filter_map(|provide| match provide {
                Provide::Host { names, .. } => Some(
                    names
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Store::exe_name(decl)),
                ),
                _ => None,
            })
            .collect()
    }

    /// When the moving pin of `tool` is next listed again, in seconds
    /// since the epoch: `None` for a tool of no moving pin, or where
    /// moving pins are not listed again by themselves. An answer kept
    /// for the tool holds until then.
    pub fn recheck_due(&self, tool: &str) -> Option<u64> {
        let decl = self.tools.get(tool)?;
        decl.versions.as_ref()?;
        let (pin, _) = self.pin(tool).ok()??;
        if versions::pin_kind(&pin) != versions::PinKind::Moving {
            return None;
        }
        let interval = self.recheck_interval();
        let (at, wait) = match self.last_checked(decl, &pin) {
            None => (0, interval?),
            Some(Checked { at, newest: Ok(_) }) => (at, interval?),
            Some(Checked { at, newest: Err(_) }) => {
                (at, interval.map_or(RETRY, |interval| interval.min(RETRY)))
            }
        };
        Some(at.saturating_add(wait.as_secs()))
    }
}

/// What is said of a pin whose lookup failed with `cause`.
pub(crate) fn unasked(cause: &str) -> String {
    format!("was not looked up ({cause})")
}

/// Why a pin whose candidates (`tried`) have no download yet resolves to
/// none.
pub(crate) fn no_download(pin: &str, tried: &[String]) -> String {
    format!(
        "no version the pin {pin} allows has its download yet (tried {})",
        tried.join(", ")
    )
}
