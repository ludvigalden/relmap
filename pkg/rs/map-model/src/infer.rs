//! Edges read from files: each component kind's manifest inferences,
//! and the literal bindings a topology input's stack declares. Only
//! declared structure is read; nothing is evaluated or run.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{InferMode, InferenceDef, Input};

use crate::classify::Classification;
use crate::graph::{Edge, Origin, edge_of};
use crate::identity::Identities;
use crate::identity::source::{json_of_jsonc, yaml};
use crate::{Catalog, Finding, Site, Tree, glob, hcl};

/// Every unit by the identifiers it is known by, per dimension.
struct Names {
    by: BTreeMap<(String, String), BTreeSet<String>>,
}

impl Names {
    fn new(identities: &Identities) -> Self {
        let mut by: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        for (path, unit) in identities.units() {
            for claim in &unit.claims {
                for id in claim.id.iter().chain(&unit.declared) {
                    by.entry((claim.dimension.clone(), id.clone()))
                        .or_default()
                        .insert(path.to_owned());
                }
            }
        }
        Self { by }
    }

    fn find(&self, dimension: &str, name: &str) -> impl Iterator<Item = &String> {
        self.by
            .get(&(dimension.to_owned(), name.to_owned()))
            .into_iter()
            .flatten()
    }
}

/// A dependency a component's manifest names that no unit of the map
/// is known by: a registry package, a module, a crate.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Unmapped {
    /// The component whose manifest names it.
    pub(crate) unit: String,
    /// The name as the manifest writes it.
    pub(crate) name: String,
    /// The kind of edge the inference would have made, as spelled.
    pub(crate) kind: &'static str,
}

/// The edges each component's kinds infer from its manifests. A name a
/// manifest lists is a unit known by that name in the kind's dimension;
/// a path it lists is the component holding the path. A name no unit
/// is known by is outside the map and makes no edge; it is kept in
/// `unmapped`, for the rules that judge such dependencies.
pub(crate) fn manifests(
    catalog: &Catalog,
    tree: &Tree,
    classified: &Classification,
    identities: &Identities,
    unmapped: &mut Vec<Unmapped>,
    findings: &mut Vec<Finding>,
) -> Vec<Edge> {
    let names = Names::new(identities);
    let sources = Sources::new(catalog, tree, classified);
    let mut edges = Vec::new();
    for (path, component) in classified.components() {
        for kind in component.kinds() {
            let Some(decl) = catalog.kinds.get(kind) else {
                continue;
            };
            for inference in &decl.infers {
                let Some(edge_kind) = inference.kind else {
                    continue;
                };
                let written = match inference.mode {
                    InferMode::Paths => strings(inference, path, tree, findings),
                    InferMode::TerraformModules => sources.modules(path, findings),
                    _ => continue,
                };
                let origin = Origin::Manifest(kind.to_owned());
                for target in local_targets(path, &written, tree) {
                    if let Some(dependency) = holder(classified, &target)
                        && dependency != *path
                    {
                        edges.push(edge_of(path, &dependency, edge_kind, origin.clone()));
                    }
                }
            }
            let dimension = catalog.dimension(kind);
            for inference in decl.infers.iter().filter(|i| i.mode == InferMode::Manifest) {
                let Some(edge_kind) = inference.kind else {
                    continue;
                };
                let origin = Origin::Manifest(kind.to_owned());
                for target in read(&inference.operands, path, tree, findings) {
                    let dependencies: Vec<String> = match target {
                        Target::Name(name) => {
                            let found: Vec<String> =
                                names.find(&dimension, &name).cloned().collect();
                            if found.is_empty() {
                                unmapped.push(Unmapped {
                                    unit: path.to_owned(),
                                    name,
                                    kind: edge_kind.member(),
                                });
                            }
                            found
                        }
                        Target::Path(at) => holder(classified, &at).into_iter().collect(),
                    };
                    for dependency in dependencies {
                        edges.push(edge_of(path, &dependency, edge_kind, origin.clone()));
                    }
                }
            }
        }
    }
    edges
}

/// A dependency a manifest takes from a path that leaves the
/// repository.
pub(crate) struct Outside {
    /// The manifest, from the repository root.
    pub(crate) manifest: String,
    /// Where the dependency lies, from the repository root: it starts
    /// with `..`.
    pub(crate) path: String,
}

/// Every dependency the manifests of the components take from a path
/// that leaves the repository, by manifest and path, each once: the
/// `path` of an entry of a dependency table a TOML inference reads
/// (`name = { path = "…" }` or `[dependencies.NAME]`), and the path a
/// `replace … => PATH` directive gives in a file a `line` inference
/// reads (a `go.mod`). Such a path is never an edge: it ends at no unit
/// of this map. A manifest that cannot be read is reported where its
/// edges are read, and yields nothing here.
pub(crate) fn outside(catalog: &Catalog, tree: &Tree, classified: &Classification) -> Vec<Outside> {
    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    let sources = Sources::new(catalog, tree, classified);
    for (at, component) in classified.components() {
        for kind in component.kinds() {
            let Some(decl) = catalog.kinds.get(kind) else {
                continue;
            };
            for inference in &decl.infers {
                let by_file: Vec<(String, Vec<String>)> = match inference.mode {
                    InferMode::Paths => {
                        let Some(file) = inference.operands.get(1) else {
                            continue;
                        };
                        let written = strings(inference, at, tree, &mut Vec::new());
                        vec![(glob::join(at, file), written)]
                    }
                    InferMode::TerraformModules => sources.modules_by_file(at),
                    _ => continue,
                };
                for (manifest, written) in by_file {
                    for path in written.iter().filter(|written| local(written)) {
                        if let Some(path) = crate::repository::leaving(at, path) {
                            found.insert((manifest.clone(), path));
                        }
                    }
                }
            }
            for inference in decl.infers.iter().filter(|i| i.mode == InferMode::Manifest) {
                let [method, file, query, ..] = inference.operands.as_slice() else {
                    continue;
                };
                let manifest = glob::join(at, file);
                if !tree.has(&manifest) {
                    continue;
                }
                let Ok(text) = tree.text(&manifest) else {
                    continue;
                };
                let paths = match method.as_str() {
                    "line" => replacements(&text),
                    "toml" => table_paths(&text, query),
                    _ => Vec::new(),
                };
                for path in paths {
                    if let Some(path) = crate::repository::leaving(at, &path) {
                        found.insert((manifest.clone(), path));
                    }
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(manifest, path)| Outside { manifest, path })
        .collect()
}

/// The `path` of every entry of the table a query (`dependencies.*`)
/// selects: an inline table and a `[dependencies.NAME]` table read
/// alike.
fn table_paths(text: &str, query: &str) -> Vec<String> {
    let Ok(table) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let mut selected = &table;
    for segment in query.split('.').filter(|segment| *segment != "*") {
        match selected.get(segment).and_then(toml::Value::as_table) {
            Some(next) => selected = next,
            None => return Vec::new(),
        }
    }
    selected
        .values()
        .filter_map(|entry| entry.get("path")?.as_str())
        .map(str::to_owned)
        .collect()
}

/// The directories `go.mod` `replace` directives name after `=>`,
/// single-line or in a `replace ( … )` block: `./…`, `../…` or absolute.
/// A replacement by a module at a version names no path.
fn replacements(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or_default().trim();
        let entry = if in_block {
            if line.starts_with(')') {
                in_block = false;
                continue;
            }
            line
        } else {
            let Some(rest) = line.strip_prefix("replace") else {
                continue;
            };
            if !rest.starts_with([' ', '\t', '(']) {
                continue;
            }
            let rest = rest.trim();
            if rest.starts_with('(') {
                in_block = true;
                continue;
            }
            rest
        };
        let Some((_, target)) = entry.split_once("=>") else {
            continue;
        };
        let Some(word) = target.split_whitespace().next() else {
            continue;
        };
        let word = word.trim_matches('"');
        if word.starts_with("./")
            || word.starts_with("../")
            || word == ".."
            || word.starts_with('/')
        {
            found.push(word.to_owned());
        }
    }
    found
}

/// The strings a `paths` inference (`method file pointer`) selects in
/// the manifest at `at`, as written: `*` is each item of a list or
/// value of an object; a `prefix` keeps the strings past it.
fn strings(
    inference: &map_kdl::types::Inference,
    at: &str,
    tree: &Tree,
    findings: &mut Vec<Finding>,
) -> Vec<String> {
    let [method, file, query, ..] = inference.operands.as_slice() else {
        return Vec::new();
    };
    let path = glob::join(at, file);
    if !tree.has(&path) {
        return Vec::new();
    }
    let Some(value) = document(method, &path, tree, findings) else {
        return Vec::new();
    };
    let segments: Vec<&str> = match method.as_str() {
        "toml" => query.split('.').collect(),
        _ => pointer(query),
    };
    let mut selected = vec![&value];
    for segment in segments {
        selected = selected
            .into_iter()
            .flat_map(|value| -> Vec<&serde_json::Value> {
                match (segment, value) {
                    ("*", serde_json::Value::Array(items)) => items.iter().collect(),
                    ("*", serde_json::Value::Object(members)) => members.values().collect(),
                    (key, serde_json::Value::Array(items)) => key
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| items.get(index))
                        .into_iter()
                        .collect(),
                    (key, value) => value.get(key).into_iter().collect(),
                }
            })
            .collect();
    }
    let mut found = Vec::new();
    for value in selected {
        let texts: Vec<&str> = match value {
            serde_json::Value::String(text) => vec![text.as_str()],
            serde_json::Value::Array(items) => {
                items.iter().filter_map(serde_json::Value::as_str).collect()
            }
            serde_json::Value::Object(members) => members
                .values()
                .filter_map(serde_json::Value::as_str)
                .collect(),
            _ => Vec::new(),
        };
        for text in texts {
            let text = match inference.prefix.as_deref() {
                Some(prefix) => match text.strip_prefix(prefix) {
                    Some(rest) => rest,
                    None => continue,
                },
                None => text,
            };
            found.push(text.to_owned());
        }
    }
    found
}

/// The document of a manifest a `paths` inference reads, as JSON; a
/// manifest that does not parse is reported and yields none.
fn document(
    method: &str,
    path: &str,
    tree: &Tree,
    findings: &mut Vec<Finding>,
) -> Option<serde_json::Value> {
    let mut unreadable = |why: String| {
        findings.push(Finding::new(
            &diagnostics::UNREADABLE_MANIFEST,
            format!("{path} cannot be read for its dependencies: {why}"),
            Site::new(path.to_owned(), None),
        ));
        None
    };
    let text = match tree.text(path) {
        Ok(text) => text,
        Err(error) => return unreadable(error.to_string()),
    };
    match method {
        "toml" => match text.parse::<toml::Table>() {
            Ok(table) => Some(serde_json::to_value(table).unwrap_or_default()),
            Err(error) => unreadable(error.message().to_owned()),
        },
        "json" => match serde_json::from_str(&json_of_jsonc(&text)) {
            Ok(value) => Some(value),
            Err(error) => unreadable(error.to_string()),
        },
        "yaml" => match yaml(&text) {
            Ok(value) => Some(value),
            Err(why) => unreadable(why),
        },
        _ => None,
    }
}

/// Whether a path as written is a local one: relative, and no URL. A
/// remote reference (`https://…`, `git::…`, `github.com/org/repo//dir`)
/// is no path of the repository.
fn local(written: &str) -> bool {
    !written.is_empty()
        && !written.contains("://")
        && !written.contains("::")
        && !written.contains("//")
        && !written.contains('?')
        && !written.starts_with('/')
        && !written.starts_with('\\')
}

/// The local paths among `written`, each read from the directory `at`
/// as a path from the root, kept where the tree holds a file at or
/// below it: a path that leaves the repository or names nothing here is
/// no target.
fn local_targets(at: &str, written: &[String], tree: &Tree) -> Vec<String> {
    let mut found: Vec<String> = written
        .iter()
        .filter(|written| local(written))
        .filter_map(|written| normalize(at, written))
        .filter(|path| tree.holds(path))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The module blocks of the Terraform and OpenTofu files of each
/// component directory, read once where a kind reads module sources: a
/// module is the files of one directory, never those below it.
struct Sources {
    by_dir: BTreeMap<String, Vec<SourceFile>>,
}

/// One file's module blocks, or why it could not be read.
struct SourceFile {
    path: String,
    read: Result<Vec<hcl::Module>, Finding>,
}

impl Sources {
    fn new(catalog: &Catalog, tree: &Tree, classified: &Classification) -> Self {
        let reads = classified.components().any(|(_, component)| {
            component.kinds().any(|kind| {
                catalog.kinds.get(kind).is_some_and(|decl| {
                    decl.infers
                        .iter()
                        .any(|inference| inference.mode == InferMode::TerraformModules)
                })
            })
        });
        let mut by_dir: BTreeMap<String, Vec<SourceFile>> = BTreeMap::new();
        if reads {
            for path in tree.files() {
                if !(path.ends_with(".tf") || path.ends_with(".tofu")) {
                    continue;
                }
                let read = match tree.text(path) {
                    Ok(text) => hcl_text(path, &text).map(|body| hcl::modules(&body, &text)),
                    Err(error) => Err(Finding::new(
                        &diagnostics::UNREADABLE_MANIFEST,
                        format!("{path} cannot be read for its module sources: {error}"),
                        Site::new(path.to_owned(), None),
                    )),
                };
                by_dir
                    .entry(glob::parent(path).to_owned())
                    .or_default()
                    .push(SourceFile {
                        path: path.to_owned(),
                        read,
                    });
            }
        }
        Self { by_dir }
    }

    /// The literal module sources each file of the directory `at` writes,
    /// by file; a file that cannot be read yields none here.
    fn modules_by_file(&self, at: &str) -> Vec<(String, Vec<String>)> {
        self.by_dir
            .get(at)
            .into_iter()
            .flatten()
            .filter_map(|file| {
                let modules = file.read.as_ref().ok()?;
                Some((
                    file.path.clone(),
                    modules
                        .iter()
                        .filter_map(|module| module.source.clone())
                        .collect(),
                ))
            })
            .collect()
    }

    /// Every literal module source the files of the directory `at`
    /// write. A file that cannot be read or parsed, and a source an
    /// expression gives, is reported.
    fn modules(&self, at: &str, findings: &mut Vec<Finding>) -> Vec<String> {
        let mut found = Vec::new();
        for file in self.by_dir.get(at).into_iter().flatten() {
            match &file.read {
                Ok(modules) => {
                    for module in modules {
                        match &module.source {
                            Some(source) => found.push(source.clone()),
                            None => findings.push(Finding::new(
                                &diagnostics::MODULE_SOURCE_NOT_LITERAL,
                                format!(
                                    "module {} in {} takes its source from an expression, which terraform init refuses; write the source as a literal string",
                                    module.name, file.path
                                ),
                                Site::new(file.path.clone(), module.at),
                            )),
                        }
                    }
                }
                Err(finding) => findings.push(finding.clone()),
            }
        }
        found
    }
}

/// A Terraform or OpenTofu file parsed; one that does not parse is the
/// finding that says so, at its position.
fn hcl_text(path: &str, text: &str) -> Result<hcl_edit::structure::Body, Finding> {
    hcl::parse(text).map_err(|unparsable| {
        Finding::new(
            &diagnostics::UNPARSABLE_HCL,
            format!(
                "{path} does not parse as HCL, so no edge is read from it: {}",
                unparsable.why
            ),
            Site::new(path.to_owned(), Some(unparsable.at)),
        )
    })
}

/// What one manifest entry names: a unit by its identifier, or a path.
enum Target {
    Name(String),
    Path(String),
}

/// Every target an inference (`method file query`) selects in the
/// manifest of the component at `at`: a table's keys, a list's names, a
/// string as a path from `at`, or each `line` directive's module.
fn read(operands: &[String], at: &str, tree: &Tree, findings: &mut Vec<Finding>) -> Vec<Target> {
    let [method, file, query, ..] = operands else {
        return Vec::new();
    };
    let path = glob::join(at, file);
    if !tree.has(&path) {
        return Vec::new();
    }
    let mut unreadable = |why: String| {
        findings.push(Finding::new(
            &diagnostics::UNREADABLE_MANIFEST,
            format!("{path} cannot be read for its dependencies: {why}"),
            Site::new(path.clone(), None),
        ));
        Vec::new()
    };
    let text = match tree.text(&path) {
        Ok(text) => text,
        Err(error) => return unreadable(error.to_string()),
    };
    let (value, segments): (serde_json::Value, Vec<&str>) = match method.as_str() {
        "line" => return directives(&text, query),
        "toml" => match text.parse::<toml::Table>() {
            Ok(table) => (
                serde_json::to_value(table).unwrap_or_default(),
                query.split('.').collect(),
            ),
            Err(error) => return unreadable(error.message().to_owned()),
        },
        "json" => match serde_json::from_str(&json_of_jsonc(&text)) {
            Ok(value) => (value, pointer(query)),
            Err(error) => return unreadable(error.to_string()),
        },
        "yaml" => match yaml(&text) {
            Ok(value) => (value, pointer(query)),
            Err(why) => return unreadable(why),
        },
        _ => return Vec::new(),
    };
    let segments = match segments.split_last() {
        Some((&"*", rest)) => rest.to_vec(),
        _ => segments,
    };
    let mut selected = &value;
    for segment in segments {
        match selected.get(segment) {
            Some(next) => selected = next,
            None => return Vec::new(),
        }
    }
    match selected {
        serde_json::Value::Object(members) => members.keys().cloned().map(Target::Name).collect(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(|name| Target::Name(name.to_owned())))
            .collect(),
        serde_json::Value::String(relative) => normalize(at, relative)
            .map(Target::Path)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn pointer(query: &str) -> Vec<&str> {
    query
        .strip_prefix('/')
        .unwrap_or(query)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// The first word of each `directive` line, or of each line of a
/// `directive ( … )` block: the modules a `go.mod` requires.
fn directives(text: &str, directive: &str) -> Vec<Target> {
    let mut found = Vec::new();
    let mut in_block = false;
    for line in text.lines().map(str::trim) {
        if in_block {
            if line.starts_with(')') {
                in_block = false;
            } else if let Some(word) = line.split_whitespace().next() {
                found.push(Target::Name(word.to_owned()));
            }
            continue;
        }
        let Some(rest) = line.strip_prefix(directive) else {
            continue;
        };
        let rest = rest.trim();
        if rest.starts_with('(') {
            in_block = true;
        } else if let Some(word) = rest.split_whitespace().next() {
            found.push(Target::Name(word.to_owned()));
        }
    }
    found
}

/// `relative`, read from the directory `at`, as a root-relative path;
/// `None` when it leaves the repository.
fn normalize(at: &str, relative: &str) -> Option<String> {
    let mut segments: Vec<&str> = if at == "." {
        Vec::new()
    } else {
        at.split('/').collect()
    };
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(if segments.is_empty() {
        ".".to_owned()
    } else {
        segments.join("/")
    })
}

/// The deepest component at or above `path`.
fn holder(classified: &Classification, path: &str) -> Option<String> {
    classified
        .components()
        .map(|(at, _)| at)
        .filter(|at| glob::at_or_below(path, at))
        .max_by_key(|at| glob::depth(at))
        .map(str::to_owned)
}

/// The edges a topology input's stack files declare through the named
/// inference: a binding naming a worker in its kind's `target`
/// (`service` by default) is an edge of that kind. A worker is known by
/// any id of its unit, the declared one included, and by each alias the
/// map declares for it.
pub(crate) fn bindings(
    input: &Input,
    definition: &InferenceDef,
    tree: &Tree,
    identities: &Identities,
    findings: &mut Vec<Finding>,
) -> Vec<Edge> {
    let mut by_id: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (path, unit) in identities.units() {
        for name in unit.names() {
            by_id.entry(name).or_default().insert(path);
        }
    }
    let files: Vec<&str> = tree
        .files()
        .filter(|path| {
            input.globs.iter().any(|glob| {
                let anchor = glob.in_dir.as_ref().map_or(".", |dir| dir.as_str());
                glob.patterns
                    .iter()
                    .any(|pattern| glob::file(pattern, anchor, path))
            }) || input
                .paths
                .iter()
                .any(|root| glob::at_or_below(path, root.as_str()))
        })
        .collect();
    let origin = Origin::Input(input.name.as_str().to_owned());
    let mut edges = Vec::new();
    for file in files {
        let text = match tree.text(file) {
            Ok(text) => text,
            Err(error) => {
                findings.push(Finding::new(
                    &diagnostics::UNREADABLE_MANIFEST,
                    format!("{file} cannot be read for its bindings: {error}"),
                    Site::new(file.to_owned(), None),
                ));
                continue;
            }
        };
        let body = match hcl_text(file, &text) {
            Ok(body) => body,
            Err(finding) => {
                findings.push(finding);
                continue;
            }
        };
        for binding in hcl::bindings(&body) {
            let Some(declared) = definition.bindings.get(&binding.kind) else {
                continue;
            };
            let target = declared.target.as_deref().unwrap_or("service");
            let (Some(caller), Some(callee)) = (&binding.caller, binding.attributes.get(target))
            else {
                continue;
            };
            for consumer in by_id.get(caller.as_str()).into_iter().flatten() {
                for dependency in by_id.get(callee.as_str()).into_iter().flatten() {
                    let mut edge = edge_of(consumer, dependency, declared.kind, origin.clone());
                    edge.origins.insert(Origin::Binding(binding.kind.clone()));
                    edge.ordering = declared.ordering;
                    edges.push(edge);
                }
            }
        }
    }
    edges.sort_by(|a, b| {
        (&a.consumer, &a.dependency, a.kind.member()).cmp(&(
            &b.consumer,
            &b.dependency,
            b.kind.member(),
        ))
    });
    edges
}
