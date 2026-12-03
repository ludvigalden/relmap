//! The map's index as the engine sees it: files with their class, tags
//! and units, units with their kinds and edges, workspaces, and what
//! exists on disk beside them.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use map_kdl::types::ExtractMethod;

use crate::glob::{join, under};
use crate::index::{Edge, FileEntry, Index, Unit, Workspace, workspace_of};
use crate::model::VarRead;

/// A read-only view of a map's index for one repository root.
#[derive(Clone, Debug)]
pub struct MapIndex<'a> {
    index: Cow<'a, map_model::Index>,
    root: PathBuf,
    files: Vec<FileEntry>,
    units: Vec<Unit>,
    workspaces: Vec<Workspace>,
    edges: Vec<Edge>,
}

fn depth(root: &str) -> usize {
    if root == "." {
        0
    } else {
        root.split('/').count()
    }
}

/// The tag every file of an area declared `role=fixture` carries in
/// the engine's view, whatever its class says.
pub const FIXTURE_TAG: &str = "fixture";

impl<'a> MapIndex<'a> {
    /// The view of `index`, whose paths are read under `root`.
    pub fn new(index: &'a map_model::Index, root: &Path) -> Self {
        Self::of(Cow::Borrowed(index), root)
    }

    /// The view of an index it keeps: one read again after the run
    /// changed the tree.
    pub fn owned(index: map_model::Index, root: &Path) -> MapIndex<'static> {
        MapIndex::of(Cow::Owned(index), root)
    }

    fn of(index: Cow<'a, map_model::Index>, root: &Path) -> Self {
        let files = index
            .files()
            .map(|file| {
                let mut units: Vec<String> = file.units.values().cloned().collect();
                units.sort_by(|left, right| {
                    depth(right).cmp(&depth(left)).then_with(|| left.cmp(right))
                });
                units.dedup();
                let mut tags: Vec<String> = file.tags.iter().cloned().collect();
                // A file of an area declared as fixture data carries the
                // fixture tag, so an action can leave such data as it is.
                if file.fixture && !tags.iter().any(|tag| tag == FIXTURE_TAG) {
                    tags.push(FIXTURE_TAG.to_owned());
                }
                FileEntry {
                    path: file.path.clone(),
                    class: file.class.clone(),
                    tags,
                    units,
                    schema: file.schema.clone(),
                }
            })
            .collect();
        let units = index
            .units()
            .map(|unit| Unit {
                root: unit.root.clone(),
                id: unit.id.clone().unwrap_or_else(|| unit.root.clone()),
                ids: unit.ids.clone(),
                kinds: unit.kinds.iter().cloned().collect(),
                tags: unit.tags.iter().cloned().collect(),
            })
            .collect();
        let mut by_root: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for workspace in index.workspaces() {
            by_root
                .entry(workspace.root.as_str())
                .or_default()
                .push(workspace.kind.clone());
        }
        let workspaces = by_root
            .into_iter()
            .map(|(root, kinds)| Workspace {
                root: root.to_owned(),
                kinds,
            })
            .collect();
        let edges = index
            .units()
            .flat_map(|unit| {
                unit.edges_out.iter().map(|edge| Edge {
                    from: unit.root.clone(),
                    to: edge.other.clone(),
                    kind: edge.kind.member().to_owned(),
                })
            })
            .collect();
        Self {
            index,
            root: root.to_path_buf(),
            files,
            units,
            workspaces,
            edges,
        }
    }

    fn on_disk(&self, path: &str) -> PathBuf {
        if path == "." {
            self.root.clone()
        } else {
            self.root.join(path)
        }
    }

    fn read(
        &self,
        method: ExtractMethod,
        dir: &str,
        file: &str,
        key: &str,
        capture: Option<&str>,
    ) -> Option<String> {
        let text = std::fs::read_to_string(self.on_disk(&join(dir, file))).ok()?;
        // A pointer with `*` may select several values: the variable
        // holds them all.
        let found = map_model::extract(method, &text, key, capture).ok()?;
        if found.is_empty() {
            return None;
        }
        Some(found.join(&crate::plan::MANY.to_string()))
    }
}

fn method(format: &str) -> Option<ExtractMethod> {
    match format {
        "toml" => Some(ExtractMethod::Toml),
        "json" => Some(ExtractMethod::Json),
        "yaml" => Some(ExtractMethod::Yaml),
        "line" => Some(ExtractMethod::Line),
        _ => None,
    }
}

impl Index for MapIndex<'_> {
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
        self.index.file(path).is_some()
            || std::fs::symlink_metadata(self.on_disk(path)).is_ok_and(|found| !found.is_dir())
    }

    fn is_dir(&self, path: &str) -> bool {
        path == "."
            || self.index.dir(path).is_some()
            || std::fs::symlink_metadata(self.on_disk(path)).is_ok_and(|found| found.is_dir())
    }

    fn in_area(&self, path: &str) -> bool {
        self.index.in_area(path) || self.index.areas().any(|(area, _)| under(area, path))
    }

    fn inputs_at(&self, path: &str) -> Vec<String> {
        self.index
            .inputs()
            .filter(|input| input.files.iter().any(|file| under(file, path)))
            .map(|input| format!("input:{}", input.name))
            .collect()
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.on_disk(path)).ok()
    }

    fn read_var(&self, read: &VarRead, dir: &str) -> Option<String> {
        if read.format != "inherit" {
            // A line expression without `capture` takes its `value`
            // group where it has one, else the whole match.
            let capture = read.capture.as_deref().or_else(|| {
                (read.format == "line" && read.key.contains("(?<value>")).then_some("value")
            });
            return self.read(method(&read.format)?, dir, &read.file, &read.key, capture);
        }
        // The key as the workspace's manifest holds it: under the key
        // itself, or under `workspace`, where a manifest keeps what its
        // members inherit.
        let method = method(read.via.as_deref()?)?;
        let workspace = workspace_of(self, dir, None)?;
        let nested = match method {
            ExtractMethod::Toml => format!("workspace.{}", read.key),
            _ => format!("/workspace/{}", read.key.trim_start_matches('/')),
        };
        [nested, read.key.clone()]
            .iter()
            .find_map(|key| self.read(method, &workspace.root, &read.file, key, None))
    }
}
