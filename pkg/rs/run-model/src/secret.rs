//! Credentials as data: the secrets an action receives, the variables a
//! tool reads, the sources a name is bound to, what a task may not see,
//! source output parsing, and the [`Redactor`]. Resolution is the executor's.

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
    /// `batch KIND PROGRAM ARG…`: many bindings read by one command.
    pub batch: Option<Batch>,
    /// Parameters and their defaults, `{var.NAME}`.
    pub vars: Vec<(String, String)>,
    pub env: Vec<(String, String)>,
    pub network: bool,
    pub timeout_secs: Option<u64>,
}

/// How a batch groups a source's bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BatchKind {
    /// 1Password secret references, grouped by vault and item
    /// ([`crate::op_item`]).
    OpItem,
}

impl BatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BatchKind::OpItem => "op-item",
        }
    }

    /// The `{batch.KEY}` placeholders its command may name.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            BatchKind::OpItem => &["vault", "item"],
        }
    }
}

/// `batch KIND PROGRAM ARG…` on a source: the command that reads one
/// group of its bindings at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub kind: BatchKind,
    pub argv: Vec<String>,
    /// The source's positional arg, which the kind groups by.
    pub arg: String,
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
    /// A credential helper: a program and its arguments, run as
    /// written; its trimmed standard output is the value.
    Helper(Vec<String>),
}

impl From {
    /// How a person reads the source: `env`, `dotenv .env.local`,
    /// `demo.vault`.
    pub fn describe(&self) -> String {
        match self {
            From::Env => "env".to_owned(),
            From::Source { source, .. } => source.clone(),
            From::Dotenv(path) => format!("dotenv {path}"),
            From::Helper(argv) => format!(
                "helper {}",
                argv.first().map(String::as_str).unwrap_or_default()
            ),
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
    /// `secret-budget N`: the commands the run's sources may run before
    /// it warns.
    pub budget: Option<u64>,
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

/// Whether a task of a form that names `form` (`secrets NAME…`; `None`
/// where it names none) receives the action's secret `name`.
pub fn form_receives(form: Option<&[String]>, name: &str) -> bool {
    form.is_none_or(|names| names.iter().any(|named| name_matches(named, name)))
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

/// Seconds since the epoch of an RFC 3339 time, as
/// [`diagnostics::time::rfc3339`] reads it.
pub fn rfc3339(text: &str) -> Option<i64> {
    diagnostics::time::rfc3339(text)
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
/// stands: one run per starting offset within a 3-byte group, which
/// also covers a value after `user:` in HTTP basic credentials.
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
    // White space alone is no credential: masking it would mask every
    // run of spaces in the output.
    if value.chars().count() < MIN_REDACTED || value.trim().is_empty() {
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
        self.forms.is_empty()
    }

    /// Where the forms lie in `bytes`, left to right, the longest at
    /// each place: by the expression, or, where its size limit kept it
    /// from being built, by a scan of the forms, never by nothing.
    fn found(&self, bytes: &[u8]) -> Vec<(usize, usize)> {
        if let Some(pattern) = &self.pattern {
            return pattern
                .find_iter(bytes)
                .map(|hit| (hit.start(), hit.end()))
                .collect();
        }
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            match self
                .forms
                .iter()
                .find(|form| !form.is_empty() && bytes[at..].starts_with(form))
            {
                Some(form) => {
                    out.push((at, at + form.len()));
                    at += form.len();
                }
                None => at += 1,
            }
        }
        out
    }

    /// Whether `text` holds one of the values as it is.
    pub fn holds(&self, text: &str) -> bool {
        self.values
            .iter()
            .any(|value| text.contains(value.as_str()))
    }

    /// `bytes` with every form replaced.
    pub fn bytes(&self, bytes: &[u8]) -> Vec<u8> {
        if let Some(pattern) = &self.pattern {
            return pattern.replace_all(bytes, MASK.as_bytes()).into_owned();
        }
        if self.forms.is_empty() {
            return bytes.to_vec();
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut at = 0;
        for (start, end) in self.found(bytes) {
            out.extend_from_slice(&bytes[at..start]);
            out.extend_from_slice(MASK.as_bytes());
            at = end;
        }
        out.extend_from_slice(&bytes[at..]);
        out
    }

    /// `text` with every form replaced.
    pub fn text(&self, text: &str) -> String {
        if self.is_empty() {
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
        if self.redactor.is_empty() {
            return piece.to_vec();
        }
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
        for (start, end) in self.redactor.found(&buffer) {
            if start >= safe {
                break;
            }
            out.extend_from_slice(&buffer[at..start]);
            out.extend_from_slice(MASK.as_bytes());
            at = end;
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
