//! Versions: listing what a tool publishes, ordering versions, and
//! resolving a pin that is not one version (`latest`, an alias, a
//! range) against the list.
//!
//! Listing runs a sub-process: `git ls-remote --tags --refs` for a git
//! repository, the download command for a JSON document or an npm
//! package. The document is read in-process.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use regex::Regex;
use serde_json::Value;

use crate::decl::{ToolDecl, ValueWhere, VersionMethod, VersionSource};
use crate::store::{Fail, Store};
use crate::template::Template;
use crate::{Failure, proc, sys, values};

/// The tag pattern a `versions` node that writes none uses.
const DEFAULT_TAG: &str = r"^v?(?<version>\d+(?:\.\d+)*(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)$";

/// The public npm registry.
const NPM_REGISTRY: &str = "https://registry.npmjs.org";

/// One listed version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The version, as relmap compares it.
    pub version: String,
    /// The version as its upstream publishes it (a tag, say).
    pub raw: String,
    /// A pre-release: excluded unless a pin names one.
    pub pre: bool,
}

/// Every version a tool lists, newest first, and its named versions.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    /// Newest first; each version once.
    pub versions: Vec<Listed>,
    /// Alias name to version.
    pub aliases: BTreeMap<String, String>,
}

impl Listing {
    /// The entry of a version.
    pub fn find(&self, version: &str) -> Option<&Listed> {
        self.versions
            .iter()
            .find(|listed| listed.version == version)
    }

    /// The newest stable version.
    pub fn latest(&self) -> Option<&Listed> {
        self.versions.iter().find(|listed| !listed.pre)
    }

    /// Whether the listing gives a version to this name of a pin:
    /// `latest`, `stable`, or one of its aliases.
    pub fn names(&self, pin: &str) -> bool {
        pin == "latest" || pin == "stable" || self.aliases.contains_key(pin)
    }

    /// The versions a pin allows, newest first: a range's matches, an
    /// alias's version, or for `latest` (and `stable` where no alias of
    /// that name is listed) every stable version.
    pub fn matching(&self, pin: &str) -> Result<Vec<&Listed>, String> {
        if let Some(version) = self.aliases.get(pin) {
            return Ok(self.find(version).into_iter().collect());
        }
        if pin == "latest" || pin == "stable" {
            return Ok(self.versions.iter().filter(|listed| !listed.pre).collect());
        }
        let range = Range::parse(pin)?;
        Ok(self
            .versions
            .iter()
            .filter(|listed| range.allows(&listed.version, listed.pre))
            .collect())
    }
}

/// How a tool's locked version compares with what it lists.
#[derive(Clone, Debug)]
pub struct Outdated {
    /// The tool's full name.
    pub tool: String,
    /// The pin, as written.
    pub pin: Option<String>,
    /// What the lock records.
    pub locked: Option<String>,
    /// The newest version the pin allows.
    pub wanted: Option<String>,
    /// The newest stable version.
    pub latest: Option<String>,
}

/// The kind of a pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PinKind {
    /// One version: `1.2.3`, or a prefix of versions, `1.24`.
    Literal,
    /// A name: `latest`, `stable`, `lts`, a dist-tag.
    Moving,
    /// A range: `^1.2`, `~1.2`, `>=20`, `1.x`.
    Range,
}

pub(crate) fn pin_kind(pin: &str) -> PinKind {
    let pin = pin.trim();
    if pin.starts_with(['^', '~', '>', '<', '='])
        || pin.contains("||")
        || pin.contains(' ')
        || pin == "*"
        || pin
            .split(['.', '-'])
            .any(|part| part == "x" || part == "X" || part == "*")
    {
        return PinKind::Range;
    }
    let digits = pin.strip_prefix('v').unwrap_or(pin);
    if digits.starts_with(|c: char| c.is_ascii_digit()) {
        PinKind::Literal
    } else {
        PinKind::Moving
    }
}

/// A version split into its parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    pub(crate) numbers: Vec<u64>,
    pub(crate) pre: String,
    pub(crate) build: String,
}

impl Parts {
    pub(crate) fn parse(version: &str) -> Self {
        let version = version.strip_prefix('v').unwrap_or(version);
        let (rest, build) = version.split_once('+').unwrap_or((version, ""));
        // The core is the leading run of dot-separated numbers; what
        // follows (`-rc.1`, `rc2`, `beta`) is the pre-release.
        let mut numbers = Vec::new();
        let mut at = 0;
        let bytes = rest.as_bytes();
        loop {
            let start = at;
            while at < bytes.len() && bytes[at].is_ascii_digit() {
                at += 1;
            }
            if at == start {
                break;
            }
            numbers.push(rest[start..at].parse().unwrap_or(u64::MAX));
            if at + 1 < bytes.len() && bytes[at] == b'.' && bytes[at + 1].is_ascii_digit() {
                at += 1;
            } else {
                break;
            }
        }
        let pre = rest[at..].trim_start_matches(['-', '.']).to_owned();
        Self {
            numbers,
            pre,
            build: build.to_owned(),
        }
    }

    pub(crate) fn number(&self, index: usize) -> u64 {
        self.numbers.get(index).copied().unwrap_or(0)
    }
}

/// Whether a version is a pre-release.
pub(crate) fn is_pre(version: &str) -> bool {
    !Parts::parse(version).pre.is_empty()
}

/// Orders versions: numbers first, then a release above its
/// pre-releases, pre-releases by their dot parts (numbers as numbers),
/// then the build.
pub(crate) fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (Parts::parse(a), Parts::parse(b));
    for index in 0..a.numbers.len().max(b.numbers.len()) {
        match a.number(index).cmp(&b.number(index)) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    let pre = match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => compare_dotted(&a.pre, &b.pre),
    };
    pre.then_with(|| compare_dotted(&a.build, &b.build))
}

fn compare_dotted(a: &str, b: &str) -> Ordering {
    let mut left = a.split(['.', '-']);
    let mut right = b.split(['.', '-']);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// One comparison of a range.
#[derive(Clone, Debug)]
struct Bound {
    op: Ordering,
    inclusive: bool,
    version: String,
}

/// A range: alternatives (`||`) of conjunctions of bounds.
#[derive(Clone, Debug)]
pub(crate) struct Range {
    alternatives: Vec<Vec<Bound>>,
    /// The range names a pre-release: pre-releases may match.
    pre: bool,
}

impl Range {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut alternatives = Vec::new();
        let mut pre = false;
        for alternative in text.split("||") {
            let mut bounds = Vec::new();
            let words: Vec<&str> = alternative.split_whitespace().collect();
            if words.is_empty() {
                return Err(format!("`{text}` is not a range of versions"));
            }
            // `>= 1.2` spelt with a space joins the two words.
            let mut joined: Vec<String> = Vec::new();
            for word in words {
                match joined.last_mut() {
                    Some(last) if ["<", ">", "<=", ">=", "="].contains(&last.as_str()) => {
                        last.push_str(word);
                    }
                    _ => joined.push(word.to_owned()),
                }
            }
            for word in &joined {
                pre |= is_pre(word.trim_start_matches(['^', '~', '>', '<', '=']));
                bounds.extend(
                    Self::term(word).ok_or_else(|| {
                        format!("`{text}` is not a range of versions (at `{word}`)")
                    })?,
                );
            }
            alternatives.push(bounds);
        }
        Ok(Self { alternatives, pre })
    }

    fn term(word: &str) -> Option<Vec<Bound>> {
        let at = |op, inclusive, version: String| Bound {
            op,
            inclusive,
            version,
        };
        let (op, rest) = if let Some(rest) = word.strip_prefix(">=") {
            (">=", rest)
        } else if let Some(rest) = word.strip_prefix("<=") {
            ("<=", rest)
        } else if let Some(rest) = word.strip_prefix('>') {
            (">", rest)
        } else if let Some(rest) = word.strip_prefix('<') {
            ("<", rest)
        } else if let Some(rest) = word.strip_prefix('=') {
            ("=", rest)
        } else if let Some(rest) = word.strip_prefix('^') {
            ("^", rest)
        } else if let Some(rest) = word.strip_prefix('~') {
            ("~", rest)
        } else {
            ("", word)
        };
        let rest = rest.strip_prefix('v').unwrap_or(rest);
        if rest == "*" || rest.eq_ignore_ascii_case("x") || rest.is_empty() && op.is_empty() {
            return Some(Vec::new());
        }
        // The written numbers, up to a wildcard.
        let core = rest.split(['-', '+']).next().unwrap_or(rest);
        let mut numbers: Vec<u64> = Vec::new();
        for part in core.split('.') {
            if part == "*" || part.eq_ignore_ascii_case("x") {
                break;
            }
            numbers.push(part.parse().ok()?);
        }
        if numbers.is_empty() {
            return None;
        }
        let exact = rest.to_owned();
        let join = |numbers: &[u64]| {
            numbers
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(".")
        };
        // The first version past a prefix: 1.2 -> 1.3, 1 -> 2.
        let next = |len: usize| {
            let mut upper: Vec<u64> = numbers[..len].to_vec();
            if let Some(last) = upper.last_mut() {
                *last += 1;
            }
            join(&upper)
        };
        let partial = numbers.len() < 3 && !rest.contains(['-', '+']);
        Some(match op {
            ">=" => vec![at(Ordering::Greater, true, exact)],
            ">" if partial => vec![at(Ordering::Greater, true, next(numbers.len()))],
            ">" => vec![at(Ordering::Greater, false, exact)],
            "<=" if partial => vec![at(Ordering::Less, false, next(numbers.len()))],
            "<=" => vec![at(Ordering::Less, true, exact)],
            "<" => vec![at(Ordering::Less, false, exact)],
            "^" => {
                // The first non-zero number may not change.
                let fixed = numbers
                    .iter()
                    .position(|n| *n != 0)
                    .map_or(numbers.len(), |at| at + 1)
                    .min(numbers.len());
                vec![
                    at(Ordering::Greater, true, exact),
                    at(Ordering::Less, false, next(fixed)),
                ]
            }
            "~" => {
                let fixed = if numbers.len() >= 2 { 2 } else { 1 };
                vec![
                    at(Ordering::Greater, true, exact),
                    at(Ordering::Less, false, next(fixed)),
                ]
            }
            _ if partial => vec![
                at(Ordering::Greater, true, join(&numbers)),
                at(Ordering::Less, false, next(numbers.len())),
            ],
            _ => vec![at(Ordering::Equal, true, exact)],
        })
    }

    pub(crate) fn allows(&self, version: &str, pre: bool) -> bool {
        if pre && !self.pre {
            return false;
        }
        self.alternatives.iter().any(|bounds| {
            bounds.iter().all(|bound| {
                let order = compare(version, &bound.version);
                order == bound.op || bound.inclusive && order == Ordering::Equal
            })
        })
    }
}

/// Whether the record holds every condition.
pub(crate) fn passes(record: &Value, wheres: &[ValueWhere]) -> bool {
    wheres.iter().all(|filter| {
        let found: Vec<String> = values::eval(record, &values::segments(&filter.path))
            .into_iter()
            .map(values::text)
            .collect();
        filter
            .equals
            .as_ref()
            .is_none_or(|wanted| found.iter().any(|value| value == wanted))
            && filter
                .differs
                .as_ref()
                .is_none_or(|unwanted| !found.iter().any(|value| value == unwanted))
            && filter
                .exists
                .is_none_or(|wanted| found.is_empty() != wanted)
    })
}

impl Store {
    /// Every version the tool lists, read once per process.
    pub fn versions(&self, tool: &str) -> Result<Listing, String> {
        let Some(decl) = self.tools.get(tool) else {
            return Err("the tool is not declared".to_owned());
        };
        self.listing(decl).map_err(|fail| fail.cause)
    }

    pub(crate) fn listing(&self, decl: &ToolDecl) -> Result<Listing, Fail> {
        let Some(source) = &decl.versions else {
            return Err(Fail::hard(
                Failure::Declaration,
                "the tool declares no versions to resolve its pin against",
            ));
        };
        if let Some(known) = self
            .listings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&decl.name)
        {
            return Ok(known.clone());
        }
        if self.opts.offline {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                "offline, and the pin needs the tool's versions listed",
            ));
        }
        let listing = self.list(decl, source)?;
        self.listings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(decl.name.clone(), listing.clone());
        Ok(listing)
    }

    fn list(&self, decl: &ToolDecl, source: &VersionSource) -> Result<Listing, Fail> {
        let unavailable = |cause: String| Fail::hard(Failure::NoVersion, cause);
        let repo = self.repo.to_string_lossy().into_owned();
        let location = Template::parse(&source.location)
            .and_then(|template| template.finish(&|name| (name == "repo").then(|| repo.clone())))
            .map_err(|e| Fail::hard(Failure::Declaration, format!("versions: {e}")))?;
        let tag = Regex::new(source.tag.as_deref().unwrap_or(DEFAULT_TAG))
            .map_err(|e| Fail::hard(Failure::Declaration, format!("versions tag: {e}")))?;
        let read = |text: &str| -> Option<Listed> {
            let found = tag.captures(text)?;
            let version = found.name("version").or_else(|| found.get(0))?.as_str();
            let raw = found.name("raw").map_or(text, |raw| raw.as_str());
            Some(Listed {
                version: version.to_owned(),
                raw: raw.to_owned(),
                pre: is_pre(version),
            })
        };
        let mut listing = Listing::default();
        let mut aliases: Vec<(String, String)> = Vec::new();
        match source.method {
            VersionMethod::Git => {
                let Some(git) = sys::which("git", &self.path) else {
                    return Err(unavailable(
                        "git is not on PATH; listing tags needs it".to_owned(),
                    ));
                };
                self.event("list", &decl.name, &location);
                let mut command = Command::new(git);
                command
                    .args(["ls-remote", "--tags", "--refs", &location])
                    .env_clear()
                    .envs(&self.opts.env)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .stdin(Stdio::null());
                let done = proc::run(command, proc::limit::LIST)
                    .map_err(|e| unavailable(format!("git ls-remote {location}: {e}")))?;
                if !done.ok() {
                    return Err(unavailable(format!(
                        "git ls-remote {location}: {}",
                        done.status()
                    ))
                    .detail(done.tail(600)));
                }
                for line in String::from_utf8_lossy(&done.stdout).lines() {
                    let Some(name) = line.split('\t').nth(1) else {
                        continue;
                    };
                    let name = name.strip_prefix("refs/tags/").unwrap_or(name);
                    listing.versions.extend(read(name));
                }
            }
            VersionMethod::Json => {
                let document = self.document(&decl.name, &location)?;
                if source.keys {
                    let path = source.path.as_deref().unwrap_or("");
                    for object in values::eval(&document, &values::segments(path)) {
                        let Some(fields) = object.as_object() else {
                            continue;
                        };
                        for (key, record) in fields {
                            if !passes(record, &source.wheres) {
                                continue;
                            }
                            if let Some(listed) = read(key) {
                                for (name, wheres) in &source.aliases {
                                    if passes(record, wheres) {
                                        aliases.push((name.clone(), listed.version.clone()));
                                    }
                                }
                                listing.versions.push(listed);
                            }
                        }
                    }
                } else {
                    let path = source.path.as_deref().unwrap_or("[*]");
                    let (records, field) = values::split_records(path);
                    for record in values::eval(&document, &values::segments(&records)) {
                        if !passes(record, &source.wheres) {
                            continue;
                        }
                        let found: Vec<String> = if field.is_empty() {
                            vec![values::text(record)]
                        } else {
                            values::eval(record, &values::segments(&field))
                                .into_iter()
                                .map(values::text)
                                .collect()
                        };
                        for text in found {
                            if let Some(listed) = read(&text) {
                                for (name, wheres) in &source.aliases {
                                    if passes(record, wheres) {
                                        aliases.push((name.clone(), listed.version.clone()));
                                    }
                                }
                                listing.versions.push(listed);
                            }
                        }
                    }
                }
            }
            VersionMethod::Npm => {
                let registry = source.registry.as_deref().unwrap_or(NPM_REGISTRY);
                let registry = Template::parse(registry)
                    .and_then(|template| {
                        template.finish(&|name| (name == "repo").then(|| repo.clone()))
                    })
                    .map_err(|e| Fail::hard(Failure::Declaration, format!("versions: {e}")))?;
                let url = format!(
                    "{}/{}",
                    registry.trim_end_matches('/'),
                    location.replace('/', "%2F")
                );
                let document = self.document(&decl.name, &url)?;
                if let Some(versions) = document.get("versions").and_then(Value::as_object) {
                    for name in versions.keys() {
                        listing.versions.extend(read(name));
                    }
                }
                if let Some(tags) = document.get("dist-tags").and_then(Value::as_object) {
                    for (name, version) in tags {
                        if let Some(listed) = version.as_str().and_then(read) {
                            aliases.push((name.clone(), listed.version));
                        }
                    }
                }
            }
        }
        listing
            .versions
            .sort_by(|a, b| compare(&b.version, &a.version));
        listing.versions.dedup_by(|a, b| a.version == b.version);
        // An alias names the newest version it is given to.
        for (name, version) in aliases {
            let newer = listing
                .aliases
                .get(&name)
                .is_none_or(|held| compare(&version, held).is_gt());
            if newer {
                listing.aliases.insert(name, version);
            }
        }
        if listing.versions.is_empty() {
            return Err(unavailable(format!("{location} lists no version")));
        }
        Ok(listing)
    }

    /// A JSON document, downloaded.
    pub(crate) fn document(&self, tool: &str, url: &str) -> Result<Value, Fail> {
        let text = self.text(tool, url)?;
        serde_json::from_str(&text)
            .map_err(|e| Fail::hard(Failure::NoVersion, format!("{url} is not JSON: {e}")))
    }

    /// A small text document, downloaded.
    pub(crate) fn text(&self, tool: &str, url: &str) -> Result<String, Fail> {
        if self.opts.offline {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                format!("offline, and {url} would be read"),
            ));
        }
        let tmp = self.root.join("tmp");
        std::fs::create_dir_all(&tmp)
            .map_err(|e| Fail::hard(Failure::InstallFailed, format!("staging: {e}")))?;
        let out = tmp.join(format!(
            "doc.{}.{}",
            std::process::id(),
            crate::hash::blake3_text(url).get(..12).unwrap_or("x")
        ));
        let result = self.download(tool, &crate::recipe::mirrored(self, url), &out);
        let text = std::fs::read_to_string(&out);
        let _ = std::fs::remove_file(&out);
        result?;
        text.map_err(|e| Fail::hard(Failure::InstallFailed, format!("{url}: {e}")))
    }

    /// Whether a URL answers, and its size when it says: a HEAD request.
    pub(crate) fn head(&self, url: &str) -> Option<Option<u64>> {
        let curl = sys::which("curl", &self.path)?;
        let mut command = Command::new(curl);
        command
            .args([
                "--fail",
                "--silent",
                "--location",
                "--head",
                "--proto",
                "=https,file",
                "--connect-timeout",
                "30",
            ])
            .arg(crate::recipe::mirrored(self, url))
            .env_clear()
            .envs(&self.opts.env)
            .stdin(Stdio::null());
        let done = proc::run(command, proc::limit::LIST).ok()?;
        if !done.ok() {
            return None;
        }
        let size = String::from_utf8_lossy(&done.stdout)
            .lines()
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<u64>().ok())?
            })
            .next_back();
        Some(size)
    }

    /// Each tool with versions: the lock against the list.
    pub fn outdated(&self) -> Vec<Result<Outdated, (String, String)>> {
        let mut out = Vec::new();
        for (name, decl) in &self.tools {
            if decl.versions.is_none() {
                continue;
            }
            let pin = match self.pin(name) {
                Ok(pin) => pin.map(|(value, _)| value),
                Err(why) => {
                    out.push(Err((name.clone(), why)));
                    continue;
                }
            };
            let listing = match self.listing(decl) {
                Ok(listing) => listing,
                Err(fail) => {
                    out.push(Err((name.clone(), fail.cause)));
                    continue;
                }
            };
            let locked = self
                .locked(name)
                .map(|entry| entry.listed.unwrap_or(entry.version))
                .filter(|version| !version.is_empty());
            // With `require-asset`, a version is newer only once its
            // download exists: the first of the candidates that has it.
            let newest = |candidates: Vec<&Listed>| -> Result<Option<String>, String> {
                match self.with_asset(decl, &candidates, "outdated") {
                    Ok(Ok(listed)) => Ok(Some(listed.version.clone())),
                    Ok(Err(_)) => Ok(None),
                    Err(fail) => Err(fail.cause),
                }
            };
            let wanted = match &pin {
                Some(pin) => newest(listing.matching(pin).unwrap_or_default()),
                None => Ok(None),
            };
            let stable: Vec<&Listed> = listing
                .versions
                .iter()
                .filter(|listed| !listed.pre)
                .collect();
            let latest = newest(stable);
            let (wanted, latest) = match (wanted, latest) {
                (Ok(wanted), Ok(latest)) => (wanted, latest),
                (Err(why), _) | (_, Err(why)) => {
                    out.push(Err((name.clone(), why)));
                    continue;
                }
            };
            out.push(Ok(Outdated {
                tool: name.clone(),
                pin,
                locked,
                wanted,
                latest,
            }));
        }
        out
    }
}
