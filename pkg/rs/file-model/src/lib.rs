//! Owned files as data: the formats relmap writes, the value model the
//! structured ones read into, the layered operations that build a file's
//! body, placeholder expansion, value comparison, rendering, in-place
//! editing that keeps comments and layout, the difference adoption
//! writes down, and a line diff.
//!
//! Nothing here touches the tree or knows a tool: the caller reads and
//! writes files and resolves placeholders.

pub mod diff;
pub mod git;
pub mod ini;
pub mod json;
pub mod ops;
pub mod placeholder;
pub mod toml;
pub mod value;
pub mod yaml;

pub use value::Value;

/// What lies at a path a file is read from and written to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// Nothing: no such path.
    Absent,
    /// A regular file (a link to one is read through) holding text.
    Text(String),
    /// Something that exists and is not readable as text: a file that
    /// is not UTF-8 or cannot be opened, a pipe, a device, a directory,
    /// a link that leads nowhere. It says why.
    Unreadable(String),
}

/// What lies at `path`. A pipe or a device is never opened.
pub fn on_disk(path: &std::path::Path) -> OnDisk {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return OnDisk::Absent,
        Err(error) => return OnDisk::Unreadable(error.to_string()),
        Ok(_) => {}
    }
    match std::fs::metadata(path) {
        Err(error) => OnDisk::Unreadable(format!("it is a link that cannot be followed: {error}")),
        Ok(meta) if !meta.is_file() => OnDisk::Unreadable("it is not a regular file".to_owned()),
        Ok(_) => match std::fs::read(path) {
            Err(error) => OnDisk::Unreadable(error.to_string()),
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => OnDisk::Text(text),
                Err(_) => OnDisk::Unreadable("it is not UTF-8 text".to_owned()),
            },
        },
    }
}

/// The text of the file at `path` when it is a regular file holding
/// text (a link to one is read through); `None` for anything else, so a
/// pipe or a device is never opened. A caller that writes the path asks
/// [`on_disk`] instead: `None` here does not mean the path is free.
pub fn read_regular(path: &std::path::Path) -> Option<String> {
    match on_disk(path) {
        OnDisk::Text(text) => Some(text),
        OnDisk::Absent | OnDisk::Unreadable(_) => None,
    }
}

/// How a file is read, written and compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    Json,
    Jsonc,
    Toml,
    Yaml,
    Ini,
    /// An `.editorconfig`: INI whose sections are globs.
    Editorconfig,
    Lines,
    Text,
    Gitignore,
    Gitattributes,
}

impl Format {
    /// The format as a declaration spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Json => "json",
            Format::Jsonc => "jsonc",
            Format::Toml => "toml",
            Format::Yaml => "yaml",
            Format::Ini => "ini",
            Format::Editorconfig => "editorconfig",
            Format::Lines => "lines",
            Format::Text => "text",
            Format::Gitignore => "gitignore",
            Format::Gitattributes => "gitattributes",
        }
    }

    /// Whether the format is compared by value and changed by pointer
    /// operations.
    pub fn structured(self) -> bool {
        matches!(
            self,
            Format::Json
                | Format::Jsonc
                | Format::Toml
                | Format::Yaml
                | Format::Ini
                | Format::Editorconfig
        )
    }

    /// Whether the format is a list of lines (`lines`, and the git
    /// files, whose generators produce lines).
    pub fn line_based(self) -> bool {
        matches!(
            self,
            Format::Lines | Format::Gitignore | Format::Gitattributes
        )
    }

    /// Whether every value is text, as in INI files.
    pub fn textual_values(self) -> bool {
        matches!(self, Format::Ini | Format::Editorconfig)
    }

    /// Whether an existing file is edited in place rather than rendered
    /// whole.
    pub fn edits_in_place(self) -> bool {
        matches!(self, Format::Json | Format::Jsonc | Format::Toml)
    }

    /// The comment a header line starts with, where the format has
    /// comments.
    pub fn comment(self) -> Option<&'static str> {
        match self {
            Format::Jsonc => Some("//"),
            Format::Toml
            | Format::Yaml
            | Format::Ini
            | Format::Editorconfig
            | Format::Lines
            | Format::Gitignore
            | Format::Gitattributes => Some("#"),
            Format::Json | Format::Text => None,
        }
    }

    /// Reads a structured document's value.
    pub fn read(self, text: &str) -> Result<Value, String> {
        match self {
            Format::Json | Format::Jsonc => json::read(text),
            Format::Toml => toml::read(text),
            Format::Yaml => yaml::read(text),
            Format::Ini | Format::Editorconfig => ini::read(text),
            _ => Err(format!("{} is not a structured format", self.as_str())),
        }
    }
}

/// One operation of a layer, in the order written.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// The base, in the file's format: replaces whatever came before.
    Content(String),
    /// A merge patch, in the file's format.
    Merge(String),
    /// A merge patch already read: what [`resolve`] makes of `Merge`.
    Patch(Value),
    Set(String, Value),
    Delete(String),
    Append(String, Vec<Value>),
    Remove(String, Vec<Value>),
    /// `append` of elements written in the file's format (an object, a
    /// TOML table, an array): each fragment is one element.
    AppendItems(String, Vec<String>),
    /// `remove` of elements written in the file's format.
    RemoveItems(String, Vec<String>),
    /// Entries of a `lines` file, added where missing.
    Lines(Vec<String>),
    /// Entries of a `lines` file, removed.
    DropLines(Vec<String>),
}

impl Edit {
    /// The operation's name as written.
    pub fn name(&self) -> &'static str {
        match self {
            Edit::Content(_) => "content",
            Edit::Merge(_) | Edit::Patch(_) => "merge",
            Edit::Set(..) => "set",
            Edit::Delete(_) => "delete",
            Edit::Append(..) | Edit::AppendItems(..) => "append",
            Edit::Remove(..) | Edit::RemoveItems(..) => "remove",
            Edit::Lines(_) => "lines",
            Edit::DropLines(_) => "drop-lines",
        }
    }

    /// Whether the operation applies to a file of `format`; why not
    /// otherwise.
    pub fn fits(&self, format: Format) -> Result<(), String> {
        let fits = match self {
            Edit::Content(_) => true,
            Edit::Merge(_)
            | Edit::Patch(_)
            | Edit::Set(..)
            | Edit::Delete(_)
            | Edit::Append(..)
            | Edit::Remove(..)
            | Edit::AppendItems(..)
            | Edit::RemoveItems(..) => format.structured(),
            Edit::Lines(_) | Edit::DropLines(_) => format.line_based(),
        };
        if fits {
            Ok(())
        } else {
            Err(format!(
                "{} does not apply to a {} file",
                self.name(),
                format.as_str()
            ))
        }
    }
}

/// What a file holds once its layers are applied.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// A structured file's value.
    Value(Value),
    /// A line-based file's entries.
    Lines(Vec<String>),
    /// A text file's bytes.
    Text(String),
}

/// Applies `edits` in order to an empty body of `format`. The error
/// names the operation that failed by its position.
pub fn build(format: Format, edits: &[Edit]) -> Result<Body, (usize, String)> {
    let mut body = match format {
        _ if format.structured() => Body::Value(Value::object()),
        _ if format.line_based() => Body::Lines(Vec::new()),
        _ => Body::Text(String::new()),
    };
    for (at, edit) in edits.iter().enumerate() {
        apply(format, &mut body, edit).map_err(|why| (at, why))?;
    }
    Ok(body)
}

/// Applies one operation.
pub fn apply(format: Format, body: &mut Body, edit: &Edit) -> Result<(), String> {
    edit.fits(format)?;
    match (body, edit) {
        (Body::Value(value), Edit::Content(text)) => {
            *value = read_fragment(format, text)
                .map_err(|why| format!("content does not read as {}: {why}", format.as_str()))?;
        }
        (Body::Value(value), Edit::Merge(text)) => {
            let patch = read_fragment(format, text)
                .map_err(|why| format!("merge does not read as {}: {why}", format.as_str()))?;
            ops::merge(value, &patch);
        }
        (Body::Value(value), Edit::Patch(patch)) => ops::merge(value, patch),
        (Body::Value(value), Edit::AppendItems(pointer, items)) => {
            let items = read_items(format, items)?;
            ops::append(value, pointer, &items)?
        }
        (Body::Value(value), Edit::RemoveItems(pointer, items)) => {
            let items = read_items(format, items)?;
            ops::remove(value, pointer, &items)?
        }
        (Body::Value(value), Edit::Set(pointer, set)) => ops::set(value, pointer, set.clone())?,
        (Body::Value(value), Edit::Delete(pointer)) => ops::delete(value, pointer)?,
        (Body::Value(value), Edit::Append(pointer, values)) => ops::append(value, pointer, values)?,
        (Body::Value(value), Edit::Remove(pointer, values)) => ops::remove(value, pointer, values)?,
        (Body::Lines(lines), Edit::Content(text)) => {
            *lines = text.lines().map(str::to_owned).collect();
        }
        (Body::Lines(lines), Edit::Lines(added)) => {
            for line in added {
                if !lines.contains(line) {
                    lines.push(line.clone());
                }
            }
        }
        (Body::Lines(lines), Edit::DropLines(dropped)) => {
            lines.retain(|line| !dropped.contains(line))
        }
        (Body::Text(held), Edit::Content(text)) => *held = text.clone(),
        (_, edit) => {
            return Err(format!(
                "{} does not apply to a {} file",
                edit.name(),
                format.as_str()
            ));
        }
    }
    Ok(())
}

fn read_items(format: Format, items: &[String]) -> Result<Vec<Value>, String> {
    items
        .iter()
        .map(|item| {
            read_item(format, item)
                .map_err(|why| format!("an element does not read as {}: {why}", format.as_str()))
        })
        .collect()
}

/// One array element written in a structured format: a JSON or YAML
/// value; in TOML a table's body (`name = "x"` lines, as under a
/// `[[table]]` header), else one value as written after `key =` (an
/// inline table, an array, a string).
pub fn read_item(format: Format, text: &str) -> Result<Value, String> {
    match format {
        Format::Toml => {
            toml::read(text).or_else(
                |first| match toml::read(&format!("item = {}", text.trim())) {
                    Ok(Value::Object(mut members)) if members.len() == 1 => Ok(members.remove(0).1),
                    _ => Err(first),
                },
            )
        }
        _ => format.read(text),
    }
}

/// An operation made ready to apply on its own: a merge fragment and
/// the elements written in the file's format read, and every string it
/// writes passed through `expand` (placeholders the caller fills).
pub fn resolve(
    format: Format,
    edit: &Edit,
    expand: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<Edit, String> {
    let mut expanded = |mut value: Value| -> Result<Value, String> {
        value.try_map_strings(&mut |text: &str| expand(text))?;
        Ok(value)
    };
    let many = |values: Vec<Value>, expanded: &mut dyn FnMut(Value) -> Result<Value, String>| {
        values
            .into_iter()
            .map(expanded)
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match edit {
        Edit::Merge(text) => {
            Edit::Patch(expanded(read_fragment(format, text).map_err(|why| {
                format!("merge does not read as {}: {why}", format.as_str())
            })?)?)
        }
        Edit::Patch(patch) => Edit::Patch(expanded(patch.clone())?),
        Edit::Set(pointer, value) => Edit::Set(pointer.clone(), expanded(value.clone())?),
        Edit::Append(pointer, values) => {
            Edit::Append(pointer.clone(), many(values.clone(), &mut expanded)?)
        }
        Edit::Remove(pointer, values) => {
            Edit::Remove(pointer.clone(), many(values.clone(), &mut expanded)?)
        }
        Edit::AppendItems(pointer, items) => Edit::Append(
            pointer.clone(),
            many(read_items(format, items)?, &mut expanded)?,
        ),
        Edit::RemoveItems(pointer, items) => Edit::Remove(
            pointer.clone(),
            many(read_items(format, items)?, &mut expanded)?,
        ),
        Edit::Content(text) => Edit::Content(expand(text)?),
        Edit::Lines(lines) => Edit::Lines(
            lines
                .iter()
                .map(|line| expand(line))
                .collect::<Result<_, _>>()?,
        ),
        Edit::DropLines(lines) => Edit::DropLines(
            lines
                .iter()
                .map(|line| expand(line))
                .collect::<Result<_, _>>()?,
        ),
        Edit::Delete(pointer) => Edit::Delete(pointer.clone()),
    })
}

/// An existing structured document with `edits` applied: changed in
/// place where the format allows it (JSON and TOML keep their comments
/// and layout), else written anew. An empty document is an empty
/// object.
pub fn edit_document(format: Format, existing: &str, edits: &[Edit]) -> Result<String, String> {
    if !format.structured() {
        return Err(format!("{} is not a structured format", format.as_str()));
    }
    let value = if existing.trim().is_empty() {
        Value::object()
    } else {
        format.read(existing)?
    };
    let mut body = Body::Value(value);
    for edit in edits {
        apply(format, &mut body, edit)?;
    }
    match edit_in_place(format, existing, &body) {
        Some(edited) => edited,
        None => render(format, &body, None),
    }
}

/// A fragment of a structured format. An empty fragment is an empty
/// object; a YAML or TOML fragment is a document of its own.
pub fn read_fragment(format: Format, text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::object());
    }
    let value = format.read(text)?;
    Ok(if format.textual_values() {
        ini::normalize(&value)
    } else {
        value
    })
}

/// Expands the placeholders of a body: in the string values of a
/// structured one, `{%NAME%}` in the others.
pub fn expand(body: &mut Body, resolver: &dyn placeholder::Resolve) -> Result<(), String> {
    match body {
        Body::Value(value) => placeholder::expand_value(value, resolver),
        Body::Lines(lines) => {
            for line in lines {
                *line = placeholder::expand_template(line, resolver)?;
            }
            Ok(())
        }
        Body::Text(text) => {
            *text = placeholder::expand_template(text, resolver)?;
            Ok(())
        }
    }
}

/// A body written as a new file: the header as comment lines first,
/// where the format has comments.
pub fn render(format: Format, body: &Body, header: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    if let (Some(header), Some(comment)) = (header, format.comment()) {
        for line in header.lines() {
            if line.is_empty() {
                out.push_str(comment);
            } else {
                out.push_str(&format!("{comment} {line}"));
            }
            out.push('\n');
        }
    }
    match body {
        Body::Value(value) => out.push_str(&match format {
            Format::Json | Format::Jsonc => json::render(value, &json::Layout::default()),
            Format::Toml => toml::render(value)?,
            Format::Yaml => yaml::render(value),
            Format::Ini | Format::Editorconfig => ini::render(&ini::normalize(value))?,
            _ => unreachable!("only structured formats hold a value"),
        }),
        Body::Lines(lines) => {
            for line in lines {
                out.push_str(line);
                out.push('\n');
            }
        }
        Body::Text(text) => out.push_str(text),
    }
    Ok(out)
}

/// Whether `existing` holds what `body` says: by value for structured
/// formats, by bytes for the others (`rendered` being the body
/// written). A structured file that does not read is not current.
pub fn current(format: Format, existing: &str, body: &Body, rendered: &str) -> bool {
    match body {
        // Every document of a YAML stream counts: the file is current
        // when it holds the one document the map declares.
        Body::Value(value) if format == Format::Yaml => match yaml::read_all(existing) {
            Ok(held) => held.len() == 1 && held[0].same(value),
            Err(_) => false,
        },
        Body::Value(value) => match format.read(existing) {
            Ok(held) if format.textual_values() => {
                ini::normalize(&held).same(&ini::normalize(value))
            }
            Ok(held) => held.same(value),
            Err(_) => false,
        },
        _ => existing == rendered,
    }
}

/// `existing` changed in place to hold `body`, where the format allows
/// it; `None` where the file must be rendered whole.
pub fn edit_in_place(
    format: Format,
    existing: &str,
    body: &Body,
) -> Option<Result<String, String>> {
    let Body::Value(value) = body else {
        return None;
    };
    match format {
        Format::Json | Format::Jsonc => Some(json::edit(existing, value)),
        Format::Toml => Some(toml::edit(existing, value)),
        _ => None,
    }
}
