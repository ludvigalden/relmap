//! `relmap test --work`: resolving its arguments (absolute directories or
//! references the resolver answers), checking each directory, and
//! classifying its files at the paths they mirror.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use diagnostics::Level;
use run_exec::Options;
use run_model::glob::{join, parent};
use run_model::model::{ActionKind, Decls};
use run_model::record::{Counts, SummaryRecord, TestCounts};
use run_model::scope::Scope;
use run_model::status::{Cause, RunState, SkipReason};
use run_model::work::{
    Boundary, RESOLVE_VERSION, Resolver, WorkFile, WorkIndex, WorkLink, WorkRequest, WorkScope,
    WorkSpec, WorkTestDir,
};
use tool_store::Store;

use super::{Request, RunFlags, World, execute_planned, plan_request};
use crate::Exit;
use map_model::{Catalog, Model};

/// The most of one work file read for the test names it declares.
const TEXT_LIMIT: u64 = 4 << 20;

/// The most tracked files of one work-test directory named before the
/// rest are counted.
const TRACKED_SHOWN: usize = 5;

/// A refusal of a work run before anything ran: the reason through the
/// registry, and with `--json` the summary record, which says the run
/// was a work run.
fn refuse(
    json: bool,
    code: &'static diagnostics::Code,
    message: &str,
    at: &str,
    cause: Cause,
    exit: Exit,
) -> Exit {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
    refused(json, cause, exit)
}

/// The summary record of a work run that did not start.
fn refused(json: bool, cause: Cause, exit: Exit) -> Exit {
    if json {
        let summary = SummaryRecord {
            counts: Counts::default(),
            tests: TestCounts::default(),
            tasks: 0,
            state: RunState::Vacuous,
            cause: Some(if exit == Exit::Usage {
                Cause::Usage
            } else {
                cause
            }),
            exit: exit.code(),
            skipped: Vec::new(),
            map_local: Vec::new(),
            failed_by_exit: Vec::new(),
            below_threshold: Vec::new(),
            extra: Vec::new(),
            work: Some(WorkScope {
                dirs: 0,
                tests: 0,
                cases: None,
                boundary: None,
            }),
            unchecked: None,
        };
        outln!("{}", summary.to_json());
    }
    exit
}

/// What a verb's `--work` and paths make of its request: the paths as
/// they are without `--work`; with it, its arguments, none of which may
/// be missing and beside which no path is taken.
pub(crate) fn arguments(
    json: bool,
    work: Option<Vec<String>>,
    paths: Vec<String>,
) -> Result<(Vec<String>, bool), Exit> {
    let Some(arguments) = work else {
        return Ok((paths, false));
    };
    if arguments.is_empty() {
        return Err(refuse(
            json,
            &diagnostics::WORK_NEEDS_ARGUMENT,
            "--work takes an absolute path to a directory of work tests, or a work reference; relmap has no place to default to",
            "the request",
            Cause::Usage,
            Exit::Usage,
        ));
    }
    if !paths.is_empty() {
        return Err(refuse(
            json,
            &diagnostics::WORK_TAKES_NO_PATH,
            &format!(
                "--work runs what its own arguments name; it takes no PATH ({})",
                paths.join(" ")
            ),
            "the request",
            Cause::Usage,
            Exit::Usage,
        ));
    }
    Ok((arguments, true))
}

/// A work-test directory as the request or the resolver names it,
/// before it is checked.
struct Named {
    path: PathBuf,
    /// How it was written, for a diagnostic.
    given: String,
    reference: Option<String>,
    label: Option<String>,
    requested: bool,
}

/// Why the resolver's answer is not one relmap reads.
fn protocol(json: bool, resolver: &Resolver, reason: &str) -> Exit {
    refuse(
        json,
        &diagnostics::WORK_RESOLVE_PROTOCOL,
        &format!(
            "{} answered what relmap does not read: {reason}",
            resolver.tool
        ),
        &resolver.site,
        Cause::WorkResolveProtocol,
        Exit::Withheld,
    )
}

/// What the resolver's document says.
struct Answer {
    dirs: Vec<Named>,
    /// The references whose store is elsewhere, each with its reason.
    unavailable: Vec<(String, String)>,
}

/// The directories the resolver's document names, each checked as the
/// contract says: absolute, an existing directory, named once.
fn answer(document: &str) -> Result<Answer, String> {
    let value: serde_json::Value = serde_json::from_str(document.trim())
        .map_err(|error| format!("its output is not one JSON document ({error})"))?;
    let Some(object) = value.as_object() else {
        return Err("its output is not a JSON object".to_owned());
    };
    match object
        .get("work_resolve")
        .and_then(serde_json::Value::as_u64)
    {
        Some(RESOLVE_VERSION) => {}
        Some(other) => {
            return Err(format!(
                "work_resolve is {other}, and relmap reads version {RESOLVE_VERSION}"
            ));
        }
        None => return Err("it names no work_resolve version".to_owned()),
    }
    let Some(listed) = object.get("dirs").and_then(serde_json::Value::as_array) else {
        return Err("it holds no dirs array".to_owned());
    };
    let text = |entry: &serde_json::Value, key: &str| -> Result<Option<String>, String> {
        match entry.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("{key} of an entry is not a string")),
        }
    };
    let mut dirs: Vec<Named> = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for entry in listed {
        let Some(dir) = text(entry, "dir")? else {
            return Err("an entry of dirs names no dir".to_owned());
        };
        if !dir.starts_with('/') {
            return Err(format!("dir {dir} is not absolute"));
        }
        let Ok(resolved) = std::fs::canonicalize(&dir) else {
            return Err(format!("dir {dir} does not exist"));
        };
        if !resolved.is_dir() {
            return Err(format!("dir {dir} is not a directory"));
        }
        if !seen.insert(resolved.clone()) {
            return Err(format!("dir {dir} is listed twice"));
        }
        let requested = match entry.get("requested") {
            None => false,
            Some(serde_json::Value::Bool(requested)) => *requested,
            Some(_) => return Err("requested of an entry is not a boolean".to_owned()),
        };
        dirs.push(Named {
            path: resolved,
            given: dir,
            reference: text(entry, "ref")?,
            label: text(entry, "label")?,
            requested,
        });
    }
    let mut unavailable = Vec::new();
    match object.get("unavailable") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::Array(entries)) => {
            for entry in entries {
                let Some(reference) = text(entry, "ref")? else {
                    return Err("an entry of unavailable names no ref".to_owned());
                };
                let reason = text(entry, "reason")?.unwrap_or_else(|| "no reason given".to_owned());
                unavailable.push((reference, reason));
            }
        }
        Some(_) => return Err("unavailable is not an array".to_owned()),
    }
    Ok(Answer { dirs, unavailable })
}

/// Asks the declared resolver for the directories of `references`: one
/// process for them all, run in the repository root with the caller's
/// environment and the tool's own. A refusal has been reported when
/// this fails.
fn resolve(
    flags: &RunFlags,
    world: &World,
    options: &Options,
    store: Option<&Store>,
    references: &[String],
) -> Result<Vec<Named>, Exit> {
    let json = flags.json;
    let Some(declared) = &world.decls.work_resolver else {
        return Err(refuse(
            json,
            &diagnostics::WORK_RESOLVER_UNDECLARED,
            &format!(
                "{}: not an absolute path, so a work reference, and the map declares no resolver for one: write work {{ resolve tool=NS.TOOL {{ run … \"{{ref}}\" }} }}, or give --work an absolute path",
                references.join(", ")
            ),
            "map",
            Cause::Usage,
            Exit::Usage,
        ));
    };
    // Diagnostics show the declaration's place from the root.
    let resolver = &Resolver {
        site: declared
            .site
            .strip_prefix(&format!("{}/", world.root.display()))
            .unwrap_or(&declared.site)
            .to_owned(),
        ..declared.clone()
    };
    let opened;
    let store = match store {
        Some(store) => store,
        None => {
            opened = world.store(options)?;
            &opened
        }
    };
    let unusable = |unresolved: &tool_store::Unresolved| {
        let code = run_model::codes::of_tool_failure(unresolved.kind.code())
            .unwrap_or(&diagnostics::TOOL_MISSING);
        refuse(
            json,
            code,
            &format!(
                "the work resolver {}: {}: {}",
                resolver.tool,
                unresolved.kind.code(),
                unresolved.cause
            ),
            &resolver.site,
            Cause::Skip(SkipReason::ToolMissing),
            Exit::Withheld,
        )
    };
    let resolved = store
        .resolve(&resolver.tool)
        .map_err(|unresolved| unusable(&unresolved))?;
    let env = store
        .task_env(&[resolver.tool.as_str()], None)
        .map_err(|unresolved| unusable(&unresolved))?;
    let program = resolved
        .exe()
        .cloned()
        .unwrap_or_else(|| PathBuf::from(run_model::local_name(&resolver.tool)));
    // The caller's environment, so that the resolver finds its store as
    // it always does, less the credentials no tool is given undeclared.
    let withholding = run_model::secret::Withholding::of(&world.decls);
    let inherited = options
        .env
        .iter()
        .filter(|(name, _)| options.env_allow.contains(name) || !withholding.withholds(name));
    let mut command = Command::new(&program);
    command
        .args(resolver.argv(references))
        .current_dir(&world.root)
        .env_clear()
        .envs(inherited)
        .env(
            "PATH",
            env.path_var(options.env.get("PATH").map_or("", String::as_str)),
        )
        .envs(env.vars.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null());
    for name in &env.drop {
        command.env_remove(name);
    }
    let output = command.output().map_err(|error| {
        protocol(
            json,
            resolver,
            &format!("{} could not be started ({error})", program.display()),
        )
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => {}
        Some(code) if stdout.trim().is_empty() => {
            // A refusal: the resolver's own words, then relmap's.
            let said: Vec<&str> = stderr
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            for line in &said {
                eprintln!("{}: {line}", resolver.tool);
            }
            return Err(refuse(
                json,
                &diagnostics::WORK_UNRESOLVED,
                &format!(
                    "{} did not resolve {} (exit {code}): {}",
                    resolver.tool,
                    references.join(", "),
                    said.first().copied().unwrap_or("it said nothing")
                ),
                "the request",
                Cause::Usage,
                Exit::Usage,
            ));
        }
        Some(code) => {
            return Err(protocol(
                json,
                resolver,
                &format!("it exited {code} and wrote a document all the same"),
            ));
        }
        None => return Err(protocol(json, resolver, "it was ended by a signal")),
    }
    let Answer { dirs, unavailable } =
        answer(&stdout).map_err(|reason| protocol(json, resolver, &reason))?;
    if !unavailable.is_empty() {
        for (reference, reason) in &unavailable {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::WORK_UNAVAILABLE,
                    &format!("{reference} is not available here: {reason}"),
                    "the request",
                    None,
                )
            );
        }
        // Nothing runs: a part of what was asked for can pass for the
        // whole.
        return Err(refused(json, Cause::WorkUnavailable, Exit::Withheld));
    }
    Ok(dirs)
}

/// The output of `git ARGS` in `root`: `None` when git cannot answer
/// (no git, or no repository there).
fn git(root: &Path, args: &[&str]) -> Option<(i32, String)> {
    let output = crate::git::command(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let code = output.status.code()?;
    (code < 128).then(|| (code, String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// The files of `dir`, from the root, that git has in the index or in
/// `HEAD`.
fn tracked(root: &Path, dir: &str) -> Vec<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    let listings = [
        git(root, &["ls-files", "-z", "--cached", "--", dir]),
        git(
            root,
            &["ls-tree", "-r", "-z", "--name-only", "HEAD", "--", dir],
        ),
    ];
    for (code, listed) in listings.into_iter().flatten() {
        if code == 0 {
            found.extend(
                listed
                    .split('\0')
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    found.into_iter().collect()
}

/// A named directory checked against the repository: where it lies, and
/// for one inside, that git ignores it and has none of its files. The
/// errors are the refusals, each with its code and the place it names.
fn bounded(
    root: &Path,
    named: Named,
) -> Result<WorkTestDir, Vec<(&'static diagnostics::Code, String)>> {
    let made = |dir: String, boundary: Boundary| WorkTestDir {
        dir,
        boundary,
        reference: named.reference.clone(),
        label: named.label.clone(),
        requested: named.requested,
    };
    if root.starts_with(&named.path) {
        return Err(vec![(
            &diagnostics::WORK_DIR_ESCAPES,
            format!(
                "{} is the repository root or a directory above it; a work-test directory holds work tests only",
                named.given
            ),
        )]);
    }
    let Ok(inside) = named.path.strip_prefix(root) else {
        return Ok(made(
            named.path.to_string_lossy().into_owned(),
            Boundary::Outside,
        ));
    };
    let dir = crate::paths::shown(Path::new(""), inside);
    // Without git nothing can be asked: the run goes on and says so.
    let Some((ignored, _)) = git(
        root,
        &["check-ignore", "-q", "--no-index", "--", &format!("{dir}/")],
    ) else {
        return Ok(made(dir, Boundary::Unchecked));
    };
    let mut refusals = Vec::new();
    if ignored != 0 {
        refusals.push((
            &diagnostics::WORK_DIR_NOT_IGNORED,
            format!(
                "the work-test directory {dir} lies in the repository and git does not ignore it; ignore it, or keep it outside the repository"
            ),
        ));
    }
    let held = tracked(root, &dir);
    for path in held.iter().take(TRACKED_SHOWN) {
        refusals.push((
            &diagnostics::WORK_DIR_TRACKED,
            format!(
                "{path} lies in the work-test directory {dir} and git has it; work files are never committed: git rm --cached {path}"
            ),
        ));
    }
    if held.len() > TRACKED_SHOWN {
        refusals.push((
            &diagnostics::WORK_DIR_TRACKED,
            format!(
                "{} more file(s) of the work-test directory {dir} are in git's index or HEAD",
                held.len() - TRACKED_SHOWN
            ),
        ));
    }
    if refusals.is_empty() {
        Ok(made(dir, Boundary::Checked))
    } else {
        Err(refusals)
    }
}

/// What a walk of one work-test directory finds, each path from the
/// directory: files, and the links not read with what each resolves to.
#[derive(Default)]
struct Walked {
    files: BTreeSet<String>,
    links: Vec<(String, String)>,
}

/// Every file under `dir` of the work-test directory at `base`, not
/// entering `.git`, pruned directories or other work-test directories.
/// A link is read only when it resolves inside; others are listed.
fn walk(
    base: &Path,
    dir: &str,
    prune: &BTreeSet<String>,
    others: &BTreeSet<PathBuf>,
    out: &mut Walked,
) {
    let Ok(entries) = std::fs::read_dir(base.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = join(dir, &name);
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                if name != ".git" && !prune.contains(&name) && !others.contains(&entry.path()) {
                    walk(base, &path, prune, others, out);
                }
            }
            Ok(kind) if kind.is_file() => {
                out.files.insert(path);
            }
            Ok(kind) if kind.is_symlink() => match std::fs::canonicalize(entry.path()) {
                Ok(target) if target.starts_with(base) => {
                    // A link to a directory inside is not entered: its
                    // files are listed where they lie.
                    if target.is_file() {
                        out.files.insert(path);
                    }
                }
                Ok(target) => out
                    .links
                    .push((path, target.to_string_lossy().into_owned())),
                Err(_) => out.links.push((path, "nothing".to_owned())),
            },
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

/// The work-test directories walked, whatever git ignores, each file
/// classified with the map's classes at the path it mirrors.
fn index(
    root: &Path,
    model: &Model,
    catalog: &Catalog,
    decls: &Decls,
    dirs: Vec<WorkTestDir>,
) -> WorkIndex {
    let prune: BTreeSet<String> = decls
        .tools
        .values()
        .flat_map(|tool| tool.prune.iter().cloned())
        .collect();
    let bases: BTreeSet<PathBuf> = dirs.iter().map(|dir| root.join(&dir.dir)).collect();
    let mut files = Vec::new();
    let mut links = Vec::new();
    for dir in &dirs {
        let base = root.join(&dir.dir);
        let mut walked = Walked::default();
        walk(&base, ".", &prune, &bases, &mut walked);
        let tree = map_model::Tree::listed(&base, walked.files.iter().cloned());
        let classified = map_model::classify(model, catalog, &tree);
        for mirror in walked.files {
            let class = classified
                .file(&mirror)
                .and_then(|placed| placed.class.clone());
            let tags = class
                .as_deref()
                .map(|class| catalog.class_tags(class).into_iter().collect())
                .unwrap_or_default();
            files.push(WorkFile {
                path: join(&dir.dir, &mirror),
                dir: dir.dir.clone(),
                text: read_text(&base.join(&mirror)),
                mirror,
                class,
                tags,
            });
        }
        links.extend(walked.links.into_iter().map(|(mirror, target)| WorkLink {
            path: join(&dir.dir, &mirror),
            mirror,
            target,
        }));
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    WorkIndex { dirs, files, links }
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

/// The work tests of the index: what a work project holds is the
/// project's, which runs where it lies and mirrors nothing.
fn tests<'a>(index: &'a WorkIndex, decls: &'a Decls) -> impl Iterator<Item = &'a WorkFile> {
    let specs = specs(decls);
    let projects = run_model::work::project_dirs(index, &run_model::work::project_markers(decls));
    index.files.iter().filter(move |file| {
        run_model::work::project_of(&projects, &file.path).is_none()
            && WorkIndex::is_test(file, specs.iter().copied())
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

/// A work run's request, checked and read.
pub(crate) struct Prepared {
    /// The directories the work tests mirror.
    pub(crate) scope: Scope,
    pub(crate) work: WorkRequest,
    /// The batches of the work cases, by the action that runs them.
    pub(crate) suites: std::collections::BTreeMap<String, run_model::cases::SuiteRun>,
    /// What the run reports of its work cases, where a suite takes any.
    pub(crate) cases: Option<run_exec::CasesContext>,
}

/// What `test --work ARG…` asks for, checked: each argument a work-test
/// directory (an absolute path) or a work reference the resolver turns
/// into some, every directory within its bounds, and the scope the
/// work tests' mirrored directories make. `store` is the run's store,
/// opened here when a reference needs it and none is given. A refusal
/// has been reported, as a diagnostic and (under `--json`) a record,
/// when this fails.
pub(crate) fn prepare(
    flags: &RunFlags,
    world: &World,
    options: &Options,
    store: Option<&Store>,
    request: &Request,
) -> Result<Prepared, Exit> {
    let json = flags.json;
    let mut named: Vec<Named> = Vec::new();
    let mut references: Vec<String> = Vec::new();
    let mut failed = false;
    for given in &request.paths {
        // Only an absolute path is a directory; anything else is the
        // resolver's to read, a relative path included.
        if !given.starts_with('/') {
            references.push(given.clone());
            continue;
        }
        match std::fs::canonicalize(given) {
            Ok(path) if path.is_dir() => named.push(Named {
                path,
                given: given.clone(),
                reference: None,
                label: None,
                requested: true,
            }),
            _ => {
                eprintln!(
                    "{}",
                    diagnostics::render(
                        Level::Error,
                        &diagnostics::WORK_DIR_MISSING,
                        &format!("{given} is not an existing directory"),
                        "the request",
                        None
                    )
                );
                failed = true;
            }
        }
    }
    if failed {
        return Err(refused(json, Cause::Usage, Exit::Usage));
    }
    if !references.is_empty() {
        named.extend(resolve(flags, world, options, store, &references)?);
    }
    // A directory named twice, by its path and by a reference, is one.
    let mut dirs: Vec<WorkTestDir> = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for named in named {
        if !seen.insert(named.path.clone()) {
            continue;
        }
        match bounded(&world.root, named) {
            Ok(dir) => dirs.push(dir),
            Err(refusals) => {
                for (code, message) in refusals {
                    eprintln!(
                        "{}",
                        diagnostics::render(Level::Error, code, &message, "the request", None)
                    );
                }
                failed = true;
            }
        }
    }
    if failed {
        return Err(refused(json, Cause::Usage, Exit::Usage));
    }
    let index = index(
        &world.root,
        &world.mapped.model,
        &world.mapped.catalog,
        &world.decls,
        dirs,
    );
    // The work cases of the directories, found before anything is
    // planned. A case that would pass for another refuses the run: the
    // identity of a case is its id, whatever path defines it.
    let found = match super::workcases::discover(world, &index, &options.only) {
        Ok(found) => found,
        Err(collisions) => {
            for message in &collisions {
                eprintln!(
                    "{}",
                    diagnostics::render(
                        Level::Error,
                        &diagnostics::WORK_CASE_COLLIDES,
                        message,
                        "the request",
                        None
                    )
                );
            }
            return Err(refused(json, Cause::Usage, Exit::Usage));
        }
    };
    if let Some((first, second)) = index.collision() {
        return Err(refuse(
            json,
            &diagnostics::WORK_MIRROR_COLLIDES,
            &format!(
                "{} and {} both mirror {}; within a run a mirrored path belongs to one work file",
                first.path, second.path, first.mirror
            ),
            &second.path,
            Cause::Usage,
            Exit::Usage,
        ));
    }
    // A work test bound to a directory the repository lacks binds to
    // nothing: the run is refused before anything is placed.
    let mut missing = false;
    for file in tests(&index, &world.decls) {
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
        return Err(refused(json, Cause::Usage, Exit::Usage));
    }
    let mut mirrored: Vec<String> = tests(&index, &world.decls)
        .map(|file| parent(&file.mirror).to_owned())
        .collect();
    mirrored.sort();
    mirrored.dedup();
    let scope = if mirrored.is_empty() || mirrored.iter().any(|dir| dir == ".") {
        Scope::whole()
    } else {
        Scope { paths: mirrored }
    };
    Ok(Prepared {
        scope,
        work: WorkRequest {
            index,
            cases: found.cases,
        },
        suites: found.suites,
        cases: found.context,
    })
}

/// `relmap test --work ARG…`: the work tests of the directories the
/// arguments name, placed and run, and nothing else.
pub(crate) fn run(flags: &RunFlags, request: Request) -> Exit {
    let mut options = flags.options();
    let world = match World::open(flags.root.clone(), flags.json) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    if let Some(exit) = super::refuse_unknown_labels(&world, &options.with, flags.json) {
        return exit;
    }
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let prepared = match prepare(flags, &world, &options, Some(&store), &request) {
        Ok(prepared) => prepared,
        Err(exit) => return exit,
    };
    options.suites = prepared.suites;
    // A run that hands work cases to a suite's engine keeps what a
    // suite run keeps: the evidence tree, and the check that the engine
    // wrote nothing to the tree.
    if let Some(cases) = prepared.cases {
        let before = super::guard::snapshot(&world.root);
        match super::suites::evidence_tree(&world, &mut options, &request) {
            Ok(Some(tree)) => {
                if let Some((_, id)) = cases.summary.iter().find(|(key, _)| key == "selection_id")
                    && let Ok(id) = serde_json::from_str::<serde_json::Value>(id)
                {
                    tree.set("selection_id", id);
                }
                let lines = cases.records.join("\n") + "\n";
                let _ = tree.write("selection.ndjson", lines.as_bytes());
                let _ = tree.begin();
                options.evidence = Some(tree);
            }
            Ok(None) => {}
            Err(exit) => return exit,
        }
        if let Some(before) = before {
            let root = world.root.clone();
            options.postlude = Some(run_exec::Postlude(std::sync::Arc::new(move || {
                super::guard::verdict(&root, &before).map(|record| (record, Vec::new()))
            })));
        }
        options.cases = Some(std::sync::Arc::new(cases));
    }
    let mut planned = plan_request(&world, &options, &request, prepared.scope);
    // The arguments named directories, not paths of the request.
    planned.work = Some(prepared.work);
    execute_planned(&world, &options, &store, &planned)
}
