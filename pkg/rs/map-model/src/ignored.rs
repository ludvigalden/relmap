//! The paths git leaves out of a work tree, decided from the files on
//! disk with git's rules and without running git.
use std::borrow::Cow;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// The file git reads ignore rules from in every directory.
const IGNORE_FILE: &str = ".gitignore";

/// The repository-wide rules: `info/exclude`, then the global excludes
/// file, both below every `.gitignore` in precedence.
pub(crate) struct Ignored {
    exclude: Gitignore,
    global: Gitignore,
}

impl Ignored {
    /// The repository-wide rules for the work tree at `root`, resolved
    /// from the process environment the way git resolves them.
    pub(crate) fn load(root: &Path) -> io::Result<Self> {
        let common = common_dir(root)?;
        let exclude = match &common {
            Some(common) => rules(".", &common.join("info").join("exclude"))?,
            None => Gitignore::empty(),
        };
        let global = match excludes_file(root, common.as_deref())? {
            Some(file) => rules(".", &file)?,
            None => Gitignore::empty(),
        };
        Ok(Self { exclude, global })
    }

    /// Whether git ignores the root-relative `path`, given the
    /// `.gitignore` rules above it, shallowest first: the deepest file
    /// with a matching line decides, and its last such line wins.
    pub(crate) fn ignores(&self, levels: &[Gitignore], path: &str, dir: bool) -> bool {
        let decided = levels
            .iter()
            .rev()
            .chain([&self.exclude, &self.global])
            .map(|rules| rules.matched(path, dir))
            .find(|found| !found.is_none());
        matches!(decided, Some(Match::Ignore(_)))
    }
}

/// The rules of the `.gitignore` in the root-relative directory `dir`,
/// when it holds one as a regular file; git reads no linked ignore file.
pub(crate) fn level(root: &Path, dir: &str) -> io::Result<Option<Gitignore>> {
    let file = if dir == "." {
        root.join(IGNORE_FILE)
    } else {
        root.join(dir).join(IGNORE_FILE)
    };
    match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => rules(dir, &file).map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The rules of the ignore file at `file`, matched against paths below
/// the root-relative directory `dir`; an absent file holds none. A line
/// that is no valid pattern never matches, as in git.
fn rules(dir: &str, file: &Path) -> io::Result<Gitignore> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Gitignore::empty()),
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("cannot read {}: {error}", file.display()),
            ));
        }
    };
    let mut builder = GitignoreBuilder::new(dir);
    for line in String::from_utf8_lossy(&bytes).lines() {
        let _invalid_pattern_never_matches = builder.add_line(None, line);
    }
    builder.build().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("cannot compile {}: {error}", file.display()),
        )
    })
}

/// The repository's common directory, holding `info/exclude` and the
/// local config: `.git`, or what a `.git` file's `gitdir:` names, then
/// what its `commondir` names. `None` without a `.git` entry.
fn common_dir(root: &Path) -> io::Result<Option<PathBuf>> {
    let dot_git = root.join(".git");
    let meta = match fs::symlink_metadata(&dot_git) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let git_dir = if meta.is_file() {
        let text = fs::read_to_string(&dot_git)?;
        let Some(named) = text.trim_end().strip_prefix("gitdir:") else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} names no gitdir", dot_git.display()),
            ));
        };
        root.join(named.trim())
    } else {
        dot_git
    };
    match fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => Ok(Some(git_dir.join(common.trim_end()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Some(git_dir)),
        Err(error) => Err(error),
    }
}

/// The global excludes file: the last `core.excludesFile` of the
/// system, global and repository config files, in git's order, else
/// `git/ignore` under the XDG config home. `None` when neither can be
/// placed (no HOME and no XDG config home).
fn excludes_file(root: &Path, common: Option<&Path>) -> io::Result<Option<PathBuf>> {
    let home = env_path("HOME");
    let config_home =
        env_path("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")));
    let mut configs: Vec<PathBuf> = Vec::new();
    if !env_true("GIT_CONFIG_NOSYSTEM") {
        configs
            .push(env_path("GIT_CONFIG_SYSTEM").unwrap_or_else(|| PathBuf::from("/etc/gitconfig")));
    }
    match env_path("GIT_CONFIG_GLOBAL") {
        Some(global) => configs.push(global),
        None => {
            configs.extend(
                config_home
                    .as_ref()
                    .map(|dir| dir.join("git").join("config")),
            );
            configs.extend(home.as_ref().map(|dir| dir.join(".gitconfig")));
        }
    }
    configs.extend(common.map(|dir| dir.join("config")));
    let mut named = None;
    for config in &configs {
        let bytes = match fs::read(config) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("cannot read {}: {error}", config.display()),
                ));
            }
        };
        if let Some(value) = last_excludes_file(&String::from_utf8_lossy(&bytes)) {
            named = Some(value);
        }
    }
    Ok(match named {
        Some(value) if value.is_empty() => None,
        Some(value) => Some(expand(root, home.as_deref(), &value)),
        None => config_home.map(|dir| dir.join("git").join("ignore")),
    })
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

/// The last `excludesFile` value of the `[core]` section in the text of
/// one git config file, with git's quoting, escapes, comments and line
/// continuations. Subsections (`[core "x"]`) are other sections.
fn last_excludes_file(text: &str) -> Option<String> {
    let mut chars = text.chars().peekable();
    let mut in_core = false;
    let mut found = None;
    while let Some(&next) = chars.peek() {
        match next {
            c if c.is_whitespace() => {
                chars.next();
            }
            '#' | ';' => skip_line(&mut chars),
            '[' => {
                chars.next();
                let header: String = chars.by_ref().take_while(|&c| c != ']').collect();
                in_core = header.trim().eq_ignore_ascii_case("core");
            }
            _ => {
                let mut key = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        key.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if key.is_empty() {
                    skip_line(&mut chars);
                    continue;
                }
                while chars.peek().is_some_and(|&c| c == ' ' || c == '\t') {
                    chars.next();
                }
                if chars.peek() != Some(&'=') {
                    skip_line(&mut chars);
                    continue;
                }
                chars.next();
                let value = config_value(&mut chars);
                if in_core && key.eq_ignore_ascii_case("excludesfile") {
                    found = Some(value);
                }
            }
        }
    }
    found
}

fn skip_line(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    for c in chars.by_ref() {
        if c == '\n' {
            break;
        }
    }
}

/// One config value up to its line's end: quotes group, unquoted
/// whitespace at either end is dropped, and a comment ends it.
fn config_value(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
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
