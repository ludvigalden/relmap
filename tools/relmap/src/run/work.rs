//! Work tests from the command line: the work root walked and its files
//! classified at the paths they mirror, `relmap test --work`, the count
//! a plain `relmap test` leaves out, and the checks `vet map` makes of
//! the work root.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};

use diagnostics::Level;
use map_model::{Finding, Site};
use run_model::Declarations;
use run_model::glob::{join, normalize, parent};
use run_model::model::{ActionKind, Decls};
use run_model::scope::Scope;
use run_model::status::Cause;
use run_model::work::{WorkFile, WorkIndex, WorkRequest, WorkRoot, WorkSpec};

use super::{Request, RunFlags, World, execute_planned, plan_request, refusal_record};
use crate::Exit;
use map_model::{Catalog, Model};

/// The most of one work file read for the test names it declares.
const TEXT_LIMIT: u64 = 4 << 20;

/// Every file under `dir` of `root`, root-relative: `.git` and the
/// directories a tool prunes are not entered, links are not followed.
fn walk(root: &Path, dir: &str, prune: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = join(dir, &name);
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                if name != ".git" && !prune.contains(&name) {
                    walk(root, &path, prune, out);
                }
            }
            Ok(kind) if kind.is_file() || kind.is_symlink() => {
                out.insert(path);
            }
            _ => {}
        }
    }
}

fn read_text(path: &Path) -> String {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let read =
        std::fs::File::open(path).and_then(|file| file.take(TEXT_LIMIT).read_to_end(&mut bytes));
    match read {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// The work root of `decls` walked, whatever git ignores, each file in
/// a binding root classified with the map's classes at the path it
/// mirrors. `None` when no work root is declared.
pub(crate) fn index(
    root: &Path,
    model: &Model,
    catalog: &Catalog,
    decls: &Decls,
) -> Option<WorkIndex> {
    let work = decls.work_root.clone()?;
    let prune: BTreeSet<String> = decls
        .tools
        .values()
        .flat_map(|tool| tool.prune.iter().cloned())
        .collect();
    let mut found = BTreeSet::new();
    if root.join(&work.root).is_dir() {
        walk(root, &work.root, &prune, &mut found);
    }
    let mut bound: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut unbound = Vec::new();
    for path in found {
        match work.bind(&path) {
            Some((binding, mirror)) => bound.entry(binding).or_default().push((path, mirror)),
            None => unbound.push(path),
        }
    }
    let mut files = Vec::new();
    for (binding, members) in bound {
        let tree = map_model::Tree::listed(
            &root.join(&binding),
            members.iter().map(|(_, mirror)| mirror.clone()),
        );
        let classified = map_model::classify(model, catalog, &tree);
        for (path, mirror) in members {
            let class = classified
                .file(&mirror)
                .and_then(|placed| placed.class.clone());
            let tags = class
                .as_deref()
                .map(|class| catalog.class_tags(class).into_iter().collect())
                .unwrap_or_default();
            let text = read_text(&root.join(&path));
            files.push(WorkFile {
                path,
                binding: binding.clone(),
                mirror,
                class,
                tags,
                text,
            });
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Some(WorkIndex {
        root: work,
        files,
        unbound,
    })
}

/// The work blocks of the test actions in effect.
fn specs(decls: &Decls) -> Vec<&WorkSpec> {
    decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled && resolved.action.kind == ActionKind::Test)
        .filter_map(|resolved| resolved.action.work.as_ref())
        .collect()
}

/// The work tests of the index.
fn tests<'a>(index: &'a WorkIndex, decls: &'a Decls) -> impl Iterator<Item = &'a WorkFile> {
    let specs = specs(decls);
    index
        .files
        .iter()
        .filter(move |file| WorkIndex::is_test(file, specs.iter().copied()))
}

/// The note a plain `relmap test` ends with when the work root holds
/// work tests it left out.
pub(crate) fn left_out(world: &World) -> Option<String> {
    let index = index(
        &world.root,
        &world.mapped.model,
        &world.mapped.catalog,
        &world.decls,
    )?;
    let count = tests(&index, &world.decls).count();
    (count > 0).then(|| {
        format!(
            "{count} work test(s) under {} left out: relmap test --work runs them",
            index.root.root
        )
    })
}

/// A work file whose mirrored directory the repository lacks.
fn mirror_missing(
    root: &Path,
    decls: &Decls,
    index: &dyn run_model::index::Index,
    file: &WorkFile,
) -> Option<String> {
    let dir = parent(&file.mirror);
    (dir != "." && !root.join(dir).is_dir() && !run_model::work::mirror_made(decls, index, file))
        .then(|| dir.to_owned())
}

/// What `test --work [PATH…]` asks for, checked: the work tests under
/// the paths (in the work root, or repository paths they mirror), and
/// the scope their mirrored directories make. A refusal has been
/// reported, as a diagnostic and (under `--json`) a record, when this
/// fails.
pub(crate) fn prepare(
    flags: &RunFlags,
    world: &World,
    request: &Request,
) -> Result<(Scope, WorkRequest), Exit> {
    let refuse = |code: &'static diagnostics::Code, message: String, at: &str, exit: Exit| {
        eprintln!(
            "{}",
            diagnostics::render(Level::Error, code, &message, at, None)
        );
        refusal_record(flags.json, Cause::Usage, exit);
        exit
    };
    let Some(index) = index(
        &world.root,
        &world.mapped.model,
        &world.mapped.catalog,
        &world.decls,
    ) else {
        return Err(refuse(
            &diagnostics::WORK_DECLARATION,
            "the map declares no work root: write work \".work\" in the map, or import the core library, which declares it".to_owned(),
            "map",
            Exit::Usage,
        ));
    };
    let mut paths = Vec::new();
    let mut failed = false;
    for given in &request.paths {
        let trimmed = given.trim_end_matches('/');
        let trimmed = if trimmed.is_empty() { "." } else { trimmed };
        let joined = if trimmed.starts_with('/') {
            None
        } else {
            normalize(&join(&world.cwd, trimmed))
        };
        let Some(path) = joined else {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::PATH_OUTSIDE_REPOSITORY,
                    &format!("{given} is outside the repository"),
                    "the request",
                    None
                )
            );
            failed = true;
            continue;
        };
        if path != "." && std::fs::symlink_metadata(world.root.join(&path)).is_err() {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::PATH_MISSING,
                    &format!("{path} does not exist"),
                    "the request",
                    None
                )
            );
            failed = true;
            continue;
        }
        if path != "." {
            paths.push(path);
        }
    }
    if failed {
        refusal_record(flags.json, Cause::Usage, Exit::Usage);
        return Err(Exit::Usage);
    }
    // A work test bound to a directory the repository lacks binds to
    // nothing: the run is refused before anything is placed.
    let tested: BTreeSet<&str> = tests(&index, &world.decls)
        .map(|file| file.path.as_str())
        .collect();
    let mut missing = false;
    for file in index
        .selected(&paths)
        .filter(|file| tested.contains(file.path.as_str()))
    {
        if let Some(dir) = mirror_missing(&world.root, &world.decls, &world.index(), file) {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::WORK_MIRROR_MISSING,
                    &format!(
                        "{} mirrors {}, whose directory {dir} does not exist in the repository",
                        file.path, file.mirror
                    ),
                    &file.path,
                    None
                )
            );
            missing = true;
        }
    }
    if missing {
        refusal_record(flags.json, Cause::Usage, Exit::Usage);
        return Err(Exit::Usage);
    }
    let mut dirs: Vec<String> = index
        .selected(&paths)
        .filter(|file| tested.contains(file.path.as_str()))
        .map(|file| parent(&file.mirror).to_owned())
        .collect();
    dirs.sort();
    dirs.dedup();
    let scope = if dirs.is_empty() || dirs.iter().any(|dir| dir == ".") {
        Scope::whole()
    } else {
        Scope { paths: dirs }
    };
    Ok((scope, WorkRequest { index, paths }))
}

/// `relmap test --work [PATH…]`: the work tests under the paths (in the
/// work root, or repository paths they mirror), placed and run, and
/// nothing else.
pub(crate) fn run(flags: &RunFlags, request: Request) -> Exit {
    let options = flags.options();
    let world = match World::open(flags.root.clone(), flags.json) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let (scope, work) = match prepare(flags, &world, &request) {
        Ok(prepared) => prepared,
        Err(exit) => return exit,
    };
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let mut planned = plan_request(&world, &options, &request, scope);
    planned.work = Some(work);
    execute_planned(&world, &options, &store, &planned)
}

/// The output of `git ARGS` in `root`: `None` when git cannot answer
/// (no git, or no repository there).
fn git(root: &Path, args: &[&str]) -> Option<(i32, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let code = output.status.code()?;
    (code < 128).then(|| (code, String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// What `vet map` says of the work root: one declaration per layer
/// (`RELMAP-WORK007`); once it exists, it must be ignored
/// (`RELMAP-WORK001`) and hold no committed file (`RELMAP-WORK002`); each
/// work test's mirrored directory must exist (`RELMAP-WORK003`).
pub(crate) fn findings(
    declared: &Declarations,
    model: &Model,
    catalog: &Catalog,
    map_index: &map_model::Index,
    root: &Path,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut seen: BTreeMap<run_model::Layer, &Site> = BTreeMap::new();
    for (layer, work) in declared.work_roots() {
        if layer == run_model::Layer::Core {
            continue;
        }
        if let Some(first) = seen.get(&layer) {
            let at = Path::new(first.path()).strip_prefix(root).map_or_else(
                |_| first.path().to_owned(),
                |rest| rest.to_string_lossy().into_owned(),
            );
            findings.push(Finding::new(
                &diagnostics::WORK_DECLARATION,
                format!(
                    "work \"{}\": the {} layer declares a work root already (at {at}); a layer declares one",
                    work.value.root,
                    layer.as_str(),
                ),
                work.site.clone(),
            ));
        } else {
            seen.insert(layer, &work.site);
        }
    }
    let Some(work) = declared.work_root() else {
        return findings;
    };
    let site = work.site.clone();
    let declared_root = WorkRoot::new(work.value.root.as_str(), &work.value.tests);
    if root.join(&declared_root.root).exists() {
        let probe = format!("{}/", declared_root.root);
        if let Some((code, _)) = git(root, &["check-ignore", "-q", "--no-index", &probe])
            && code == 1
        {
            findings.push(Finding::new(
                &diagnostics::WORK_ROOT_NOT_IGNORED,
                format!(
                    "the work root {} is not ignored by git; ignore it (the generated .gitignore does) so no work file is committed",
                    declared_root.root
                ),
                site.clone(),
            ));
        }
        // Committed files: one only staged is the pre-commit hook's to
        // refuse (RELMAP-HOOK006).
        if let Some((0, listed)) = git(
            root,
            &[
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                "HEAD",
                "--",
                &declared_root.root,
            ],
        ) {
            for path in listed.split('\0').filter(|path| !path.is_empty()) {
                findings.push(Finding::new(
                    &diagnostics::WORK_ROOT_TRACKED,
                    format!(
                        "{path} lies under the work root {} and git tracks it; work files are never committed: git rm --cached {path}",
                        declared_root.root
                    ),
                    Site::new(path.to_owned(), None),
                ));
            }
        }
    }
    let decls = {
        let mut decls = run_model::convert::decls(declared);
        decls.work_root = Some(declared_root);
        decls
    };
    let mapped = run_model::mapped::MapIndex::new(map_index, root);
    if let Some(index) = index(root, model, catalog, &decls) {
        for file in tests(&index, &decls) {
            if let Some(dir) = mirror_missing(root, &decls, &mapped, file) {
                findings.push(Finding::new(
                    &diagnostics::WORK_MIRROR_MISSING,
                    format!(
                        "{} mirrors {}, whose directory {dir} does not exist in the repository",
                        file.path, file.mirror
                    ),
                    Site::new(file.path.clone(), None),
                ));
            }
        }
    }
    findings
}
