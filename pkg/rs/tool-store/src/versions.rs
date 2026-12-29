//! Versions: listing what a tool publishes (via `git ls-remote` or a
//! JSON document a library names), ordering them, and resolving `latest`,
//! aliases and ranges against the list.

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

/// Whether a word of a range writes a pre-release part: `1.2.3-rc.1`
/// does; a wildcard (`1.x`, `1.*`, `*`) is no pre-release and lets
/// none in.
fn written_pre(word: &str) -> bool {
    let pre = Parts::parse(word).pre;
    !pre.is_empty()
        && !pre
            .split('.')
            .all(|part| part == "*" || part.eq_ignore_ascii_case("x"))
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
                pre |= written_pre(word.trim_start_matches(['^', '~', '>', '<', '=']));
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

    /// The bounds one word of a range sets. A wildcard ends the
    /// numbers (`1.2.x`, `20.11.1.x`), and what is written before it is
    /// a prefix, however many numbers that is.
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
        let mut wildcard = false;
        for part in core.split('.') {
            if part == "*" || part.eq_ignore_ascii_case("x") {
                wildcard = true;
                break;
            }
            numbers.push(part.parse().ok()?);
        }
        if numbers.is_empty() {
            return None;
        }
        let join = |numbers: &[u64]| {
            numbers
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(".")
        };
        // A bound is the written numbers, never a wildcard: `>=1.x` is
        // `>=1`.
        let exact = if wildcard {
            join(&numbers)
        } else {
            rest.to_owned()
        };
        // The first version past a prefix: 1.2 -> 1.3, 1 -> 2.
        let next = |len: usize| {
            let mut upper: Vec<u64> = numbers[..len].to_vec();
            if let Some(last) = upper.last_mut() {
                *last += 1;
            }
            join(&upper)
        };
        let partial = (numbers.len() < 3 || wildcard) && !rest.contains(['-', '+']);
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

/// The versions a tool's recipes name with `version = V`, newest
/// first, each once: `versions recipes`, a closed set listed with no
/// network.
pub(crate) fn recipe_listing(decl: &ToolDecl) -> Listing {
    let mut versions: Vec<String> = decl
        .provides
        .iter()
        .filter_map(|provide| match provide {
            crate::decl::Provide::Recipe(recipe) => recipe.when.as_deref(),
            _ => None,
        })
        .filter_map(recipe_version)
        .map(str::to_owned)
        .collect();
    versions.sort_by(|a, b| compare(b, a));
    versions.dedup();
    Listing {
        versions: versions
            .into_iter()
            .map(|version| Listed {
                pre: is_pre(&version),
                raw: version.clone(),
                version,
            })
            .collect(),
        aliases: BTreeMap::new(),
    }
}

/// The version a recipe's condition names with `version = V`.
pub(crate) fn recipe_version(when: &str) -> Option<&str> {
    when.split(" and ").find_map(|condition| {
        let rest = condition.trim().strip_prefix("version")?.trim_start();
        let rest = rest.strip_prefix('=')?.trim();
        (!rest.is_empty()).then_some(rest)
    })
}

/// One end of an interval of versions: the version, and whether it is
/// in the interval.
type End = Option<(String, bool)>;

impl Range {
    /// The intervals the range's alternatives allow, each from its
    /// lower end to its upper end (`None`: unbounded).
    fn intervals(&self) -> Vec<(End, End)> {
        self.alternatives
            .iter()
            .filter_map(|bounds| {
                let mut low: End = None;
                let mut high: End = None;
                for bound in bounds {
                    let end = Some((bound.version.clone(), bound.inclusive));
                    match bound.op {
                        Ordering::Greater => low = tighter(low, end, Ordering::Greater),
                        Ordering::Less => high = tighter(high, end, Ordering::Less),
                        Ordering::Equal => {
                            low = tighter(low, end.clone(), Ordering::Greater);
                            high = tighter(high, end, Ordering::Less);
                        }
                    }
                }
                (!empty(&low, &high)).then_some((low, high))
            })
            .collect()
    }

    /// Whether some version is in every one of `ranges`. Versions are
    /// read as a continuum here: `>1.0.0 <1.0.1` is not empty.
    pub(crate) fn overlap(ranges: &[&Range]) -> bool {
        let mut meet: Vec<(End, End)> = vec![(None, None)];
        for range in ranges {
            let mut next = Vec::new();
            for (low, high) in &meet {
                for (other_low, other_high) in range.intervals() {
                    let low = tighter(low.clone(), other_low, Ordering::Greater);
                    let high = tighter(high.clone(), other_high, Ordering::Less);
                    if !empty(&low, &high) {
                        next.push((low, high));
                    }
                }
            }
            meet = next;
            if meet.is_empty() {
                return false;
            }
        }
        true
    }
}

/// The tighter of two ends: the higher of two lower ends (`Greater`),
/// the lower of two upper ends (`Less`); at one version, the exclusive.
fn tighter(a: End, b: End, side: Ordering) -> End {
    match (a, b) {
        (None, end) | (end, None) => end,
        (Some((x, xi)), Some((y, yi))) => match compare(&x, &y) {
            Ordering::Equal => Some((x, xi && yi)),
            order if order == side => Some((x, xi)),
            _ => Some((y, yi)),
        },
    }
}

/// Whether no version lies between two ends.
fn empty(low: &End, high: &End) -> bool {
    match (low, high) {
        (Some((low, low_in)), Some((high, high_in))) => match compare(low, high) {
            Ordering::Greater => true,
            Ordering::Equal => !(*low_in && *high_in),
            Ordering::Less => false,
        },
        _ => false,
    }
}

/// The conjunction of ranges, as one range in the same syntax: `*` and
/// repeats left out; alternatives distributed.
pub(crate) fn conjoin(ranges: &[&str]) -> String {
    let mut written: Vec<&str> = Vec::new();
    for range in ranges {
        let range = range.trim();
        if range != "*" && !range.is_empty() && !written.contains(&range) {
            written.push(range);
        }
    }
    let mut out: Vec<String> = vec![String::new()];
    for range in written {
        let mut next = Vec::new();
        for prefix in &out {
            for alternative in range.split("||") {
                let alternative = alternative.trim();
                next.push(if prefix.is_empty() {
                    alternative.to_owned()
                } else {
                    format!("{prefix} {alternative}")
                });
            }
        }
        out = next;
    }
    match out.join(" || ").as_str() {
        "" => "*".to_owned(),
        joined => joined.to_owned(),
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
        self.listing_within(decl, proc::limit::LIST)
    }

    /// The listing, each question to git and to GitHub's API within
    /// `limit`.
    pub(crate) fn listing_within(
        &self,
        decl: &ToolDecl,
        limit: std::time::Duration,
    ) -> Result<Listing, Fail> {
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
        if self.opts.offline && source.method != VersionMethod::Recipes {
            return Err(Fail::soft(
                Failure::OfflineRefused,
                "offline, and the pin needs the tool's versions listed",
            ));
        }
        let listing = self.list(decl, source, limit)?;
        self.listings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(decl.name.clone(), listing.clone());
        Ok(listing)
    }

    fn list(
        &self,
        decl: &ToolDecl,
        source: &VersionSource,
        limit: std::time::Duration,
    ) -> Result<Listing, Fail> {
        if source.method == VersionMethod::Recipes {
            return Ok(recipe_listing(decl));
        }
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
            VersionMethod::Recipes => {}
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
                let done = proc::run(command, limit)
                    .map_err(|e| unavailable(format!("git ls-remote {location}: {e}")))?;
                if done.ok() {
                    for line in String::from_utf8_lossy(&done.stdout).lines() {
                        let Some(name) = line.split('\t').nth(1) else {
                            continue;
                        };
                        let name = name.strip_prefix("refs/tags/").unwrap_or(name);
                        listing.versions.extend(read(name));
                    }
                } else {
                    // A private GitHub repository's tags are listed by
                    // git only with git credentials; the API lists them
                    // with the token a release fetch uses.
                    let failed = format!("git ls-remote {location}: {}", done.status());
                    // A network that says nothing says no more there.
                    if done.timed_out {
                        return Err(unavailable(failed));
                    }
                    let names = self
                        .tags_through_api(&decl.name, &location, limit)
                        .map_err(|why| {
                            unavailable(match why {
                                Some(why) => format!("{failed}; {why}"),
                                None => failed.clone(),
                            })
                            .detail(done.tail(600))
                        })?;
                    for name in names {
                        listing.versions.extend(read(&name));
                    }
                }
            }
            VersionMethod::Json => {
                let document = self.document(&decl.name, &location)?;
                // Aliases a document lists by name (a registry's
                // dist-tags): each key names the version its value holds.
                if let Some(path) = &source.alias_path {
                    for object in values::eval(&document, &values::segments(path)) {
                        for (name, version) in object.as_object().into_iter().flatten() {
                            if let Some(listed) = version.as_str().and_then(read) {
                                aliases.push((name.clone(), listed.version));
                            }
                        }
                    }
                }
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

    /// The tags of the GitHub repository `location` names, through the
    /// API with the store's token. `Err(None)`: no such repository, or a
    /// fetcher of the store's own; `Err(Some)` says why none were listed.
    fn tags_through_api(
        &self,
        tool: &str,
        location: &str,
        limit: std::time::Duration,
    ) -> Result<Vec<String>, Option<String>> {
        if self.opts.fetcher.is_some() || self.opts.offline {
            return Err(None);
        }
        let repo = crate::github::Repo::of(location, &self.opts.env).ok_or(None)?;
        let Some((token, source)) = crate::github::token(
            &self.opts.github_tokens,
            &self.opts.env,
            &self.path,
            &repo.host,
        ) else {
            return Err(Some(format!(
                "a private GitHub repository's tags are listed only with git credentials or, through GitHub's API, with a token: set {} or sign gh in (`gh auth login`)",
                crate::github::TOKEN_VARIABLES.join(" or ")
            )));
        };
        let tmp = self.root.join("tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| Some(format!("staging: {e}")))?;
        let out = tmp.join(format!(
            "tags.{}.{}",
            crate::store::writer(),
            crate::hash::blake3_text(location).get(..12).unwrap_or("x")
        ));
        self.github_tags(tool, &repo, &token, &out, limit)
            .map_err(|why| {
                Some(format!(
                    "through GitHub's API with the token of {source}: {why}"
                ))
            })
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
            crate::store::writer(),
            crate::hash::blake3_text(url).get(..12).unwrap_or("x")
        ));
        let result = self.download(tool, &crate::recipe::mirrored(self, url), &out);
        let text = std::fs::read_to_string(&out);
        let _ = std::fs::remove_file(&out);
        result?;
        text.map_err(|e| Fail::hard(Failure::InstallFailed, format!("{url}: {e}")))
    }

    /// Whether a URL answers, and its size when it says: a HEAD request,
    /// and where that is refused, a request for the first byte. A
    /// download behind a signed address (a GitHub release's asset) may
    /// answer the method it was signed for alone. `Ok(None)` where
    /// nothing is there, `Err` where that could not be told.
    pub(crate) fn head(&self, url: &str) -> Result<Option<Option<u64>>, String> {
        let first = [
            "--range",
            "0-0",
            "--dump-header",
            "-",
            "--output",
            "/dev/null",
        ];
        let answer = match self.answers_to(url, &["--head"]) {
            Err(Refusal::Status(_)) => self.answers_to(url, &first),
            answer => answer,
        };
        match answer {
            Ok(headers) => Ok(Some(total_size(&headers))),
            Err(Refusal::Absent) => Ok(None),
            // An object store says 403 of a name it does not hold;
            // GitHub says 404, and 403 of what it will not say.
            Err(Refusal::Status(403)) if !url.starts_with("https://github.com/") => Ok(None),
            Err(Refusal::Status(status)) => Err(format!("status {status}")),
            Err(Refusal::Failed(why)) => Err(why),
        }
    }

    /// Whether nothing is at `url`; a failure where that could not be
    /// told.
    pub(crate) fn is_absent(&self, url: &str) -> Result<bool, Fail> {
        self.head(url)
            .map(|answer| answer.is_none())
            .map_err(|why| {
                Fail::hard(
                    Failure::InstallFailed,
                    format!("asking for {url} failed: {why}"),
                )
            })
    }

    /// The headers curl prints for `url`, asked with `how`.
    fn answers_to(&self, url: &str, how: &[&str]) -> Result<String, Refusal> {
        let curl = sys::which("curl", &self.path)
            .ok_or_else(|| Refusal::Failed("curl is not on PATH".to_owned()))?;
        let mut command = Command::new(curl);
        command
            .args([
                "--fail",
                "--silent",
                "--location",
                "--proto",
                "=https,file",
                // A server that ignores the range sends no whole archive.
                "--max-filesize",
                "1048576",
                "--write-out",
                "\nrelmap-status: %{http_code}\n",
            ])
            .args(how)
            .arg(crate::recipe::mirrored(self, url))
            .env_clear()
            .envs(&self.opts.env)
            .stdin(Stdio::null());
        let done = proc::run(command, proc::limit::LOOKUP)
            .map_err(|why| Refusal::Failed(why.to_string()))?;
        let headers = String::from_utf8_lossy(&done.stdout).into_owned();
        // curl's exit for a file over --max-filesize: it is there.
        if done.ok() || done.code == Some(63) {
            return Ok(headers);
        }
        let status = header(&headers, "relmap-status").and_then(|status| status.parse().ok());
        Err(match status {
            Some(404 | 410) => Refusal::Absent,
            Some(status) if status != 0 => Refusal::Status(status),
            // curl's exit for a file that cannot be read.
            _ if done.code == Some(37) => Refusal::Absent,
            _ => Refusal::Failed(done.status()),
        })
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
                    out.push(Err((name.clone(), why.cause)));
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
                match self.with_asset(decl, &candidates, "outdated", false) {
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

/// Why a URL did not answer as asked.
enum Refusal {
    /// Nothing is there.
    Absent,
    /// The HTTP status of the answer.
    Status(u16),
    /// No answer came.
    Failed(String),
}

/// The last value of a header: that of the answer the redirects ended
/// in.
fn header<'a>(headers: &'a str, wanted: &str) -> Option<&'a str> {
    headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case(wanted))
        .map(|(_, value)| value.trim())
        .next_back()
}

/// The size of a whole download the headers of an answer say: what
/// follows the slash of `Content-Range: bytes 0-0/SIZE` where the answer
/// is a part of it, else its length.
fn total_size(headers: &str) -> Option<u64> {
    match header(headers, "content-range") {
        Some(range) => range.rsplit_once('/')?.1.parse().ok(),
        None => header(headers, "content-length")?.parse().ok(),
    }
}
