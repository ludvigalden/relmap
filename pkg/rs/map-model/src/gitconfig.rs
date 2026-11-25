//! The global excludes file git would use, found by reading git's
//! config files from disk, without running git. `include.path` and
//! `includeIf.<condition>.path` are followed as git follows them.
use std::borrow::Cow;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::wildmatch::{self, Mode};

/// How deep includes may nest; git's limit.
const MAX_INCLUDE_DEPTH: usize = 10;

/// How many symbolic refs git follows from `HEAD`.
const MAX_SYMREF_DEPTH: usize = 5;

/// The directories of the repository a work tree belongs to.
pub(crate) struct Repository {
    /// The work tree's own git directory, holding its `HEAD`.
    pub(crate) git_dir: PathBuf,
    /// The directory shared by every work tree: `info/exclude`, the
    /// local config, and the refs.
    pub(crate) common: PathBuf,
}

/// The global excludes file: the last `core.excludesFile` of the
/// system, global and repository config files in git's order, includes
/// followed, else `git/ignore` under the XDG config home. `None` when
/// neither can be placed (no HOME and no XDG config home).
pub(crate) fn excludes_file(root: &Path, repo: Option<&Repository>) -> io::Result<Option<PathBuf>> {
    let home = env_path("HOME");
    let config_home =
        env_path("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")));
    let mut files: Vec<PathBuf> = Vec::new();
    if !env_true("GIT_CONFIG_NOSYSTEM") {
        files
            .push(env_path("GIT_CONFIG_SYSTEM").unwrap_or_else(|| PathBuf::from("/etc/gitconfig")));
    }
    match env_path("GIT_CONFIG_GLOBAL") {
        Some(global) => files.push(global),
        None => {
            files.extend(
                config_home
                    .as_ref()
                    .map(|dir| dir.join("git").join("config")),
            );
            files.extend(home.as_ref().map(|dir| dir.join(".gitconfig")));
        }
    }
    files.extend(repo.map(|repo| repo.common.join("config")));
    let mut reader = Reader {
        home: home.as_deref(),
        repo,
        files: &files,
        remote_urls: None,
    };
    let mut named = None;
    reader.read(Pass::Values, &mut |entry: &Entry| {
        if entry.is("core", None, "excludesfile") {
            named = entry.value.clone();
        }
    })?;
    Ok(match named {
        Some(value) if value.is_empty() => None,
        Some(value) => Some(expand(root, home.as_deref(), &value)),
        None => config_home.map(|dir| dir.join("git").join("ignore")),
    })
}

/// The two ways git reads the config sequence.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// The ordinary read, every condition evaluated.
    Values,
    /// The read that gathers remote URLs for `hasconfig:` conditions:
    /// those conditions count as true, and a file any `includeIf`
    /// brings in may set no remote URL, so the answer cannot depend on
    /// itself. Its other values are not seen.
    RemoteUrls,
}

struct Reader<'a> {
    home: Option<&'a Path>,
    repo: Option<&'a Repository>,
    files: &'a [PathBuf],
    /// Every remote URL of the config sequence, read on first need.
    remote_urls: Option<Vec<String>>,
}

impl Reader<'_> {
    fn read(&mut self, pass: Pass, sink: &mut dyn FnMut(&Entry)) -> io::Result<()> {
        for file in self.files {
            if let Some(text) = read_config(file)? {
                self.read_text(pass, file, &text, 0, false, sink)?;
            }
        }
        Ok(())
    }

    /// Read the config `text` of `file`, `depth` includes deep; under
    /// `guarded`, the file came in through an `includeIf` while remote
    /// URLs are gathered, and may set none.
    fn read_text(
        &mut self,
        pass: Pass,
        file: &Path,
        text: &str,
        depth: usize,
        guarded: bool,
        sink: &mut dyn FnMut(&Entry),
    ) -> io::Result<()> {
        for entry in entries(text) {
            if guarded {
                if entry.is_remote_url() {
                    return Err(invalid(format!(
                        "{}: a file included through includeIf may not set a remote URL \
                         while a hasconfig:remote.*.url: condition is in use",
                        file.display()
                    )));
                }
            } else {
                sink(&entry);
            }
            let Some(value) = &entry.value else { continue };
            let conditional = match (&entry.section[..], &entry.subsection, &entry.key[..]) {
                ("include", None, "path") => false,
                ("includeif", Some(condition), "path") if self.holds(pass, file, condition)? => {
                    true
                }
                _ => continue,
            };
            let Some(included) = self.include_path(file, value)? else {
                continue;
            };
            let Some(text) = read_config(&included)? else {
                continue;
            };
            if depth + 1 > MAX_INCLUDE_DEPTH {
                return Err(invalid(format!(
                    "{} includes {} more than {MAX_INCLUDE_DEPTH} levels deep; \
                     the includes may be circular",
                    file.display(),
                    included.display()
                )));
            }
            let guarded = guarded || (conditional && pass == Pass::RemoteUrls);
            self.read_text(pass, &included, &text, depth + 1, guarded, sink)?;
        }
        Ok(())
    }

    /// The file an include's `value` names: `~` expanded, and a relative
    /// path read from the including file's directory.
    fn include_path(&self, file: &Path, value: &str) -> io::Result<Option<PathBuf>> {
        let Some(expanded) = interpolate(value, self.home, false)? else {
            return Err(invalid(format!(
                "{}: cannot expand include path {value}",
                file.display()
            )));
        };
        let path = PathBuf::from(expanded);
        if path.is_absolute() {
            return Ok(Some(path));
        }
        Ok(Some(match file.parent() {
            Some(dir) => dir.join(path),
            None => path,
        }))
    }

    /// Whether an `includeIf` `condition` holds; one git does not know,
    /// or cannot evaluate here, does not.
    fn holds(&mut self, pass: Pass, file: &Path, condition: &str) -> io::Result<bool> {
        if let Some(pattern) = condition.strip_prefix("gitdir:") {
            return self.gitdir(file, pattern, false);
        }
        if let Some(pattern) = condition.strip_prefix("gitdir/i:") {
            return self.gitdir(file, pattern, true);
        }
        if let Some(pattern) = condition.strip_prefix("onbranch:") {
            return Ok(self.on_branch(pattern));
        }
        if let Some(pattern) = condition.strip_prefix("hasconfig:remote.*.url:") {
            if pass == Pass::RemoteUrls {
                return Ok(true);
            }
            let mode = Mode { fold: false };
            return Ok(self
                .remote_urls()?
                .iter()
                .any(|url| wildmatch::matches(pattern, url, mode)));
        }
        Ok(false)
    }

    fn remote_urls(&mut self) -> io::Result<&[String]> {
        if self.remote_urls.is_none() {
            let mut urls = Vec::new();
            self.read(Pass::RemoteUrls, &mut |entry: &Entry| {
                if entry.is_remote_url() {
                    urls.extend(entry.value.clone());
                }
            })?;
            self.remote_urls = Some(urls);
        }
        Ok(self.remote_urls.as_deref().unwrap_or_default())
    }

    /// `gitdir:`: the git directory, resolved or as given, against the
    /// pattern with `~/` expanded and `./` read from the including
    /// file's directory; a relative pattern matches at any depth, and a
    /// trailing `/` matches everything below.
    fn gitdir(&self, file: &Path, pattern: &str, fold: bool) -> io::Result<bool> {
        let Some(repo) = self.repo else {
            return Ok(false);
        };
        let mut pattern = match interpolate(pattern, self.home, true)? {
            Some(expanded) => expanded,
            None => pattern.to_owned(),
        };
        let mut prefix = 0;
        if let Some(rest) = pattern.strip_prefix("./") {
            let Some(dir) = fs::canonicalize(file)
                .ok()
                .and_then(|real| real.parent().map(Path::to_path_buf))
            else {
                return Ok(false);
            };
            let dir = dir.to_string_lossy().into_owned();
            prefix = dir.len() + 1;
            pattern = format!("{dir}/{rest}");
        } else if !Path::new(&pattern).is_absolute() {
            pattern = format!("**/{pattern}");
        }
        if pattern.ends_with('/') {
            pattern.push_str("**");
        }
        let mode = Mode { fold };
        let candidates = [
            fs::canonicalize(&repo.git_dir).ok(),
            std::path::absolute(&repo.git_dir).ok(),
        ];
        Ok(candidates.into_iter().flatten().any(|dir| {
            let text = dir.to_string_lossy();
            let (Some(head), Some(text_head)) = (pattern.get(..prefix), text.get(..prefix)) else {
                return false;
            };
            let same = if fold {
                head.eq_ignore_ascii_case(text_head)
            } else {
                head == text_head
            };
            same && wildmatch::matches(&pattern[prefix..], &text[prefix..], mode)
        }))
    }

    /// `onbranch:`: the branch `HEAD` names, read from disk; a detached
    /// `HEAD` is on no branch.
    fn on_branch(&self, pattern: &str) -> bool {
        let Some(repo) = self.repo else {
            return false;
        };
        let Some(branch) = head_branch(repo) else {
            return false;
        };
        let mut pattern = pattern.to_owned();
        if pattern.ends_with('/') {
            pattern.push_str("**");
        }
        let mode = Mode { fold: false };
        wildmatch::matches(&pattern, &branch, mode)
    }
}

/// The branch the work tree's `HEAD` points at, following symbolic refs
/// as git does; `None` when `HEAD` is detached or not a branch.
fn head_branch(repo: &Repository) -> Option<String> {
    let mut target = fs::read_to_string(repo.git_dir.join("HEAD"))
        .ok()?
        .strip_prefix("ref:")?
        .trim()
        .to_owned();
    for _ in 1..MAX_SYMREF_DEPTH {
        let Ok(text) = fs::read_to_string(repo.common.join(&target)) else {
            break;
        };
        match text.strip_prefix("ref:") {
            Some(next) => target = next.trim().to_owned(),
            None => break,
        }
    }
    target.strip_prefix("refs/heads/").map(str::to_owned)
}

/// The text of the config file at `file`; `None` when there is none.
fn read_config(file: &Path) -> io::Result<Option<String>> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!("cannot read {}: {error}", file.display()),
        )),
    }
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// A leading `~` or `~user` as git expands it: to HOME (resolved when
/// `real` is set) or to the named user's home directory. `None` when
/// the home directory is unknown.
fn interpolate(value: &str, home: Option<&Path>, real: bool) -> io::Result<Option<String>> {
    let Some(rest) = value.strip_prefix('~') else {
        return Ok(Some(value.to_owned()));
    };
    let (user, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let dir = if user.is_empty() {
        let Some(home) = home else { return Ok(None) };
        if real {
            fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf())
        } else {
            home.to_path_buf()
        }
    } else {
        match user_home(user)? {
            Some(dir) => dir,
            None => return Ok(None),
        }
    };
    Ok(Some(format!("{}{tail}", dir.to_string_lossy())))
}

/// The home directory of `user` from the password file.
fn user_home(user: &str) -> io::Result<Option<PathBuf>> {
    let text = match fs::read_to_string("/etc/passwd") {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(text.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        (fields.len() >= 6 && fields[0] == user).then(|| PathBuf::from(fields[5]))
    }))
}

/// A config path value as git reads it: `~/` is the home directory, and
/// a relative path is read from the work tree's root.
fn expand(root: &Path, home: Option<&Path>, value: &str) -> PathBuf {
    if let (Some(rest), Some(home)) = (value.strip_prefix("~/"), home) {
        return home.join(rest);
    }
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// A path-valued environment variable; set but empty reads as unset.
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// A boolean environment variable as git reads it.
fn env_true(name: &str) -> bool {
    std::env::var_os(name)
        .map(OsString::into_string)
        .and_then(Result::ok)
        .is_some_and(|value| {
            ["1", "true", "yes", "on"]
                .iter()
                .any(|truthy| value.eq_ignore_ascii_case(truthy))
        })
}

/// One variable of a config file. Section and key are lowercase; the
/// subsection keeps its case, as in git.
struct Entry {
    section: String,
    subsection: Option<String>,
    key: String,
    /// `None` for a key with no `=`, git's boolean shorthand.
    value: Option<String>,
}

impl Entry {
    fn is(&self, section: &str, subsection: Option<&str>, key: &str) -> bool {
        self.section == section && self.subsection.as_deref() == subsection && self.key == key
    }

    fn is_remote_url(&self) -> bool {
        self.section == "remote" && self.subsection.is_some() && self.key == "url"
    }
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// The variables of one config file's text, in order, with git's
/// quoting, escapes, comments and line continuations. A line git would
/// reject is skipped.
fn entries(text: &str) -> Vec<Entry> {
    // git reads past a byte-order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut chars = text.chars().peekable();
    let mut section = String::new();
    let mut subsection = None;
    let mut found = Vec::new();
    while let Some(&next) = chars.peek() {
        match next {
            c if c.is_whitespace() => {
                chars.next();
            }
            '#' | ';' => skip_line(&mut chars),
            '[' => {
                chars.next();
                match header(&mut chars) {
                    Some((name, sub)) => (section, subsection) = (name, sub),
                    None => {
                        (section, subsection) = (String::new(), None);
                        skip_line(&mut chars);
                    }
                }
            }
            _ => {
                let mut key = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        key.push(c.to_ascii_lowercase());
                        chars.next();
                    } else {
                        break;
                    }
                }
                if key.is_empty() || !key.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    skip_line(&mut chars);
                    continue;
                }
                while chars.peek().is_some_and(|&c| c == ' ' || c == '\t') {
                    chars.next();
                }
                let value = match chars.peek() {
                    Some('=') => {
                        chars.next();
                        Some(config_value(&mut chars))
                    }
                    None | Some('\n' | '\r' | '#' | ';') => {
                        skip_line(&mut chars);
                        None
                    }
                    Some(_) => {
                        skip_line(&mut chars);
                        continue;
                    }
                };
                if !section.is_empty() {
                    found.push(Entry {
                        section: section.clone(),
                        subsection: subsection.clone(),
                        key,
                        value,
                    });
                }
            }
        }
    }
    found
}

/// A section header after its `[`: `[name]`, `[name "sub"]`, or the
/// older `[name.sub]`, whose subsection git lowercases.
fn header(chars: &mut Chars<'_>) -> Option<(String, Option<String>)> {
    let mut name = String::new();
    loop {
        let c = chars.next()?;
        match c {
            ']' => break,
            c if c == ' ' || c == '\t' => {
                while chars.peek().is_some_and(|&c| c == ' ' || c == '\t') {
                    chars.next();
                }
                if chars.next()? != '"' {
                    return None;
                }
                let mut sub = String::new();
                loop {
                    match chars.next()? {
                        '\n' => return None,
                        '"' => break,
                        '\\' => match chars.next()? {
                            '\n' => return None,
                            escaped => sub.push(escaped),
                        },
                        other => sub.push(other),
                    }
                }
                if chars.next()? != ']' {
                    return None;
                }
                return (!name.is_empty()).then_some((name, Some(sub)));
            }
            c if c.is_ascii_alphanumeric() || c == '-' || c == '.' => {
                name.push(c.to_ascii_lowercase());
            }
            _ => return None,
        }
    }
    match name.split_once('.') {
        Some((section, sub)) if !section.is_empty() => {
            Some((section.to_owned(), Some(sub.to_owned())))
        }
        Some(_) => None,
        None if name.is_empty() => None,
        None => Some((name, None)),
    }
}

fn skip_line(chars: &mut Chars<'_>) {
    for c in chars.by_ref() {
        if c == '\n' {
            break;
        }
    }
}

/// One config value up to its line's end: quotes group, unquoted
/// whitespace at either end is dropped, and a comment ends it.
fn config_value(chars: &mut Chars<'_>) -> String {
    let mut value = String::new();
    let mut spaces = String::new();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\n' if !quoted => break,
            '"' => {
                value.push_str(&spaces);
                spaces.clear();
                quoted = !quoted;
            }
            '#' | ';' if !quoted => {
                skip_line(chars);
                break;
            }
            '\\' => {
                let escaped: Cow<'static, str> = match chars.next() {
                    Some('\n') | None => continue,
                    Some('n') => "\n".into(),
                    Some('t') => "\t".into(),
                    Some('b') => "\u{8}".into(),
                    Some(other) => other.to_string().into(),
                };
                value.push_str(&spaces);
                spaces.clear();
                value.push_str(&escaped);
            }
            c if c.is_whitespace() && !quoted => {
                if !value.is_empty() {
                    spaces.push(c);
                }
            }
            c => {
                value.push_str(&spaces);
                spaces.clear();
                value.push(c);
            }
        }
    }
    value
}
