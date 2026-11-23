//! The pattern scan: the patterns in effect and what excuses a match.
//! Pure: the caller reads the tree and git. An excuse names patterns of
//! its own layer alone, so `map.local/` never excuses committed ones.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{ScanAccept, ScanDisable, ScanMarker, ScanScope};
use map_model::{Finding, Site};
use regex::Regex;

use crate::declared::{Declarations, Layer};
use crate::glob::Glob;
use crate::spans::{self, Span};

/// The label every literal token is reported under.
pub const DENY: &str = "deny";

/// How many commits HEAD reaches are read when no window is declared.
pub const DEFAULT_LAST: u64 = 100;

/// What of a tracked file's text a pattern reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// Every line.
    #[default]
    All,
    /// The comments of a file in a language the scan lexes.
    Comments,
    /// The comments, and the whole of a prose document.
    Prose,
}

impl Scope {
    fn of(written: Option<&ScanScope>) -> Self {
        match written {
            None | Some(ScanScope::All) => Self::All,
            Some(ScanScope::Comments) => Self::Comments,
            Some(ScanScope::Prose) => Self::Prose,
        }
    }
}

/// One pattern in effect.
#[derive(Clone, Debug)]
pub struct Rule {
    /// The authored name, `SET.NAME` for one of a used set, or `deny`.
    pub label: String,
    /// Declared or used under `map.local/`: what it matches is never
    /// shown, only its label.
    pub local: bool,
    pub scope: Scope,
    regex: Regex,
    /// A match inside a match of this expression on its line is none.
    unless: Option<Regex>,
}

impl Rule {
    /// The first match in `text` that `reads` keeps, by its start, and
    /// that no match of `unless` holds.
    fn first<'t>(&self, text: &'t str, reads: impl Fn(usize) -> bool) -> Option<&'t str> {
        let spared: Vec<(usize, usize)> = self
            .unless
            .iter()
            .flat_map(|unless| unless.find_iter(text))
            .map(|found| (found.start(), found.end()))
            .collect();
        self.regex
            .find_iter(text)
            .find(|found| {
                reads(found.start())
                    && !spared
                        .iter()
                        .any(|(start, end)| *start <= found.start() && found.end() <= *end)
            })
            .map(|found| found.as_str())
    }

    /// The first match of the rule in `text`, as written.
    pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
        self.first(text, |_| true)
    }

    /// The first match in `text`, a line of a tracked file starting at
    /// its byte `offset`, that the rule's scope reads.
    pub fn find_in<'t>(&self, text: &'t str, reading: &Reading, offset: usize) -> Option<&'t str> {
        self.first(text, |start| reading.reads(self.scope, offset + start))
    }
}

/// One file's text as the scoped patterns and the markers read it: its
/// comments, its line starts, the lines each marker marks, and whether
/// it is prose.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    prose: bool,
    /// The comments a reader reads: one that speaks to a tool (a
    /// `nolint`, a `noqa`) is none.
    comments: Vec<Span>,
    starts: Vec<usize>,
    /// The 1-based lines a comment holding each marker's text is on.
    marks: Vec<BTreeSet<usize>>,
}

fn within(spans: &[Span], offset: usize) -> bool {
    let after = spans.partition_point(|span| span.start <= offset);
    after > 0 && offset < spans[after - 1].end
}

/// Whether a comment speaks to a tool, past its delimiter.
fn directive(comment: &str) -> bool {
    let text = comment
        .strip_prefix("<!--")
        .unwrap_or(comment)
        .trim_start_matches(['/', '*', '!', '#']);
    crate::comments::directive(text)
}

impl Reading {
    /// The file at `path` holding `text`, as `policy` reads it.
    pub fn new(path: &str, text: &str, policy: &Policy) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(at, _)| at + 1),
        );
        let all = spans::language(path)
            .map(|language| spans::comments(text, language))
            .unwrap_or_default();
        let line = |offset: usize| starts.partition_point(|start| *start <= offset);
        let marks = policy
            .markers
            .iter()
            .map(|marker| {
                let mut lines = BTreeSet::new();
                for span in &all {
                    let comment = &text[span.start..span.end];
                    for (at, _) in comment.match_indices(marker.text.as_str()) {
                        lines.insert(line(span.start + at));
                    }
                }
                lines
            })
            .collect();
        let comments = all
            .into_iter()
            .filter(|span| !directive(&text[span.start..span.end]))
            .collect();
        Self {
            prose: spans::prose(path),
            comments,
            starts,
            marks,
        }
    }

    /// Whether `scope` reads the byte at `offset`.
    pub fn reads(&self, scope: Scope, offset: usize) -> bool {
        match scope {
            Scope::All => true,
            Scope::Prose if self.prose => true,
            Scope::Comments | Scope::Prose => within(&self.comments, offset),
        }
    }

    /// The byte the 1-based `line` starts at, where the file has it.
    pub fn start(&self, line: usize) -> Option<usize> {
        line.checked_sub(1)
            .and_then(|at| self.starts.get(at).copied())
    }

    /// Whether the marker of index `marker` marks the 1-based `line`: a
    /// comment holding its text is on the line or the one before.
    pub fn marked(&self, marker: usize, line: usize) -> bool {
        self.marks.get(marker).is_some_and(|lines| {
            lines.contains(&line) || line.checked_sub(1).is_some_and(|up| lines.contains(&up))
        })
    }
}

/// One `marker` in force: a comment holding its text excuses the
/// patterns it names, on its line and the next.
#[derive(Clone, Debug)]
pub struct Marker {
    pub text: String,
    pub labels: Vec<String>,
    pub local: bool,
    pub reason: String,
    pub site: Site,
}

impl Marker {
    /// Whether the marker excuses matches of `rule`.
    pub fn names(&self, rule: &Rule) -> bool {
        self.local == rule.local && self.labels.contains(&rule.label)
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
    pub markers: Vec<Marker>,
    pub window: Window,
    /// Where the window is declared; none for the default.
    pub window_site: Option<Site>,
}

/// What excuses one match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Excused {
    /// A disable or an acceptance, by index.
    Excuse(usize),
    /// A marker, by index.
    Marker(usize),
}

impl Policy {
    /// Whether a file's text needs a [`Reading`]: a pattern reads in a
    /// scope, or a marker is declared.
    pub fn lexes(&self) -> bool {
        !self.markers.is_empty() || self.rules.iter().any(|rule| rule.scope != Scope::All)
    }

    /// What excuses a match of `rule` at `place`, which is on the
    /// 1-based line of the file `marked` names where it is a file's: a
    /// disable first, then a marker, then an acceptance.
    pub fn excused_at(
        &self,
        rule: &Rule,
        place: Place<'_>,
        marked: Option<(&Reading, usize)>,
    ) -> Option<Excused> {
        let excused = self.excused(rule, place);
        if let Some(at) = excused
            && self.excuses[at].form() == "disable"
        {
            return Some(Excused::Excuse(at));
        }
        let marker = marked.and_then(|(reading, line)| {
            self.markers
                .iter()
                .enumerate()
                .position(|(at, marker)| marker.names(rule) && reading.marked(at, line))
        });
        marker.map(Excused::Marker).or(excused.map(Excused::Excuse))
    }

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
    scope: Scope,
    regex: &'a str,
    unless: Option<&'a str>,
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
                scope: Scope::of(pattern.scope.as_ref()),
                regex: pattern.regex.as_str(),
                unless: pattern.unless.as_ref().map(|unless| unless.as_str()),
                site: &scan.site,
            });
        }
        for used in &scan.value.uses {
            for name in &used.sets {
                let Some((_, set)) = declared.pattern_set(name.as_str()) else {
                    continue;
                };
                for pattern in &set.value.patterns {
                    patterns.push(Written {
                        label: format!("{}.{}", set.value.name, pattern.name),
                        local,
                        scope: Scope::of(used.scope.as_ref().or(pattern.scope.as_ref())),
                        regex: pattern.regex.as_str(),
                        unless: pattern.unless.as_ref().map(|unless| unless.as_str()),
                        site: &set.site,
                    });
                }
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

/// Why a `marker` line is no marker as written.
fn marker_misshapen(marker: &ScanMarker) -> Option<&'static str> {
    let text = marker.text.as_str();
    if text.trim().is_empty() || text.contains('\n') {
        Some("a comment holds the text: write it on one line, and not blank")
    } else if marker.patterns.is_empty() {
        Some("names no pattern: write the patterns the marker excuses")
    } else {
        None
    }
}

fn marker_of(layer: Layer, marker: &ScanMarker, site: &Site) -> Option<Marker> {
    if marker_misshapen(marker).is_some() {
        return None;
    }
    Some(Marker {
        text: marker.text.as_str().to_owned(),
        labels: marker
            .patterns
            .iter()
            .map(|pattern| pattern.as_str().to_owned())
            .collect(),
        local: layer_local(layer),
        reason: marker.reason.as_str().to_owned(),
        site: site.clone(),
    })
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
                scope: pattern.scope,
                regex: Regex::new(pattern.regex).ok()?,
                unless: match pattern.unless {
                    Some(unless) => Some(Regex::new(unless).ok()?),
                    None => None,
                },
            })
        })
        .collect();
    for (local, token) in tokens {
        rules.push(Rule {
            label: DENY.to_owned(),
            local,
            scope: Scope::All,
            regex: deny_regex(&token),
            unless: None,
        });
    }
    let mut excuses = Vec::new();
    let mut markers = Vec::new();
    for (layer, scan) in declared.scans() {
        for disable in &scan.value.disables {
            excuses.push(excuse_of_disable(layer, disable, &scan.site));
        }
        for accept in &scan.value.accepts {
            excuses.extend(excuse_of_accept(layer, accept, &scan.site));
        }
        for marker in &scan.value.markers {
            markers.extend(marker_of(layer, marker, &scan.site));
        }
    }
    let (window, window_site) = window(declared);
    Some(Policy {
        rules,
        excuses,
        markers,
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
        let expressions = std::iter::once(("", pattern.regex))
            .chain(pattern.unless.map(|unless| (" unless=", unless)));
        for (part, regex) in expressions {
            if let Err(error) = Regex::new(regex) {
                findings.push(Finding::new(
                    &diagnostics::INVALID_REGEX,
                    format!(
                        "scan pattern {}{part} is no regular expression: {}",
                        pattern.label,
                        error.to_string().lines().last().unwrap_or_default()
                    ),
                    pattern.site.clone(),
                ));
            }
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
        for used in scan.value.uses.iter().flat_map(|used| &used.sets) {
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
        for marker in &scan.value.markers {
            let text = marker.text.as_str();
            if let Some(why) = marker_misshapen(marker) {
                findings.push(declaration(format!("marker \"{text}\": {why}"), site));
            }
            for pattern in &marker.patterns {
                if !known(local, pattern.as_str()) {
                    findings.push(declaration(
                        format!(
                            "marker \"{text}\" {pattern}: no pattern {scope} is named so; a line excuses only the patterns of its own layer"
                        ),
                        site,
                    ));
                }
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
