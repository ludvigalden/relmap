//! The index: one read-only view of what the map's areas hold —
//! files with their class, tags and nearest units, units with their
//! kinds, ids and edges. Every named path resolves through it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component as Segment, Path};

use crate::attributes::Marks;
use crate::graph::{EdgeKind, INPUT_PREFIX};
use crate::{Catalog, Classification, Graph, Identities, Model, Tree, glob};

/// The files, directories, units and workspaces of a classified map.
#[derive(Clone, Debug, Default)]
pub struct Index {
    files: BTreeMap<String, File>,
    dirs: BTreeMap<String, Dir>,
    units: BTreeMap<String, IndexUnit>,
    workspaces: BTreeSet<IndexWorkspace>,
    inputs: BTreeMap<String, IndexInput>,
    roots: BTreeMap<String, bool>,
}

/// The tag a generated file carries.
const GENERATED_TAG: &str = "generated";

/// The tag a file git-lfs stores carries.
const LFS_TAG: &str = "lfs";

/// One file of an area.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct File {
    pub path: String,
    /// The class that claims the file; none when no class does.
    pub class: Option<String>,
    /// The tags of the class, each with the tags it descends from.
    pub tags: BTreeSet<String>,
    /// The nearest unit of each kind at or above the file: kind to the
    /// unit's root.
    pub units: BTreeMap<String, String>,
    /// The nearest workspace of each kind at or above the file: kind
    /// to the workspace's root.
    pub workspaces: BTreeMap<String, String>,
    /// Every declared input whose globs or paths name the file.
    pub inputs: BTreeSet<String>,
    /// Whether the file lies in an area declared as fixture data.
    pub fixture: bool,
    /// The KDL schema its class reads it under: a path from the
    /// repository root, or `$relmap/…` for one relmap carries.
    pub schema: Option<String>,
}

/// One directory holding files of an area.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Dir {
    pub path: String,
    /// The files directly in the directory, by path.
    pub files: BTreeSet<String>,
}

/// One unit: a directory a kind's marker or the map makes a component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct IndexUnit {
    pub root: String,
    pub kinds: BTreeSet<String>,
    /// The unit's identifier, when its kinds read one or the map
    /// declares one.
    pub id: Option<String>,
    /// The identifier each kind reads: kind to identifier.
    pub ids: BTreeMap<String, String>,
    /// The tags of the unit's kinds and the tags the map gives it,
    /// each with the tags it descends from.
    pub tags: BTreeSet<String>,
    /// The nearest workspace of each kind at or above the unit.
    pub workspaces: BTreeMap<String, String>,
    /// What the unit depends on.
    pub edges_out: Vec<UnitEdge>,
    /// What depends on the unit.
    pub edges_in: Vec<UnitEdge>,
}

/// One end of a dependency edge, seen from a unit: the unit or input
/// (`input:<name>`) at the other end, and the edge's kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitEdge {
    pub other: String,
    pub kind: EdgeKind,
}

/// One workspace: a directory a workspace kind's marker selects.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IndexWorkspace {
    pub root: String,
    pub kind: String,
}

/// One declared input: files outside a unit's tree that units read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct IndexInput {
    pub name: String,
    /// The units that read the input, by root.
    pub consumers: BTreeSet<String>,
    /// The files of the areas the input names.
    pub files: BTreeSet<String>,
}

/// What one requested path selects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Targets {
    /// The files at or below the path.
    pub files: BTreeSet<String>,
    /// The directories holding those files.
    pub dirs: BTreeSet<String>,
    /// The units those files belong to, and the units at or below the
    /// path, by root.
    pub units: BTreeSet<String>,
    /// The workspaces those files and units belong to.
    pub workspaces: BTreeSet<IndexWorkspace>,
    /// The inputs those files are part of.
    pub inputs: BTreeSet<String>,
}

/// Why a requested path selects nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// The path leaves the repository or is not a relative path.
    Outside(String),
    /// Nothing exists at the path.
    Missing(String),
    /// The path exists and lies in no area, or everything at it is
    /// ignored, excluded or pruned.
    NotIndexed(String),
}

/// Which way a walk over the edges goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// From a unit to what it depends on.
    Dependencies,
    /// From a unit to what depends on it.
    Dependents,
}

impl Index {
    /// The index of a classified map.
    pub fn new(
        model: &Model,
        catalog: &Catalog,
        tree: &Tree,
        classified: &Classification,
        identities: &Identities,
        graph: &Graph,
    ) -> Self {
        let mut index = Self {
            roots: tree
                .roots()
                .map(|(root, fixture)| (root.to_owned(), fixture))
                .collect(),
            ..Self::default()
        };
        for (path, kinds) in classified.workspaces() {
            index.workspaces.extend(kinds.map(|kind| IndexWorkspace {
                root: path.to_owned(),
                kind: kind.to_owned(),
            }));
        }
        // The map names a workspace it overrides; one no marker found
        // still stands where the tree holds its path.
        for (path, kind, _) in model.workspaces() {
            if tree.holds(path) {
                index.workspaces.insert(IndexWorkspace {
                    root: path.to_owned(),
                    kind: kind.to_owned(),
                });
            }
        }
        let declared_tags: BTreeMap<&str, BTreeSet<String>> = model
            .units()
            .map(|(path, unit)| {
                (
                    path,
                    unit.tags
                        .iter()
                        .map(|tag| tag.written().to_owned())
                        .collect(),
                )
            })
            .collect();
        for (root, component) in classified.components() {
            let kinds: BTreeSet<String> = component.kinds().map(str::to_owned).collect();
            let identity = identities.unit(root);
            let mut tags: BTreeSet<String> = kinds
                .iter()
                .flat_map(|kind| catalog.kind_tags(kind))
                .collect();
            for (pattern, declared) in &declared_tags {
                if *pattern == root || (pattern.contains('*') && glob::unit(pattern, root)) {
                    tags.extend(catalog.with_parents(declared));
                }
            }
            index.units.insert(
                root.to_owned(),
                IndexUnit {
                    root: root.to_owned(),
                    id: identity
                        .and_then(|identity| identity.id())
                        .map(|(id, _)| id.to_owned()),
                    ids: identity
                        .into_iter()
                        .flat_map(|identity| &identity.claims)
                        .filter_map(|claim| Some((claim.kind.clone(), claim.id.clone()?)))
                        .collect(),
                    tags,
                    workspaces: index.workspaces_above(root),
                    kinds,
                    ..IndexUnit::default()
                },
            );
        }
        for edge in graph.edges() {
            if let Some(unit) = index.units.get_mut(&edge.consumer) {
                unit.edges_out.push(UnitEdge {
                    other: edge.dependency.clone(),
                    kind: edge.kind,
                });
            }
            if let Some(unit) = index.units.get_mut(&edge.dependency) {
                unit.edges_in.push(UnitEdge {
                    other: edge.consumer.clone(),
                    kind: edge.kind,
                });
            }
            if let Some(name) = edge.dependency.strip_prefix(INPUT_PREFIX) {
                let input = index.inputs.entry(name.to_owned()).or_default();
                input.consumers.insert(edge.consumer.clone());
            }
        }
        for input in model.inputs() {
            let name = input.name.as_str();
            index.inputs.entry(name.to_owned()).or_default().name = name.to_owned();
        }
        // A file `.gitattributes` marks generated carries the tag, as a
        // generated class's files do; one it sends through git-lfs
        // carries `lfs`.
        let marks = Marks::load(
            tree.root(),
            std::iter::once(".").chain(classified.files().flat_map(|(path, _)| {
                let mut dirs = Vec::new();
                let mut dir = glob::parent(path);
                while dir != "." {
                    dirs.push(dir);
                    dir = glob::parent(dir);
                }
                dirs
            })),
        );
        for (path, placed) in classified.files() {
            let dir = glob::parent(path);
            let entry = index.dirs.entry(dir.to_owned()).or_default();
            entry.path = dir.to_owned();
            entry.files.insert(path.to_owned());
            for name in &placed.inputs {
                if let Some(input) = index.inputs.get_mut(name) {
                    input.files.insert(path.to_owned());
                }
            }
            index.files.insert(
                path.to_owned(),
                File {
                    path: path.to_owned(),
                    tags: {
                        let mut tags = placed
                            .class
                            .as_deref()
                            .map(|class| catalog.class_tags(class))
                            .unwrap_or_default();
                        if marks.generated(path) {
                            tags.insert(GENERATED_TAG.to_owned());
                        }
                        if marks.lfs(path) {
                            tags.insert(LFS_TAG.to_owned());
                        }
                        tags
                    },
                    class: placed.class.clone(),
                    units: index.units_above(dir),
                    workspaces: index.workspaces_above(dir),
                    inputs: placed.inputs.clone(),
                    fixture: tree.fixture(path),
                    schema: placed
                        .class
                        .as_deref()
                        .and_then(|class| catalog.class_schema(class)),
                },
            );
        }
        index
    }

    /// Every file, by path.
    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.files.values()
    }

    /// The file at `path`.
    pub fn file(&self, path: &str) -> Option<&File> {
        self.files.get(path)
    }

    /// Every directory that holds a file directly, by path.
    pub fn dirs(&self) -> impl Iterator<Item = &Dir> {
        self.dirs.values()
    }

    /// The directory at `path`, when it holds a file directly.
    pub fn dir(&self, path: &str) -> Option<&Dir> {
        self.dirs.get(path)
    }

    /// Every unit, by root.
    pub fn units(&self) -> impl Iterator<Item = &IndexUnit> {
        self.units.values()
    }

    /// The unit rooted at `root`.
    pub fn unit(&self, root: &str) -> Option<&IndexUnit> {
        self.units.get(root)
    }

    /// Every workspace, by root and kind.
    pub fn workspaces(&self) -> impl Iterator<Item = &IndexWorkspace> {
        self.workspaces.iter()
    }

    /// Every declared input, by name.
    pub fn inputs(&self) -> impl Iterator<Item = &IndexInput> {
        self.inputs.values()
    }

    /// The input named `name`.
    pub fn input(&self, name: &str) -> Option<&IndexInput> {
        self.inputs.get(name)
    }

    /// Each file or directory an area matched, with whether the area
    /// holds fixture data.
    pub fn areas(&self) -> impl Iterator<Item = (&str, bool)> {
        self.roots
            .iter()
            .map(|(root, fixture)| (root.as_str(), *fixture))
    }

    /// Whether `path` lies in an area, whatever the walk found there.
    pub fn in_area(&self, path: &str) -> bool {
        self.roots.keys().any(|root| glob::at_or_below(path, root))
    }

    /// The nearest unit of each kind at or above the directory `dir`:
    /// kind to the unit's root.
    pub fn units_above(&self, dir: &str) -> BTreeMap<String, String> {
        let mut nearest: BTreeMap<String, String> = BTreeMap::new();
        for unit in self
            .units
            .values()
            .filter(|unit| glob::at_or_below(dir, &unit.root))
        {
            for kind in &unit.kinds {
                let deeper = nearest
                    .get(kind)
                    .is_none_or(|held| glob::depth(held) < glob::depth(&unit.root));
                if deeper {
                    nearest.insert(kind.clone(), unit.root.clone());
                }
            }
        }
        nearest
    }

    /// The nearest workspace of each kind at or above the directory
    /// `dir`: kind to the workspace's root.
    pub fn workspaces_above(&self, dir: &str) -> BTreeMap<String, String> {
        let mut nearest: BTreeMap<String, String> = BTreeMap::new();
        for workspace in self
            .workspaces
            .iter()
            .filter(|workspace| glob::at_or_below(dir, &workspace.root))
        {
            let deeper = nearest
                .get(&workspace.kind)
                .is_none_or(|held| glob::depth(held) < glob::depth(&workspace.root));
            if deeper {
                nearest.insert(workspace.kind.clone(), workspace.root.clone());
            }
        }
        nearest
    }

    /// What the path `request` selects. The path is relative to the
    /// repository root (`cwd` is the root-relative directory a relative
    /// request is read from, `.` for the root itself): a file selects
    /// itself, a directory every file at or below it; the files select
    /// the directories holding them, the nearest unit of each kind at
    /// or above them, and their workspaces; a directory also selects
    /// the units rooted at or below it.
    pub fn resolve(&self, root: &Path, cwd: &str, request: &str) -> Result<Targets, Unresolved> {
        let path =
            normalize(cwd, request).ok_or_else(|| Unresolved::Outside(request.to_owned()))?;
        let mut targets = Targets::default();
        if let Some(file) = self.files.get(&path) {
            targets.files.insert(file.path.clone());
        } else {
            targets.files.extend(
                self.files
                    .keys()
                    .filter(|file| glob::at_or_below(file, &path))
                    .cloned(),
            );
            targets.units.extend(
                self.units
                    .keys()
                    .filter(|unit| glob::at_or_below(unit, &path))
                    .cloned(),
            );
        }
        if targets.files.is_empty() && targets.units.is_empty() {
            let on_disk = if path == "." {
                root.to_path_buf()
            } else {
                root.join(&path)
            };
            return Err(if std::fs::symlink_metadata(on_disk).is_ok() {
                Unresolved::NotIndexed(path)
            } else {
                Unresolved::Missing(path)
            });
        }
        for file in targets.files.iter().filter_map(|file| self.files.get(file)) {
            targets.dirs.insert(glob::parent(&file.path).to_owned());
            targets.units.extend(file.units.values().cloned());
            targets
                .workspaces
                .extend(file.workspaces.iter().map(|(kind, root)| IndexWorkspace {
                    root: root.clone(),
                    kind: kind.clone(),
                }));
            targets.inputs.extend(file.inputs.iter().cloned());
        }
        for unit in targets.units.iter().filter_map(|unit| self.units.get(unit)) {
            targets
                .workspaces
                .extend(unit.workspaces.iter().map(|(kind, root)| IndexWorkspace {
                    root: root.clone(),
                    kind: kind.clone(),
                }));
        }
        Ok(targets)
    }

    /// Every unit and input a walk from `from` reaches over edges of
    /// the `kinds`, the starting points left out unless an edge leads
    /// back to them. An input is named `input:<name>`.
    pub fn reach<'a>(
        &self,
        from: impl IntoIterator<Item = &'a str>,
        direction: Direction,
        kinds: &[EdgeKind],
    ) -> BTreeSet<String> {
        let mut reached = BTreeSet::new();
        let mut queue: Vec<String> = from.into_iter().map(str::to_owned).collect();
        while let Some(node) = queue.pop() {
            for next in self.neighbours(&node, direction, kinds) {
                if reached.insert(next.clone()) {
                    queue.push(next);
                }
            }
        }
        reached
    }

    /// [`Self::reach`] with the starting points included, and for each
    /// unit and input reached the chain that first reached it: the
    /// nodes from a starting point to it, each two joined by the kind of
    /// the edge between them. The walk is breadth first over sorted
    /// neighbours, so a chain is a shortest one and the same on every
    /// reading; a circle ends where it closes.
    pub fn reach_with_witness<'a>(
        &self,
        from: impl IntoIterator<Item = &'a str>,
        direction: Direction,
        kinds: &[EdgeKind],
    ) -> BTreeMap<String, Vec<String>> {
        let mut reached: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        let starts: BTreeSet<&str> = from.into_iter().collect();
        for start in starts {
            reached.insert(start.to_owned(), vec![start.to_owned()]);
            queue.push_back(start.to_owned());
        }
        while let Some(node) = queue.pop_front() {
            let chain = reached.get(&node).cloned().unwrap_or_default();
            let mut next: Vec<(String, EdgeKind)> = self.neighbours_by(&node, direction, kinds);
            next.sort_by(|left, right| left.0.cmp(&right.0));
            for (other, kind) in next {
                if reached.contains_key(&other) {
                    continue;
                }
                let mut witness = chain.clone();
                witness.push(kind.member().to_owned());
                witness.push(other.clone());
                reached.insert(other.clone(), witness);
                queue.push_back(other);
            }
        }
        reached
    }

    /// The units and inputs one edge of the `kinds` away from `node`.
    fn neighbours(&self, node: &str, direction: Direction, kinds: &[EdgeKind]) -> Vec<String> {
        self.neighbours_by(node, direction, kinds)
            .into_iter()
            .map(|(other, _)| other)
            .collect()
    }

    /// [`Self::neighbours`], each with the kind of the edge to it.
    fn neighbours_by(
        &self,
        node: &str,
        direction: Direction,
        kinds: &[EdgeKind],
    ) -> Vec<(String, EdgeKind)> {
        if let Some(unit) = self.units.get(node) {
            let edges = match direction {
                Direction::Dependencies => &unit.edges_out,
                Direction::Dependents => &unit.edges_in,
            };
            return edges
                .iter()
                .filter(|edge| kinds.contains(&edge.kind))
                .map(|edge| (edge.other.clone(), edge.kind))
                .collect();
        }
        // An input's edges are held by the units at their other end.
        self.units
            .values()
            .filter_map(|unit| {
                let edges = match direction {
                    Direction::Dependencies => &unit.edges_in,
                    Direction::Dependents => &unit.edges_out,
                };
                edges
                    .iter()
                    .find(|edge| edge.other == node && kinds.contains(&edge.kind))
                    .map(|edge| (unit.root.clone(), edge.kind))
            })
            .collect()
    }
}

/// `request`, read from the root-relative directory `cwd`, as a path
/// from the root: `.` for the root, no `.` or `..` segment otherwise.
/// `None` when it is absolute or leaves the root.
fn normalize(cwd: &str, request: &str) -> Option<String> {
    let mut segments: Vec<&str> = if cwd == "." {
        Vec::new()
    } else {
        cwd.split('/').collect()
    };
    for segment in Path::new(request).components() {
        match segment {
            Segment::Normal(name) => segments.push(name.to_str()?),
            Segment::CurDir => {}
            Segment::ParentDir => {
                segments.pop()?;
            }
            Segment::RootDir | Segment::Prefix(_) => return None,
        }
    }
    Some(if segments.is_empty() {
        ".".to_owned()
    } else {
        segments.join("/")
    })
}
