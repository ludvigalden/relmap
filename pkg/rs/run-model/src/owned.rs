//! Owned files as the map declares them: each `file` with every
//! `configure` laid over it, the `style` in effect, the conditions that
//! put a file in effect, the instances an `each` file has, and what one
//! instance renders to. What a file is compared with and how it is
//! written is the caller's; nothing here writes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use file_model::placeholder::{self, Resolve};
use file_model::{Body, Edit, Format, Value};
use map_model::{Finding, Site};
use map_proc::types::{self as read, FileEachLevel};

use crate::declared::{Declarations, Layer, State};
use crate::index::Index;
use crate::model::Var;

/// The operations of one layer of a file.
#[derive(Clone, Debug)]
pub struct FileLayer {
    /// `None` for the declaration itself, which comes first.
    pub layer: Option<Layer>,
    pub site: Site,
    pub edits: Vec<Edit>,
    /// `configure … { unit "ROOT" { … } }`: the operations apply only to
    /// the file of the unit or workspace at this root.
    pub unit: Option<String>,
}

impl FileLayer {
    /// Whether the operations apply to the instance at `root`.
    pub fn applies(&self, root: &str) -> bool {
        self.unit.as_deref().is_none_or(|unit| unit == root)
    }
}

/// A root as a `unit` block names it, as an instance's root reads: from
/// the repository root, without `./` or a trailing `/`, `.` for the root.
pub fn unit_root(root: &str) -> String {
    let trimmed = root.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_prefix("./").unwrap_or(trimmed);
    if trimmed.is_empty() || trimmed == "." {
        ".".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// One file per unit or workspace of the kinds named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Each {
    pub workspaces: bool,
    pub kinds: Vec<String>,
}

/// A file with every `configure` that names it laid over it.
#[derive(Clone, Debug)]
pub struct EffectiveFile {
    /// `NS.NAME`.
    pub name: String,
    pub format: Format,
    pub about: Option<String>,
    /// Alternatives in the order the tool reads them.
    pub paths: Vec<String>,
    pub each: Option<Each>,
    /// The tool or action the file configures.
    pub configures: Option<String>,
    pub commit: bool,
    pub header: Option<String>,
    pub when: Vec<String>,
    pub vars: Vec<Var>,
    /// The declaration's operations, then each configure's, lowest
    /// layer first.
    pub layers: Vec<FileLayer>,
    pub state: State,
    /// The map adopts the file: relmap writes it when it is not current.
    pub adopted: bool,
    pub site: Site,
    /// The roots a `unit` block declares `absent`: no file is written,
    /// or checked, there.
    pub absent: BTreeSet<String>,
    /// Every root a `unit` block names, with where: what vet checks.
    pub unit_roots: Vec<(String, Site)>,
}

impl EffectiveFile {
    /// Every operation that applies to every instance, in the order they
    /// apply.
    pub fn edits(&self) -> Vec<Edit> {
        self.layers
            .iter()
            .filter(|layer| layer.unit.is_none())
            .flat_map(|layer| layer.edits.iter().cloned())
            .collect()
    }
}

/// The format a declaration names.
pub fn format_of(format: read::FileFormat) -> Format {
    match format {
        read::FileFormat::Json => Format::Json,
        read::FileFormat::Jsonc => Format::Jsonc,
        read::FileFormat::Toml => Format::Toml,
        read::FileFormat::Yaml => Format::Yaml,
        read::FileFormat::Ini => Format::Ini,
        read::FileFormat::Editorconfig => Format::Editorconfig,
        read::FileFormat::Lines => Format::Lines,
        read::FileFormat::Text => Format::Text,
        read::FileFormat::Gitignore => Format::Gitignore,
        read::FileFormat::Gitattributes => Format::Gitattributes,
    }
}

/// A KDL scalar as a value of a structured file.
pub fn value_of(value: &map_proc::Value) -> Value {
    match value {
        map_proc::Value::Null => Value::Null,
        map_proc::Value::Bool(flag) => Value::Bool(*flag),
        map_proc::Value::Number(text) => {
            let plain = text.replace('_', "");
            if let Ok(number) = plain.parse::<i64>() {
                Value::Integer(number)
            } else if let Ok(number) = plain.parse::<f64>() {
                Value::Float(number)
            } else {
                Value::String(text.clone())
            }
        }
        map_proc::Value::String(text) => Value::String(text.clone()),
        map_proc::Value::List(items) => Value::Array(items.iter().map(value_of).collect()),
        other => Value::String(format!("{other:?}")),
    }
}

/// An operation as written.
pub fn edit_of(edit: &read::FileEdit) -> Vec<Edit> {
    // Elements written in the file's format follow those given as
    // values, in one operation each.
    let with_items = |values: Edit, items: Edit, any_items: bool| {
        if any_items {
            vec![values, items]
        } else {
            vec![values]
        }
    };
    vec![match edit {
        read::FileEdit::Content(content) => Edit::Content(content.text.clone()),
        read::FileEdit::Merge(merge) => Edit::Merge(merge.fragment.clone()),
        read::FileEdit::Set(set) => {
            Edit::Set(set.pointer.as_str().to_owned(), value_of(&set.value))
        }
        read::FileEdit::Delete(delete) => Edit::Delete(delete.pointer.as_str().to_owned()),
        read::FileEdit::Append(append) => {
            let pointer = append.pointer.as_str().to_owned();
            return with_items(
                Edit::Append(
                    pointer.clone(),
                    append.values.iter().map(value_of).collect(),
                ),
                Edit::AppendItems(pointer, append.items.clone()),
                !append.items.is_empty(),
            );
        }
        read::FileEdit::Remove(remove) => {
            let pointer = remove.pointer.as_str().to_owned();
            return with_items(
                Edit::Remove(
                    pointer.clone(),
                    remove.values.iter().map(value_of).collect(),
                ),
                Edit::RemoveItems(pointer, remove.items.clone()),
                !remove.items.is_empty(),
            );
        }
        read::FileEdit::Lines(lines) => Edit::Lines(lines.lines.clone()),
        read::FileEdit::DropLines(lines) => Edit::DropLines(lines.lines.clone()),
    }]
}

impl Declarations {
    /// The owned file `NS.NAME` with every `configure` of it laid over
    /// it, lowest layer first: `var` replaces the declaration's
    /// variables by name, `commit` and `header` replace, and the
    /// operations come after the declaration's.
    pub fn file(&self, name: &str) -> Option<EffectiveFile> {
        let declared = self.declared_file(name)?;
        let file = &declared.value;
        let mut vars: BTreeMap<String, Var> = file
            .vars
            .iter()
            .map(|(key, var)| {
                (
                    key.as_str().to_owned(),
                    crate::convert::var(key.as_str(), var),
                )
            })
            .collect();
        let mut effective = EffectiveFile {
            name: name.to_owned(),
            format: format_of(file.format),
            about: file.about.as_ref().map(|about| about.as_str().to_owned()),
            paths: file.paths.clone(),
            each: file.each.as_ref().map(|each| Each {
                workspaces: each.level == FileEachLevel::Workspaces,
                kinds: each
                    .kinds
                    .iter()
                    .map(|kind| kind.written().to_owned())
                    .collect(),
            }),
            configures: file.r#for.as_ref().map(|target| target.as_str().to_owned()),
            commit: file.commit.unwrap_or(true),
            header: file
                .header
                .as_ref()
                .map(|header| header.as_str().to_owned()),
            when: file
                .when
                .iter()
                .map(|when| when.as_str().to_owned())
                .collect(),
            vars: Vec::new(),
            layers: vec![FileLayer {
                layer: None,
                site: declared.site.clone(),
                edits: file.edits.iter().flat_map(edit_of).collect(),
                unit: None,
            }],
            state: self.file_state(name).unwrap_or(State::On),
            adopted: self.adopted().any(|adopt| adopt.value == name),
            site: declared.site.clone(),
            absent: BTreeSet::new(),
            unit_roots: Vec::new(),
        };
        // Whether the file is committed is the committed layers' say; a
        // `map.local/` layer changes only a file they leave uncommitted
        // (another is reported when the map is vetted, and left out).
        for (layer, configure) in self.configures() {
            if layer != Layer::Local
                && configure.value.target.as_str() == name
                && let Some(commit) = configure.value.commit
            {
                effective.commit = commit;
            }
        }
        let committed = effective.commit;
        for (layer, configure) in self.configures() {
            let value = &configure.value;
            if value.target.as_str() != name || layer == Layer::Local && committed {
                continue;
            }
            if let Some(commit) = value.commit {
                effective.commit = commit;
            }
            if let Some(header) = &value.header {
                effective.header = Some(header.as_str().to_owned());
            }
            for (key, var) in value.vars.iter().flatten() {
                vars.insert(
                    key.as_str().to_owned(),
                    crate::convert::var(key.as_str(), var),
                );
            }
            effective.layers.push(FileLayer {
                layer: Some(layer),
                site: configure.site.clone(),
                edits: value.edits.iter().flat_map(edit_of).collect(),
                unit: None,
            });
            // A configure's `unit` blocks apply after its own operations,
            // each to the units it names alone.
            for unit in &value.units {
                let edits: Vec<Edit> = unit.edits.iter().flat_map(edit_of).collect();
                for root in &unit.roots {
                    let root = unit_root(root);
                    effective
                        .unit_roots
                        .push((root.clone(), configure.site.clone()));
                    match unit.absent {
                        Some(true) => {
                            effective.absent.insert(root.clone());
                        }
                        Some(false) => {
                            effective.absent.remove(&root);
                        }
                        None => {}
                    }
                    if !edits.is_empty() {
                        effective.layers.push(FileLayer {
                            layer: Some(layer),
                            site: configure.site.clone(),
                            edits: edits.clone(),
                            unit: Some(root),
                        });
                    }
                }
            }
        }
        effective.vars = vars.into_values().collect();
        Some(effective)
    }
}

// ---- style ----------------------------------------------------------------

/// The names a `style` sets, as `{style.NAME}` spells them.
pub const STYLE_NAMES: &[&str] = &[
    "indent-style",
    "indent-width",
    "line-width",
    "end-of-line",
    "final-newline",
    "trim-whitespace",
    "quote",
];

/// The style in effect: the default values and each class's own, every
/// layer's `style` laid over the one below field by field.
#[derive(Clone, Debug, Default)]
pub struct StyleTable {
    pub default: BTreeMap<String, String>,
    pub classes: BTreeMap<String, BTreeMap<String, String>>,
    /// The map itself declares a `style`.
    pub declared_by_map: bool,
}

impl StyleTable {
    /// `{style.NAME}`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.default.get(name).map(String::as_str)
    }

    /// `{style.CLASS.NAME}`: the class's own value, else the default.
    pub fn class(&self, class: &str, name: &str) -> Option<&str> {
        self.classes
            .get(class)
            .and_then(|values| values.get(name))
            .map(String::as_str)
            .or_else(|| self.get(name))
    }

    /// The classes whose style differs from the default, each with the
    /// values that differ.
    pub fn differing(&self) -> Vec<(&str, BTreeMap<&str, &str>)> {
        self.classes
            .iter()
            .filter_map(|(class, values)| {
                let differs: BTreeMap<&str, &str> = values
                    .iter()
                    .filter(|(name, value)| self.get(name) != Some(value.as_str()))
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                (!differs.is_empty()).then_some((class.as_str(), differs))
            })
            .collect()
    }
}

fn style_fields(
    indent_style: Option<read::IndentStyle>,
    indent_width: Option<i64>,
    line_width: Option<i64>,
    end_of_line: Option<read::EndOfLine>,
    final_newline: Option<bool>,
    trim_whitespace: Option<bool>,
    quote: Option<read::QuoteStyle>,
) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(value) = indent_style {
        out.push(("indent-style", value.member().to_owned()));
    }
    if let Some(value) = indent_width {
        out.push(("indent-width", value.to_string()));
    }
    if let Some(value) = line_width {
        out.push(("line-width", value.to_string()));
    }
    if let Some(value) = end_of_line {
        out.push(("end-of-line", value.member().to_owned()));
    }
    if let Some(value) = final_newline {
        out.push(("final-newline", value.to_string()));
    }
    if let Some(value) = trim_whitespace {
        out.push(("trim-whitespace", value.to_string()));
    }
    if let Some(value) = quote {
        out.push(("quote", value.member().to_owned()));
    }
    out
}

/// The style the libraries and the map declare. A `style` under
/// `map.local/` is left out: committed files render the same on every
/// machine (`vet` reports it).
pub fn style(declared: &Declarations) -> StyleTable {
    let mut table = StyleTable::default();
    for (layer, style) in declared.styles() {
        if layer == Layer::Local {
            continue;
        }
        if layer == Layer::Repo {
            table.declared_by_map = true;
        }
        let value = &style.value;
        for (name, text) in style_fields(
            value.indent_style,
            value.indent_width,
            value.line_width,
            value.end_of_line,
            value.final_newline,
            value.trim_whitespace,
            value.quote,
        ) {
            table.default.insert(name.to_owned(), text);
        }
        for class in &value.classes {
            let entry = table
                .classes
                .entry(class.class.written().to_owned())
                .or_default();
            for (name, text) in style_fields(
                class.indent_style,
                class.indent_width,
                class.line_width,
                class.end_of_line,
                class.final_newline,
                class.trim_whitespace,
                class.quote,
            ) {
                entry.insert(name.to_owned(), text);
            }
        }
    }
    table
}

// ---- conditions -----------------------------------------------------------

/// One `when` of a file.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    Not(Box<Condition>),
    /// A unit of the kind exists.
    Units(String),
    /// A workspace of the kind exists.
    Workspaces(String),
    /// A file exists, from the instance's root.
    File(String),
    /// A variable of the file yields a value.
    Var(String),
    /// The tool is in effect: an action in effect runs it.
    Tool(String),
    /// The map declares a `style`.
    Style,
    /// A member of a JSON, TOML or YAML file exists, or equals a value.
    Pointer {
        format: Format,
        file: String,
        pointer: String,
        equals: Option<Value>,
    },
}

/// Reads a `when`.
pub fn condition(text: &str) -> Result<Condition, String> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("not ") {
        return Ok(Condition::Not(Box::new(condition(rest)?)));
    }
    let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
    let rest = rest.trim();
    let one = |what: &str| {
        if rest.is_empty() || rest.contains(' ') {
            Err(format!("{word} takes one {what}"))
        } else {
            Ok(rest.to_owned())
        }
    };
    Ok(match word {
        "units" => Condition::Units(one("kind")?),
        "workspaces" => Condition::Workspaces(one("kind")?),
        "file" if !rest.is_empty() => Condition::File(rest.to_owned()),
        "var" => Condition::Var(one("name")?),
        "tool" => Condition::Tool(one("NS.NAME")?),
        "style" if rest.is_empty() => Condition::Style,
        "json" | "toml" | "yaml" => {
            let format = match word {
                "json" => Format::Jsonc,
                "toml" => Format::Toml,
                _ => Format::Yaml,
            };
            let mut parts = rest.split_whitespace();
            let (Some(file), Some(pointer)) = (parts.next(), parts.next()) else {
                return Err(format!("{word} takes a file and a pointer"));
            };
            file_model::value::segments(pointer)?;
            let equals = match parts.next() {
                None => None,
                Some(term) => {
                    let Some(value) = term.strip_prefix("equals=") else {
                        return Err(format!("{term:?} is not equals=VALUE"));
                    };
                    if parts.next().is_some() {
                        return Err("more follows equals=VALUE".to_owned());
                    }
                    Some(literal(value))
                }
            };
            Condition::Pointer {
                format,
                file: file.to_owned(),
                pointer: pointer.to_owned(),
                equals,
            }
        }
        _ => {
            return Err(
                "a file's condition is units KIND, workspaces KIND, file PATH, var NAME, tool NS.NAME, style, or json|toml|yaml FILE POINTER [equals=VALUE], each optionally after not"
                    .to_owned(),
            );
        }
    })
}

/// A value written after `equals=`: a JSON or KDL literal, else text.
fn literal(text: &str) -> Value {
    match text {
        "#true" => Value::Bool(true),
        "#false" => Value::Bool(false),
        "#null" => Value::Null,
        _ => file_model::json::read(text).unwrap_or_else(|_| Value::String(text.to_owned())),
    }
}

// ---- instances ------------------------------------------------------------

/// What one file is written for: the repository, or one unit or
/// workspace of an `each` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    Repo,
    Unit(crate::index::Unit),
    Workspace(crate::index::Workspace),
}

/// One file relmap owns at one place.
#[derive(Clone, Debug)]
pub struct Instance {
    /// `NS.NAME`.
    pub name: String,
    /// The directory its paths are relative to: `.` or a unit's root.
    pub root: String,
    pub owner: Owner,
    /// The path written: the first alternative that exists, else the
    /// first; from the repository root.
    pub path: String,
    /// Every alternative that exists, from the repository root.
    pub present: Vec<String>,
}

/// `path` below `root`, from the repository root.
pub fn joined(root: &str, path: &str) -> String {
    if root == "." || root.is_empty() {
        path.to_owned()
    } else {
        format!("{root}/{path}")
    }
}

/// The relative path from a directory to the repository root.
pub fn to_root(root: &str) -> String {
    if root == "." || root.is_empty() {
        ".".to_owned()
    } else {
        root.split('/').map(|_| "..").collect::<Vec<_>>().join("/")
    }
}

/// What deciding which files are in effect and rendering them reads.
pub struct Context<'a> {
    pub declared: &'a Declarations,
    pub index: &'a dyn Index,
    pub root: &'a Path,
    /// The repository's name.
    pub repo: String,
    pub style: StyleTable,
    /// The actions in effect, by `NS.NAME`.
    pub actions: BTreeSet<String>,
    /// The tools an action in effect runs, by `NS.NAME`.
    pub tools: BTreeSet<String>,
    /// The globs of the classes the style names, as patterns from the
    /// root; filled by the caller, which holds the classes.
    pub class_globs: BTreeMap<String, Vec<String>>,
    /// The marker files of the kinds `each` files name; filled by the
    /// caller, which holds the kinds.
    pub kind_markers: BTreeMap<String, BTreeSet<String>>,
    /// What the git files read besides declarations; filled by the
    /// caller, which runs git and holds the classes and areas.
    pub git: crate::gitfiles::GitInputs,
}

impl<'a> Context<'a> {
    /// The context of a map: the actions and tools in effect are read
    /// from `declared`.
    pub fn new(declared: &'a Declarations, index: &'a dyn Index, root: &'a Path) -> Context<'a> {
        let mut actions = BTreeSet::new();
        let mut tools = BTreeSet::new();
        for (name, _) in declared.actions() {
            if declared.state(name) == Some(State::On)
                && let Some(action) = declared.action(name)
            {
                actions.insert(name.to_owned());
                if let Some(tool) = &action.action.tool {
                    tools.insert(tool.written().to_owned());
                    let mut stack = vec![tool.written().to_owned()];
                    // The tools a tool needs on its PATH are in effect with it.
                    while let Some(next) = stack.pop() {
                        if let Some(effective) = declared.tool(&next) {
                            for need in effective.needs {
                                if tools.insert(need.clone()) {
                                    stack.push(need);
                                }
                            }
                        }
                    }
                }
            }
        }
        // The map's own namespace is the name its `repo` node gives;
        // a map that declares nothing of its own is named by its
        // directory.
        let repo = declared
            .own_namespaces()
            .next()
            .map(str::to_owned)
            .or_else(|| {
                root.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        Context {
            declared,
            index,
            root,
            repo,
            style: style(declared),
            actions,
            tools,
            class_globs: BTreeMap::new(),
            kind_markers: BTreeMap::new(),
            git: crate::gitfiles::GitInputs::default(),
        }
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    fn read(&self, path: &str) -> Option<String> {
        file_model::read_regular(&self.root.join(path))
    }

    /// Why `file` is not in effect, or `None` when it is. The map's own
    /// `enable` puts a file in effect whatever its `for` says.
    pub fn out_of_effect(&self, file: &EffectiveFile) -> Option<String> {
        match file.state {
            State::Disabled => return Some("disabled by the repository".to_owned()),
            State::OptIn => return Some("declared default=off and not enabled".to_owned()),
            State::On => {}
        }
        if let Some(target) = &file.configures
            && !self.declared.enables(&file.name)
            && !self.actions.contains(target)
            && !self.tools.contains(target)
        {
            return Some(format!("{target} is not in effect"));
        }
        if file.each.is_none() {
            for when in &file.when {
                match self.holds(file, when, ".") {
                    Ok(true) => {}
                    Ok(false) => return Some(format!("its condition {when:?} does not hold")),
                    Err(why) => {
                        return Some(format!("its condition {when:?} cannot be read: {why}"));
                    }
                }
            }
        }
        None
    }

    /// Whether `when` holds for `file` at `root`.
    pub fn holds(&self, file: &EffectiveFile, when: &str, root: &str) -> Result<bool, String> {
        self.test(file, &condition(when)?, root)
    }

    fn test(
        &self,
        file: &EffectiveFile,
        condition: &Condition,
        root: &str,
    ) -> Result<bool, String> {
        Ok(match condition {
            Condition::Not(inner) => !self.test(file, inner, root)?,
            Condition::Units(kind) => self
                .index
                .units()
                .iter()
                .any(|unit| unit.kinds.contains(kind)),
            Condition::Workspaces(kind) => self
                .index
                .workspaces()
                .iter()
                .any(|workspace| workspace.kinds.contains(kind)),
            Condition::File(path) => self.exists(&joined(root, path)),
            Condition::Var(name) => self.var(file, name, root).is_some(),
            Condition::Tool(tool) => self.tools.contains(tool),
            Condition::Style => self.style.declared_by_map,
            Condition::Pointer {
                format,
                file: path,
                pointer,
                equals,
            } => {
                let Some(text) = self.read(&joined(root, path)) else {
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

    /// The value of a variable of `file` read at `root`.
    pub fn var(&self, file: &EffectiveFile, name: &str, root: &str) -> Option<String> {
        let var = file.vars.iter().find(|var| var.name == name)?;
        var.reads
            .iter()
            .find_map(|read| self.index.read_var(read, root))
            .or_else(|| var.default.clone())
    }

    /// The instances of a file in effect: one at the repository root, or
    /// one per unit or workspace of the kinds an `each` names whose
    /// conditions hold there.
    pub fn instances(&self, file: &EffectiveFile) -> Vec<Instance> {
        let owners: Vec<(String, Owner)> = match &file.each {
            None => vec![(".".to_owned(), Owner::Repo)],
            Some(each) if each.workspaces => self
                .index
                .workspaces()
                .iter()
                .filter(|workspace| workspace.kinds.iter().any(|kind| each.kinds.contains(kind)))
                .map(|workspace| (workspace.root.clone(), Owner::Workspace(workspace.clone())))
                .collect(),
            Some(each) => self
                .index
                .units()
                .iter()
                .filter(|unit| unit.kinds.iter().any(|kind| each.kinds.contains(kind)))
                .map(|unit| (unit.root.clone(), Owner::Unit(unit.clone())))
                .collect(),
        };
        let mut seen = BTreeSet::new();
        owners
            .into_iter()
            .filter(|(root, _)| seen.insert(root.clone()))
            .filter(|(root, _)| file.each.is_none() || !file.absent.contains(root))
            .filter(|(root, _)| {
                file.each.is_none()
                    || file
                        .when
                        .iter()
                        .all(|when| self.holds(file, when, root).unwrap_or(false))
            })
            .map(|(root, owner)| {
                let present: Vec<String> = file
                    .paths
                    .iter()
                    .map(|path| joined(&root, path))
                    .filter(|path| self.root.join(path).is_file())
                    .collect();
                let path = present
                    .first()
                    .cloned()
                    .unwrap_or_else(|| joined(&root, &file.paths[0]));
                Instance {
                    name: file.name.clone(),
                    root,
                    owner,
                    path,
                    present,
                }
            })
            .collect()
    }

    /// The version `{tool.NS.T.version}` names: the tool's exact
    /// committed pin. A range, a moving or partial version, a pin no
    /// committed source yields, or one only the local lock records, is
    /// refused with the reason.
    pub fn tool_version(&self, tool: &str) -> Result<String, String> {
        let Some(effective) = self.declared.tool(tool) else {
            return Err(format!("{tool} is no tool the map imports"));
        };
        for pin in &effective.tool.pins {
            let source: Vec<&str> = pin.source.iter().map(String::as_str).collect();
            let value = match source.as_slice() {
                [version] => Some((*version).to_owned()),
                [method, path, key] => {
                    if map_model::is_local(path) {
                        return Err(format!(
                            "{tool} is pinned in {path}, which is not committed"
                        ));
                    }
                    self.read(path)
                        .and_then(|text| pin_value(method, &text, key, pin.capture.as_deref()))
                }
                _ => None,
            };
            let Some(mut value) = value else {
                continue;
            };
            if let Some(pattern) = &pin.r#match
                && let Ok(regex) = regex::Regex::new(pattern.as_str())
            {
                match regex.captures(&value) {
                    Some(found) => {
                        value = found
                            .name("version")
                            .or_else(|| found.get(0))
                            .map(|hit| hit.as_str().to_owned())
                            .unwrap_or_default();
                    }
                    None => continue,
                }
            }
            let value = value.trim().to_owned();
            if pin.range {
                return Err(format!(
                    "{tool} is pinned to the range {value}, not one version"
                ));
            }
            if !exact(&value) {
                return Err(format!(
                    "{tool} is pinned to {value}, which is not one exact version"
                ));
            }
            return Ok(value);
        }
        Err(format!(
            "{tool} has no committed pin; a version only the local tool lock records differs from machine to machine"
        ))
    }
}

/// Whether a pin names one version: `MAJOR.MINOR.PATCH`, optionally
/// after `v` and before a pre-release or build part.
fn exact(version: &str) -> bool {
    let version = version.strip_prefix('v').unwrap_or(version);
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// A pin read from a file: a TOML dotted key, a JSON or YAML pointer, a
/// line expression.
fn pin_value(method: &str, text: &str, key: &str, capture: Option<&str>) -> Option<String> {
    match method {
        "toml" => {
            let value = Format::Toml.read(text).ok()?;
            let mut current = &value;
            for part in key.split('.') {
                current = current.member(part)?;
            }
            current.scalar_text()
        }
        "json" => Format::Jsonc.read(text).ok()?.pointer(key)?.scalar_text(),
        "yaml" => Format::Yaml.read(text).ok()?.pointer(key)?.scalar_text(),
        "line" => {
            let regex = regex::Regex::new(key).ok()?;
            text.lines().find_map(|line| {
                let found = regex.captures(line)?;
                let hit = match capture {
                    Some(group) => found.name(group),
                    None => found.name("version").or_else(|| found.get(0)),
                }?;
                Some(hit.as_str().to_owned())
            })
        }
        _ => None,
    }
}

// ---- rendering ------------------------------------------------------------

/// What resolves the placeholders of one instance.
pub struct Placeholders<'a> {
    pub context: &'a Context<'a>,
    pub file: &'a EffectiveFile,
    pub instance: &'a Instance,
}

impl Resolve for Placeholders<'_> {
    fn resolve(&self, name: &str) -> Result<String, String> {
        let context = self.context;
        let each = self.file.each.is_some();
        let (root, rest) = name.split_once('.').unwrap_or((name, ""));
        match root {
            "style" => {
                let found = match rest.rsplit_once('.') {
                    Some((class, field)) => context.style.class(class, field),
                    None => context.style.get(rest),
                };
                found.map(str::to_owned).ok_or_else(|| {
                    if STYLE_NAMES.contains(&rest.rsplit('.').next().unwrap_or_default()) {
                        format!("{{{name}}} has no value: no style sets it")
                    } else {
                        format!(
                            "{{{name}}} names no style value; a style has {}",
                            STYLE_NAMES.join(", ")
                        )
                    }
                })
            }
            "var" => context
                .var(self.file, rest, &self.instance.root)
                .ok_or_else(|| {
                    if self.file.vars.iter().any(|var| var.name == rest) {
                        format!("{{{name}}} yields no value and has no default")
                    } else {
                        format!("{{{name}}} names no var of {}", self.file.name)
                    }
                }),
            "tool" => match rest.strip_suffix(".version") {
                Some(tool) => context.tool_version(tool),
                None => Err(format!(
                    "{{{name}}} names nothing; a tool gives {{tool.NS.NAME.version}}"
                )),
            },
            "repo" if rest == "name" => Ok(context.repo.clone()),
            "to-root" if rest.is_empty() && each => Ok(to_root(&self.instance.root)),
            "unit" if each => match &self.instance.owner {
                Owner::Unit(unit) => match rest {
                    "root" => Ok(unit.root.clone()),
                    "id" => Ok(unit.id.clone()),
                    "name" => Ok(unit
                        .root
                        .rsplit('/')
                        .next()
                        .unwrap_or(&unit.root)
                        .to_owned()),
                    "kind" => Ok(unit.kinds.first().cloned().unwrap_or_default()),
                    _ => Err(format!(
                        "{{{name}}} names nothing; a unit gives root, id, name and kind"
                    )),
                },
                _ => Err(format!(
                    "{{{name}}}: {} is written per workspace, not per unit",
                    self.file.name
                )),
            },
            "workspace" if each => match &self.instance.owner {
                Owner::Workspace(workspace) => match rest {
                    "root" => Ok(workspace.root.clone()),
                    "kind" => Ok(workspace.kinds.first().cloned().unwrap_or_default()),
                    _ => Err(format!(
                        "{{{name}}} names nothing; a workspace gives root and kind"
                    )),
                },
                Owner::Unit(unit) => {
                    let workspace = context
                        .index
                        .workspaces()
                        .iter()
                        .filter(|workspace| crate::glob::under(&workspace.root, &unit.root))
                        .max_by_key(|workspace| workspace.root.len());
                    match (workspace, rest) {
                        (Some(workspace), "root") => Ok(workspace.root.clone()),
                        (Some(workspace), "kind") => {
                            Ok(workspace.kinds.first().cloned().unwrap_or_default())
                        }
                        (None, _) => Err(format!("{{{name}}}: {} lies in no workspace", unit.root)),
                        _ => Err(format!(
                            "{{{name}}} names nothing; a workspace gives root and kind"
                        )),
                    }
                }
                Owner::Repo => Err(format!("{{{name}}} has no workspace")),
            },
            "to-root" | "unit" | "workspace" => Err(format!(
                "{{{name}}} expands only in a file written per unit or workspace (each)"
            )),
            _ => Err(format!("{{{name}}} names nothing a file expands")),
        }
    }
}

/// One instance rendered: its body and the bytes a new file holds.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub body: Body,
    pub text: String,
}

/// Why rendering failed, and where.
#[derive(Clone, Debug)]
pub struct RenderError {
    pub site: Site,
    pub message: String,
    /// The placeholder could not be expanded (`FILE007`/`FILE015`) as
    /// opposed to an operation that does not apply (`FILE003`).
    pub placeholder: bool,
    pub version: bool,
}

/// Builds one instance's body from its layers, expands its placeholders
/// and writes it as a new file would be written. `generated` is the
/// body a generator produced for a format whose content is computed
/// (the git files), laid under the layers' own operations.
pub fn render(
    context: &Context<'_>,
    file: &EffectiveFile,
    instance: &Instance,
    generated: Option<Body>,
) -> Result<Rendered, RenderError> {
    render_with(context, file, instance, generated, false)
}

/// A resolver that leaves a placeholder it cannot expand as written.
struct Lenient<'a>(&'a dyn Resolve);

impl Resolve for Lenient<'_> {
    fn resolve(&self, name: &str) -> Result<String, String> {
        Ok(self
            .0
            .resolve(name)
            .unwrap_or_else(|_| format!("{{{name}}}")))
    }
}

/// [`render`], where `lenient` leaves the placeholders that cannot be
/// expanded as they are written: what adoption compares a file with,
/// since the operations it finds may replace the very values that hold
/// them.
pub fn render_with(
    context: &Context<'_>,
    file: &EffectiveFile,
    instance: &Instance,
    generated: Option<Body>,
    lenient: bool,
) -> Result<Rendered, RenderError> {
    let mut body = match generated {
        Some(body) => body,
        None => file_model::build(file.format, &[]).map_err(|(_, message)| RenderError {
            site: file.site.clone(),
            message,
            placeholder: false,
            version: false,
        })?,
    };
    for layer in file
        .layers
        .iter()
        .filter(|layer| layer.applies(&instance.root))
    {
        for edit in &layer.edits {
            file_model::apply(file.format, &mut body, edit).map_err(|message| RenderError {
                site: layer.site.clone(),
                message: format!("{} of {}: {message}", edit.name(), file.name),
                placeholder: false,
                version: false,
            })?;
        }
    }
    let strict = Placeholders {
        context,
        file,
        instance,
    };
    let lenient_resolver = Lenient(&strict);
    let resolver: &dyn Resolve = if lenient { &lenient_resolver } else { &strict };
    file_model::expand(&mut body, resolver).map_err(|message| RenderError {
        site: file.site.clone(),
        version: message.contains("pinned") || message.contains("committed pin"),
        message: format!("{}: {message}", file.name),
        placeholder: true,
    })?;
    let text =
        file_model::render(file.format, &body, file.header.as_deref()).map_err(|message| {
            RenderError {
                site: file.site.clone(),
                message: format!("{}: {message}", file.name),
                placeholder: false,
                version: false,
            }
        })?;
    Ok(Rendered { body, text })
}

// ---- vet ------------------------------------------------------------------

/// What the schema cannot say about owned files: names that must be
/// unique and must name something, operations that must apply to the
/// format, placeholders and conditions that must read, and changes
/// `map.local/` may not make.
pub fn vet(declared: &Declarations, context: &Context<'_>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut report = |code: &'static diagnostics::Code, message: String, site: &Site| {
        findings.push(Finding::new(code, message, site.clone()));
    };
    for (name, file) in declared.files() {
        if declared.declared_tool(name).is_some() {
            report(
                &diagnostics::TOOL_ACTION_NAME,
                format!(
                    "{name} names both a tool and an owned file; a configure could not tell them apart, so rename one"
                ),
                &file.site,
            );
        }
    }
    for adopt in declared.adopted() {
        if declared.declared_file(&adopt.value).is_none() {
            report(
                &diagnostics::FILE_UNKNOWN_NAME,
                format!("adopt {} names no owned file the map imports", adopt.value),
                &adopt.site,
            );
        }
    }
    for (layer, style) in declared.styles() {
        if layer == Layer::Local {
            report(
                &diagnostics::FILE_LOCAL_COMMITTED,
                "style in map.local/ would render committed files differently on this machine; declare it in map/".to_owned(),
                &style.site,
            );
        }
    }
    for (name, _) in declared.files() {
        let Some(file) = declared.file(name) else {
            continue;
        };
        vet_file(declared, context, &file, &mut report);
    }
    findings
}

/// A site as a key: where it is.
fn site_key(site: &Site) -> String {
    format!("{site:?}")
}

fn vet_file(
    declared: &Declarations,
    context: &Context<'_>,
    file: &EffectiveFile,
    report: &mut dyn FnMut(&'static diagnostics::Code, String, &Site),
) {
    let name = &file.name;
    if file.paths.iter().any(|path| {
        path.is_empty() || path.starts_with('/') || path.split('/').any(|part| part == "..")
    }) {
        report(
            &diagnostics::FILE_OPERATION,
            format!("{name}: a path is relative to its root and stays below it"),
            &file.site,
        );
    }
    // A library may name a tool of a library the map does not import;
    // the file then stays out of effect. A file the map declares, or
    // one in effect, must name something.
    let own = declared
        .own_namespaces()
        .any(|namespace| crate::namespace_of(name) == namespace);
    if let Some(target) = &file.configures
        && (own || file.state == State::On)
        && declared.declared_action(target).is_none()
        && declared.declared_tool(target).is_none()
    {
        report(
            &diagnostics::FILE_UNKNOWN_NAME,
            format!("{name} is for {target}, which is no tool or action the map imports"),
            &file.site,
        );
    }
    for when in &file.when {
        if let Err(why) = condition(when) {
            report(
                &diagnostics::FILE_CONDITION,
                format!("{name} tests {when:?}: {why}"),
                &file.site,
            );
        }
    }
    // map.local/ changes only files that are not committed.
    for (layer, configure) in declared.configures() {
        if layer == Layer::Local && configure.value.target.as_str() == name && file.commit {
            report(
                &diagnostics::FILE_LOCAL_COMMITTED,
                format!(
                    "configure {name} in map.local/ changes a committed file, which must render the same on every machine; declare commit #false or move the configure to map/"
                ),
                &configure.site,
            );
        }
    }
    // A `unit` block names a unit or workspace the file is written for.
    let mut unit_roots: Vec<String> = Vec::new();
    for (root, site) in &file.unit_roots {
        let problem = match &file.each {
            None => Some("the file is written once, at the root; only a file declared with each is written per unit".to_owned()),
            Some(each) => {
                let known = if each.workspaces {
                    context.index.workspaces().iter().any(|workspace| {
                        &workspace.root == root
                            && workspace.kinds.iter().any(|kind| each.kinds.contains(kind))
                    })
                } else {
                    context.index.units().iter().any(|unit| {
                        &unit.root == root
                            && unit.kinds.iter().any(|kind| each.kinds.contains(kind))
                    })
                };
                (!known).then(|| {
                    format!(
                        "no {} of the kinds {} has its root there",
                        if each.workspaces { "workspace" } else { "unit" },
                        each.kinds.join(", ")
                    )
                })
            }
        };
        match problem {
            Some(problem) => report(
                &diagnostics::FILE_UNIT,
                format!("configure {name} unit {root:?}: {problem}"),
                site,
            ),
            None => {
                if !unit_roots.contains(root) {
                    unit_roots.push(root.clone());
                }
            }
        }
    }
    // Every operation applies, in order, to a body of the format: the
    // operations every file takes, then those of each unit block with
    // them.
    let mut bodies: Vec<Body> = Vec::new();
    let mut ok = true;
    let mut reported: BTreeSet<(String, String)> = BTreeSet::new();
    for unit in std::iter::once(None).chain(unit_roots.iter().map(Some)) {
        let mut body = match file_model::build(file.format, &[]) {
            Ok(body) => body,
            Err(_) => return,
        };
        let layers = file.layers.iter().filter(|layer| match unit {
            None => layer.unit.is_none(),
            Some(root) => layer.applies(root),
        });
        for layer in layers {
            for edit in &layer.edits {
                if let Err(why) = file_model::apply(file.format, &mut body, edit) {
                    let code = if why.contains("does not read") {
                        &diagnostics::FILE_UNREADABLE
                    } else {
                        &diagnostics::FILE_OPERATION
                    };
                    let message = format!("{} of {name}: {why}", edit.name());
                    if reported.insert((message.clone(), site_key(&layer.site))) {
                        report(code, message, &layer.site);
                    }
                    ok = false;
                }
            }
        }
        bodies.push(body);
    }
    if !ok {
        return;
    }
    // Placeholders name something this file can expand.
    let mut names: Vec<String> = Vec::new();
    for body in &bodies {
        let found: Vec<String> = match body {
            Body::Value(value) => placeholder::names_in_value(value),
            Body::Lines(lines) => lines
                .iter()
                .flat_map(|line| {
                    placeholder::find_template(line)
                        .into_iter()
                        .map(|(_, _, name)| name.to_owned())
                })
                .collect(),
            Body::Text(text) => placeholder::find_template(text)
                .into_iter()
                .map(|(_, _, name)| name.to_owned())
                .collect(),
        };
        for found in found {
            if !names.contains(&found) {
                names.push(found);
            }
        }
    }
    let each = file.each.is_some();
    for placeholder_name in names {
        let (root, rest) = placeholder_name
            .split_once('.')
            .unwrap_or((&placeholder_name, ""));
        let problem = match root {
            "style" => {
                let field = rest.rsplit('.').next().unwrap_or_default();
                (!STYLE_NAMES.contains(&field))
                    .then(|| format!("a style has {}", STYLE_NAMES.join(", ")))
            }
            "var" => (!file.vars.iter().any(|var| var.name == rest))
                .then(|| format!("{name} declares no var {rest}")),
            "tool" => match rest.strip_suffix(".version") {
                Some(tool) if declared.declared_tool(tool).is_none() => {
                    Some(format!("{tool} is no tool the map imports"))
                }
                // Only a file that is rendered needs the pin to be one
                // version: a library file the map leaves off renders
                // nothing.
                Some(_) if !own && context.out_of_effect(file).is_some() => None,
                Some(tool) => context.tool_version(tool).err().map(|why| {
                    report(
                        &diagnostics::FILE_TOOL_VERSION,
                        format!("{name} uses {{{placeholder_name}}}: {why}"),
                        &file.site,
                    );
                    String::new()
                }),
                None => Some("a tool gives {tool.NS.NAME.version}".to_owned()),
            },
            "repo" => (rest != "name").then(|| "the repository gives {repo.name}".to_owned()),
            "to-root" | "unit" | "workspace" if !each => {
                Some("it expands only in a file written per unit or workspace (each)".to_owned())
            }
            "to-root" => (!rest.is_empty()).then(|| "{to-root} takes no name".to_owned()),
            "unit" => (!matches!(rest, "root" | "id" | "name" | "kind"))
                .then(|| "a unit gives root, id, name and kind".to_owned()),
            "workspace" => (!matches!(rest, "root" | "kind"))
                .then(|| "a workspace gives root and kind".to_owned()),
            _ => Some(format!(
                "a placeholder starts with one of {}",
                placeholder::ROOTS.join(", ")
            )),
        };
        if let Some(problem) = problem.filter(|problem| !problem.is_empty()) {
            report(
                &diagnostics::FILE_PLACEHOLDER,
                format!("{name} uses {{{placeholder_name}}}, which names nothing: {problem}"),
                &file.site,
            );
        }
    }
}
