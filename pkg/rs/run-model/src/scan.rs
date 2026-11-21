//! The pattern scan: the patterns in effect, by name, and what excuses
//! a match of one. Pure: the caller reads the tree and git.
//!
//! A pattern belongs to the layer it is declared or used in: a
//! committed map document, or one under `map.local/`. A `disable` or an
//! `accept` names patterns of its own layer alone, so a local line
//! never excuses what the committed map refuses, and an excuse of a
//! private pattern stays as private as the pattern.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{ScanAccept, ScanDisable};
use map_model::{Finding, Site};
use regex::Regex;

use crate::declared::{Declarations, Layer};
use crate::glob::Glob;

/// The label every literal token is reported under.
pub const DENY: &str = "deny";

/// How many commits HEAD reaches are read when no window is declared.
pub const DEFAULT_LAST: u64 = 100;

/// One pattern in effect.
#[derive(Clone, Debug)]
pub struct Rule {
    /// The authored name, `SET.NAME` for one of a used set, or `deny`.
    pub label: String,
    /// Declared or used under `map.local/`: what it matches is never
    /// shown, only its label.
    pub local: bool,
    regex: Regex,
}

impl Rule {
    /// The first match of the rule in `text`, as written.
    pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
        self.regex.find(text).map(|found| found.as_str())
    }
}

/// What an excuse names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `disable PATTERN reason=…`: every match.
    Everywhere,
    /// `disable PATTERN "GLOB"… reason=…`: matches in the files the
    /// patterns match.
    Paths(Vec<String>),
    /// `accept PATTERN file=… sha256=…`: matches in the file's lines and
    /// its path while its bytes hash to the pinned value, and in the
    /// lines of commits that added what it still holds.
    File { path: String, sha256: String },
    /// `accept PATTERN commit=…`: matches in the commit's message and
    /// added lines.
    Commit(String),
}

/// One `disable` or `accept` in force.
#[derive(Clone, Debug)]
pub struct Excuse {
    pub label: String,
    pub local: bool,
    pub target: Target,
    pub reason: String,
    pub site: Site,
    globs: Vec<Glob>,
}

impl Excuse {
    /// `disable` or `accept`.
    pub fn form(&self) -> &'static str {
        match self.target {
            Target::Everywhere | Target::Paths(_) => "disable",
            Target::File { .. } | Target::Commit(_) => "accept",
        }
    }

    /// What the excuse names, as a line of the scan says it.
    pub fn shown(&self) -> String {
        match &self.target {
            Target::Everywhere => "everywhere".to_owned(),
            Target::Paths(globs) => globs
                .iter()
                .map(|glob| format!("\"{glob}\""))
                .collect::<Vec<_>>()
                .join(" "),
            Target::File { path, .. } => format!("file={path}"),
            Target::Commit(sha) => format!("commit={sha}"),
        }
    }

    fn names(&self, rule: &Rule) -> bool {
        self.label == rule.label && self.local == rule.local
    }
}

/// Where a match lies, for the excuses to judge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place<'a> {
    /// The file the line or the path belongs to; none for a commit
    /// message.
    pub path: Option<&'a str>,
    /// The SHA-256 of the tracked file's bytes as the work tree holds
    /// it, where the path is tracked.
    pub sha256: Option<&'a str>,
    /// The commit, for a message line, an added line or a path a commit
    /// touches.
    pub commit: Option<&'a str>,
    /// What matched is in the file as it stands: a line or the path of
    /// the tree, or a line a commit added that the file still holds.
    pub held: bool,
}

/// The commits whose messages and added lines are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Window {
    /// From the floor commit, itself the first read, to HEAD.
    From(String),
    /// The last N commits HEAD reaches.
    Last(u64),
}

/// The scan a map declares.
#[derive(Clone, Debug)]
pub struct Policy {
    pub rules: Vec<Rule>,
    pub excuses: Vec<Excuse>,
    pub window: Window,
    /// Where the window is declared; none for the default.
    pub window_site: Option<Site>,
}

impl Policy {
    /// The index of the excuse that covers a match of `rule` at
    /// `place`: a disable first, then an acceptance. An acceptance of a
    /// file whose bytes are not the pinned ones covers nothing.
    pub fn excused(&self, rule: &Rule, place: Place<'_>) -> Option<usize> {
        let covers = |excuse: &Excuse| match &excuse.target {
            Target::Everywhere => true,
            Target::Paths(_) => place
                .path
                .is_some_and(|path| excuse.globs.iter().any(|glob| glob.matches(path))),
            Target::File { path, sha256 } => {
                place.held
                    && place.path == Some(path.as_str())
                    && place.sha256 == Some(sha256.as_str())
            }
            Target::Commit(sha) => place.commit == Some(sha.as_str()),
        };
        let disables = self
            .excuses
            .iter()
            .enumerate()
            .filter(|(_, excuse)| excuse.form() == "disable");
        let accepts = self
            .excuses
            .iter()
            .enumerate()
            .filter(|(_, excuse)| excuse.form() == "accept");
        disables
            .chain(accepts)
            .find(|(_, excuse)| excuse.names(rule) && covers(excuse))
            .map(|(at, _)| at)
    }
}

/// A token as the expression that matches it where it stands as a whole
/// word, in any case.
fn deny_regex(token: &str) -> Regex {
    let word = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    let mut expression = String::from("(?i)");
    if word(token.chars().next()) {
        expression.push_str(r"\b");
    }
    expression.push_str(&regex::escape(token));
    if word(token.chars().last()) {
        expression.push_str(r"\b");
    }
    Regex::new(&expression).expect("an escaped literal compiles")
}

fn layer_local(layer: Layer) -> bool {
    layer == Layer::Local
}

/// One pattern as declared, before it compiles.
struct Written<'a> {
    label: String,
    local: bool,
    regex: &'a str,
    site: &'a Site,
}

/// Every pattern the scan blocks put in effect, in the order read:
/// authored ones, those of the used sets, then the tokens (one rule per
/// token, all labelled `deny`).
fn written(declared: &Declarations) -> (Vec<Written<'_>>, Vec<(bool, String)>) {
    let mut patterns = Vec::new();
    let mut tokens = Vec::new();
    for (layer, scan) in declared.scans() {
        let local = layer_local(layer);
        for pattern in &scan.value.patterns {
            patterns.push(Written {
                label: pattern.name.as_str().to_owned(),
                local,
                regex: pattern.regex.as_str(),
                site: &scan.site,
            });
        }
        for used in &scan.value.uses {
            let Some((_, set)) = declared.pattern_set(used.as_str()) else {
                continue;
            };
            for pattern in &set.value.patterns {
                patterns.push(Written {
                    label: format!("{}.{}", set.value.name, pattern.name),
                    local,
                    regex: pattern.regex.as_str(),
                    site: &set.site,
                });
            }
        }
        for token in &scan.value.denies {
            tokens.push((local, token.as_str().to_owned()));
        }
    }
    (patterns, tokens)
}

fn excuse_of_disable(layer: Layer, disable: &ScanDisable, site: &Site) -> Excuse {
    let target = if disable.globs.is_empty() {
        Target::Everywhere
    } else {
        Target::Paths(disable.globs.clone())
    };
    Excuse {
        label: disable.pattern.as_str().to_owned(),
        local: layer_local(layer),
        target,
        reason: disable.reason.as_str().to_owned(),
        site: site.clone(),
        globs: disable.globs.iter().map(|glob| Glob::new(glob)).collect(),
    }
}

/// Why an `accept` line is no acceptance as written.
fn misshapen(accept: &ScanAccept) -> Option<&'static str> {
    match (&accept.file, &accept.sha256, &accept.commit) {
        (Some(_), Some(_), None) | (None, None, Some(_)) => None,
        (Some(_), None, None) => {
            Some("an accepted file is pinned to its content: write sha256= of its bytes")
        }
        (None, Some(_), None) => Some("sha256= pins a file: write file= beside it"),
        (None, None, None) => Some("names neither file= nor commit="),
        _ => Some("names a file and a commit: write one line for each"),
    }
}

fn excuse_of_accept(layer: Layer, accept: &ScanAccept, site: &Site) -> Option<Excuse> {
    if misshapen(accept).is_some() {
        return None;
    }
    let target = match (&accept.file, &accept.sha256, &accept.commit) {
        (Some(path), Some(sha256), None) => Target::File {
            path: path.as_str().to_owned(),
            sha256: sha256.as_str().to_owned(),
        },
        (None, None, Some(commit)) => Target::Commit(commit.as_str().to_owned()),
        _ => return None,
    };
    Some(Excuse {
        label: accept.pattern.as_str().to_owned(),
        local: layer_local(layer),
        target,
        reason: accept.reason.as_str().to_owned(),
        site: site.clone(),
        globs: Vec::new(),
    })
}

/// The window the committed map declares, with where it is written.
fn window(declared: &Declarations) -> (Window, Option<Site>) {
    for (layer, scan) in declared.scans() {
        if layer_local(layer) {
            continue;
        }
        let Some(history) = &scan.value.history else {
            continue;
        };
        match (&history.from, history.last) {
            (Some(from), None) => {
                return (
                    Window::From(from.as_str().to_owned()),
                    Some(scan.site.clone()),
                );
            }
            (None, Some(last)) if last > 0 => {
                return (Window::Last(last as u64), Some(scan.site.clone()));
            }
            _ => {}
        }
    }
    (Window::Last(DEFAULT_LAST), None)
}

/// The scan the map declares; `None` when no document declares one.
/// Patterns that do not compile and excuses that are misshapen are left
/// out: `vet map` refuses them.
pub fn policy(declared: &Declarations) -> Option<Policy> {
    declared.scans().next()?;
    let (patterns, tokens) = written(declared);
    let mut rules: Vec<Rule> = patterns
        .into_iter()
        .filter_map(|pattern| {
            Some(Rule {
                label: pattern.label,
                local: pattern.local,
                regex: Regex::new(pattern.regex).ok()?,
            })
        })
        .collect();
    for (local, token) in tokens {
        rules.push(Rule {
            label: DENY.to_owned(),
            local,
            regex: deny_regex(&token),
        });
    }
    let mut excuses = Vec::new();
    for (layer, scan) in declared.scans() {
        for disable in &scan.value.disables {
            excuses.push(excuse_of_disable(layer, disable, &scan.site));
        }
        for accept in &scan.value.accepts {
            excuses.extend(excuse_of_accept(layer, accept, &scan.site));
        }
    }
    let (window, window_site) = window(declared);
    Some(Policy {
        rules,
        excuses,
        window,
        window_site,
    })
}

fn declaration(why: String, site: &Site) -> Finding {
    Finding::new(&diagnostics::SCAN_DECLARATION, why, site.clone())
}

/// What the schema cannot say about the scan: every pattern compiles,
/// every used set and every pattern an excuse names exists in its
/// layer, labels are unique, an acceptance has one form, and the window
/// is declared once, in a committed document, by one of its two forms.
pub fn vet(declared: &Declarations) -> Vec<Finding> {
    let mut findings = Vec::new();
    let (patterns, tokens) = written(declared);
    let mut labels: BTreeMap<(bool, String), &Site> = BTreeMap::new();
    for pattern in &patterns {
        if let Err(error) = Regex::new(pattern.regex) {
            findings.push(Finding::new(
                &diagnostics::INVALID_REGEX,
                format!(
                    "scan pattern {} is no regular expression: {}",
                    pattern.label,
                    error.to_string().lines().last().unwrap_or_default()
                ),
                pattern.site.clone(),
            ));
        }
        if pattern.label == DENY {
            findings.push(declaration(
                "pattern deny: the name is the literal tokens'; name the pattern otherwise"
                    .to_owned(),
                pattern.site,
            ));
            continue;
        }
        let key = (pattern.local, pattern.label.clone());
        if let std::collections::btree_map::Entry::Vacant(entry) = labels.entry(key) {
            entry.insert(pattern.site);
        } else {
            findings.push(declaration(
                format!(
                    "pattern {} is in effect twice; each pattern of a layer has its own name",
                    pattern.label
                ),
                pattern.site,
            ));
        }
    }
    let denied: BTreeSet<bool> = tokens.iter().map(|(local, _)| *local).collect();
    let known = |local: bool, label: &str| {
        if label == DENY {
            denied.contains(&local)
        } else {
            labels.contains_key(&(local, label.to_owned()))
        }
    };
    let mut windows: Vec<&Site> = Vec::new();
    for (layer, scan) in declared.scans() {
        let local = layer_local(layer);
        let site = &scan.site;
        for used in &scan.value.uses {
            if declared.pattern_set(used.as_str()).is_none() {
                findings.push(declaration(
                    format!(
                        "use {used}: no document the map reads declares that pattern set; import the library that does"
                    ),
                    site,
                ));
            }
        }
        let scope = if local {
            "of map.local/"
        } else {
            "of the committed map"
        };
        for disable in &scan.value.disables {
            if !known(local, disable.pattern.as_str()) {
                findings.push(declaration(
                    format!(
                        "disable {}: no pattern {scope} is named so; a line excuses only the patterns of its own layer",
                        disable.pattern
                    ),
                    site,
                ));
            }
        }
        for accept in &scan.value.accepts {
            if let Some(why) = misshapen(accept) {
                findings.push(declaration(
                    format!("accept {}: {why}", accept.pattern),
                    site,
                ));
            }
            if !known(local, accept.pattern.as_str()) {
                findings.push(declaration(
                    format!(
                        "accept {}: no pattern {scope} is named so; a line excuses only the patterns of its own layer",
                        accept.pattern
                    ),
                    site,
                ));
            }
        }
        if let Some(history) = &scan.value.history {
            if local {
                findings.push(declaration(
                    "history in map.local/ would move the window on this machine alone; declare it in a committed map document".to_owned(),
                    site,
                ));
            } else {
                windows.push(site);
            }
            match (&history.from, history.last) {
                (Some(_), None) | (None, Some(_)) => {}
                (Some(_), Some(_)) => findings.push(declaration(
                    "history names both from= and last=: the window is one or the other".to_owned(),
                    site,
                )),
                (None, None) => findings.push(declaration(
                    "history names neither from= nor last=".to_owned(),
                    site,
                )),
            }
        }
    }
    if windows.len() > 1 {
        for site in &windows[1..] {
            findings.push(declaration(
                "history is declared again; the committed map declares the window once".to_owned(),
                site,
            ));
        }
    }
    findings
}
