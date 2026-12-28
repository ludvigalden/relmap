//! The index the run engine consumes, as a trait plus an in-memory
//! implementation. Paths are repository-relative and `/`-separated; the
//! root is `.`.

use std::collections::{BTreeMap, BTreeSet};

use crate::glob::{join, parent, under};
use crate::model::VarRead;

/// An indexed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub class: Option<String>,
    pub tags: Vec<String>,
    /// Roots of the nearest unit of each kind at or above the file.
    pub units: Vec<String>,
    /// The KDL schema the file's class reads it under: a path from the
    /// repository root, or `$relmap/…`; `{schema}` in a member stands for
    /// it as an absolute path.
    pub schema: Option<String>,
}

/// A unit: a directory holding a kind's marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub root: String,
    /// The identity its manifest gives it (a crate or package name); the
    /// root when it has none.
    pub id: String,
    /// The identity each of its kinds reads, by kind: a directory that is
    /// both a crate and a package has a name for each.
    pub ids: BTreeMap<String, String>,
    pub kinds: Vec<String>,
    pub tags: Vec<String>,
}

impl Unit {
    /// The identity of the first of the kinds that reads one, else the
    /// unit's own: what `{unit.id}` is for an action on those kinds.
    pub fn id_for(&self, kinds: &[String]) -> &str {
        kinds
            .iter()
            .find_map(|kind| self.ids.get(kind))
            .unwrap_or(&self.id)
    }
}

/// A workspace: a directory grouping units of an ecosystem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub root: String,
    pub kinds: Vec<String>,
}

/// `from` is built from, or reads, `to`. `to` is a unit root, or
/// `input:NAME` for a declared input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: String,
}

/// Edge kinds a closure follows: a unit is built from, or reads, these.
pub const CLOSURE_EDGES: [&str; 5] = ["build", "contract", "data", "generates", "ships"];

/// What planning and interpretation read from the map.
pub trait Index {
    /// Every indexed file, sorted by path.
    fn files(&self) -> &[FileEntry];
    fn units(&self) -> &[Unit];
    fn workspaces(&self) -> &[Workspace];
    fn edges(&self) -> &[Edge];
    /// Whether a file exists at the path, indexed or not (configuration
    /// lookup, `when=file`, request validation).
    fn exists(&self, path: &str) -> bool;
    /// Whether a directory exists at the path.
    fn is_dir(&self, path: &str) -> bool;
    /// Whether the path lies inside a declared area.
    fn in_area(&self, path: &str) -> bool;
    /// The declared inputs (`input:NAME`) a path lies in or contains.
    fn inputs_at(&self, path: &str) -> Vec<String>;
    /// Reads one source of a variable at a directory; `None` when the
    /// source yields nothing there.
    fn read_var(&self, read: &VarRead, dir: &str) -> Option<String>;
    /// The text of a file of the repository (a tool's configuration, an
    /// ignore file); `None` when there is none or it does not read.
    fn read(&self, _path: &str) -> Option<String> {
        None
    }

    /// The indexed file at a path.
    fn file(&self, path: &str) -> Option<&FileEntry> {
        let files = self.files();
        files
            .binary_search_by(|entry| entry.path.as_str().cmp(path))
            .ok()
            .map(|at| &files[at])
    }

    /// The nearest of the named configuration files at or above a
    /// directory: its repository-relative path. A name may also be a
    /// directory, for a tool whose configuration is one.
    fn nearest_config(&self, dir: &str, names: &[String]) -> Option<String> {
        let mut dir = dir;
        loop {
            for name in names {
                let candidate = join(dir, name);
                if self.exists(&candidate) || (candidate != "." && self.is_dir(&candidate)) {
                    return Some(candidate);
                }
            }
            if dir == "." || dir.is_empty() {
                return None;
            }
            dir = parent(dir);
        }
    }
}

/// The unit at a root.
pub fn unit_at<'a>(index: &'a dyn Index, root: &str) -> Option<&'a Unit> {
    index.units().iter().find(|unit| unit.root == root)
}

/// The nearest unit at or above a path, of the given kind when one is
/// named.
pub fn unit_of<'a>(index: &'a dyn Index, path: &str, kind: Option<&str>) -> Option<&'a Unit> {
    index
        .units()
        .iter()
        .filter(|unit| {
            under(path, &unit.root)
                && kind.is_none_or(|kind| unit.kinds.iter().any(|have| have == kind))
        })
        .max_by_key(|unit| depth(&unit.root))
}

/// The nearest workspace at or above a path, of the given kind when one
/// is named.
pub fn workspace_of<'a>(
    index: &'a dyn Index,
    path: &str,
    kind: Option<&str>,
) -> Option<&'a Workspace> {
    index
        .workspaces()
        .iter()
        .filter(|ws| {
            under(path, &ws.root)
                && kind.is_none_or(|kind| ws.kinds.iter().any(|have| have == kind))
        })
        .max_by_key(|ws| depth(&ws.root))
}

fn depth(root: &str) -> usize {
    if root == "." || root.is_empty() {
        0
    } else {
        root.split('/').count()
    }
}

fn walk(index: &dyn Index, start: &BTreeSet<String>, forward: bool) -> BTreeSet<String> {
    let mut seen = start.clone();
    let mut queue: Vec<String> = start.iter().cloned().collect();
    while let Some(current) = queue.pop() {
        for edge in index.edges() {
            if !CLOSURE_EDGES.contains(&edge.kind.as_str()) {
                continue;
            }
            let next = if forward && edge.from == current {
                &edge.to
            } else if !forward && edge.to == current {
                &edge.from
            } else {
                continue;
            };
            if seen.insert(next.clone()) {
                queue.push(next.clone());
            }
        }
    }
    seen
}

/// The units and inputs the given units are built from, themselves
/// included.
pub fn dependencies(index: &dyn Index, units: &BTreeSet<String>) -> BTreeSet<String> {
    walk(index, units, true)
}

/// The units built from the given units or inputs, themselves included.
pub fn dependents(index: &dyn Index, units: &BTreeSet<String>) -> BTreeSet<String> {
    walk(index, units, false)
}

/// An index held in memory: for drivers, and as the reference
/// implementation of the trait's contract.
#[derive(Clone, Debug, Default)]
pub struct MemIndex {
    files: Vec<FileEntry>,
    units: Vec<Unit>,
    workspaces: Vec<Workspace>,
    edges: Vec<Edge>,
    extra_files: BTreeSet<String>,
    dirs: BTreeSet<String>,
    areas: Vec<String>,
    inputs: BTreeMap<String, Vec<String>>,
    vars: BTreeMap<(String, String, String), String>,
    texts: BTreeMap<String, String>,
}

impl MemIndex {
    pub fn new() -> MemIndex {
        MemIndex::default()
    }

    /// Adds an indexed file.
    pub fn add_file(&mut self, path: &str, class: Option<&str>, tags: &[&str]) -> &mut MemIndex {
        self.files.push(FileEntry {
            path: path.to_string(),
            class: class.map(str::to_string),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            units: Vec::new(),
            schema: None,
        });
        self
    }

    /// Adds a file that exists but is not indexed (outside every area,
    /// or a configuration file nobody classifies).
    pub fn add_extra_file(&mut self, path: &str) -> &mut MemIndex {
        self.extra_files.insert(path.to_string());
        self
    }

    pub fn add_unit(&mut self, root: &str, id: &str, kinds: &[&str]) -> &mut MemIndex {
        self.units.push(Unit {
            root: root.to_string(),
            id: id.to_string(),
            ids: BTreeMap::new(),
            kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
            tags: Vec::new(),
        });
        self
    }

    pub fn add_workspace(&mut self, root: &str, kinds: &[&str]) -> &mut MemIndex {
        self.workspaces.push(Workspace {
            root: root.to_string(),
            kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
        });
        self
    }

    pub fn add_edge(&mut self, from: &str, to: &str, kind: &str) -> &mut MemIndex {
        self.edges.push(Edge {
            from: from.to_string(),
            to: to.to_string(),
            kind: kind.to_string(),
        });
        self
    }

    /// Declares an area; with none declared every path is inside one.
    pub fn add_area(&mut self, root: &str) -> &mut MemIndex {
        self.areas.push(root.to_string());
        self
    }

    /// Declares a map input and the paths it covers.
    pub fn add_input(&mut self, name: &str, paths: &[&str]) -> &mut MemIndex {
        self.inputs.insert(
            format!("input:{name}"),
            paths.iter().map(|path| path.to_string()).collect(),
        );
        self
    }

    /// The value a variable source yields at a directory.
    pub fn set_var(&mut self, dir: &str, file: &str, key: &str, value: &str) -> &mut MemIndex {
        self.vars.insert(
            (dir.to_string(), file.to_string(), key.to_string()),
            value.to_string(),
        );
        self
    }

    /// The text of a file, which then exists if it was not indexed.
    pub fn set_text(&mut self, path: &str, text: &str) -> &mut MemIndex {
        if !self.files.iter().any(|file| file.path == path) {
            self.extra_files.insert(path.to_string());
        }
        self.texts.insert(path.to_string(), text.to_string());
        self
    }

    /// Sorts the files and derives directories and each file's units.
    pub fn finish(&mut self) -> &mut MemIndex {
        self.files.sort_by(|left, right| left.path.cmp(&right.path));
        self.files.dedup_by(|left, right| left.path == right.path);
        self.dirs.clear();
        let paths: Vec<String> = self
            .files
            .iter()
            .map(|file| file.path.clone())
            .chain(self.extra_files.iter().cloned())
            .collect();
        for path in &paths {
            let mut dir = parent(path);
            while self.dirs.insert(dir.to_string()) && dir != "." {
                dir = parent(dir);
            }
        }
        for unit in &self.units {
            self.dirs.insert(unit.root.clone());
        }
        let units = self.units.clone();
        for file in &mut self.files {
            let mut kinds: BTreeMap<&str, &Unit> = BTreeMap::new();
            for unit in units.iter().filter(|unit| under(&file.path, &unit.root)) {
                for kind in &unit.kinds {
                    let nearer = kinds
                        .get(kind.as_str())
                        .is_none_or(|have| depth(&have.root) < depth(&unit.root));
                    if nearer {
                        kinds.insert(kind, unit);
                    }
                }
            }
            let mut roots: Vec<String> = kinds.values().map(|unit| unit.root.clone()).collect();
            roots.sort_by_key(|root| std::cmp::Reverse(depth(root)));
            roots.dedup();
            file.units = roots;
        }
        self
    }
}

impl Index for MemIndex {
    fn files(&self) -> &[FileEntry] {
        &self.files
    }

    fn units(&self) -> &[Unit] {
        &self.units
    }

    fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    fn edges(&self) -> &[Edge] {
        &self.edges
    }

    fn exists(&self, path: &str) -> bool {
        self.extra_files.contains(path) || self.file(path).is_some()
    }

    fn is_dir(&self, path: &str) -> bool {
        path == "." || self.dirs.contains(path)
    }

    fn in_area(&self, path: &str) -> bool {
        self.areas.is_empty()
            || self
                .areas
                .iter()
                .any(|area| under(path, area) || under(area, path))
    }

    fn inputs_at(&self, path: &str) -> Vec<String> {
        self.inputs
            .iter()
            .filter(|(_, paths)| {
                paths
                    .iter()
                    .any(|covered| under(covered, path) || under(path, covered))
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    fn read_var(&self, read: &VarRead, dir: &str) -> Option<String> {
        let dir = if read.format == "inherit" {
            let kind = read.from.as_deref().filter(|from| *from != "workspace");
            workspace_of(self, dir, kind)?.root.clone()
        } else {
            dir.to_string()
        };
        let file = if read.format == "inherit" {
            ""
        } else {
            read.file.as_str()
        };
        self.vars
            .get(&(dir, file.to_string(), read.key.clone()))
            .cloned()
    }

    fn read(&self, path: &str) -> Option<String> {
        self.texts.get(path).cloned()
    }
}

/// The indexed files at or below the directory `dir`, which lie
/// together in an index sorted by path.
pub fn files_under<'a>(index: &'a dyn Index, dir: &str) -> &'a [FileEntry] {
    let files = index.files();
    if dir == "." || dir.is_empty() {
        return files;
    }
    let below = format!("{dir}/");
    let from = files.partition_point(|file| file.path.as_str() < below.as_str());
    let rest = &files[from..];
    &rest[..rest.partition_point(|file| file.path.starts_with(&below))]
}
