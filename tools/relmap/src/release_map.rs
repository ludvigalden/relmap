//! The map entries `release init` adds for doctor's `github-untracked`
//! and `workflow-lint-off`: found as nodes of a parsed `repo` block, a
//! missing one spliced in beside its kind, the rest kept as written.

use std::path::Path;

use kdlith_parse::tree::{Block, Document, ItemKind, Node, Part};

/// The run libraries the lint tasks are declared in, as a map imports
/// them: `core.workflow-lint` is core's, `github.act-list` github's.
const IMPORTS: [&str; 2] = [
    "$relmap/profiles/core/tools.kdl",
    "$relmap/profiles/github/tools.kdl",
];

/// The workflow lint tasks, as doctor's fix names them.
const LINT: [&str; 2] = ["core.workflow-lint", "github.act-list"];

/// One entry to add to one map document.
pub(crate) struct Entry {
    /// The document, from the root (`map/git.kdl`).
    pub(crate) file: String,
    /// The entry as written (`track ".github/"`).
    pub(crate) line: String,
    /// The document does not exist yet.
    pub(crate) creates: bool,
}

/// What the map lacks, and each document's text with it added.
pub(crate) struct Plan {
    pub(crate) entries: Vec<Entry>,
    /// `(file, text)` for each document the entries change.
    pub(crate) writes: Vec<(String, String)>,
}

/// One map document as read.
struct Doc {
    file: String,
    text: String,
}

/// Plans the missing entries of the map under `root`.
pub(crate) fn plan(root: &Path) -> Result<Plan, String> {
    let docs = read(root)?;
    let mut name = None;
    let mut tracked = false;
    let mut imported = [false; IMPORTS.len()];
    let mut enabled = [false; LINT.len()];
    for doc in &docs {
        let tree = parse(doc)?;
        for repo in repos(&tree.block) {
            if name.is_none() {
                name = strings(repo).into_iter().next();
            }
            let Some(block) = repo.children() else {
                continue;
            };
            for node in nodes(block) {
                let args = strings(node);
                match node.name.as_str() {
                    Some("track") => {
                        tracked |= args.iter().any(|arg| arg.starts_with(".github"));
                    }
                    Some("import") => {
                        for (have, want) in imported.iter_mut().zip(IMPORTS) {
                            let tail = want.trim_start_matches("$relmap/");
                            *have |= args.first().is_some_and(|arg| arg.ends_with(tail));
                        }
                    }
                    Some("enable") => {
                        for (have, want) in enabled.iter_mut().zip(LINT) {
                            *have |= args.iter().any(|arg| arg == want);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let Some(name) = name else {
        return Err("map/ declares no repo block to add the entries to".into());
    };
    let mut plan = Plan {
        entries: Vec::new(),
        writes: Vec::new(),
    };
    if !tracked {
        let mut wanted = Wanted::default();
        wanted.after("track", line("track", &[quoted(".github/")]));
        add(&mut plan, &docs, &name, "map/git.kdl", GIT_HEAD, wanted)?;
    }
    let imports: Vec<String> = IMPORTS
        .iter()
        .zip(imported)
        .filter(|(_, have)| !have)
        .map(|(path, _)| line("import", &[quoted(path)]))
        .collect();
    let lint: Vec<String> = LINT
        .iter()
        .zip(enabled)
        .filter(|(_, have)| !have)
        .map(|(task, _)| (*task).to_owned())
        .collect();
    if !imports.is_empty() || !lint.is_empty() {
        let mut wanted = Wanted::default();
        for import in imports {
            wanted.first("import", import);
        }
        if !lint.is_empty() {
            wanted.after("enable", line("enable", &lint));
        }
        add(&mut plan, &docs, &name, "map/run.kdl", RUN_HEAD, wanted)?;
    }
    Ok(plan)
}

/// Plans the delivery entries `release init` adds: a target, where one
/// is given, before the block's targets, and each artifact after its
/// artifacts, in `map/delivery.kdl`.
pub(crate) fn delivery(
    root: &Path,
    target: Option<String>,
    artifacts: Vec<String>,
) -> Result<Plan, String> {
    let docs = read(root)?;
    let mut name = None;
    for doc in &docs {
        let tree = parse(doc)?;
        if let Some(repo) = repos(&tree.block).into_iter().next() {
            name = strings(repo).into_iter().next();
            break;
        }
    }
    let Some(name) = name else {
        return Err("map/ declares no repo block to add the delivery to".into());
    };
    let mut plan = Plan {
        entries: Vec::new(),
        writes: Vec::new(),
    };
    if target.is_none() && artifacts.is_empty() {
        return Ok(plan);
    }
    let mut wanted = Wanted::default();
    if let Some(target) = target {
        wanted.first("target", target);
    }
    for artifact in artifacts {
        wanted.after("artifact", artifact);
    }
    add(
        &mut plan,
        &docs,
        &name,
        "map/delivery.kdl",
        DELIVERY_HEAD,
        wanted,
    )?;
    Ok(plan)
}

/// The kinds of the artifacts the map's repo blocks declare, slashdashed
/// ones left out.
pub(crate) fn artifact_kinds(root: &Path) -> Vec<String> {
    let Ok(docs) = read(root) else {
        return Vec::new();
    };
    let mut kinds = Vec::new();
    for doc in &docs {
        let Ok(tree) = parse(doc) else {
            continue;
        };
        for repo in repos(&tree.block) {
            let Some(block) = repo.children() else {
                continue;
            };
            for node in nodes(block) {
                if node.name.as_str() != Some("artifact") {
                    continue;
                }
                let kind = node
                    .entries()
                    .filter(|entry| !entry.slashdash)
                    .find(|entry| entry.key.as_ref().and_then(|key| key.as_str()) == Some("kind"))
                    .and_then(|entry| entry.value.as_str().map(str::to_owned));
                kinds.extend(kind);
            }
        }
    }
    kinds
}

/// The comment a created `map/delivery.kdl` opens with.
const DELIVERY_HEAD: &str = "// Where the releases go, and the files they ship: one archive per\n// platform, built by relmap (core.release-build).\n";

/// The comment a created `map/git.kdl` opens with.
const GIT_HEAD: &str = "// The git files: .github/ holds the release workflow.\n";
/// The comment a created `map/run.kdl` opens with.
const RUN_HEAD: &str = "// The run libraries, and the lint tasks of the release workflow.\n";

/// Lines to add to one document, each with the kind of node it goes
/// beside.
#[derive(Default)]
struct Wanted {
    lines: Vec<(&'static str, Where, String)>,
}

/// Where a line goes when the block has no node of its kind.
#[derive(Clone, Copy, PartialEq)]
enum Where {
    Start,
    End,
}

impl Wanted {
    fn first(&mut self, kind: &'static str, line: String) {
        self.lines.push((kind, Where::Start, line));
    }

    fn after(&mut self, kind: &'static str, line: String) {
        self.lines.push((kind, Where::End, line));
    }
}

/// Adds `wanted` to `file`'s first `repo` block, or writes the file
/// with a block of its own.
fn add(
    plan: &mut Plan,
    docs: &[Doc],
    name: &str,
    file: &str,
    head: &str,
    wanted: Wanted,
) -> Result<(), String> {
    let existing = docs.iter().find(|doc| doc.file == file);
    let text = match existing {
        Some(doc) => splice(doc, name, &wanted)?,
        None => {
            let mut text = String::from(head);
            block_text(&mut text, name, wanted.lines.iter());
            text
        }
    };
    for (_, _, line) in &wanted.lines {
        plan.entries.push(Entry {
            file: file.to_owned(),
            line: line.clone(),
            creates: existing.is_none(),
        });
    }
    plan.writes.push((file.to_owned(), text));
    Ok(())
}

/// A `repo NAME` block of `lines`, a blank line between kinds.
fn block_text<'w>(
    text: &mut String,
    name: &str,
    lines: impl Iterator<Item = &'w (&'static str, Where, String)>,
) {
    text.push_str("repo ");
    kdlith_parse::write_name(text, name);
    text.push_str(" {\n");
    let mut last = None;
    for (kind, _, line) in lines {
        if last.is_some_and(|last| last != *kind) {
            text.push('\n');
        }
        text.push_str(&indented("    ", line));
        last = Some(*kind);
    }
    text.push_str("}\n");
}

/// `doc`'s text with `wanted` spliced into its first `repo` block, or,
/// where it has none, with a block of its own after what it holds.
fn splice(doc: &Doc, name: &str, wanted: &Wanted) -> Result<String, String> {
    let tree = parse(doc)?;
    let src = doc.text.as_str();
    let Some((repo, children)) = repos(&tree.block).into_iter().find_map(|repo| {
        repo.parts.iter().find_map(|part| match part {
            Part::Children(children) if !children.slashdash => Some((repo, children)),
            _ => None,
        })
    }) else {
        let mut text = src.to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push('\n');
        block_text(&mut text, name, wanted.lines.iter());
        return Ok(text);
    };
    let outer = indent(src, repo.span.start as usize);
    let block = &children.block;
    let inner = nodes(block)
        .first()
        .map(|node| indent(src, node.span.start as usize))
        .unwrap_or_else(|| format!("{outer}    "));
    let open = children.span.start as usize;
    let close = children.span.end as usize - 1;
    // Where the block's end takes a line, and whether `}` must first be
    // moved to a line of its own.
    let line_start = src[..close].rfind('\n').map_or(0, |at| at + 1);
    let (end, end_breaks) = if line_start > open && src[line_start..close].trim().is_empty() {
        (line_start, false)
    } else {
        (close, true)
    };
    let start = match src[open..close].find('\n') {
        Some(at) => (open + at + 1, false),
        None => (end, end_breaks),
    };
    let mut has_nodes = !nodes(block).is_empty();
    // (offset, whether `}` moves first, text), in the order wanted.
    let mut inserts: Vec<(usize, bool, String)> = Vec::new();
    // The lines of one kind go in together.
    let mut groups: Vec<(&str, Where, String)> = Vec::new();
    for (kind, place, line) in &wanted.lines {
        let text = indented(&inner, line);
        match groups.last_mut() {
            Some((last, _, lines)) if last == kind => lines.push_str(&text),
            _ => groups.push((kind, *place, text)),
        }
    }
    for (kind, place, text) in groups {
        let last = nodes(block)
            .into_iter()
            .rfind(|node| node.name.as_str() == Some(kind));
        match (last, place) {
            (Some(node), _) => {
                let after = line_end(src, node.span.end as usize);
                inserts.push((after.0, after.1, text));
            }
            (None, Where::Start) => {
                let gap = if has_nodes && start.0 != end {
                    "\n"
                } else {
                    ""
                };
                inserts.push((start.0, start.1, format!("{text}{gap}")));
            }
            (None, Where::End) => {
                let gap = if has_nodes { "\n" } else { "" };
                inserts.push((end, end_breaks, format!("{gap}{text}")));
            }
        }
        has_nodes = true;
    }
    // Applied front to back; lines at one offset keep the order wanted.
    inserts.sort_by_key(|(at, _, _)| *at);
    let mut out = String::with_capacity(src.len() + 128);
    let mut from = 0;
    let mut broke = Vec::new();
    for (at, breaks, text) in inserts {
        out.push_str(&src[from..at]);
        if breaks && !broke.contains(&at) {
            out.push('\n');
            broke.push(at);
        }
        out.push_str(&text);
        from = at;
    }
    // A `}` moved to a line of its own is indented as the repo node.
    if broke.contains(&from) && from == close {
        out.push_str(&outer);
    }
    out.push_str(&src[from..]);
    Ok(out)
}

/// Just after the line `at` falls on, and whether the file must first
/// be given the newline it ends without.
fn line_end(src: &str, at: usize) -> (usize, bool) {
    // A node's span takes in the newline that ends it.
    if src[..at].ends_with('\n') {
        return (at, false);
    }
    match src[at..].find('\n') {
        Some(newline) => (at + newline + 1, false),
        None => (src.len(), true),
    }
}

/// The white space a line starts with, up to `at` on it.
fn indent(src: &str, at: usize) -> String {
    let start = src[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let lead = &src[start..at];
    if lead.trim().is_empty() {
        lead.to_owned()
    } else {
        lead.chars().take_while(|c| c.is_whitespace()).collect()
    }
}

/// `entry`, each of its lines indented by `inner`, ending in a newline.
fn indented(inner: &str, entry: &str) -> String {
    let mut text = String::new();
    for line in entry.lines() {
        if !line.is_empty() {
            text.push_str(inner);
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// `name` and its arguments as a line of a block.
fn line(name: &str, args: &[String]) -> String {
    let mut text = name.to_owned();
    for arg in args {
        text.push(' ');
        text.push_str(arg);
    }
    text
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    kdlith_parse::write_string(&mut out, text);
    out
}

/// The `.kdl` documents directly under `map/`, by name.
fn read(root: &Path) -> Result<Vec<Doc>, String> {
    let mut docs = Vec::new();
    let dir = root.join("map");
    let entries = std::fs::read_dir(&dir).map_err(|error| format!("cannot read map/: {error}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "kdl") || !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let file = format!("map/{name}");
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {file}: {error}"))?;
        docs.push(Doc { file, text });
    }
    docs.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(docs)
}

fn parse(doc: &Doc) -> Result<Document<'_>, String> {
    Document::parse(&doc.text).map_err(|error| format!("cannot parse {}: {error}", doc.file))
}

/// The top-level `repo` nodes, slashdashed ones left out.
fn repos<'a, 's>(block: &'a Block<'s>) -> Vec<&'a Node<'s>> {
    nodes(block)
        .into_iter()
        .filter(|node| node.name.as_str() == Some("repo"))
        .collect()
}

/// The nodes of `block`, slashdashed ones left out.
fn nodes<'a, 's>(block: &'a Block<'s>) -> Vec<&'a Node<'s>> {
    block
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Node(node) if !node.slashdash => Some(node),
            _ => None,
        })
        .collect()
}

/// The node's string arguments, slashdashed ones left out.
fn strings(node: &Node<'_>) -> Vec<String> {
    node.entries()
        .filter(|entry| !entry.slashdash && entry.key.is_none())
        .filter_map(|entry| entry.value.as_str().map(str::to_owned))
        .collect()
}
