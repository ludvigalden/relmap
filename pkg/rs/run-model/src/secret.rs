//! Credentials as data, and what keeps their values out of sight.
//!
//! An action names the secrets its tasks receive ([`SecretUse`]); a tool
//! names the variables it reads credentials from and the login it keeps
//! itself; a repository binds each name to the sources it is tried from
//! ([`Secrets::sources_of`]). Nothing here resolves a value: the executor
//! does, lazily. What is here is pure: which variables a task may not
//! see ([`Withholding`]), how a source's output reads ([`read_output`],
//! [`dotenv`], [`expiry`]), and the [`Redactor`] that replaces every
//! known value, in every encoding a tool may print it in, by `***`.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Action, Decls, Ref};

/// What stands where a value was.
pub const MASK: &str = "***";

/// Values shorter than this are not redacted: replacing every `true` or
/// `1234` in a tool's output would make it unreadable and hide nothing.
pub const MIN_REDACTED: usize = 6;

/// `secret NAME { optional #true; as file }` on an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretUse {
    pub name: String,
    /// The task runs without it when no source yields it.
    pub optional: bool,
    /// The variable holds the path of a private file holding the value.
    pub file: bool,
}

/// `login PATH { hint … }` on a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// From the repository root, absolute, or `~/` for the home
    /// directory.
    pub path: String,
    /// The command that logs in.
    pub hint: Option<String>,
}

/// What a source's command prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFormat {
    Value,
    Dotenv,
    Json,
}

impl SourceFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceFormat::Value => "value",
            SourceFormat::Dotenv => "dotenv",
            SourceFormat::Json => "json",
        }
    }
}

/// What a release reads on standard input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseInput {
    Handle,
    Value,
}

/// `release PROGRAM ARG… { stdin handle|value }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub argv: Vec<String>,
    pub stdin: Option<ReleaseInput>,
}

/// `expires POINTER { min-left DURATION }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expiry {
    pub pointer: String,
    pub min_left_secs: u64,
}

/// `secret-source NAME tool=NS.T { run …; expires …; release …; var … }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretSource {
    /// `NS.NAME`.
    pub name: Ref,
    pub tool: Option<Ref>,
    pub about: String,
    pub argv: Vec<String>,
    pub format: SourceFormat,
    /// json: the pointer to the value.
    pub value: Option<String>,
    /// json: the pointer to the handle a release names the value by.
    pub handle: Option<String>,
    pub expires: Option<Expiry>,
    pub release: Option<Release>,
    /// Parameters and their defaults, `{var.NAME}`.
    pub vars: Vec<(String, String)>,
    pub env: Vec<(String, String)>,
    pub network: bool,
    pub timeout_secs: Option<u64>,
}

/// The time a source's command and its release get when the source
/// says nothing.
pub const SOURCE_TIMEOUT_SECS: u64 = 60;

/// One place a name's value is looked for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum From {
    /// The caller's environment.
    Env,
    /// A declared source, with the binding's arguments.
    Source {
        source: Ref,
        args: Vec<(String, String)>,
    },
    /// A dotenv file, as written.
    Dotenv(String),
}

impl From {
    /// How a person reads the source: `env`, `dotenv .env.local`,
    /// `demo.vault`.
    pub fn describe(&self) -> String {
        match self {
            From::Env => "env".to_owned(),
            From::Source { source, .. } => source.clone(),
            From::Dotenv(path) => format!("dotenv {path}"),
        }
    }
}

/// The credential declarations of a map in effect.
#[derive(Clone, Debug, Default)]
pub struct Secrets {
    pub sources: BTreeMap<Ref, SecretSource>,
    /// Each bound name's sources, in order: the map.local binding where
    /// one exists, else the map's.
    pub bindings: BTreeMap<String, Vec<From>>,
    /// Patterns of names withheld from tasks that do not declare them.
    pub withhold: Vec<String>,
}

impl Secrets {
    /// Where `name` is looked for: its binding, else the caller's
    /// environment.
    pub fn sources_of(&self, name: &str) -> Vec<From> {
        self.bindings
            .get(name)
            .cloned()
            .unwrap_or_else(|| vec![From::Env])
    }
}

/// Whether `name` matches `pattern`, where `*` matches any run of
/// characters.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// The names a task of `action` receives: its own secrets, by name.
/// Whether a declared secret name is a pattern over names (`*` matching
/// any run of characters): a task receives every variable of the caller
/// it matches, each optional, from the environment alone.
pub fn is_pattern(name: &str) -> bool {
    name.contains('*')
}

pub fn declared_names(action: &Action) -> BTreeSet<String> {
    action
        .secrets
        .iter()
        .map(|secret| secret.name.clone())
        .collect()
}

/// The variables of the caller a task may not see unless its action
/// declares them: every secret any action declares, every name a tool
/// reads credentials from, and the withheld patterns.
#[derive(Clone, Debug, Default)]
pub struct Withholding {
    names: BTreeSet<String>,
    patterns: Vec<String>,
}

impl Withholding {
    pub fn of(decls: &Decls) -> Withholding {
        let mut names = BTreeSet::new();
        let mut patterns = decls.secrets.withhold.clone();
        for resolved in decls.actions.values() {
            for name in declared_names(&resolved.action) {
                // A pattern an action declares (`CARGO_REGISTRIES_*_TOKEN`)
                // withholds every name it matches from other tasks.
                if is_pattern(&name) {
                    patterns.push(name);
                } else {
                    names.insert(name);
                }
            }
        }
        for tool in decls.tools.values() {
            names.extend(tool.secret_names.iter().cloned());
        }
        names.extend(decls.secrets.bindings.keys().cloned());
        Withholding { names, patterns }
    }

    /// Whether `name` is withheld from a task that does not declare it.
    pub fn withholds(&self, name: &str) -> bool {
        self.names.contains(name)
            || self
                .patterns
                .iter()
                .any(|pattern| name_matches(pattern, name))
    }
}

/// The value a source's output holds for `name`, and the handle a
/// release names it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yield {
    pub value: String,
    pub handle: Option<String>,
    /// Seconds since the epoch the value stops working at.
    pub expires_at: Option<i64>,
}

/// Reads a source's standard output. A dotenv source yields every name
/// it prints; the others yield one value, under `name`.
pub fn read_output(
    source: &SecretSource,
    name: &str,
    stdout: &[u8],
) -> Result<BTreeMap<String, Yield>, String> {
    let text = String::from_utf8(stdout.to_vec())
        .map_err(|_| "its output is not UTF-8 text".to_owned())?;
    let mut out = BTreeMap::new();
    match source.format {
        SourceFormat::Value => {
            let value = text
                .strip_suffix("\r\n")
                .or_else(|| text.strip_suffix('\n'))
                .unwrap_or(&text);
            if value.is_empty() {
                return Err("it printed nothing".to_owned());
            }
            out.insert(
                name.to_owned(),
                Yield {
                    value: value.to_owned(),
                    handle: None,
                    expires_at: None,
                },
            );
        }
        SourceFormat::Dotenv => {
            for (key, value) in dotenv(&text)? {
                out.insert(
                    key,
                    Yield {
                        value,
                        handle: None,
                        expires_at: None,
                    },
                );
            }
        }
        SourceFormat::Json => {
            let document: serde_json::Value = serde_json::from_str(text.trim())
                .map_err(|error| format!("its output is no JSON document: {error}"))?;
            let pointer = source.value.as_deref().unwrap_or("");
            let value = scalar(&document, pointer)
                .ok_or_else(|| format!("its output holds no value at {pointer:?}"))?;
            if value.is_empty() {
                return Err(format!("the value at {pointer:?} is empty"));
            }
            let handle = match &source.handle {
                Some(pointer) => Some(
                    scalar(&document, pointer)
                        .ok_or_else(|| format!("its output holds no handle at {pointer:?}"))?,
                ),
                None => None,
            };
            let expires_at = match &source.expires {
                Some(expiry) => {
                    let at = document
                        .pointer(&expiry.pointer)
                        .ok_or_else(|| {
                            format!("its output holds no expiry at {:?}", expiry.pointer)
                        })
                        .and_then(|value| {
                            expiry_of(value).ok_or_else(|| {
                                format!(
                                    "the expiry at {:?} is no RFC 3339 time or number of seconds",
                                    expiry.pointer
                                )
                            })
                        })?;
                    Some(at)
                }
                None => None,
            };
            out.insert(
                name.to_owned(),
                Yield {
                    value,
                    handle,
                    expires_at,
                },
            );
        }
    }
    Ok(out)
}

/// A string, number or boolean at `pointer`, as text.
fn scalar(document: &serde_json::Value, pointer: &str) -> Option<String> {
    match document.pointer(pointer)? {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// An expiry: an RFC 3339 time, or seconds (milliseconds, when it is
/// that large) since the epoch.
fn expiry_of(value: &serde_json::Value) -> Option<i64> {
    match value {
        serde_json::Value::Number(number) => {
            let seconds = number
                .as_i64()
                .or_else(|| number.as_f64().map(|value| value as i64))?;
            Some(if seconds > 100_000_000_000 {
                seconds / 1000
            } else {
                seconds
            })
        }
        serde_json::Value::String(text) => rfc3339(text)
            .or_else(|| text.trim().parse::<i64>().ok())
            .map(|seconds| {
                if seconds > 100_000_000_000 {
                    seconds / 1000
                } else {
                    seconds
                }
            }),
        _ => None,
    }
}

/// Seconds since the epoch of an RFC 3339 time:
/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)`.
pub fn rfc3339(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let number = |from: usize, len: usize| -> Option<i64> {
        let part = text.get(from..from + len)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &fraction[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        zone if zone.len() == 6 && zone.as_bytes()[3] == b':' => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let hours: i64 = zone[1..3].parse().ok()?;
            let minutes: i64 = zone[4..6].parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
        _ => return None,
    };
    // Days from the civil date (proleptic Gregorian).
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// The entries of a dotenv text: `NAME=VALUE` lines, `export ` allowed
/// in front, `#` comments, values in single quotes taken as written and
/// in double quotes with `\n`, `\"` and `\\` read; a quoted value may
/// span lines.
pub fn dotenv(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((number, line)) = lines.next() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, rest)) = line.split_once('=') else {
            return Err(format!("line {} is no NAME=VALUE", number + 1));
        };
        let key = key.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(format!("line {} names no variable", number + 1));
        }
        let rest = rest.trim_start();
        let value = if let Some(quoted) = rest.strip_prefix('\'') {
            // Taken as written, line breaks included, up to the quote
            // that closes it.
            let mut value = String::new();
            let mut text = quoted.to_owned();
            loop {
                if let Some(end) = text.find('\'') {
                    value.push_str(&text[..end]);
                    break;
                }
                value.push_str(&text);
                match lines.next() {
                    Some((_, next)) => {
                        value.push('\n');
                        text = next.to_owned();
                    }
                    None => return Err(format!("line {}: the quote is not closed", number + 1)),
                }
            }
            value
        } else if let Some(quoted) = rest.strip_prefix('"') {
            let mut value = String::new();
            let mut text = quoted.to_owned();
            loop {
                let mut chars = text.chars();
                let mut closed = false;
                while let Some(ch) = chars.next() {
                    match ch {
                        '\\' => match chars.next() {
                            Some('n') => value.push('\n'),
                            Some('r') => value.push('\r'),
                            Some('t') => value.push('\t'),
                            Some(other) => value.push(other),
                            None => value.push('\\'),
                        },
                        '"' => {
                            closed = true;
                            break;
                        }
                        other => value.push(other),
                    }
                }
                if closed {
                    break;
                }
                match lines.next() {
                    Some((_, next)) => {
                        value.push('\n');
                        text = next.to_owned();
                    }
                    None => return Err(format!("line {}: the quote is not closed", number + 1)),
                }
            }
            value
        } else {
            let value = match rest.find(" #") {
                Some(at) => &rest[..at],
                None => rest,
            };
            value.trim_end().to_owned()
        };
        out.retain(|(known, _)| known != key);
        out.push((key.to_owned(), value));
    }
    Ok(out)
}

// ---- redaction --------------------------------------------------------------

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(BASE64[((word >> (18 - 6 * at)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The base64 characters that depend on `value` alone wherever it
/// stands in an encoded stream: one run for each of the three places a
/// value can start within a group of three bytes. A value after a user
/// name and a colon (HTTP basic credentials) is encoded as one of them.
fn base64_cores(value: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for shift in 0..3usize {
        let mut padded = vec![0u8; shift];
        padded.extend_from_slice(value);
        let encoded = base64(&padded);
        let first = (8 * shift).div_ceil(6);
        let last = (8 * (shift + value.len())) / 6;
        if last > first + 3 {
            out.push(encoded[first..last].to_owned());
        }
    }
    out
}

fn url_encoded(value: &str, upper: bool, plus: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else if plus && byte == b' ' {
            out.push('+');
        } else if upper {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push_str(&format!("%{byte:02x}"));
        }
    }
    out
}

/// Every form `value` may be printed in: as it is, JSON-escaped,
/// URL-encoded, in hex, in base64 (alone, or after a user name and a
/// colon), and each of its lines on its own.
pub fn encodings(value: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if value.chars().count() < MIN_REDACTED {
        return out;
    }
    out.insert(value.to_owned());
    if let Ok(json) = serde_json::to_string(value) {
        out.insert(json[1..json.len() - 1].to_owned());
    }
    for (upper, plus) in [(true, false), (false, false), (true, true)] {
        out.insert(url_encoded(value, upper, plus));
    }
    let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
    out.insert(hex.to_ascii_uppercase());
    out.insert(hex);
    let full = base64(value.as_bytes());
    let mut base = vec![full.clone(), full.trim_end_matches('=').to_owned()];
    base.extend(base64_cores(value.as_bytes()));
    for form in base {
        out.insert(form.replace('+', "-").replace('/', "_"));
        out.insert(form);
    }
    if value.contains('\n') {
        for line in value.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().chars().count() >= MIN_REDACTED {
                out.insert(line.to_owned());
                if let Ok(json) = serde_json::to_string(line) {
                    out.insert(json[1..json.len() - 1].to_owned());
                }
            }
        }
    }
    out.retain(|form| form.len() >= MIN_REDACTED.min(value.len()));
    out
}

/// Replaces every encoding of a set of values by [`MASK`].
#[derive(Clone, Debug, Default)]
pub struct Redactor {
    pattern: Option<regex::bytes::Regex>,
    /// Every form, for what a stream must hold back.
    forms: std::sync::Arc<Vec<Vec<u8>>>,
    /// The values themselves, for [`Redactor::holds`].
    values: Vec<String>,
}

impl Redactor {
    /// A redactor of `values`; those shorter than [`MIN_REDACTED`] are
    /// left alone.
    pub fn new<'a>(values: impl IntoIterator<Item = &'a str>) -> Redactor {
        let mut forms: BTreeSet<String> = BTreeSet::new();
        let mut kept: Vec<String> = Vec::new();
        for value in values {
            let encoded = encodings(value);
            if !encoded.is_empty() && !kept.iter().any(|known| known == value) {
                kept.push(value.to_owned());
            }
            forms.extend(encoded);
        }
        if forms.is_empty() {
            return Redactor::default();
        }
        // Longest first: of two forms that start at one place, the
        // longer is replaced whole.
        let mut sorted: Vec<&String> = forms.iter().collect();
        sorted.sort_by(|left, right| right.len().cmp(&left.len()).then(left.cmp(right)));
        let kept_forms: Vec<Vec<u8>> = sorted.iter().map(|form| form.as_bytes().to_vec()).collect();
        let alternation: Vec<String> = sorted.iter().map(|form| regex::escape(form)).collect();
        let pattern = regex::bytes::RegexBuilder::new(&alternation.join("|"))
            .size_limit(64 << 20)
            .build()
            .ok();
        Redactor {
            pattern,
            forms: std::sync::Arc::new(kept_forms),
            values: kept,
        }
    }

    /// Whether there is nothing to redact.
    pub fn is_empty(&self) -> bool {
        self.pattern.is_none()
    }

    /// Whether `text` holds one of the values as it is.
    pub fn holds(&self, text: &str) -> bool {
        self.values
            .iter()
            .any(|value| text.contains(value.as_str()))
    }

    /// `bytes` with every form replaced.
    pub fn bytes(&self, bytes: &[u8]) -> Vec<u8> {
        match &self.pattern {
            Some(pattern) => pattern.replace_all(bytes, MASK.as_bytes()).into_owned(),
            None => bytes.to_vec(),
        }
    }

    /// `text` with every form replaced.
    pub fn text(&self, text: &str) -> String {
        if self.pattern.is_none() {
            return text.to_owned();
        }
        String::from_utf8_lossy(&self.bytes(text.as_bytes())).into_owned()
    }

    /// A redactor of a stream that arrives in pieces: a form split
    /// across two pieces is still replaced.
    pub fn stream(&self) -> Streaming {
        Streaming {
            redactor: self.clone(),
            pending: Vec::new(),
        }
    }
}

/// Redacts a stream piece by piece, holding back only what could be the
/// start of a form the next piece completes, and never half a
/// character.
#[derive(Clone, Debug)]
pub struct Streaming {
    redactor: Redactor,
    pending: Vec<u8>,
}

impl Streaming {
    /// What of the stream so far can be passed on, redacted.
    pub fn feed(&mut self, piece: &[u8]) -> Vec<u8> {
        let Some(pattern) = &self.redactor.pattern else {
            return piece.to_vec();
        };
        self.pending.extend_from_slice(piece);
        let buffer = std::mem::take(&mut self.pending);
        // The longest end of the buffer that begins a form: what the
        // next piece may complete. Every form that starts before `safe`
        // lies whole in the buffer.
        let open = self
            .redactor
            .forms
            .iter()
            .filter_map(|form| {
                (1..form.len().min(buffer.len() + 1))
                    .rev()
                    .find(|len| buffer.ends_with(&form[..*len]))
            })
            .max()
            .unwrap_or(0);
        let safe = buffer.len() - open;
        let mut out = Vec::with_capacity(buffer.len());
        let mut at = 0;
        for found in pattern.find_iter(&buffer) {
            if found.start() >= safe {
                break;
            }
            out.extend_from_slice(&buffer[at..found.start()]);
            out.extend_from_slice(MASK.as_bytes());
            at = found.end();
        }
        // A character split across two pieces waits for its last byte.
        let keep_from = boundary(&buffer, at.max(safe), at);
        out.extend_from_slice(&buffer[at..keep_from]);
        self.pending = buffer[keep_from..].to_vec();
        out
    }

    /// The rest of the stream, redacted.
    pub fn finish(&mut self) -> Vec<u8> {
        let rest = std::mem::take(&mut self.pending);
        self.redactor.bytes(&rest)
    }
}

/// The last place at or before `at`, and not before `floor`, where
/// `bytes` does not end inside a UTF-8 character.
fn boundary(bytes: &[u8], at: usize, floor: usize) -> usize {
    let continuation = |byte: u8| byte & 0b1100_0000 == 0b1000_0000;
    let mut start = at;
    while start > floor && at - start < 3 && continuation(bytes[start - 1]) {
        start -= 1;
    }
    if start == floor || bytes[start - 1] < 0b1100_0000 {
        return at;
    }
    let lead = bytes[start - 1];
    let width = if lead >= 0b1111_0000 {
        4
    } else if lead >= 0b1110_0000 {
        3
    } else {
        2
    };
    if at - (start - 1) < width {
        start - 1
    } else {
        at
    }
}

/// A login path with `~/` read against `home`; relative paths are
/// read from `root`.
pub fn login_path(path: &str, home: Option<&str>, root: &std::path::Path) -> std::path::PathBuf {
    if let (Some(rest), Some(home)) = (path.strip_prefix("~/"), home) {
        return std::path::Path::new(home).join(rest);
    }
    let path = std::path::Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}
