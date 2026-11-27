//! Claims and tool choice: what a tool would really touch, read from its
//! configuration, and which action serves a concern for a file several
//! claim. A [`Reader`] reads each file once through the index.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde_json::Value;

use crate::glob::{Glob, join, normalize, parent, relative};
use crate::index::Index;
use crate::model::{
    Action, Claim, ClaimBase, ClaimForm, ClaimThen, Decls, Prefer, Signal, SwitchTest, ValueTest,
};

/// A configuration document as read: its value, or why it cannot be.
#[derive(Clone, Debug)]
enum Doc {
    Value(Value),
    Unreadable(String),
    Absent,
}

/// What took a file out of an action's claim.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Removal {
    /// The claim as written: `ignore-file .prettierignore`,
    /// `includes /formatter/includes`.
    pub claim: String,
    /// The file it read, from the root.
    pub source: String,
}

/// An action's configuration relmap cannot read: it claims every file
/// it selects there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unreadable {
    pub action: String,
    pub config: String,
    pub reason: String,
}

/// Reads configurations and ignore files through an index, once each.
pub struct Reader<'a> {
    index: &'a dyn Index,
    docs: RefCell<BTreeMap<String, Rc<Doc>>>,
    ignores: RefCell<BTreeMap<String, Option<Rc<Gitignore>>>>,
    configs: RefCell<BTreeMap<(String, String), Option<String>>>,
    /// What is at each path a lookup asked about: a file, a directory.
    probes: RefCell<BTreeMap<String, (bool, bool)>>,
    /// Files claims took out, by action: the claim and the file it read.
    pub removed: RefCell<BTreeMap<(String, String), Removal>>,
    pub unreadable: RefCell<BTreeSet<Unreadable>>,
}

impl<'a> Reader<'a> {
    pub fn new(index: &'a dyn Index) -> Reader<'a> {
        Reader {
            index,
            docs: RefCell::new(BTreeMap::new()),
            ignores: RefCell::new(BTreeMap::new()),
            configs: RefCell::new(BTreeMap::new()),
            probes: RefCell::new(BTreeMap::new()),
            removed: RefCell::new(BTreeMap::new()),
            unreadable: RefCell::new(BTreeSet::new()),
        }
    }

    // ---- documents --------------------------------------------------------

    fn doc(&self, path: &str) -> Rc<Doc> {
        if let Some(doc) = self.docs.borrow().get(path) {
            return Rc::clone(doc);
        }
        let doc = Rc::new(match self.index.read(path) {
            None if !self.index.exists(path) => Doc::Absent,
            None => Doc::Unreadable("it does not read as text".to_string()),
            Some(text) => match parse(path, &text) {
                Ok(value) => Doc::Value(value),
                Err(reason) => Doc::Unreadable(reason),
            },
        });
        self.docs
            .borrow_mut()
            .insert(path.to_string(), Rc::clone(&doc));
        doc
    }

    /// The value of the action's configuration at `config`: the file, or
    /// the key a `config-key` names in it.
    fn config_doc(&self, action: &Action, config: &str) -> Result<Value, String> {
        let name = config.rsplit('/').next().unwrap_or(config);
        let keyed = action
            .config_keys
            .iter()
            .find(|key| key.file == name && !action.config.iter().any(|known| known == name));
        match (&*self.doc(config), keyed) {
            (Doc::Value(value), Some(key)) => Ok(at(value, &key.pointer)
                .into_iter()
                .next()
                .cloned()
                .unwrap_or(Value::Null)),
            (Doc::Value(value), None) => Ok(value.clone()),
            (Doc::Unreadable(reason), _) => Err(reason.clone()),
            (Doc::Absent, _) => Err("it does not exist".to_string()),
        }
    }

    /// The action's configuration at `config` with every configuration
    /// it extends laid under it: objects merged member by member, lists
    /// joined (what is extended first), anything else replaced.
    pub fn merged(&self, action: &Action, config: &str) -> Result<Value, String> {
        self.merged_at(action, config, 0)
    }

    fn merged_at(&self, action: &Action, config: &str, depth: usize) -> Result<Value, String> {
        let own = self.config_doc(action, config)?;
        let extends: Vec<&Claim> = action
            .claims
            .iter()
            .filter(|claim| claim.form == ClaimForm::Extends)
            .collect();
        if extends.is_empty() {
            return Ok(own);
        }
        if depth > 8 {
            return Err("its extends go deeper than eight configurations".to_string());
        }
        let mut merged = Value::Null;
        for claim in extends {
            for target in at(&own, &claim.target) {
                let names: Vec<&str> = match target {
                    Value::String(one) => vec![one.as_str()],
                    Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
                    _ => Vec::new(),
                };
                for name in names {
                    let base = if name == "//" {
                        let dir = parent(config);
                        if dir == "." {
                            None
                        } else {
                            self.config_of(action, parent(dir))
                        }
                    } else {
                        normalize(&join(parent(config), name))
                            .filter(|path| self.index.exists(path))
                    };
                    let Some(base) = base else {
                        return Err(format!("it extends {name}, which relmap cannot find"));
                    };
                    let value = self.merged_at(action, &base, depth + 1)?;
                    merged = merge(merged, value);
                }
            }
        }
        Ok(merge(merged, own))
    }

    // ---- configurations ---------------------------------------------------

    /// The nearest configuration of the action at or above `dir`: a
    /// name, else a file that holds one of its keys.
    pub fn config_of(&self, action: &Action, dir: &str) -> Option<String> {
        if action.config.is_empty() && action.config_keys.is_empty() {
            return None;
        }
        let key = (action.name.clone(), dir.to_string());
        if let Some(found) = self.configs.borrow().get(&key) {
            return found.clone();
        }
        let found = self.find_config(action, dir);
        self.configs.borrow_mut().insert(key, found.clone());
        found
    }

    /// The action's configuration in `dir` itself, else what the
    /// directory above answers: each directory is looked at once per
    /// action, however many directories below it ask.
    fn find_config(&self, action: &Action, dir: &str) -> Option<String> {
        for name in &action.config {
            let candidate = join(dir, name);
            let (file, directory) = self.probe(&candidate);
            if file || (candidate != "." && directory) {
                return Some(candidate);
            }
        }
        for key in &action.config_keys {
            let candidate = join(dir, &key.file);
            if let Doc::Value(value) = &*self.doc(&candidate)
                && !at(value, &key.pointer).is_empty()
            {
                return Some(candidate);
            }
        }
        if dir == "." || dir.is_empty() {
            return None;
        }
        self.config_of(action, parent(dir))
    }

    /// Whether a file and whether a directory is at `path`, asked of
    /// the index once: many actions look for the same few names.
    fn probe(&self, path: &str) -> (bool, bool) {
        if let Some(found) = self.probes.borrow().get(path) {
            return *found;
        }
        let found = (self.index.exists(path), self.index.is_dir(path));
        self.probes.borrow_mut().insert(path.to_owned(), found);
        found
    }

    /// The outermost configuration of the action at or above `dir`.
    fn outermost(&self, action: &Action, dir: &str) -> Option<String> {
        let mut found = None;
        let mut at = Some(dir.to_string());
        while let Some(dir) = at {
            match self.config_of(action, &dir) {
                Some(config) => {
                    let above = parent(&config).to_string();
                    found = Some(config);
                    at = (above != ".").then(|| parent(&above).to_string());
                }
                None => at = None,
            }
        }
        found
    }

    // ---- ignore files -----------------------------------------------------

    fn ignore(&self, path: &str) -> Option<Rc<Gitignore>> {
        if let Some(found) = self.ignores.borrow().get(path) {
            return found.clone();
        }
        let found = self
            .index
            .read(path)
            .map(|text| Rc::new(gitignore(text.lines().map(str::to_string))));
        self.ignores
            .borrow_mut()
            .insert(path.to_string(), found.clone());
        found
    }

    /// The ignore files a claim reads for a group: its name in each
    /// directory `at` names, those that exist, from the root.
    pub fn ignore_files(&self, claim: &Claim, config: Option<&str>, group: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for base in &claim.at {
            let dir = match base {
                ClaimBase::Repo => ".".to_string(),
                ClaimBase::Config => match config {
                    Some(config) => parent(config).to_string(),
                    None => continue,
                },
                ClaimBase::Group => group.to_string(),
            };
            let path = join(&dir, &claim.target);
            if self.index.exists(&path) && !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }

    /// Whether the action's claims keep `path`, a file it selects; what
    /// took it out otherwise. `config` is the configuration resolved for
    /// the file, `group` the directory of its group.
    pub fn claims(
        &self,
        action: &Action,
        path: &str,
        config: Option<&str>,
        group: &str,
    ) -> Result<(), Removal> {
        let class = self.index.file(path).and_then(|file| file.class.clone());
        let mut merged: Option<Result<Value, String>> = None;
        for claim in &action.claims {
            match claim.form {
                ClaimForm::Extends | ClaimForm::Probe => continue,
                ClaimForm::IgnoreFile => {
                    for file in self.ignore_files(claim, config, group) {
                        if let Some(rules) = self.ignore(&file)
                            && ignored(&rules, &relative(path, parent(&file)))
                        {
                            return Err(Removal {
                                claim: format!("ignore-file {}", claim.target),
                                source: file,
                            });
                        }
                    }
                    continue;
                }
                _ => {}
            }
            // The other forms read the configuration, or a named file.
            let (value, source, base_dir) = if let Some(file) = &claim.file {
                let dir = self.base_dir(claim.base, config, group);
                let path = join(&dir, file);
                match &*self.doc(&path) {
                    Doc::Value(value) => (value.clone(), path, dir),
                    Doc::Absent => continue,
                    Doc::Unreadable(reason) => {
                        self.note_unreadable(action, &path, reason);
                        return Ok(());
                    }
                }
            } else {
                let Some(config) = config else { continue };
                let value = merged
                    .get_or_insert_with(|| self.merged(action, config))
                    .clone();
                match value {
                    Ok(value) => (
                        value,
                        config.to_string(),
                        self.base_dir(claim.base, Some(config), group),
                    ),
                    Err(reason) => {
                        // A configuration relmap cannot read claims every
                        // file the action selects.
                        self.note_unreadable(action, config, &reason);
                        return Ok(());
                    }
                }
            };
            let removal = || Removal {
                claim: format!("{} {}", claim.form.as_str(), claim.target),
                source: source.clone(),
            };
            match claim.form {
                ClaimForm::Includes => {
                    if claim.spare_config
                        && self.outermost(action, parent(path)).as_deref() == Some(path)
                    {
                        continue;
                    }
                    let found = at(&value, &claim.target);
                    let Some(list) = found.first() else { continue };
                    let patterns = strings(list);
                    if !admits(&patterns, &relative(path, &base_dir), claim.any, claim.dirs) {
                        return Err(removal());
                    }
                    if claim.outermost
                        && let Some(outer) = self.outermost(action, parent(path))
                        && outer != source
                        && let Ok(outer_value) = self.config_doc(action, &outer)
                        && let Some(list) = at(&outer_value, &claim.target).first()
                        && !admits(
                            &strings(list),
                            &relative(path, parent(&outer)),
                            claim.any,
                            claim.dirs,
                        )
                    {
                        return Err(Removal {
                            claim: format!("includes {}", claim.target),
                            source: outer,
                        });
                    }
                }
                ClaimForm::Excludes => {
                    let found = at(&value, &claim.target);
                    let Some(list) = found.first() else { continue };
                    let rules = gitignore(strings(list).into_iter());
                    if ignored(&rules, &relative(path, &base_dir)) {
                        return Err(removal());
                    }
                }
                ClaimForm::Switch => {
                    let found = at(&value, &claim.target);
                    if !switched(&found, &claim.test) {
                        continue;
                    }
                    let named = class
                        .as_ref()
                        .is_some_and(|class| claim.classes.contains(class))
                        || crate::glob::GlobSet::new(&claim.globs).matches(path);
                    let unnamed = claim.classes.is_empty() && claim.globs.is_empty();
                    let gone = match claim.then {
                        ClaimThen::None => unnamed || named,
                        ClaimThen::Drop => named,
                        ClaimThen::Keep => !named,
                    };
                    if gone {
                        return Err(removal());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn base_dir(&self, base: ClaimBase, config: Option<&str>, group: &str) -> String {
        match base {
            ClaimBase::Repo => ".".to_string(),
            ClaimBase::Config => config.map_or(".", parent).to_string(),
            ClaimBase::Group => group.to_string(),
        }
    }

    fn note_unreadable(&self, action: &Action, config: &str, reason: &str) {
        self.unreadable.borrow_mut().insert(Unreadable {
            action: action.name.clone(),
            config: config.to_string(),
            reason: reason.to_string(),
        });
    }

    /// Records what took `path` out of the action's claim.
    pub fn note_removed(&self, action: &str, path: &str, removal: Removal) {
        self.removed
            .borrow_mut()
            .insert((action.to_string(), path.to_string()), removal);
    }

    // ---- values and signals -------------------------------------------------

    /// Whether a value test holds, its file read from `dir` and
    /// `{config}` the configuration given.
    pub fn value_holds(
        &self,
        action: Option<&Action>,
        test: &ValueTest,
        dir: &str,
        config: Option<&str>,
    ) -> bool {
        let value = if test.file == "{config}" {
            let (Some(config), Some(action)) = (config, action) else {
                return false;
            };
            match self.merged(action, config) {
                Ok(value) => value,
                Err(_) => return false,
            }
        } else {
            let path = normalize(&join(dir, &test.file)).unwrap_or_default();
            match &*self.doc(&path) {
                Doc::Value(value) => value.clone(),
                _ => return false,
            }
        };
        let found = at(&value, &test.pointer);
        match &test.equals {
            Some(wanted) => found.iter().any(|value| same(value, wanted)),
            None => found
                .iter()
                .any(|value| !matches!(value, Value::Null | Value::Bool(false))),
        }
    }

    /// The nearest file at or above `dir` with this name.
    fn nearest(&self, dir: &str, name: &str) -> Option<String> {
        let mut dir = dir;
        loop {
            let candidate = join(dir, name);
            if self.probe(&candidate).0 {
                return Some(candidate);
            }
            if dir == "." || dir.is_empty() {
                return None;
            }
            dir = parent(dir);
        }
    }

    /// The evidence a signal shows for an action at `path`, when it holds.
    pub fn signal(
        &self,
        decls: &Decls,
        action: &Action,
        signal: &Signal,
        path: &str,
    ) -> Option<String> {
        let dir = parent(path);
        match signal {
            Signal::Config => self.config_of(action, dir),
            Signal::Dependency(name) | Signal::Script(name) => {
                let script = matches!(signal, Signal::Script(_));
                let pattern = if script {
                    Some(regex::Regex::new(name).ok()?)
                } else {
                    None
                };
                for source in decls
                    .signal_sources
                    .iter()
                    .filter(|source| source.script == script)
                {
                    let mut at_dir = dir;
                    loop {
                        let file = join(at_dir, &source.file);
                        if let Doc::Value(value) = &*self.doc(&file) {
                            for pointer in &source.pointers {
                                for found in at(value, pointer) {
                                    let hit = match &pattern {
                                        Some(pattern) => strings_of(found)
                                            .iter()
                                            .find(|text| pattern.is_match(text))
                                            .map(|text| format!("script \"{text}\" in {file}")),
                                        None => names_of(found)
                                            .contains(name)
                                            .then(|| format!("dependency {name}")),
                                    };
                                    if hit.is_some() {
                                        return hit;
                                    }
                                }
                            }
                        }
                        if at_dir == "." || at_dir.is_empty() {
                            break;
                        }
                        at_dir = parent(at_dir);
                    }
                }
                None
            }
            Signal::Value(test) => {
                let file = if test.file == "{config}" {
                    self.config_of(action, dir)?
                } else {
                    self.nearest(dir, &test.file)?
                };
                let holds = if test.file == "{config}" {
                    self.value_holds(Some(action), test, dir, Some(&file))
                } else {
                    self.value_holds(Some(action), test, parent(&file), None)
                };
                holds.then(|| format!("{file} {}", test.pointer))
            }
            Signal::File(name) => self.nearest(dir, name).map(|file| format!("file {file}")),
        }
    }
}

// ---- choosing ---------------------------------------------------------------

/// How a file's owner for a concern was decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// The map chose these actions (none: nobody serves the concern).
    Chosen { actions: Vec<String>, site: String },
    /// A preference: the winner and the signals it showed.
    Preferred {
        action: String,
        evidence: Vec<String>,
    },
    /// Nothing decides between the candidates; each with its signals.
    Conflict { signals: Vec<(String, Vec<String>)> },
    /// One candidate and no choice of the map: it serves the concern.
    Alone,
}

/// The map's choice for a concern and class: `map.local/` over the map,
/// a choice that names classes over one that does not, the last
/// written over an earlier one.
pub fn chosen<'d>(
    decls: &'d Decls,
    concern: &str,
    class: Option<&str>,
) -> Option<&'d crate::model::Choose> {
    decls
        .chooses
        .iter()
        .enumerate()
        .filter(|(_, choose)| {
            choose.concern == concern
                && (choose.classes.is_empty()
                    || class.is_some_and(|class| choose.classes.iter().any(|one| one == class)))
        })
        .max_by_key(|(at, choose)| (choose.local, !choose.classes.is_empty(), *at))
        .map(|(_, choose)| choose)
}

/// A candidate as ranked: its strongest signal, its place among the
/// preferences, the action and what showed for it.
type Ranked<'a> = (u8, (usize, usize), &'a Action, Vec<String>);

/// Decides who serves `concern` for `path` among the actions that claim
/// it (at least one).
pub fn decide(
    reader: &Reader<'_>,
    decls: &Decls,
    concern: &str,
    path: &str,
    candidates: &[&Action],
) -> Decision {
    let class = reader.index.file(path).and_then(|file| file.class.clone());
    if let Some(choose) = chosen(decls, concern, class.as_deref()) {
        return Decision::Chosen {
            actions: choose.actions.clone(),
            site: choose.site.clone(),
        };
    }
    if candidates.len() < 2 {
        return Decision::Alone;
    }
    // Each candidate's preferences for this concern and class, in the
    // order read: its strongest signal wins, ties by that order.
    let applies = |prefer: &Prefer| {
        prefer.concern == concern
            && (prefer.classes.is_empty()
                || class
                    .as_ref()
                    .is_some_and(|class| prefer.classes.contains(class)))
    };
    let mut ranked: Vec<Ranked<'_>> = Vec::new();
    for action in candidates {
        let mut strength = 0;
        let mut order = (usize::MAX, usize::MAX);
        let mut evidence: Vec<(u8, String)> = Vec::new();
        for (at, prefer) in decls.prefers.iter().enumerate().filter(|(_, p)| applies(p)) {
            let Some(position) = prefer.actions.iter().position(|name| *name == action.name) else {
                continue;
            };
            order = order.min((at, position));
            for signal in &prefer.signals {
                if let Some(shown) = reader.signal(decls, action, signal, path) {
                    strength = strength.max(signal.strength());
                    if !evidence.iter().any(|(_, known)| *known == shown) {
                        evidence.push((signal.strength(), shown));
                    }
                }
            }
        }
        evidence.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        ranked.push((
            strength,
            order,
            action,
            evidence.into_iter().map(|(_, shown)| shown).collect(),
        ));
    }
    ranked.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    // Candidates tied on the strongest signal are ordered by the first
    // preference that names them all, where one does.
    let best = ranked.first().map_or(0, |first| first.0);
    let tied: Vec<&str> = ranked
        .iter()
        .filter(|entry| entry.0 == best)
        .map(|entry| entry.2.name.as_str())
        .collect();
    if best > 0
        && tied.len() > 1
        && let Some(common) = decls.prefers.iter().find(|prefer| {
            applies(prefer)
                && tied
                    .iter()
                    .all(|name| prefer.actions.iter().any(|a| a == name))
        })
    {
        let position = |name: &str| {
            common
                .actions
                .iter()
                .position(|action| action == name)
                .unwrap_or(usize::MAX)
        };
        ranked.sort_by(|left, right| {
            right.0.cmp(&left.0).then(
                position(&left.2.name)
                    .cmp(&position(&right.2.name))
                    .then(left.1.cmp(&right.1)),
            )
        });
    }
    match ranked.first() {
        Some((strength, _, action, evidence)) if *strength > 0 => Decision::Preferred {
            action: action.name.clone(),
            evidence: evidence.clone(),
        },
        _ => Decision::Conflict {
            signals: ranked
                .into_iter()
                .map(|(_, _, action, evidence)| (action.name.clone(), evidence))
                .collect(),
        },
    }
}

/// What a concern's winner does, for skip texts: `formats`, `lints`.
pub fn verb(concern: &str) -> String {
    match concern {
        "format" => "formats".to_string(),
        "lint" => "lints".to_string(),
        "typecheck" => "type-checks".to_string(),
        "imports" => "sorts the imports of".to_string(),
        "classes" => "sorts the classes of".to_string(),
        other => format!("serves {other} for"),
    }
}

/// A configuration's text as a value, by extension: JSON/JSONC, TOML or
/// YAML; no extension tries JSON, then YAML. JSON5 and modules a runtime
/// would evaluate are refused.
fn parse(path: &str, text: &str) -> Result<Value, String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name
        .rsplit_once('.')
        .map(|(stem, ext)| if stem.is_empty() { "" } else { ext })
        .unwrap_or("");
    match extension {
        "json" | "jsonc" => jsonc(text),
        "json5" => Err(format!(
            "{name} is JSON5, which relmap does not read (it reads JSON, JSONC, TOML and YAML)"
        )),
        "toml" => map_model::document(map_kdl::types::ExtractMethod::Toml, text),
        "yaml" | "yml" => map_model::document(map_kdl::types::ExtractMethod::Yaml, text),
        "js" | "cjs" | "mjs" | "ts" | "cts" | "mts" => Err(format!(
            "{name} is a module a runtime evaluates, which relmap does not run"
        )),
        _ => {
            jsonc(text).or_else(|_| map_model::document(map_kdl::types::ExtractMethod::Yaml, text))
        }
    }
}

/// JSON with `//` and `/* */` comments and trailing commas.
pub fn jsonc(text: &str) -> Result<Value, String> {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    let mut in_string = false;
    while at < chars.len() {
        let ch = chars[at];
        if in_string {
            out.push(ch);
            if ch == '\\' && at + 1 < chars.len() {
                out.push(chars[at + 1]);
                at += 2;
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            at += 1;
            continue;
        }
        match (ch, chars.get(at + 1)) {
            ('"', _) => {
                in_string = true;
                out.push(ch);
                at += 1;
            }
            ('/', Some('/')) => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
            }
            ('/', Some('*')) => {
                at += 2;
                while at + 1 < chars.len() && !(chars[at] == '*' && chars[at + 1] == '/') {
                    at += 1;
                }
                at += 2;
                out.push(' ');
            }
            (',', _) => {
                // A comma before a closing bracket is dropped.
                if !trailing_after_comments(&chars[at + 1..]) {
                    out.push(ch);
                }
                at += 1;
            }
            _ => {
                out.push(ch);
                at += 1;
            }
        }
    }
    serde_json::from_str(&out).map_err(|error| error.to_string())
}

/// Whether only comments and blanks stand between here and a closing
/// bracket.
fn trailing_after_comments(rest: &[char]) -> bool {
    let mut at = 0;
    loop {
        while at < rest.len() && rest[at].is_whitespace() {
            at += 1;
        }
        match (rest.get(at), rest.get(at + 1)) {
            (Some('/'), Some('/')) => {
                while at < rest.len() && rest[at] != '\n' {
                    at += 1;
                }
            }
            (Some('/'), Some('*')) => {
                at += 2;
                while at + 1 < rest.len() && !(rest[at] == '*' && rest[at + 1] == '/') {
                    at += 1;
                }
                at += 2;
            }
            (Some('}' | ']'), _) => return true,
            _ => return false,
        }
    }
}

/// Every value a pointer selects: `/a/b`, `*` every element or member,
/// `~1` a slash and `~0` a tilde in a key; the empty pointer and `/`
/// the document.
pub fn at<'v>(value: &'v Value, pointer: &str) -> Vec<&'v Value> {
    let trimmed = pointer.strip_prefix('/').unwrap_or(pointer);
    let mut found = vec![value];
    if trimmed.is_empty() {
        return found;
    }
    for raw in trimmed.split('/') {
        let segment = raw.replace("~1", "/").replace("~0", "~");
        found = found
            .into_iter()
            .flat_map(|value| -> Vec<&Value> {
                match (segment.as_str(), value) {
                    ("*", Value::Array(items)) => items.iter().collect(),
                    ("*", Value::Object(members)) => members.values().collect(),
                    (key, Value::Object(members)) => members.get(key).into_iter().collect(),
                    (index, Value::Array(items)) => index
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| items.get(index))
                        .into_iter()
                        .collect(),
                    _ => Vec::new(),
                }
            })
            .collect();
    }
    found
}

/// Two values the same: numbers by value, strings and booleans as
/// written; a string `"true"` is not the boolean.
fn same(have: &Value, wanted: &Value) -> bool {
    match (have, wanted) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        _ => have == wanted,
    }
}

fn merge(base: Value, over: Value) -> Value {
    match (base, over) {
        (Value::Object(mut base), Value::Object(over)) => {
            for (key, value) in over {
                let merged = match base.remove(&key) {
                    Some(old) => merge(old, value),
                    None => value,
                };
                base.insert(key, merged);
            }
            Value::Object(base)
        }
        (Value::Array(mut base), Value::Array(over)) => {
            base.extend(over);
            Value::Array(base)
        }
        (Value::Null, over) => over,
        (_, over) => over,
    }
}

/// The strings of a list (or the one string).
fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Value::String(one) => vec![one.clone()],
        _ => Vec::new(),
    }
}

/// Every string a value holds, at any depth.
fn strings_of(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items.iter().flat_map(strings_of).collect(),
        Value::Object(members) => members.values().flat_map(strings_of).collect(),
        _ => Vec::new(),
    }
}

/// The package names a dependency source holds: an object's keys, or
/// the names a list of requirements starts with (`ruff>=0.5`).
fn names_of(value: &Value) -> Vec<String> {
    match value {
        Value::Object(members) => members.keys().cloned().collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|text| {
                let end = text
                    .char_indices()
                    .skip(1)
                    .find(|(_, ch)| {
                        !(ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/' | '@'))
                    })
                    .map_or(text.len(), |(at, _)| at);
                text[..end].to_string()
            })
            .collect(),
        Value::String(text) => vec![text.clone()],
        _ => Vec::new(),
    }
}

fn switched(found: &[&Value], test: &SwitchTest) -> bool {
    match test {
        SwitchTest::Present => !found.is_empty(),
        SwitchTest::Equals(wanted) => found.iter().any(|value| same(value, wanted)),
        SwitchTest::Matches(pattern) => regex::Regex::new(pattern).is_ok_and(|pattern| {
            found
                .iter()
                .flat_map(|value| strings_of(value))
                .any(|text| pattern.is_match(&text))
        }),
        SwitchTest::Lacks(pattern) => regex::Regex::new(pattern).is_ok_and(|pattern| {
            !found
                .iter()
                .flat_map(|value| strings_of(value))
                .any(|text| pattern.is_match(&text))
        }),
    }
}

/// Gitignore rules from lines, matched against paths relative to the
/// directory they are read from.
fn gitignore(lines: impl Iterator<Item = String>) -> Gitignore {
    let mut builder = GitignoreBuilder::new(".");
    for line in lines {
        let _invalid_pattern_never_matches = builder.add_line(None, &line);
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

/// Whether gitignore rules leave out a path relative to their directory,
/// by itself or by a directory above it.
fn ignored(rules: &Gitignore, path: &str) -> bool {
    if path.starts_with("../") {
        return false;
    }
    rules.matched_path_or_any_parents(path, false).is_ignore()
}

/// Whether an include list admits a path relative to its base. In
/// `last-match` order a `!` entry excludes and the last entry that
/// matches decides; in `any` order an entry must match and no `!` entry
/// may. With `dirs`, a `!` entry that matches a directory above the
/// path excludes it whatever follows.
pub fn admits(patterns: &[String], path: &str, any: bool, dirs: bool) -> bool {
    if path.starts_with("../") {
        return false;
    }
    let entries: Vec<(bool, Glob)> = patterns
        .iter()
        .map(|pattern| {
            let negated = pattern.starts_with('!');
            let body = pattern.trim_start_matches('!');
            (negated, Glob::new(body.trim_end_matches('/')))
        })
        .collect();
    if dirs {
        let mut dir = parent(path);
        while dir != "." {
            if entries
                .iter()
                .any(|(negated, glob)| *negated && glob.matches(dir))
            {
                return false;
            }
            dir = parent(dir);
        }
    }
    if any {
        entries
            .iter()
            .any(|(negated, glob)| !negated && glob.matches(path))
            && !entries
                .iter()
                .any(|(negated, glob)| *negated && glob.matches(path))
    } else {
        entries
            .iter()
            .rev()
            .find(|(_, glob)| glob.matches(path))
            .is_some_and(|(negated, _)| !negated)
    }
}
