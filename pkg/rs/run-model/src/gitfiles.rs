//! The git files relmap writes: `.gitignore` from the tracked set, the
//! ignore sets and `ignore`/`untracked`; `.gitattributes` from
//! `attributes`, fixture areas, classes, generator outputs and the
//! files `lfs` rules send through git-lfs.

use std::collections::{BTreeMap, BTreeSet};

use file_model::git::{self as rules, Ignores};
use file_model::placeholder::{self, Resolve};
use map_model::{Finding, Site};

use crate::declared::{Declarations, Layer, State};
use crate::glob::{Glob, under};
use crate::owned::{Condition, Context, EffectiveFile, Instance, Placeholders, condition};

/// What the git files read besides declarations, filled by the caller.
#[derive(Clone, Debug, Default)]
pub struct GitInputs {
    /// The files git tracks, from the root; `None` outside a git work
    /// tree.
    pub tracked: Option<Vec<String>>,
    /// Each area as declared.
    pub areas: Vec<AreaDecl>,
    /// The paths `untracked` declares.
    pub untracked: Vec<String>,
    /// The classes in effect that set attributes or override a class
    /// that does.
    pub classes: Vec<ClassDecl>,
    /// The generators' output patterns, from the root.
    pub generated: Vec<String>,
    /// The hand-written `.gitignore` files git tracks below the root:
    /// each one's directory and lines.
    pub nested: Vec<(String, Vec<String>)>,
    /// The tracked files whose content in the index has CRLF line
    /// endings, as `git ls-files --eol` reports them.
    pub crlf: Vec<String>,
    /// The untracked files git would add (`git ls-files --others
    /// --exclude-standard`), from the root; asked only where the map
    /// declares an `lfs` rule.
    pub others: Vec<String>,
    /// The tracked files an `lfs` rule's patterns take whose entry in
    /// the index is a git-lfs pointer.
    pub lfs_pointers: BTreeSet<String>,
}

/// One `area` declaration.
#[derive(Clone, Debug)]
pub struct AreaDecl {
    pub patterns: Vec<String>,
    pub fixture: bool,
    pub site: Site,
}

/// One class as the `.gitattributes` reads it.
#[derive(Clone, Debug)]
pub struct ClassDecl {
    pub name: String,
    /// Its globs as patterns from the root (`in-dir` ones as
    /// `DIR/**/GLOB`).
    pub globs: Vec<String>,
    pub overrides: Option<String>,
    /// It claims files by their content as well.
    pub by_content: bool,
    /// `set NAME VALUE`, in name order: a boolean or a text.
    pub attributes: Vec<(String, AttrValue)>,
    pub site: Site,
}

/// A class attribute's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttrValue {
    Bool(bool),
    Text(String),
}

/// The class attributes relmap writes to `.gitattributes`.
pub const CLASS_ATTRIBUTES: &[&str] = &[
    "binary",
    "diff",
    "eol",
    "export-ignore",
    "lfs",
    "linguist-documentation",
    "linguist-generated",
    "linguist-vendored",
];

/// The line that ignores every top-level entry, the allowlist's first.
/// git never tests the repository's root against an ignore line, so `/*`
/// and `/?*` ignore the same entries (every name has a character); but
/// a reader built on the `ignore` crate's matcher that tests the root
/// itself, as the empty path, finds `*` matching it and takes the whole
/// tree for ignored (Biome 2 does, with `vcs.useIgnoreFile`: it then
/// indexes no manifest and loses the rules a package's dependencies
/// turn on). `?` needs a character, so `/?*` reads the same everywhere.
pub const ALLOWLIST_HEAD: &str = "/?*";

/// Whether a `.gitignore` line is an allowlist's head: `/?*`, or `/*`
/// as a hand-written file has it.
pub fn is_allowlist_head(line: &str) -> bool {
    matches!(line.trim(), "/*" | "/?*")
}

/// The attributes git-lfs sets on a file it stores.
pub const LFS: &[&str] = &["filter=lfs", "diff=lfs", "merge=lfs", "-text"];

/// The words a class attribute writes.
fn class_words(name: &str, value: &AttrValue) -> Vec<String> {
    match (name, value) {
        ("lfs", AttrValue::Bool(true)) => LFS.iter().map(|word| (*word).to_owned()).collect(),
        ("lfs", AttrValue::Bool(false)) => ["!filter", "!diff", "!merge", "!text"]
            .iter()
            .map(|word| (*word).to_owned())
            .collect(),
        (name, AttrValue::Bool(true)) => vec![name.to_owned()],
        (name, AttrValue::Bool(false)) => vec![format!("-{name}")],
        (name, AttrValue::Text(text)) => vec![format!("{name}={text}")],
    }
}

/// The attribute names a class attribute touches, for unspecifying.
fn class_names(name: &str) -> Vec<&str> {
    match name {
        "lfs" => vec!["filter", "diff", "merge", "text"],
        "binary" => vec!["binary", "diff", "merge", "text"],
        other => vec![other],
    }
}

// ---- the tracked set ------------------------------------------------------

/// One path the tracked set holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    /// From the root, without a leading or trailing `/`; may hold
    /// wildcards.
    pub path: String,
    /// It names a directory.
    pub dir: bool,
    /// A `track` pattern that is a bare name (no `/` but a trailing
    /// one): as in gitignore syntax, it matches at any depth, so where a
    /// line re-includes it, the line is the bare name too.
    pub any_depth: bool,
}

impl Entry {
    fn line(&self, negated: bool) -> String {
        format!(
            "{}{}{}{}",
            if negated { "!" } else { "" },
            if self.any_depth { "" } else { "/" },
            self.path,
            if self.dir { "/" } else { "" }
        )
    }
}

/// Whether a `track` or `ignore` pattern is a bare name, which gitignore
/// syntax matches at any depth: no `/` but a trailing one, and not
/// written from the root (`./NAME`).
pub fn bare_name(pattern: &str) -> bool {
    let pattern = pattern.trim();
    let pattern = pattern.strip_prefix('!').unwrap_or(pattern);
    !pattern.starts_with("./") && !pattern.trim_end_matches('/').contains('/')
}

/// The tracked set and where each part of it comes from.
#[derive(Clone, Debug, Default)]
pub struct TrackedSet {
    pub entries: BTreeSet<Entry>,
    /// The root is an area (`area "."` or a top-level glob): the
    /// top-level entries git reports joined the set.
    pub root_area: bool,
    /// The uncommitted owned files, which are ignored.
    pub uncommitted: BTreeSet<String>,
    /// The directories `track` names: what git tracks in them is kept,
    /// whatever an ignore set says.
    pub track_dirs: BTreeSet<String>,
}

/// `pattern` from the root, without `./`, a leading `/` or a trailing
/// `/`; and whether it ended in `/`.
fn clean(pattern: &str) -> (String, bool) {
    let pattern = pattern.trim();
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    let pattern = pattern.trim_start_matches('/');
    let dir = pattern.ends_with('/');
    (pattern.trim_end_matches('/').to_owned(), dir)
}

impl Context<'_> {
    /// Whether `path` is a directory: git tracks files below it, or the
    /// tree holds one there.
    fn directory(&self, path: &str) -> Option<bool> {
        if let Some(tracked) = &self.git.tracked {
            let below = format!("{path}/");
            if tracked.iter().any(|file| file.starts_with(&below)) {
                return Some(true);
            }
            if tracked.iter().any(|file| file == path) {
                return Some(false);
            }
        }
        let on_disk = self.root.join(path);
        if on_disk.is_dir() {
            Some(true)
        } else if on_disk.is_file() {
            Some(false)
        } else {
            None
        }
    }

    /// Whether a condition of a git declaration holds: it reads
    /// declarations and named files only.
    pub fn declared_holds(&self, when: &str) -> Result<bool, String> {
        self.plain(&condition(when)?)
    }

    fn plain(&self, condition: &Condition) -> Result<bool, String> {
        Ok(match condition {
            Condition::Not(inner) => !self.plain(inner)?,
            Condition::Units(_) | Condition::Workspaces(_) => {
                return Err(
                    "units and workspaces are found by classifying the tree, which a git file never reads"
                        .to_owned(),
                );
            }
            Condition::Var(_) => return Err("a git declaration has no var".to_owned()),
            Condition::File(path) => self.root.join(path).exists(),
            Condition::Tool(tool) => self.tools.contains(tool),
            Condition::Style => self.style.declared_by_map,
            Condition::Pointer {
                format,
                file,
                pointer,
                equals,
            } => {
                let Some(text) = file_model::read_regular(&self.root.join(file)) else {
                    return Ok(false);
                };
                let Ok(value) = format.read(&text) else {
                    return Ok(false);
                };
                match (value.pointer(pointer), equals) {
                    (None, _) => false,
                    (Some(_), None) => true,
                    (Some(held), Some(wanted)) => held.same(wanted),
                }
            }
        })
    }

    /// Whether every condition holds; one that cannot be read does not.
    fn all_hold(&self, when: &[map_kdl::types::Text]) -> bool {
        when.iter()
            .all(|when| self.declared_holds(when.as_str()).unwrap_or(false))
    }

    /// The ignore sets in effect, lowest layer first, by name within a
    /// layer.
    pub fn ignore_sets(&self) -> Vec<(&str, &map_kdl::types::IgnoreSet)> {
        let mut sets: Vec<(Layer, &str, &map_kdl::types::IgnoreSet)> = self
            .declared
            .ignore_sets()
            .filter(|(name, layer, set)| {
                *layer != Layer::Local
                    && self.declared.ignore_set_state(name) == Some(State::On)
                    && self.all_hold(&set.value.when)
            })
            .map(|(name, layer, set)| (layer, name, &set.value))
            .collect();
        sets.sort_by_key(|(layer, name, _)| (*layer, *name));
        sets.into_iter().map(|(_, name, set)| (name, set)).collect()
    }

    /// The `track` patterns in effect: the map's and the libraries',
    /// and those of the ignore sets in effect.
    fn track_patterns(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (layer, track) in self.declared.tracks() {
            if layer != Layer::Local && self.all_hold(&track.value.when) {
                out.extend(track.value.patterns.iter().cloned());
            }
        }
        for (_, set) in self.ignore_sets() {
            for track in &set.tracks {
                if self.all_hold(&track.when) {
                    out.extend(track.patterns.iter().cloned());
                }
            }
        }
        out
    }

    /// The owned files in effect, each with its instances.
    pub fn owned_in_effect(&self) -> Vec<(EffectiveFile, Vec<Instance>)> {
        let mut out = Vec::new();
        for (name, _) in self.declared.files() {
            let Some(file) = self.declared.file(name) else {
                continue;
            };
            if self.out_of_effect(&file).is_some() {
                continue;
            }
            let instances = self.instances(&file);
            out.push((file, instances));
        }
        out
    }

    /// The tracked set: every area's literal prefix (the top-level
    /// entries git reports, under a root area), `track`, `map/`,
    /// `changelog/` and the committed owned files.
    pub fn tracked_set(&self) -> TrackedSet {
        let mut set = TrackedSet::default();
        let add = |set: &mut TrackedSet, path: String, dir: Option<bool>| {
            if path.is_empty() || path == "." {
                return;
            }
            let dir = dir.or_else(|| self.directory(&path)).unwrap_or(false);
            set.entries.insert(Entry {
                path,
                dir,
                any_depth: false,
            });
        };
        for area in &self.git.areas {
            for pattern in &area.patterns {
                let (pattern, _) = clean(pattern);
                let prefix = Glob::new(&pattern).prefix().to_owned();
                if prefix == "." || pattern == "." || pattern.is_empty() {
                    set.root_area = true;
                    // A glob of top-level names maps the files that
                    // match it, tracked or not yet.
                    if !pattern.contains('/') && rules::has_wildcard(&pattern) {
                        add(&mut set, pattern.clone(), Some(false));
                    }
                    continue;
                }
                let dir = if prefix != pattern {
                    Some(true)
                } else {
                    self.directory(&prefix)
                };
                add(&mut set, prefix, dir);
            }
        }
        if set.root_area
            && let Some(tracked) = &self.git.tracked
        {
            let mut top: BTreeMap<String, bool> = BTreeMap::new();
            for file in tracked {
                let (name, dir) = match file.split_once('/') {
                    Some((name, _)) => (name, true),
                    None => (file.as_str(), false),
                };
                let held = top.entry(name.to_owned()).or_insert(dir);
                *held |= dir;
            }
            for (name, dir) in top {
                add(&mut set, name, Some(dir));
            }
        }
        for pattern in self.track_patterns() {
            let any_depth = bare_name(&pattern);
            let (path, dir) = clean(&pattern);
            let dir = if dir {
                Some(true)
            } else if rules::has_wildcard(&path) {
                Some(false)
            } else {
                None
            };
            if dir == Some(true) || self.directory(&path) == Some(true) {
                set.track_dirs.insert(path.clone());
            }
            if any_depth && !path.is_empty() {
                let dir = dir.or_else(|| self.directory(&path)).unwrap_or(false);
                set.entries.insert(Entry {
                    path,
                    dir,
                    any_depth: true,
                });
            } else {
                add(&mut set, path, dir);
            }
        }
        add(&mut set, "map".to_owned(), Some(true));
        if self.directory("changelog") == Some(true) {
            add(&mut set, "changelog".to_owned(), Some(true));
        }
        for (file, instances) in self.owned_in_effect() {
            for instance in instances {
                if file.commit {
                    add(&mut set, instance.path.clone(), Some(false));
                } else {
                    set.uncommitted.insert(instance.path.clone());
                }
            }
        }
        set
    }

    /// Why the `.gitignore` cannot be rendered here: its rendering reads
    /// the files git tracks (a root area takes git's top-level entries;
    /// fixture areas and tracked directories keep what git tracks in
    /// them) and git's list is not at hand. `None` when it can be.
    /// Without the list a rendering would differ from the one a checkout
    /// gives, so relmap renders none: it fails closed.
    pub fn gitignore_needs_git(&self) -> Option<String> {
        if self.git.tracked.is_some() {
            return None;
        }
        let set = self.tracked_set();
        let mut why = Vec::new();
        if set.root_area {
            why.push("a root area takes the top-level entries git tracks");
        }
        if self.git.areas.iter().any(|area| area.fixture) {
            why.push("a fixture area keeps the files git tracks in it");
        }
        if !set.track_dirs.is_empty() {
            why.push("a tracked directory keeps the files git tracks in it");
        }
        (!why.is_empty()).then(|| why.join("; "))
    }

    /// The paths relmap keeps for itself and never commits:
    /// `map.local/`.
    pub fn local_state(&self) -> Vec<String> {
        vec!["map.local".to_owned()]
    }

    /// The `gitignore { mode }` of the map: allowlist unless it says
    /// denylist.
    pub fn allowlist(&self) -> bool {
        self.declared
            .gitignores()
            .filter(|(layer, _)| *layer != Layer::Local)
            .filter_map(|(_, gitignore)| gitignore.value.mode)
            .last()
            .is_none_or(|mode| mode == map_kdl::types::GitignoreMode::Allowlist)
    }
}

// ---- .gitignore -------------------------------------------------------------

/// One group of the output: the comment naming it and its lines.
struct Group {
    comment: String,
    lines: Vec<String>,
}

/// A map `ignore` pattern as written in the output: one holding a `/`
/// before its end is anchored at the root; a bare name matches at any
/// depth.
pub fn anchored(pattern: &str) -> String {
    let (negated, rest) = match pattern.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, pattern),
    };
    let rest = rest.strip_prefix("./").unwrap_or(rest);
    let inner = rest.trim_end_matches('/');
    let anchored = if rest.starts_with('/') || !inner.contains('/') {
        rest.to_owned()
    } else {
        format!("/{rest}")
    };
    format!("{}{anchored}", if negated { "!" } else { "" })
}

/// The allowlist head: [`ALLOWLIST_HEAD`], then one re-include per
/// top-level entry.
/// And the nested re-includes: below a directory only part of which is
/// tracked, `/DIR/*` and then each tracked entry in it.
fn allowlist(entries: &BTreeSet<Entry>) -> (Vec<String>, Vec<String>) {
    // The tracked entries as a tree: a node is whole when an entry
    // names it.
    #[derive(Default)]
    struct Node {
        whole: Option<bool>,
        children: BTreeMap<String, Node>,
    }
    let mut tree = Node::default();
    for entry in entries {
        let mut node = &mut tree;
        let parts: Vec<&str> = entry.path.split('/').collect();
        for (at, part) in parts.iter().enumerate() {
            if node.whole.is_some() && at > 0 {
                break;
            }
            node = node.children.entry((*part).to_owned()).or_default();
            if at + 1 == parts.len() {
                node.whole = Some(entry.dir || node.whole == Some(true));
                node.children.clear();
            }
        }
    }
    let mut head = vec![ALLOWLIST_HEAD.to_owned()];
    let mut nested = Vec::new();
    fn walk(path: &str, node: &Node, nested: &mut Vec<String>) {
        if node.whole.is_some() || node.children.is_empty() {
            return;
        }
        nested.push(format!("/{path}/*"));
        for (name, child) in &node.children {
            let child_path = format!("{path}/{name}");
            match child.whole {
                Some(dir) => nested.push(format!("!/{child_path}{}", if dir { "/" } else { "" })),
                None => nested.push(format!("!/{child_path}/")),
            }
        }
        for (name, child) in &node.children {
            walk(&format!("{path}/{name}"), child, nested);
        }
    }
    for (name, child) in &tree.children {
        match child.whole {
            Some(dir) => head.push(format!("!/{name}{}", if dir { "/" } else { "" })),
            None => head.push(format!("!/{name}/")),
        }
    }
    for (name, child) in &tree.children {
        walk(name, child, &mut nested);
    }
    (head, nested)
}

/// Lines in the order git reads them: positive lines first, sorted,
/// then the negations, sorted.
fn sorted(lines: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut lines: Vec<String> = lines.into_iter().collect();
    lines.sort_by(|a, b| (a.starts_with('!'), a).cmp(&(b.starts_with('!'), b)));
    lines.dedup();
    lines
}

/// The lines re-including `entry` under `before`, appended as found:
/// each ignored directory on the way re-included and, unless `whole`,
/// hidden again but for the way down. Only added lines are compiled.
fn rescue(before: &mut Ignores, entry: &Entry, whole: bool) -> Vec<String> {
    let mut added = Vec::new();
    for _ in 0..64 {
        let Some((at, dir)) = before.ignored_at(&entry.path, entry.dir) else {
            break;
        };
        let mut lines = Vec::new();
        if at == entry.path {
            lines.push(entry.line(true));
        } else {
            lines.push(format!("!/{at}/"));
            if !whole {
                lines.push(format!("/{at}/*"));
            }
        }
        let extra = rules::Level::new(".", &lines);
        let after = before.ignored_at_with(&extra, &entry.path, entry.dir);
        if after == Some((at.clone(), dir)) {
            // A line git does not let re-include it (a negation below
            // an ignored directory of another file): nothing more helps.
            break;
        }
        before.push(extra);
        added.extend(lines);
    }
    added
}

/// Drops the negations that do nothing: one of a literal path below a
/// directory the lines before it ignore (git cannot re-include it), or
/// of a literal path nothing before it ignores.
fn without_dead_negations(groups: &mut [Group]) {
    // The lines kept so far, compiled as they are needed: only those
    // added since the last negation checked are.
    let mut before = Ignores::default();
    let mut pending: Vec<String> = Vec::new();
    for group in groups.iter_mut() {
        let mut kept = Vec::new();
        for line in group.lines.drain(..) {
            if let Some(negated) = line.strip_prefix('!') {
                let anchored = negated.starts_with('/');
                let (path, dir) = clean(negated);
                if anchored {
                    before.append(&pending);
                    pending.clear();
                }
                if anchored && !rules::has_wildcard(&path) && !path.is_empty() {
                    let rules = &before;
                    let dead = match rules.ignored_at(&path, dir) {
                        None => true,
                        Some((at, _)) => at != path,
                    };
                    if dead {
                        continue;
                    }
                } else if anchored {
                    // A pattern: dead when a literal directory above
                    // its first wildcard is ignored.
                    let literal: Vec<&str> = path
                        .split('/')
                        .take_while(|part| !rules::has_wildcard(part))
                        .collect();
                    if literal.len() > 1 || (literal.len() == 1 && path.contains('/')) {
                        let dir_path = literal.join("/");
                        let rules = &before;
                        if let Some((at, _)) = rules.ignored_at(&dir_path, true)
                            && at != dir_path
                        {
                            continue;
                        }
                    }
                }
            }
            pending.push(line.clone());
            kept.push(line);
        }
        group.lines = kept;
    }
}

/// Drops a line already written, where nothing between the two
/// occurrences could change what it decides: no negation between two
/// equal ignore lines, no ignore line between two equal negations.
fn deduplicated(groups: &mut [Group]) {
    let mut written: Vec<String> = Vec::new();
    for group in groups.iter_mut() {
        let mut kept = Vec::new();
        for line in group.lines.drain(..) {
            let negation = line.starts_with('!');
            let redundant = written
                .iter()
                .rposition(|held| held == &line)
                .is_some_and(|at| {
                    written[at + 1..]
                        .iter()
                        .all(|between| between.starts_with('!') == negation)
                });
            if redundant {
                continue;
            }
            written.push(line.clone());
            kept.push(line);
        }
        group.lines = kept;
    }
}

/// The generated `.gitignore` of `file`, as lines: each group after a
/// comment naming it, groups apart by a blank line.
pub fn gitignore(context: &Context<'_>, file: &EffectiveFile) -> Vec<String> {
    let _ = file;
    let set = context.tracked_set();
    let mut groups: Vec<Group> = Vec::new();
    if context.allowlist() {
        let (head, nested) = allowlist(&set.entries);
        groups.push(Group {
            comment: "Everything at the top is ignored but what the map tracks".to_owned(),
            lines: head,
        });
        groups.push(Group {
            comment: "Tracked paths below directories tracked only in part".to_owned(),
            lines: nested,
        });
    }
    for (name, ignore_set) in context.ignore_sets() {
        let comment = match &ignore_set.about {
            Some(about) => format!("{name}: {about}"),
            None => name.to_owned(),
        };
        let lines = ignore_set
            .ignores
            .iter()
            .flat_map(|ignore| ignore.patterns.iter())
            .map(|pattern| pattern.trim().to_owned())
            .filter(|pattern| !pattern.is_empty());
        groups.push(Group {
            comment,
            lines: sorted(lines),
        });
    }
    groups.push(Group {
        comment: "relmap's local state, never committed".to_owned(),
        lines: sorted(
            context
                .local_state()
                .into_iter()
                .map(|path| format!("/{path}/")),
        ),
    });
    let mut map_lines: Vec<String> = Vec::new();
    for (layer, ignore) in context.declared.ignores() {
        if layer == Layer::Local {
            continue;
        }
        map_lines.extend(
            ignore
                .value
                .patterns
                .iter()
                .map(|pattern| anchored(pattern)),
        );
    }
    map_lines.extend(context.git.untracked.iter().map(|path| {
        let (path, _) = clean(path);
        format!("/{path}")
    }));
    let map_lines = sorted(map_lines);
    groups.push(Group {
        comment: "The map's ignore and untracked paths".to_owned(),
        lines: map_lines.clone(),
    });
    groups.push(Group {
        comment: "Owned files git does not keep".to_owned(),
        lines: sorted(set.uncommitted.iter().map(|path| format!("/{path}"))),
    });
    // Rescues: what the lines so far would hide of the tracked set and
    // of the files git tracks in fixture areas, re-included after them,
    // unless the map's own lines hide it.
    let map_rules = {
        let mut lines = map_lines.clone();
        lines.extend(set.uncommitted.iter().map(|path| format!("/{path}")));
        Ignores::root(&lines)
    };
    // Fixture data stands for other repositories: a bare name the map
    // ignores at any depth is meant for this one, and only the map's
    // paths from the root keep a fixture file out.
    let fixture_rules = {
        let mut lines: Vec<String> = map_lines
            .iter()
            .filter(|line| line.trim_start_matches('!').starts_with('/'))
            .cloned()
            .collect();
        lines.extend(set.uncommitted.iter().map(|path| format!("/{path}")));
        Ignores::root(&lines)
    };
    let mut before = Ignores::root(
        &groups
            .iter()
            .take(groups.len() - 2)
            .flat_map(|group| group.lines.iter().cloned())
            .collect::<Vec<String>>(),
    );
    let local = context.local_state();
    let mut rescues = Vec::new();
    for entry in &set.entries {
        if map_rules.ignored(&entry.path, entry.dir)
            || local.iter().any(|path| under(&entry.path, path))
        {
            continue;
        }
        rescues.extend(rescue(&mut before, entry, false));
    }
    // Fixture files are judged by every line, the map's included, and
    // the rescues so far.
    let mut before = Ignores::root(
        &groups
            .iter()
            .flat_map(|group| group.lines.iter().cloned())
            .chain(rescues.iter().cloned())
            .collect::<Vec<String>>(),
    );
    if let Some(tracked) = &context.git.tracked {
        // Each fixture area's literal prefix, and the glob of what lies
        // below it where the pattern has wildcards: compiled once.
        let fixtures: Vec<(String, Option<Glob>)> = context
            .git
            .areas
            .iter()
            .filter(|area| area.fixture)
            .flat_map(|area| area.patterns.iter())
            .map(|pattern| {
                let pattern = clean(pattern).0;
                let prefix = Glob::new(&pattern).prefix().to_owned();
                let below = (prefix != pattern).then(|| Glob::new(&format!("{pattern}/**")));
                (prefix, below)
            })
            .collect();
        for path in tracked {
            let in_fixture = fixtures.iter().any(|(prefix, below)| {
                under(path, prefix) && below.as_ref().is_none_or(|glob| glob.matches(path))
            });
            let in_track = set.track_dirs.iter().any(|dir| under(path, dir));
            let kept = (in_fixture && !fixture_rules.ignored(path, false))
                || (in_track && !map_rules.ignored(path, false));
            if !kept {
                continue;
            }
            let entry = Entry {
                path: path.clone(),
                dir: false,
                any_depth: false,
            };
            rescues.extend(rescue(&mut before, &entry, true));
        }
    }
    groups.push(Group {
        comment: "Tracked paths the lines above would hide".to_owned(),
        lines: rescues,
    });
    deduplicated(&mut groups);
    without_dead_negations(&mut groups);
    let mut out = Vec::new();
    for group in groups.into_iter().filter(|group| !group.lines.is_empty()) {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(format!("# {}", group.comment));
        out.extend(group.lines);
    }
    out
}

/// The tracked files the rendered `.gitignore` (`lines`) would ignore,
/// with the hand-written ones below the root read as git reads them.
pub fn hidden_tracked(context: &Context<'_>, lines: &[String]) -> Vec<String> {
    let Some(tracked) = &context.git.tracked else {
        return Vec::new();
    };
    let mut rules = Ignores::root(lines);
    for (dir, lines) in &context.git.nested {
        rules.push(rules::Level::new(dir, lines));
    }
    tracked
        .iter()
        .filter(|path| rules.ignored(path, false))
        .cloned()
        .collect()
}

// ---- git-lfs ----------------------------------------------------------------

/// The first line of a git-lfs pointer, and the most bytes one holds
/// (git-lfs's specification, v1).
const LFS_POINTER_HEAD: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
pub const LFS_POINTER_MAX: u64 = 1024;

/// Whether a blob is a git-lfs pointer: no larger than a pointer is,
/// its first line the specification's, and an `oid sha256:` line in it.
pub fn lfs_pointer(blob: &[u8]) -> bool {
    blob.len() as u64 <= LFS_POINTER_MAX
        && blob.starts_with(LFS_POINTER_HEAD)
        && blob
            .split(|byte| *byte == b'\n')
            .any(|line| line.starts_with(b"oid sha256:"))
}

/// An `lfs` rule's size in bytes: a whole number of bytes, or one with
/// `k`, `M` or `G` (1024, 1024², 1024³ bytes), as find's -size reads
/// those units. `None` for anything else, or a size beyond u64.
pub fn lfs_size(text: &str) -> Option<u64> {
    let (digits, scale) = match text.strip_suffix(['k', 'M', 'G']) {
        Some(digits) => (
            digits,
            match &text[digits.len()..] {
                "k" => 1u64 << 10,
                "M" => 1 << 20,
                _ => 1 << 30,
            },
        ),
        None => (text, 1),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(scale)
}

/// One `lfs` rule of the map, its size read.
pub struct LfsRule {
    /// The size a file must exceed, in bytes.
    pub over: u64,
    /// Its globs as `.gitattributes` patterns from the root; `None`
    /// takes every file.
    globs: Option<rules::Attributes>,
    excepts: rules::Attributes,
}

impl LfsRule {
    /// Whether the rule's patterns take the root-relative file `path`,
    /// its size aside.
    pub fn takes(&self, path: &str) -> bool {
        self.globs.as_ref().is_none_or(|globs| globs.matches(path)) && !self.excepts.matches(path)
    }
}

/// The patterns as `.gitattributes` lines that set one attribute, so
/// they match as that file's patterns do.
fn patterns(patterns: &[String]) -> rules::Attributes {
    let text: String = patterns
        .iter()
        .map(|pattern| format!("{pattern} lfs\n"))
        .collect();
    rules::Attributes::new(&text)
}

impl Context<'_> {
    /// The map's `lfs` rules whose size reads. One under `map.local/`
    /// would render the committed `.gitattributes` differently on one
    /// machine: `vet` refuses it, and it is left out.
    pub fn lfs_rules(&self) -> Vec<LfsRule> {
        self.declared
            .lfs()
            .filter(|(layer, _)| *layer == Layer::Repo)
            .filter_map(|(_, lfs)| {
                Some(LfsRule {
                    over: lfs_size(&lfs.value.over)?,
                    globs: (!lfs.value.globs.is_empty()).then(|| patterns(&lfs.value.globs)),
                    excepts: patterns(&lfs.value.excepts),
                })
            })
            .collect()
    }

    /// The files the `lfs` rules send through git-lfs, sorted: of the
    /// files git tracks and the untracked ones it would add, each a
    /// rule takes that is a regular file larger than the rule's size,
    /// or that the index holds as a git-lfs pointer, so a file never
    /// moves back and forth between git-lfs and plain blobs. `None`
    /// outside a git work tree.
    pub fn lfs_files(&self) -> Option<Vec<String>> {
        let tracked = self.git.tracked.as_ref()?;
        let rules = self.lfs_rules();
        if rules.is_empty() {
            return Some(Vec::new());
        }
        let candidates: BTreeSet<&String> = tracked.iter().chain(&self.git.others).collect();
        let mut files = Vec::new();
        for path in candidates {
            let taking: Vec<&LfsRule> = rules.iter().filter(|rule| rule.takes(path)).collect();
            if taking.is_empty() {
                continue;
            }
            if self.git.lfs_pointers.contains(path) {
                files.push(path.clone());
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(self.root.join(path)) else {
                continue;
            };
            if meta.is_file() && taking.iter().any(|rule| meta.len() > rule.over) {
                files.push(path.clone());
            }
        }
        Some(files)
    }

    /// Why the `.gitattributes` cannot be rendered here: an `lfs` rule
    /// reads the files git tracks and would add, and git's lists are not
    /// at hand. `None` when it can be. As for the `.gitignore`, relmap
    /// then fails closed.
    pub fn gitattributes_needs_git(&self) -> Option<String> {
        (self.git.tracked.is_none() && self.declared.lfs().any(|(layer, _)| layer == Layer::Repo))
            .then(|| "an lfs rule reads the files git tracks and would add".to_owned())
    }
}

// ---- .gitattributes ---------------------------------------------------------

/// A class glob as a `.gitattributes` pattern: one holding a `/` is
/// anchored at the root, a bare name matches at any depth.
fn attribute_pattern(glob: &str) -> String {
    let glob = glob.strip_prefix("./").unwrap_or(glob);
    if glob.contains('/') && !glob.starts_with('/') {
        format!("/{glob}")
    } else {
        glob.to_owned()
    }
}

/// The attribute words of an `attributes` line: `lfs` stands for
/// git-lfs's four, placeholders expanded. A word whose placeholder does
/// not expand is left out (`vet` reports it).
fn words(words: &[String], resolver: &dyn Resolve) -> Vec<String> {
    let mut out = Vec::new();
    for word in words {
        if word == "lfs" {
            out.extend(LFS.iter().map(|word| (*word).to_owned()));
            continue;
        }
        match placeholder::expand_string(word, resolver) {
            Ok(value) => out.push(value.scalar_text().unwrap_or_else(|| word.clone())),
            Err(_) => continue,
        }
    }
    out
}

/// Every class a class overrides, nearest first.
fn overridden<'a>(classes: &'a BTreeMap<&str, &ClassDecl>, name: &str) -> Vec<&'a ClassDecl> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = classes.get(name).and_then(|class| class.overrides.clone());
    while let Some(over) = next.filter(|over| seen.insert(over.clone())) {
        let Some(class) = classes.get(over.as_str()) else {
            break;
        };
        out.push(*class);
        next = class.overrides.clone();
    }
    out
}

/// The generated `.gitattributes` of `file` at `instance`, as lines.
pub fn gitattributes(
    context: &Context<'_>,
    file: &EffectiveFile,
    instance: &Instance,
) -> Vec<String> {
    let resolver = Placeholders {
        context,
        file,
        instance,
    };
    let mut groups: Vec<Group> = Vec::new();
    let line = |pattern: &str, words: &[String]| format!("{pattern} {}", words.join(" "));
    let lfs_words: Vec<String> = LFS.iter().map(|word| (*word).to_owned()).collect();
    let library_words: Vec<(String, Vec<String>)> = context
        .declared
        .git_attributes()
        .filter(|(layer, _)| *layer < Layer::Repo)
        .map(|(_, attributes)| {
            (
                attributes.value.pattern.clone(),
                words(&attributes.value.attributes, &resolver),
            )
        })
        .collect();
    let library: Vec<String> = library_words
        .iter()
        .map(|(pattern, words)| line(pattern, words))
        .collect();
    // What a library line for every file gives an attribute: what an
    // overriding class puts back rather than leaving it unspecified.
    let everywhere = |name: &str| -> Option<String> {
        library_words
            .iter()
            .rev()
            .filter(|(pattern, _)| pattern == "*")
            .flat_map(|(_, words)| words.iter().rev())
            .find(|word| {
                let bare = word.trim_start_matches(['-', '!']);
                bare == name || bare.split_once('=').is_some_and(|(key, _)| key == name)
            })
            .cloned()
    };
    groups.push(Group {
        comment: "Line endings and the libraries' attributes".to_owned(),
        lines: library,
    });
    // Classes: each after the classes it overrides, unspecifying the
    // attributes of theirs it does not set itself.
    let by_name: BTreeMap<&str, &ClassDecl> = context
        .git
        .classes
        .iter()
        .map(|class| (class.name.as_str(), class))
        .collect();
    let mut order: Vec<(usize, &str)> = by_name
        .keys()
        .map(|name| (overridden(&by_name, name).len(), *name))
        .collect();
    order.sort();
    let mut class_lines = Vec::new();
    for (_, name) in order {
        let class = by_name[name];
        if class.by_content {
            continue;
        }
        let mut set_words: Vec<String> = Vec::new();
        let mut set_names: BTreeSet<&str> = BTreeSet::new();
        for (attribute, value) in &class.attributes {
            if !CLASS_ATTRIBUTES.contains(&attribute.as_str()) {
                continue;
            }
            set_words.extend(class_words(attribute, value));
            set_names.extend(class_names(attribute));
        }
        let mut unspecified: BTreeSet<&str> = BTreeSet::new();
        for over in overridden(&by_name, name) {
            for (attribute, _) in &over.attributes {
                for touched in class_names(attribute) {
                    if !set_names.contains(touched) {
                        unspecified.insert(touched);
                    }
                }
            }
        }
        set_words.extend(
            unspecified
                .iter()
                .map(|name| everywhere(name).unwrap_or_else(|| format!("!{name}"))),
        );
        if set_words.is_empty() {
            continue;
        }
        for glob in &class.globs {
            class_lines.push(line(&attribute_pattern(glob), &set_words));
        }
    }
    groups.push(Group {
        comment: "The classes' attributes".to_owned(),
        lines: class_lines,
    });
    // Fixture data after the classes, so no class line reaches it.
    let mut fixtures = Vec::new();
    for area in context.git.areas.iter().filter(|area| area.fixture) {
        for pattern in &area.patterns {
            let (pattern, _) = clean(pattern);
            fixtures.push(if pattern.is_empty() || pattern == "." {
                "* -text".to_owned()
            } else {
                format!("/{pattern}/** -text")
            });
        }
    }
    groups.push(Group {
        comment: "Fixture data, kept byte for byte".to_owned(),
        lines: fixtures,
    });
    let mut generated: Vec<String> = context
        .git
        .generated
        .iter()
        .map(|pattern| format!("{} linguist-generated", attribute_pattern_root(pattern)))
        .collect();
    generated.sort();
    generated.dedup();
    groups.push(Group {
        comment: "What the generators write".to_owned(),
        lines: generated,
    });
    let map: Vec<String> = context
        .declared
        .git_attributes()
        .filter(|(layer, _)| *layer == Layer::Repo)
        .map(|(_, attributes)| {
            line(
                &attributes.value.pattern,
                &words(&attributes.value.attributes, &resolver),
            )
        })
        .collect();
    groups.push(Group {
        comment: "The map's attributes".to_owned(),
        lines: map,
    });
    // Last, so no line after it takes a file back from git-lfs; and a
    // file the lines before already send through git-lfs, by git's
    // last-match rule, needs no line of its own.
    let before = rules::Attributes::new(
        &groups
            .iter()
            .flat_map(|group| &group.lines)
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    );
    groups.push(Group {
        comment: "What the lfs rules send through git-lfs".to_owned(),
        lines: context
            .lfs_files()
            .unwrap_or_default()
            .iter()
            .filter(|path| !stored_by_lfs(&before, path))
            .map(|path| line(&rules::literal_pattern(path), &lfs_words))
            .collect(),
    });
    let mut out = Vec::new();
    for group in groups.into_iter().filter(|group| !group.lines.is_empty()) {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(format!("# {}", group.comment));
        out.extend(group.lines);
    }
    out
}

/// Whether `attributes` already give the file `path` git-lfs's four
/// attributes: `filter`, `diff` and `merge` set to `lfs`, `text` unset.
pub fn stored_by_lfs(attributes: &rules::Attributes, path: &str) -> bool {
    let lfs = Some(rules::State::Value("lfs".to_owned()));
    ["filter", "diff", "merge"]
        .iter()
        .all(|name| attributes.of(path, name) == lfs)
        && attributes.of(path, "text") == Some(rules::State::Unset)
}

/// A pattern from the root as a `.gitattributes` pattern: always
/// anchored, since it names paths from the root.
fn attribute_pattern_root(pattern: &str) -> String {
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    if pattern.starts_with('/') {
        pattern.to_owned()
    } else {
        format!("/{pattern}")
    }
}

/// The tracked files whose content in the index has CRLF line endings
/// under a rule of `text` that normalises them: `git add
/// --renormalize` would rewrite them.
pub fn crlf_normalised(context: &Context<'_>, text: &str) -> Vec<String> {
    let attributes = rules::Attributes::new(text);
    context
        .git
        .crlf
        .iter()
        .filter(|path| {
            match attributes.of(path, "text") {
                Some(rules::State::Unset) => false,
                Some(rules::State::Set) => true,
                Some(rules::State::Value(value)) => value == "auto",
                // An eol of its own makes a file text.
                None | Some(rules::State::Unspecified) => attributes.of(path, "eol").is_some(),
            }
        })
        .cloned()
        .collect()
}

// ---- vet --------------------------------------------------------------------

/// What `vet` says of the git declarations: conditions that read the
/// classified tree (`RELMAP-FILE016`) or do not read, tracked paths
/// relmap keeps for itself (`RELMAP-FILE010`), an `ignore` that hides a
/// whole area (`RELMAP-FILE012`), class attributes `.gitattributes`
/// cannot carry (`RELMAP-FILE017`), git declarations under `map.local/`
/// (`RELMAP-FILE014`), `attributes` placeholders that name nothing
/// (`RELMAP-FILE007`), and an `lfs` size that does not read
/// (`RELMAP-FILE022`).
pub fn vet(declared: &Declarations, context: &Context<'_>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut conditions: Vec<(&str, &Site)> = Vec::new();
    for (_, track) in declared.tracks() {
        conditions.extend(
            track
                .value
                .when
                .iter()
                .map(|when| (when.as_str(), &track.site)),
        );
    }
    for (_, _, set) in declared.ignore_sets() {
        conditions.extend(set.value.when.iter().map(|when| (when.as_str(), &set.site)));
        for track in &set.value.tracks {
            conditions.extend(track.when.iter().map(|when| (when.as_str(), &set.site)));
        }
    }
    for (when, site) in conditions {
        match condition(when) {
            Err(why) => findings.push(Finding::new(
                &diagnostics::FILE_CONDITION,
                format!("a git declaration tests {when:?}: {why}"),
                site.clone(),
            )),
            Ok(parsed) => {
                if let Err(why) = context.plain(&parsed) {
                    let code = if reads_tree(&parsed) {
                        &diagnostics::FILE_CONDITION_TREE
                    } else {
                        &diagnostics::FILE_CONDITION
                    };
                    findings.push(Finding::new(
                        code,
                        format!("a git declaration tests {when:?}: {why}"),
                        site.clone(),
                    ));
                }
            }
        }
    }
    // Local state cannot be tracked.
    let local = context.local_state();
    let mut tracked: Vec<(String, Site)> = Vec::new();
    for area in &context.git.areas {
        for pattern in &area.patterns {
            let (pattern, _) = clean(pattern);
            tracked.push((Glob::new(&pattern).prefix().to_owned(), area.site.clone()));
        }
    }
    for (layer, track) in declared.tracks() {
        if layer == Layer::Local {
            continue;
        }
        for pattern in &track.value.patterns {
            tracked.push((clean(pattern).0, track.site.clone()));
        }
    }
    for (path, site) in &tracked {
        if path == "." || path.is_empty() {
            continue;
        }
        if let Some(kept) = local.iter().find(|kept| under(path, kept)) {
            findings.push(Finding::new(
                &diagnostics::FILE_LOCAL_TRACKED,
                format!(
                    "{path} lies in {kept}/, which relmap keeps for this machine and the generated .gitignore always ignores; it cannot be tracked"
                ),
                site.clone(),
            ));
        }
    }
    // An ignore of the map that hides a whole area.
    let map_lines: Vec<String> = declared
        .ignores()
        .filter(|(layer, _)| *layer != Layer::Local)
        .flat_map(|(_, ignore)| {
            ignore
                .value
                .patterns
                .iter()
                .map(|pattern| anchored(pattern))
        })
        .collect();
    if !map_lines.is_empty() {
        for area in &context.git.areas {
            for pattern in &area.patterns {
                let (pattern, _) = clean(pattern);
                let prefix = Glob::new(&pattern).prefix().to_owned();
                if prefix == "." {
                    continue;
                }
                let dir = prefix != pattern || context.directory(&prefix).unwrap_or(true);
                for line in &map_lines {
                    if Ignores::root(std::slice::from_ref(line)).ignored(&prefix, dir) {
                        findings.push(Finding::new(
                            &diagnostics::FILE_IGNORE_AREA,
                            format!(
                                "ignore {line:?} hides the whole area {pattern}; drop the area, or ignore what in it is not committed"
                            ),
                            area.site.clone(),
                        ));
                    }
                }
            }
        }
    }
    // Class attributes.
    for class in &context.git.classes {
        let names: Vec<&str> = class
            .attributes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        if names.is_empty() {
            continue;
        }
        for name in &names {
            if !CLASS_ATTRIBUTES.contains(name) {
                findings.push(Finding::new(
                    &diagnostics::FILE_CLASS_ATTRIBUTE,
                    format!(
                        "class {} sets {name}, which is no attribute .gitattributes takes from a class ({})",
                        class.name,
                        CLASS_ATTRIBUTES.join(", ")
                    ),
                    class.site.clone(),
                ));
            }
        }
        if class.by_content {
            findings.push(Finding::new(
                &diagnostics::FILE_CLASS_ATTRIBUTE,
                format!(
                    "class {} claims files by their content, which .gitattributes cannot match; it sets no git attribute (set them on a class of globs, or with attributes lines)",
                    class.name
                ),
                class.site.clone(),
            ));
        }
    }
    // Git declarations under map.local/ would render committed files
    // differently on this machine.
    let local_sites = declared
        .tracks()
        .filter(|(layer, _)| *layer == Layer::Local)
        .map(|(_, track)| ("track", &track.site))
        .chain(
            declared
                .ignores()
                .filter(|(layer, _)| *layer == Layer::Local)
                .map(|(_, ignore)| ("ignore", &ignore.site)),
        )
        .chain(
            declared
                .ignore_sets()
                .filter(|(_, layer, _)| *layer == Layer::Local)
                .map(|(_, _, set)| ("ignore-set", &set.site)),
        )
        .chain(
            declared
                .git_attributes()
                .filter(|(layer, _)| *layer == Layer::Local)
                .map(|(_, attributes)| ("attributes", &attributes.site)),
        )
        .chain(
            declared
                .gitignores()
                .filter(|(layer, _)| *layer == Layer::Local)
                .map(|(_, gitignore)| ("gitignore", &gitignore.site)),
        )
        .chain(
            declared
                .lfs()
                .filter(|(layer, _)| *layer == Layer::Local)
                .map(|(_, lfs)| ("lfs", &lfs.site)),
        );
    for (what, site) in local_sites {
        findings.push(Finding::new(
            &diagnostics::FILE_LOCAL_COMMITTED,
            format!(
                "{what} in map.local/ would render the committed .gitignore or .gitattributes differently on this machine; declare it in map/"
            ),
            site.clone(),
        ));
    }
    // The size of an lfs rule.
    for (_, lfs) in declared.lfs() {
        if lfs_size(&lfs.value.over).is_none() {
            findings.push(Finding::new(
                &diagnostics::FILE_LFS_SIZE,
                format!(
                    "lfs over={:?} is no size: write bytes, or a whole number with k, M or G (1024, 1024², 1024³ bytes)",
                    lfs.value.over
                ),
                lfs.site.clone(),
            ));
        }
    }
    // Placeholders of attributes lines.
    for (_, attributes) in declared.git_attributes() {
        for word in &attributes.value.attributes {
            for (_, _, name) in placeholder::find(word) {
                let (root, rest) = name.split_once('.').unwrap_or((name, ""));
                let field = rest.rsplit('.').next().unwrap_or_default();
                if root != "style" || !crate::owned::STYLE_NAMES.contains(&field) {
                    findings.push(Finding::new(
                        &diagnostics::FILE_PLACEHOLDER,
                        format!(
                            "attributes {} uses {{{name}}}, which names nothing: an attribute expands {{style.NAME}} only",
                            attributes.value.pattern
                        ),
                        attributes.site.clone(),
                    ));
                }
            }
        }
    }
    findings
}

/// Whether a condition reads the classified tree.
fn reads_tree(condition: &Condition) -> bool {
    match condition {
        Condition::Not(inner) => reads_tree(inner),
        Condition::Units(_) | Condition::Workspaces(_) => true,
        _ => false,
    }
}
