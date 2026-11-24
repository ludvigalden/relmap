//! Placing work tests: an overlay in the task's scratch, rendered files,
//! or a work copy outside the repository. The repository is never
//! written; a work copy is repaired from its manifest on next use.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use run_model::glob::{join, parent};
use run_model::outcome::{Reading, TaskResult};
use run_model::plan::{self, Task};
use run_model::status::Cause;
use run_model::work::{self, EditMethod, PlaceMethod, WorkItem, WorkRow, WorkTask};
use serde_json::{Map, Value};

use crate::exec::{Cx, How, Ran, run_form};
use crate::proc::Cancel;
use crate::scratch::TaskDirs;

/// What a failed placement makes of a task.
pub(crate) fn refused(cause: Cause, detail: String) -> Ran {
    Ran::refused(TaskResult::new(String::new()).fail(cause, detail))
}

fn at(root: &Path, path: &str) -> PathBuf {
    if path == "." {
        root.to_path_buf()
    } else {
        root.join(path)
    }
}

/// Runs a work task: places its work tests, runs its form, reads the
/// results back onto the work files.
pub(crate) fn run(
    cx: &Cx<'_>,
    task: &Task,
    dirs: &TaskDirs,
    cancel: &Cancel,
) -> (Ran, Vec<WorkRow>) {
    let Some(work) = task.work.as_deref() else {
        return (
            refused(Cause::WorkPlacement, "the task places nothing".to_owned()),
            Vec::new(),
        );
    };
    let ran = match work.method {
        PlaceMethod::Overlay => overlay(cx, task, work, dirs, cancel),
        PlaceMethod::Template => template(cx, task, work, dirs, cancel),
        PlaceMethod::Copy => copy(cx, task, work, dirs, cancel),
        PlaceMethod::Project => project(cx, task, work, dirs, cancel),
    };
    let mut ran = ran;
    let output = ran.result.excerpt.clone();
    let (result, rows) = work::settle(
        task,
        std::mem::replace(&mut ran.result, TaskResult::new(String::new())),
        &output,
    );
    ran.result = result;
    (ran, rows)
}

fn verdict<'a>(task: &Task, place: (&'a Path, &'a [String])) -> How<'a> {
    How {
        form: task.form,
        reading: Reading::Verdict,
        place,
        stem: "run",
    }
}

/// The path of a file the way the tool spells it: the canonical form of
/// its directory, which must exist, and its name.
fn canonical(path: &Path) -> PathBuf {
    if let Ok(found) = fs::canonicalize(path) {
        return found;
    }
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => fs::canonicalize(dir)
            .map(|dir| dir.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

// ---- overlay ----------------------------------------------------------

fn overlay(cx: &Cx<'_>, task: &Task, work: &WorkTask, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    let repo = &cx.repo;
    let mut mapping = Map::new();
    for item in &work.items {
        let placed = at(repo, &item.placed);
        if fs::symlink_metadata(&placed).is_ok() {
            return refused(
                Cause::WorkPlacedExists,
                format!(
                    "{} exists: an overlay of {} would shadow it",
                    item.placed, item.source
                ),
            );
        }
        let placed = canonical(&placed);
        let source = canonical(&at(repo, &item.source));
        mapping.insert(
            placed.to_string_lossy().into_owned(),
            Value::String(source.to_string_lossy().into_owned()),
        );
    }
    // The key the tool reads the mapping under is the library's to say;
    // vet reports a rule that names none.
    let Some(key) = work.mapping.clone() else {
        return refused(
            Cause::WorkPlacement,
            "the overlay rule declares no mapping key (mapping json { object KEY })".to_owned(),
        );
    };
    let mut document = Map::new();
    document.insert(key, Value::Object(mapping));
    let dir = dirs.scratch.join("work");
    let written = fs::create_dir_all(&dir).and_then(|()| {
        fs::write(
            dir.join("overlay.json"),
            serde_json::to_string(&Value::Object(document)).unwrap_or_default(),
        )
    });
    if let Err(error) = written {
        return refused(
            Cause::WorkPlacement,
            format!("the overlay mapping was not written: {error}"),
        );
    }
    run_form(
        cx,
        task,
        &task.argv,
        verdict(task, (repo.as_path(), cx.roots.as_slice())),
        dirs,
        cancel,
    )
}

// ---- template ---------------------------------------------------------

fn template(cx: &Cx<'_>, task: &Task, work: &WorkTask, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    if let Err(detail) = rendered(cx, task, work, dirs) {
        return refused(Cause::WorkPlacement, detail);
    }
    run_form(
        cx,
        task,
        &task.argv,
        verdict(task, (cx.repo.as_path(), cx.roots.as_slice())),
        dirs,
        cancel,
    )
}

/// Renders a template's files into the task's scratch; the error says
/// which could not be written.
pub(crate) fn rendered(
    cx: &Cx<'_>,
    task: &Task,
    work: &WorkTask,
    dirs: &TaskDirs,
) -> Result<(), String> {
    let repo = cx.repo.to_string_lossy().into_owned();
    let dir = dirs.scratch.join("work");
    if let Err(error) = fs::create_dir_all(&dir) {
        return Err(format!("the template directory was not made: {error}"));
    }
    let shown = dir.to_string_lossy().into_owned();
    for (name, text) in &work.files {
        let rendered = work::render(text, &|placeholder| {
            work::template_value(task, work, placeholder, &repo, &shown)
        });
        if let Err(error) = fs::write(dir.join(name), rendered) {
            return Err(format!("{name} was not rendered: {error}"));
        }
    }
    Ok(())
}

// ---- project ----------------------------------------------------------

/// Runs a work project where it lies: its directory is the task's root,
/// so the paths its tool prints are read from there, and the caches of
/// its tools scoped to the checkout are keyed by `work`, apart from
/// what the checkout's own tasks built.
fn project(cx: &Cx<'_>, task: &Task, work: &WorkTask, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    let Some(dir) = work.source_dir.as_deref() else {
        return refused(
            Cause::WorkPlacement,
            "the work project names no directory".to_owned(),
        );
    };
    let root = canonical(Path::new(dir));
    if !root.is_dir() {
        return refused(
            Cause::WorkPlacement,
            format!("the work project {dir} is not a directory"),
        );
    }
    let roots = vec![root.to_string_lossy().into_owned()];
    run_form(
        cx,
        task,
        &task.argv,
        verdict(task, (root.as_path(), roots.as_slice())),
        dirs,
        cancel,
    )
}

// ---- copy -------------------------------------------------------------

/// The manifest of a work copy: what each file of it holds, what is
/// linked, and what relmap placed or edited.
#[derive(Default)]
struct Manifest {
    /// Each file of the copy: its digest, size and modification time as
    /// written.
    files: BTreeMap<String, (String, u64, i64)>,
    links: BTreeMap<String, String>,
    placed: BTreeSet<String>,
    edited: BTreeSet<String>,
}

const MANIFEST: &str = "manifest.json";
const TREE: &str = "tree";

impl Manifest {
    fn read(path: &Path) -> Manifest {
        let Ok(text) = fs::read_to_string(path) else {
            return Manifest::default();
        };
        let Ok(Value::Object(document)) = serde_json::from_str::<Value>(&text) else {
            return Manifest::default();
        };
        let mut manifest = Manifest::default();
        if let Some(Value::Object(files)) = document.get("files") {
            for (path, entry) in files {
                let (Some(digest), Some(size), Some(mtime)) = (
                    entry.get("digest").and_then(Value::as_str),
                    entry.get("size").and_then(Value::as_u64),
                    entry.get("mtime").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                manifest
                    .files
                    .insert(path.clone(), (digest.to_owned(), size, mtime));
            }
        }
        if let Some(Value::Object(links)) = document.get("links") {
            for (path, target) in links {
                if let Some(target) = target.as_str() {
                    manifest.links.insert(path.clone(), target.to_owned());
                }
            }
        }
        let list = |key: &str| -> BTreeSet<String> {
            document
                .get(key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        manifest.placed = list("placed");
        manifest.edited = list("edited");
        manifest
    }

    /// Writes the manifest through a temporary file and a rename.
    fn write(&self, path: &Path, source: &Path, group: &str) -> io::Result<()> {
        let mut files = Map::new();
        for (file, (digest, size, mtime)) in &self.files {
            files.insert(
                file.clone(),
                serde_json::json!({ "digest": digest, "size": size, "mtime": mtime }),
            );
        }
        let document = serde_json::json!({
            "version": 1,
            "source": source.to_string_lossy(),
            "group": group,
            "files": files,
            "links": self.links,
            "placed": self.placed,
            "edited": self.edited,
        });
        let text = serde_json::to_string_pretty(&document).unwrap_or_default();
        atomic_write(path, text.as_bytes())
    }
}

/// Writes a file through a temporary name in its directory and a
/// rename, so a reader never sees it half written.
fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = dir.join(format!(".{name}.relmap-work-{}", std::process::id()));
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn stamp(path: &Path) -> Option<(u64, i64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    meta.is_file().then(|| {
        (
            meta.size(),
            meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
        )
    })
}

/// Where a work copy lives: `$XDG_CACHE_HOME/relmap/work/CHECKOUT/GROUP`
/// (`~/.cache` when the variable is not set), keyed by the BLAKE3 of the
/// checkout's canonical path and of the group's directory.
fn copy_home(cx: &Cx<'_>, group: &str) -> Option<PathBuf> {
    let base = cx
        .options
        .env
        .get("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty() && Path::new(dir).is_absolute())
        .map(PathBuf::from)
        .or_else(|| {
            cx.options
                .env
                .get("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| Path::new(home).join(".cache"))
        })?;
    let key = |text: &str| hex(blake3::hash(text.as_bytes()).as_bytes())[..16].to_owned();
    Some(
        base.join("relmap")
            .join("work")
            .join(key(&cx.repo.to_string_lossy()))
            .join(key(group)),
    )
}

/// Makes `dir` and every missing directory on the way readable by its
/// owner alone (0700), and `dir` itself so whatever made it: a work copy
/// holds the repository's sources.
fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Holds the lock of a work copy until dropped.
struct Locked(#[allow(dead_code)] fs::File);

/// Takes the copy's lock, waiting while another run holds it; `None`
/// when the run is cancelled while it waits.
fn lock(home: &Path, cx: &Cx<'_>, task: &Task, cancel: &Cancel) -> io::Result<Option<Locked>> {
    use rustix::fs::{FlockOperation, flock};
    private_dir(home)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("lock"))?;
    let mut said = false;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(Some(Locked(file))),
            Err(rustix::io::Errno::WOULDBLOCK) | Err(rustix::io::Errno::INTR) => {
                if !said {
                    cx.note(format!(
                        "{}: waited for another run's use of the work copy {}",
                        task.id,
                        home.display()
                    ));
                    said = true;
                }
                if cancel.is_set() || crate::signals::interrupted() {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// What the copy holds: the group's directory whole, and above it only
/// what is read there. Work-test directories, `.git`, nested
/// repositories and secrets are left out; pruned ones are linked.
struct Source {
    files: BTreeSet<String>,
    links: BTreeMap<String, PathBuf>,
}

/// What a work copy takes of the repository besides the group's
/// directory: the names read in the directories above it, and the
/// patterns no copied file may match.
struct Reads {
    /// File names (or paths below a directory, `.cargo/config.toml`),
    /// read at each directory above the group.
    above: BTreeSet<String>,
    /// The `core.secrets` lines.
    secrets: file_model::git::Ignores,
}

/// The names a task reads in the directories above its group: kind
/// markers, `config` names and the files its variables read, all from
/// declarations.
fn reads(cx: &Cx<'_>, task: &Task) -> Reads {
    let mut above = BTreeSet::new();
    let action = cx.decls.action(&task.action);
    let mut kinds: Vec<String> = Vec::new();
    if let Some(action) = action {
        kinds.extend(action.select.kinds.iter().cloned());
        if let Some(run_model::model::Group::Kind(kind)) = &action.group {
            kinds.push(kind.clone());
        }
        above.extend(action.config.iter().cloned());
        let spec_vars = action.work.iter().flat_map(|spec| spec.vars.iter());
        for var in action.vars.iter().chain(spec_vars) {
            for read in &var.reads {
                if !read.file.is_empty() {
                    above.insert(read.file.clone());
                }
            }
        }
    }
    let mut dir = task.group.clone();
    while dir != "." {
        dir = parent(&dir).to_owned();
        for unit in cx.index.units().iter().filter(|unit| unit.root == dir) {
            kinds.extend(unit.kinds.iter().cloned());
        }
        for workspace in cx
            .index
            .workspaces()
            .iter()
            .filter(|workspace| workspace.root == dir)
        {
            kinds.extend(workspace.kinds.iter().cloned());
        }
    }
    for kind in kinds {
        if let Some(markers) = cx.decls.kind_markers.get(&kind) {
            above.extend(markers.iter().cloned());
        }
    }
    Reads {
        above: above
            .into_iter()
            .map(|name| name.trim_start_matches("./").to_owned())
            .filter(|name| !name.is_empty() && !name.split('/').any(|part| part == ".."))
            .collect(),
        secrets: file_model::git::Ignores::root(&cx.decls.secret_files),
    }
}

fn survey(
    repo: &Path,
    group: &str,
    work_dirs: &[&str],
    prune: &BTreeSet<String>,
    reads: &Reads,
) -> Source {
    let mut source = Source {
        files: BTreeSet::new(),
        links: BTreeMap::new(),
    };
    let skip = |path: &str, name: &str, dir: bool| {
        name == ".git" || work_dirs.contains(&path) || reads.secrets.ignored(path, dir)
    };
    // The group's directory, walked whole.
    let mut pending = vec![group.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(at(repo, &dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let path = join(&dir, &name);
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if skip(&path, &name, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                if prune.contains(&name) {
                    source.links.insert(path, at(repo, &join(&dir, &name)));
                } else if fs::symlink_metadata(entry.path().join(".git")).is_err() {
                    // Another repository's work tree is not the group's.
                    pending.push(path);
                }
            } else if kind.is_file() || kind.is_symlink() {
                source.files.insert(path);
            }
        }
    }
    // Each directory above it: only what is read there.
    let mut dir = group.to_owned();
    while dir != "." {
        dir = parent(&dir).to_owned();
        for name in &reads.above {
            let path = join(&dir, name);
            if run_model::glob::under(&path, group) || skip(&path, name, false) {
                continue;
            }
            if fs::symlink_metadata(at(repo, &path))
                .is_ok_and(|meta| meta.is_file() || meta.file_type().is_symlink())
            {
                source.files.insert(path);
            }
        }
    }
    source
}

/// The content an edit leaves a file with.
fn edited(
    method: EditMethod,
    text: Option<&str>,
    ops: &[file_model::Edit],
    before: &[u8],
    file: &str,
) -> Result<Vec<u8>, String> {
    match method {
        EditMethod::AppendLine => {
            let mut out = before.to_vec();
            if !out.is_empty() && !out.ends_with(b"\n") {
                out.push(b'\n');
            }
            out.extend_from_slice(text.unwrap_or_default().as_bytes());
            out.push(b'\n');
            Ok(out)
        }
        // Edited in place as an owned file is: comments and layout kept.
        EditMethod::Json | EditMethod::Toml => {
            let format = edit_format(method);
            let text = String::from_utf8_lossy(before);
            if !text.trim().is_empty() && format.read(&text).is_err() {
                let error = format.read(&text).err().unwrap_or_default();
                return Err(format!(
                    "{file} does not read as {}: {error}",
                    format.as_str()
                ));
            }
            file_model::edit_document(format, &text, ops)
                .map(String::into_bytes)
                .map_err(|error| format!("{file}: {error}"))
        }
    }
}

/// The format a structured edit reads and writes its file in.
fn edit_format(method: EditMethod) -> file_model::Format {
    if method == EditMethod::Json {
        file_model::Format::Json
    } else {
        file_model::Format::Toml
    }
}

/// Why a work test could not be placed: the cause and its evidence.
struct Refusal(Cause, String);

impl Refusal {
    fn ran(self) -> Ran {
        refused(self.0, self.1)
    }
}

/// What a work copy holds beyond the repository's files: each placed
/// and edited file's content, the placed paths, the edited paths.
type Desired = (
    BTreeMap<String, Vec<u8>>,
    BTreeSet<String>,
    BTreeSet<String>,
);

/// The content every placed and edited file of the copy takes: the
/// work files at their placed paths, then each work test's edits over
/// the repository's file, in order.
fn desired(
    cx: &Cx<'_>,
    task: &Task,
    work: &WorkTask,
    tree: &Path,
    source: &Source,
) -> Result<Desired, Refusal> {
    let repo = &cx.repo;
    let mut contents: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut placed = BTreeSet::new();
    for item in &work.items {
        if source.files.contains(&item.placed) || source.links.contains_key(&item.placed) {
            return Err(Refusal(
                Cause::WorkPlacedExists,
                format!(
                    "{} exists in the repository: placing {} there would replace it",
                    item.placed, item.source
                ),
            ));
        }
        let bytes = fs::read(at(repo, &item.source)).map_err(|error| {
            Refusal(
                Cause::WorkPlacement,
                format!("{} cannot be read: {error}", item.source),
            )
        })?;
        contents.insert(item.placed.clone(), bytes);
        placed.insert(item.placed.clone());
    }
    let root = tree.to_string_lossy().into_owned();
    let repo_text = repo.to_string_lossy().into_owned();
    // The files a rule renders for each work test: from its unit's root,
    // placed with it.
    for item in work.tests() {
        let value = |name: &str| work::item_value(item, task, name, &root, &repo_text);
        for (name, text) in &item.files {
            let path = join(&item.base, &work::render(name, &value));
            if source.files.contains(&path) || source.links.contains_key(&path) {
                return Err(Refusal(
                    Cause::WorkPlacedExists,
                    format!(
                        "{path} exists in the repository: rendering it for {} would replace it",
                        item.source
                    ),
                ));
            }
            contents.insert(path.clone(), work::render(text, &value).into_bytes());
            placed.insert(path);
        }
    }
    let mut edited_files = BTreeSet::new();
    for item in work.tests() {
        for edit in &item.edits {
            let expand = |template: &str| -> Result<String, Refusal> {
                expand_item(template, item, task, &root, &repo_text)
            };
            let mut candidates = vec![expand(&edit.file)?];
            for fallback in &edit.fallbacks {
                candidates.push(expand(fallback)?);
            }
            let found = candidates.iter().map(|file| {
                let file = file.strip_prefix("./").unwrap_or(file);
                if Path::new(file).is_absolute() {
                    Path::new(file)
                        .strip_prefix(tree)
                        .map(|rest| rest.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| file.to_owned())
                } else {
                    join(&item.base, file)
                }
            });
            let found: Vec<String> = found.collect();
            let Some(file) = found
                .iter()
                .find(|file| contents.contains_key(*file) || source.files.contains(*file))
                .cloned()
            else {
                return Err(Refusal(
                    Cause::WorkPlacement,
                    format!(
                        "edit {} of {} names {}, which the work copy does not hold",
                        edit.method.as_str(),
                        item.source,
                        found.join(", ")
                    ),
                ));
            };
            let before = match contents.get(&file) {
                Some(bytes) => bytes.clone(),
                None => fs::read(at(repo, &file)).map_err(|error| {
                    Refusal(
                        Cause::WorkPlacement,
                        format!("{file} cannot be read: {error}"),
                    )
                })?,
            };
            let text = match &edit.text {
                Some(text) => Some(expand(text)?),
                None => None,
            };
            // A string an operation writes takes the item's values too.
            let mut ops = Vec::with_capacity(edit.ops.len());
            for op in &edit.ops {
                ops.push(expand_op(edit_format(edit.method), op, &expand)?);
            }
            let after = edited(edit.method, text.as_deref(), &ops, &before, &file)
                .map_err(|why| Refusal(Cause::WorkPlacement, why))?;
            contents.insert(file.clone(), after);
            if !placed.contains(&file) {
                edited_files.insert(file);
            }
        }
    }
    Ok((contents, placed, edited_files))
}

/// An operation made ready to apply: what it writes in the file's format
/// read, and every string it writes with the item's placeholders
/// expanded.
fn expand_op(
    format: file_model::Format,
    op: &file_model::Edit,
    expand: &dyn Fn(&str) -> Result<String, Refusal>,
) -> Result<file_model::Edit, Refusal> {
    file_model::resolve(format, op, &mut |text: &str| {
        expand(text).map_err(|Refusal(_, why)| why)
    })
    .map_err(|why| Refusal(Cause::WorkPlacement, why))
}

/// A placeholder of an item's edit expanded; a name nothing gives is a
/// placement failure.
fn expand_item(
    template: &str,
    item: &WorkItem,
    task: &Task,
    root: &str,
    repo: &str,
) -> Result<String, Refusal> {
    let lookup = |name: &str| match work::item_value(item, task, name, root, repo) {
        Some(value) => run_model::expand::Lookup::Value(value),
        None => run_model::expand::Lookup::Unknown,
    };
    run_model::expand::expand(template, &lookup)
        .map(|arg| arg.to_string())
        .map_err(|error| Refusal(Cause::WorkPlacement, format!("{}: {error}", item.source)))
}

/// Brings the copy to the repository's files with the work tests
/// placed: unchanged files stay, changed ones are written through a
/// temporary name and a rename, and extra ones are removed.
fn sync(
    repo: &Path,
    tree: &Path,
    source: &Source,
    contents: &BTreeMap<String, Vec<u8>>,
    manifest: &mut Manifest,
) -> io::Result<()> {
    let mut wanted: BTreeSet<&String> = source.files.iter().collect();
    wanted.extend(contents.keys());
    // Links first: a directory a link replaces is removed.
    for (path, target) in &source.links {
        let place = at(tree, path);
        let current = fs::read_link(&place).ok();
        if current.as_deref() != Some(target.as_path()) {
            if let Ok(meta) = fs::symlink_metadata(&place) {
                if meta.is_dir() {
                    fs::remove_dir_all(&place)?;
                } else {
                    fs::remove_file(&place)?;
                }
            }
            if let Some(dir) = place.parent() {
                fs::create_dir_all(dir)?;
            }
            std::os::unix::fs::symlink(target, &place)?;
        }
        manifest
            .links
            .insert(path.clone(), target.to_string_lossy().into_owned());
    }
    manifest
        .links
        .retain(|path, _| source.links.contains_key(path));
    for path in wanted {
        let place = at(tree, path);
        let link = fs::symlink_metadata(at(repo, path))
            .ok()
            .filter(|meta| meta.file_type().is_symlink() && !contents.contains_key(path));
        if link.is_some() {
            let target = fs::read_link(at(repo, path))?;
            if fs::read_link(&place).ok().as_deref() != Some(target.as_path()) {
                let _ = fs::remove_file(&place);
                if let Some(dir) = place.parent() {
                    fs::create_dir_all(dir)?;
                }
                std::os::unix::fs::symlink(&target, &place)?;
            }
            manifest.files.remove(path);
            continue;
        }
        let bytes = match contents.get(path) {
            Some(bytes) => bytes.clone(),
            None => match fs::read(at(repo, path)) {
                Ok(bytes) => bytes,
                // A file that went away while the copy was made.
                Err(_) => continue,
            },
        };
        let digest = hex(blake3::hash(&bytes).as_bytes());
        let current = stamp(&place);
        let unchanged = matches!(
            (manifest.files.get(path), current),
            (Some((known, size, mtime)), Some((now_size, now_mtime)))
                if *known == digest && *size == now_size && *mtime == now_mtime
        );
        if unchanged {
            continue;
        }
        if fs::symlink_metadata(&place).is_ok_and(|meta| meta.is_dir() && !meta.is_symlink()) {
            fs::remove_dir_all(&place)?;
        }
        atomic_write(&place, &bytes)?;
        if let Ok(meta) = fs::metadata(at(repo, path))
            && !contents.contains_key(path)
        {
            let _ = fs::set_permissions(&place, meta.permissions());
        }
        let (size, mtime) = stamp(&place).unwrap_or((bytes.len() as u64, 0));
        manifest.files.insert(path.clone(), (digest, size, mtime));
    }
    // What the copy holds and should not: files of the repository that
    // are gone, placements of an earlier run, a tool's leftovers.
    let mut present = BTreeSet::new();
    walk_copy(tree, ".", &mut present);
    let keep: BTreeSet<&str> = source
        .files
        .iter()
        .chain(contents.keys())
        .map(String::as_str)
        .collect();
    let mut emptied: BTreeSet<String> = BTreeSet::new();
    for path in present {
        if keep.contains(path.as_str()) || source.links.contains_key(&path) {
            continue;
        }
        let _ = fs::remove_file(at(tree, &path));
        manifest.files.remove(&path);
        emptied.insert(parent(&path).to_owned());
    }
    for dir in emptied {
        let mut dir = dir;
        while dir != "." && fs::remove_dir(at(tree, &dir)).is_ok() {
            dir = parent(&dir).to_owned();
        }
    }
    manifest
        .files
        .retain(|path, _| keep.contains(path.as_str()));
    Ok(())
}

/// Every file and link of the copy, links to directories not followed.
fn walk_copy(tree: &Path, dir: &str, out: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(at(tree, dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = join(dir, &name);
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk_copy(tree, &path, out),
            Ok(_) => {
                out.insert(path);
            }
            Err(_) => {}
        }
    }
}

fn copy(cx: &Cx<'_>, task: &Task, work: &WorkTask, dirs: &TaskDirs, cancel: &Cancel) -> Ran {
    let Some(home) = copy_home(cx, &task.group) else {
        return refused(
            Cause::WorkPlacement,
            "neither XDG_CACHE_HOME nor HOME says where the work copy goes".to_owned(),
        );
    };
    let failed = |what: &str, error: io::Error| {
        refused(
            Cause::WorkPlacement,
            format!("{what} {}: {error}", home.display()),
        )
    };
    let _held = match lock(&home, cx, task, cancel) {
        Ok(Some(held)) => held,
        Ok(None) => {
            return Ran::refused(TaskResult::new(String::new()).fail(
                Cause::Interrupted,
                "ended while waiting for the work copy".to_owned(),
            ));
        }
        Err(error) => return failed("the work copy cannot be locked at", error),
    };
    // The checkout the copies under its key belong to, for `store gc`
    // to remove them once it is gone.
    if let Some(checkout) = home.parent()
        && let Err(error) =
            tool_store::record_checkout(&checkout.join(tool_store::WORK_CHECKOUT_MARKER), &cx.repo)
    {
        return failed("the work copy's checkout cannot be recorded at", error);
    }
    let tree = home.join(TREE);
    if let Err(error) = fs::create_dir_all(&tree) {
        return failed("the work copy cannot be made at", error);
    }
    let tree = fs::canonicalize(&tree).unwrap_or(tree);
    let repo = &cx.repo;
    let prune: BTreeSet<String> = cx
        .decls
        .tools
        .values()
        .flat_map(|tool| tool.prune.iter().cloned())
        .collect();
    let work_dirs: Vec<&str> = cx
        .request
        .work
        .iter()
        .flat_map(|request| request.index.dirs.iter())
        .map(|dir| dir.dir.as_str())
        .collect();
    let source = survey(repo, &task.group, &work_dirs, &prune, &reads(cx, task));
    let (contents, placed, edited_files) = match desired(cx, task, work, &tree, &source) {
        Ok(found) => found,
        Err(refusal) => return refusal.ran(),
    };
    let manifest_path = home.join(MANIFEST);
    let mut manifest = Manifest::read(&manifest_path);
    // What this use places and edits is recorded before the copy
    // changes: whatever ends the run, the next use knows what to put
    // back.
    manifest.placed.extend(placed.iter().cloned());
    manifest.edited.extend(edited_files.iter().cloned());
    if let Err(error) = manifest.write(&manifest_path, repo, &task.group) {
        return failed("the work copy's manifest cannot be written at", error);
    }
    if let Err(error) = sync(repo, &tree, &source, &contents, &mut manifest) {
        return failed("the work copy cannot be brought up to date at", error);
    }
    manifest.placed = placed;
    manifest.edited = edited_files;
    if let Err(error) = manifest.write(&manifest_path, repo, &task.group) {
        return failed("the work copy's manifest cannot be written at", error);
    }
    let _ = fs::create_dir_all(at(&tree, &task.cwd));
    // The task as it runs in the copy: every path from the copy's root.
    let mut request = cx.request.clone();
    request.repo_root = tree.to_string_lossy().into_owned();
    let moved = plan::with_members(cx.decls, cx.index, &request, task, task.members.clone());
    let mut roots = vec![request.repo_root.clone()];
    roots.extend(cx.roots.iter().cloned());
    let ran = run_form(
        cx,
        &moved,
        &moved.argv,
        How {
            form: moved.form,
            reading: Reading::Verdict,
            place: (&tree, &roots),
            stem: "run",
        },
        dirs,
        cancel,
    );
    if cx.options.keep_scratch {
        cx.note(format!(
            "{}: ran in the work copy {}",
            task.id,
            home.display()
        ));
    }
    ran
}
