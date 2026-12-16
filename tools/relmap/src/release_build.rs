//! `relmap release build`: the release workflow's build. Each file is
//! built by its component's build action, packed with what its artifact
//! names and checked; a file artifact is what its build action makes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use map_kdl::types::Artifact;
use run_exec::Options;
use run_model::model::On;
use run_model::scope::Scope;
use serde_json::Value;
use tool_store::{Arch, Os, Platform, Store};

use crate::Exit;
use crate::run::{World, builds_of, run_capturing};

/// What to build, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) out: Option<PathBuf>,
    pub(crate) lines: Vec<String>,
    pub(crate) branch: String,
    pub(crate) targets: Vec<String>,
    pub(crate) build: Option<String>,
}

/// How a file holds what was built.
#[derive(Clone, Copy, PartialEq)]
enum Packing {
    /// A gzipped tar archive with the binaries at its top level, and
    /// the libraries and files its artifact names beside them.
    Tarball,
    /// The one binary itself, under the file's name.
    Binary,
    /// The one file a named build action makes, the same for every
    /// platform.
    File,
}

/// The prefix of the capture key a build action names a shared library
/// under: `cdylib:NAME`, NAME its library's name (`rust.build`'s).
const LIBRARY_CAPTURE: &str = "cdylib:";

/// One file of a release to make on this runner.
struct File {
    version: String,
    component: String,
    artifact: String,
    packing: Packing,
    triple: Option<String>,
    name: String,
}

pub(crate) fn run(args: Args) -> Exit {
    let root = match crate::paths::open_root(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let out = args.out.clone().or_else(|| {
        std::env::var_os("RELEASE_DIR")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    });
    let Some(out) = out else {
        eprintln!(
            "relmap: no directory to write the release's files into: give --out DIR or set RELEASE_DIR"
        );
        return Exit::Usage;
    };
    let decisions = match decisions(&root, &args) {
        Ok(decisions) => decisions,
        Err(exit) => return exit,
    };
    let host = match Platform::detect() {
        Ok(host) => host,
        Err(error) => {
            eprintln!("relmap: cannot tell this runner's platform: {error}");
            return Exit::Usage;
        }
    };
    let (files, skipped) = match wanted(&decisions, &host, &args.targets) {
        Ok(found) => found,
        Err(why) => {
            eprintln!("relmap: {why}");
            return Exit::Usage;
        }
    };
    for (name, why) in &skipped {
        outln!("release build skip {name} ({why})");
    }
    if files.is_empty() {
        if skipped.is_empty() {
            outln!("release build none (no planned release ships files)");
            return Exit::Clean;
        }
        eprintln!(
            "relmap: the release names no file this runner builds ({}): give its runner, or --target",
            here(&host, &args.targets)
        );
        return Exit::Findings;
    }
    if let Err(error) = std::fs::create_dir_all(&out) {
        eprintln!("relmap: cannot make {}: {error}", out.display());
        return Exit::Usage;
    }
    let work = std::env::temp_dir().join(format!("relmap-release-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    if let Err(error) = std::fs::create_dir_all(&work) {
        eprintln!("relmap: cannot make {}: {error}", work.display());
        return Exit::Withheld;
    }
    let exit = build_all(&root, &out, &work, &host, &files, args.build.as_deref());
    let _ = std::fs::remove_dir_all(&work);
    if exit == Exit::Clean {
        outln!(
            "release build wrote={} skipped={} into {}",
            files.len(),
            skipped.len(),
            out.display()
        );
    }
    exit
}

/// The releases to build: the one `RELEASE_DECISION` holds, as the
/// workflow's build job and preflight give it, else what decide plans
/// on `--branch`, each held to `--line`.
fn decisions(root: &Path, args: &Args) -> Result<Vec<Value>, Exit> {
    let wanted = |decision: &Value| {
        args.lines.is_empty()
            || decision["line"]
                .as_str()
                .is_some_and(|line| args.lines.iter().any(|want| want == line))
    };
    if let Some(text) = std::env::var("RELEASE_DECISION")
        .ok()
        .filter(|text| !text.trim().is_empty())
    {
        let decision: Value = serde_json::from_str(&text).map_err(|error| {
            eprintln!("relmap: RELEASE_DECISION is not one of decide's decisions: {error}");
            Exit::Usage
        })?;
        if !wanted(&decision) {
            eprintln!(
                "relmap: RELEASE_DECISION releases {}, which --line does not name",
                decision["line"].as_str().unwrap_or("no line")
            );
            return Err(Exit::Usage);
        }
        return Ok(vec![decision]);
    }
    let exe = std::env::current_exe().map_err(|_| {
        eprintln!("relmap: cannot find relmap's own executable");
        Exit::Withheld
    })?;
    let output = Command::new(exe)
        .args(["decide", "--branch", &args.branch, "--json"])
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|error| {
            eprintln!("relmap: cannot run decide: {error}");
            Exit::Withheld
        })?;
    let document: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
        eprintln!("relmap: decide wrote no document to build from");
        Exit::Withheld
    })?;
    Ok(document["decisions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|decision| decision["decision"] == "release" && wanted(decision))
        .cloned()
        .collect())
}

/// The files this runner builds, and those left to another runner, by
/// name and why.
type Wanted = (Vec<File>, Vec<(String, String)>);

/// The files of `decisions` this runner builds, and those it leaves to
/// another runner; a kind relmap does not make is refused. A file of no
/// platform is the first runner's, so no two runners upload it.
fn wanted(decisions: &[Value], host: &Platform, targets: &[String]) -> Result<Wanted, String> {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    for decision in decisions {
        let version = decision["version"].as_str().unwrap_or_default();
        for component in decision["components"].as_array().into_iter().flatten() {
            let path = component["component"].as_str().unwrap_or_default();
            for publish in component["publish"].as_array().into_iter().flatten() {
                let names = publish["files"].as_array().into_iter().flatten();
                let artifact = publish["artifact"].as_str().unwrap_or_default();
                let kind = publish["kind"].as_str().unwrap_or_default();
                let packing = match kind {
                    "tarball" => Packing::Tarball,
                    "binary" => Packing::Binary,
                    "file" => Packing::File,
                    _ if publish["files"].as_array().is_none_or(Vec::is_empty) => continue,
                    _ => {
                        return Err(format!(
                            "{artifact} ships {kind} files, which relmap release build does not make: name a release-build action of the map's own"
                        ));
                    }
                };
                for file in names {
                    let name = file["name"].as_str().unwrap_or_default().to_owned();
                    let triple = file["platform"].as_str().map(str::to_owned);
                    match &triple {
                        Some(triple) if !builds_here(host, targets, triple) => {
                            skipped.push((name, format!("{triple} is built on another runner")));
                            continue;
                        }
                        None if !first_runner() => {
                            skipped.push((
                                name,
                                "a file of no platform is built on the first runner".to_owned(),
                            ));
                            continue;
                        }
                        _ => {}
                    }
                    files.push(File {
                        version: version.to_owned(),
                        component: path.to_owned(),
                        artifact: artifact.to_owned(),
                        packing,
                        triple,
                        name,
                    });
                }
            }
        }
    }
    Ok((files, skipped))
}

/// Whether this runner is the release's first build runner, which
/// builds the files of no platform: `RELEASE_SLOT`, the workflow's index
/// of the runner among the build runners, is 0, or nothing sets it.
fn first_runner() -> bool {
    std::env::var("RELEASE_SLOT")
        .ok()
        .map(|slot| slot.trim().to_owned())
        .is_none_or(|slot| slot.is_empty() || slot == "0")
}

/// Whether this runner builds the files of `triple`: the targets given,
/// else those of the host's system and architecture, and on an arm64
/// Mac the x86_64 macOS one too, which Rosetta 2 runs.
fn builds_here(host: &Platform, targets: &[String], triple: &str) -> bool {
    if !targets.is_empty() {
        return targets.iter().any(|target| target == triple);
    }
    let arch = match triple.split('-').next() {
        Some("x86_64") => Some(Arch::X64),
        Some("aarch64" | "arm64") => Some(Arch::Arm64),
        _ => None,
    };
    let os = if triple.contains("-apple-darwin") {
        Some(Os::Macos)
    } else if triple.contains("-linux") {
        Some(Os::Linux)
    } else {
        None
    };
    let (Some(arch), Some(os)) = (arch, os) else {
        return false;
    };
    os == host.os
        && (arch == host.arch
            || (host.os == Os::Macos && host.arch == Arch::Arm64 && arch == Arch::X64))
}

/// What this runner builds, as a refusal says it.
fn here(host: &Platform, targets: &[String]) -> String {
    if targets.is_empty() {
        format!(
            "it builds the targets of {} {}",
            host.os_name(),
            host.arch_name()
        )
    } else {
        format!("--target names {}", targets.join(" "))
    }
}

/// Build, pack and check every file, each component once per target and
/// each library once per target; a file artifact by its own build.
fn build_all(
    root: &Path,
    out: &Path,
    work: &Path,
    host: &Platform,
    files: &[File],
    build: Option<&str>,
) -> Exit {
    let world = match World::open(Some(root.to_path_buf()), false) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let mut options = Options::default();
    // A build that asks relmap for the version it presents (a build
    // script running `relmap version`) finds this relmap first.
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        let path = options.env.get("PATH").cloned().unwrap_or_default();
        options.env.insert(
            "PATH".to_owned(),
            format!("{}:{path}", dir.display())
                .trim_end_matches(':')
                .to_owned(),
        );
    }
    let store = match world.store(&options) {
        Ok(store) => store,
        Err(exit) => return exit,
    };
    let head = git_head(root);
    let host_triple = host.triple();
    let declared: BTreeMap<&str, &Artifact> = world
        .mapped
        .model
        .artifacts()
        .map(|artifact| (artifact.name.as_str(), artifact))
        .collect();
    let mut paths: BTreeMap<&str, String> = BTreeMap::new();
    for file in files {
        if paths.contains_key(file.component.as_str()) {
            continue;
        }
        let Some(path) = component_path(&world, &file.component) else {
            eprintln!(
                "relmap: the release names the component {}, which the map does not declare",
                file.component
            );
            return Exit::Usage;
        };
        paths.insert(&file.component, path);
    }
    let builder = Builder {
        world: &world,
        options: &options,
        store: &store,
        host_triple: &host_triple,
    };
    let mut groups: BTreeMap<(&str, Option<&str>), Vec<&File>> = BTreeMap::new();
    let mut singles: Vec<&File> = Vec::new();
    for file in files {
        if file.packing == Packing::File {
            singles.push(file);
            continue;
        }
        groups
            .entry((
                paths[file.component.as_str()].as_str(),
                file.triple.as_deref(),
            ))
            .or_default()
            .push(file);
    }
    let mut actions: BTreeMap<&str, String> = BTreeMap::new();
    let mut libraries: BTreeMap<(String, String), Library> = BTreeMap::new();
    for ((component, triple), files) in groups {
        let action = match actions.get(component) {
            Some(action) => action.clone(),
            None => match build_action(&world, &options, component, build) {
                Ok(action) => {
                    actions.insert(component, action.clone());
                    action
                }
                Err(why) => {
                    eprintln!("relmap: {why}");
                    return Exit::Usage;
                }
            },
        };
        let target = triple.unwrap_or(host_triple.as_str());
        let captures = match builder.run(&action, component, triple, false) {
            Ok(captures) => captures,
            Err((exit, why)) => {
                eprintln!("relmap: {why}");
                return exit;
            }
        };
        let binaries = match binaries(&world, component, &action, &captures) {
            Ok(binaries) => binaries,
            Err(why) => {
                eprintln!("relmap: {component} for {target}: {why}");
                return Exit::Withheld;
            }
        };
        if let Some(triple) = triple
            && let Err(why) = rosetta(host, triple)
        {
            eprintln!("relmap: {why}");
            return Exit::Withheld;
        }
        for file in files {
            // An artifact the map does not declare packs its binaries
            // alone: no library or file of the map goes beside them.
            let (artifact_libraries, artifact_includes): (&[String], &[String]) =
                match declared.get(file.artifact.as_str()) {
                    Some(artifact) => (&artifact.libraries, &artifact.includes),
                    None => (&[], &[]),
                };
            let mut packed = Contents {
                binaries: binaries.clone(),
                libraries: Vec::new(),
                includes: Vec::new(),
            };
            if file.packing == Packing::Tarball {
                for path in artifact_libraries {
                    let key = (path.clone(), target.to_owned());
                    if !libraries.contains_key(&key) {
                        match builder.library(path, &action, triple) {
                            Ok(library) => {
                                libraries.insert(key.clone(), library);
                            }
                            Err((exit, why)) => {
                                eprintln!("relmap: {}: {why}", file.name);
                                return exit;
                            }
                        }
                    }
                    packed.libraries.push(libraries[&key].clone());
                }
                for path in artifact_includes {
                    let source = world.root.join(path);
                    if !source.is_file() {
                        eprintln!(
                            "relmap: {}: {} includes {path}, which is no file of the repository",
                            file.name, file.artifact
                        );
                        return Exit::Usage;
                    }
                    let name = Path::new(path)
                        .file_name()
                        .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
                    packed.includes.push((name, source));
                }
            } else if !artifact_libraries.is_empty() || !artifact_includes.is_empty() {
                eprintln!(
                    "relmap: {}: {} is a binary, which holds its one executable and nothing beside it",
                    file.name, file.artifact
                );
                return Exit::Usage;
            }
            let made = match pack(work, file, &packed) {
                Ok(made) => made,
                Err(why) => {
                    eprintln!("relmap: {}: {why}", file.name);
                    return Exit::Withheld;
                }
            };
            let said = match check(work, file, &made, &packed, head.as_deref()) {
                Ok(said) => said,
                Err(why) => {
                    eprintln!("relmap: {}: {why}", file.name);
                    return Exit::Findings;
                }
            };
            if let Err(error) = move_file(&made, &out.join(&file.name)) {
                eprintln!("relmap: cannot write {}: {error}", file.name);
                return Exit::Withheld;
            }
            outln!(
                "release build wrote {} ({} of {component} by {action} for {target}; {said})",
                file.name,
                file.artifact,
            );
        }
    }
    for file in singles {
        let component = paths[file.component.as_str()].as_str();
        let Some(made) = declared
            .get(file.artifact.as_str())
            .and_then(|artifact| artifact.build.as_ref())
        else {
            eprintln!(
                "relmap: {}: {} names no build, the action that makes the file (build NS.ACTION capture=\"KEY\")",
                file.name, file.artifact
            );
            return Exit::Usage;
        };
        let action = made.action.as_str();
        let captures = match builder.run(action, component, file.triple.as_deref(), true) {
            Ok(captures) => captures,
            Err((exit, why)) => {
                eprintln!("relmap: {why}");
                return exit;
            }
        };
        let Some(built) = captures.get(&(action.to_owned(), made.capture.clone())) else {
            eprintln!(
                "relmap: {}: {action} captured nothing under {} (it captured {})",
                file.name,
                made.capture,
                captured_keys(&captures, action)
            );
            return Exit::Withheld;
        };
        let built = world.root.join(built);
        let bytes = match std::fs::metadata(&built) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => meta.len(),
            _ => {
                eprintln!(
                    "relmap: {}: {action} captured {} under {}, which is no file with content",
                    file.name,
                    built.display(),
                    made.capture
                );
                return Exit::Findings;
            }
        };
        let staged = work.join(&file.name);
        if let Err(error) = std::fs::copy(&built, &staged) {
            eprintln!("relmap: cannot copy {}: {error}", built.display());
            return Exit::Withheld;
        }
        if let Err(error) = move_file(&staged, &out.join(&file.name)) {
            eprintln!("relmap: cannot write {}: {error}", file.name);
            return Exit::Withheld;
        }
        outln!(
            "release build wrote {} ({} of {component} by {action}, captured as {}; {bytes} bytes)",
            file.name,
            file.artifact,
            made.capture,
        );
    }
    Exit::Clean
}

/// What runs the builds of one release build.
struct Builder<'a> {
    world: &'a World,
    options: &'a Options,
    store: &'a Store,
    host_triple: &'a str,
}

impl Builder<'_> {
    /// Runs `action` over `path` for `triple` (the host's when `None`),
    /// in the release profile where the action takes one, and answers
    /// what it captured. `one_file` is a file artifact's build, which
    /// makes one file for every platform.
    fn run(
        &self,
        action: &str,
        path: &str,
        triple: Option<&str>,
        one_file: bool,
    ) -> Result<BTreeMap<(String, String), String>, (Exit, String)> {
        let Some(resolved) = self.world.decls.actions.get(action) else {
            return Err((
                Exit::Usage,
                format!("no action {action} is in effect in the map"),
            ));
        };
        let takes = |name: &str| {
            resolved
                .action
                .options
                .iter()
                .any(|option| option.name == name && option.value && option.fixed.is_none())
        };
        let host_triple = self.host_triple;
        let mut given = BTreeMap::new();
        if let Some(triple) = triple
            && triple != host_triple
        {
            if !takes("target") {
                return Err((
                    Exit::Usage,
                    format!(
                        "{action} takes no target option, so this {host_triple} runner cannot build {triple} with it"
                    ),
                ));
            }
            given.insert("target".to_owned(), Some(triple.to_owned()));
        }
        if takes("profile") {
            given.insert("profile".to_owned(), Some("release".to_owned()));
        }
        let run_options = Options {
            options: given,
            ..self.options.clone()
        };
        let target = triple.unwrap_or(host_triple);
        if one_file {
            eprintln!("relmap: building {path} with {action}");
        } else {
            eprintln!("relmap: building {path} for {target} with {action}");
        }
        // An action on the repository builds what it builds whatever the
        // path; one on units, files or directories builds the path's.
        let scope = if resolved.action.on == On::Repo {
            Scope::whole()
        } else {
            Scope {
                paths: vec![path.to_owned()],
            }
        };
        let mut report = std::io::stderr();
        run_capturing(
            self.world,
            &run_options,
            self.store,
            action,
            scope,
            Some(&mut report),
        )
        .map_err(|why| (Exit::Withheld, format!("{path} for {target}: {why}")))
    }

    /// Builds the shared library of the unit at `path` for `triple`, by
    /// the unit's build action (the component's, where several build it):
    /// the platform's file name for the `cdylib:NAME` capture's NAME,
    /// beside the captured output.
    fn library(
        &self,
        path: &str,
        component_action: &str,
        triple: Option<&str>,
    ) -> Result<Library, (Exit, String)> {
        let found = builds_of(self.world, self.options, path);
        let action = match found.as_slice() {
            [one] => one.clone(),
            [] => {
                return Err((
                    Exit::Usage,
                    format!(
                        "no build action of the map builds the library {path} (a kind=build action on its unit, such as rust.build)"
                    ),
                ));
            }
            many if many.iter().any(|one| one == component_action) => component_action.to_owned(),
            many => {
                return Err((
                    Exit::Usage,
                    format!(
                        "several build actions build the library {path} ({})",
                        many.join(", ")
                    ),
                ));
            }
        };
        let target = triple.unwrap_or(self.host_triple);
        let captures = self.run(&action, path, triple, false)?;
        let named: Vec<(&str, &str)> = captures
            .iter()
            .filter(|((of, key), _)| *of == action && key.starts_with(LIBRARY_CAPTURE))
            .map(|((_, key), value)| (&key[LIBRARY_CAPTURE.len()..], value.as_str()))
            .collect();
        let (name, built) = match named.as_slice() {
            [one] => *one,
            [] => {
                return Err((
                    Exit::Withheld,
                    format!(
                        "{action} built no shared library of {path} for {target}: it captured nothing under {LIBRARY_CAPTURE}NAME (a crate of crate-type cdylib, as rust.build captures it)"
                    ),
                ));
            }
            many => {
                let names: Vec<&str> = many.iter().map(|(name, _)| *name).collect();
                return Err((
                    Exit::Withheld,
                    format!(
                        "{action} built several shared libraries over {path} for {target} ({}), so which one it ships is not known",
                        names.join(", ")
                    ),
                ));
            }
        };
        let platform = library_file(name, target);
        let built = self.world.root.join(built);
        let beside = built
            .parent()
            .map_or_else(|| PathBuf::from(&platform), |dir| dir.join(&platform));
        if !beside.is_file() {
            return Err((
                Exit::Withheld,
                format!(
                    "{action} built no {platform} for {target} beside {}",
                    built.display()
                ),
            ));
        }
        Ok(Library {
            unit: path.to_owned(),
            name: platform,
            path: beside,
            target: target.to_owned(),
        })
    }
}

/// A shared library a tarball packs: the unit that builds it, its file
/// name on its platform, where the build left it, and its target.
#[derive(Clone)]
struct Library {
    unit: String,
    name: String,
    path: PathBuf,
    target: String,
}

/// What one file packs: the binaries by name, the libraries, and the
/// repository's files by the name each takes in the archive.
struct Contents {
    binaries: Vec<(String, PathBuf)>,
    libraries: Vec<Library>,
    includes: Vec<(String, PathBuf)>,
}

impl Contents {
    /// Every name the archive holds, in the order packed.
    fn names(&self) -> Vec<&str> {
        self.binaries
            .iter()
            .map(|(name, _)| name.as_str())
            .chain(self.libraries.iter().map(|library| library.name.as_str()))
            .chain(self.includes.iter().map(|(name, _)| name.as_str()))
            .collect()
    }
}

/// The keys `action` captured, as a refusal lists them.
fn captured_keys(captures: &BTreeMap<(String, String), String>, action: &str) -> String {
    let keys: Vec<&str> = captures
        .keys()
        .filter(|(of, _)| of == action)
        .map(|(_, key)| key.as_str())
        .collect();
    if keys.is_empty() {
        "nothing".to_owned()
    } else {
        keys.join(", ")
    }
}

/// The path of the component a decision names by its key (the declared
/// `key`, else its path with every `/` as `-`), or by its path.
fn component_path(world: &World, named: &str) -> Option<String> {
    let identities = &world.mapped.identities;
    if world.mapped.model.components().any(|path| path == named) {
        return Some(named.to_owned());
    }
    identities.units().find_map(|(path, unit)| {
        let key = unit.key.clone().unwrap_or_else(|| path.replace('/', "-"));
        (key == named).then(|| path.to_owned())
    })
}

/// The build action of `component`: the one given, else the one
/// kind=build action of the map that builds it.
fn build_action(
    world: &World,
    options: &Options,
    component: &str,
    given: Option<&str>,
) -> Result<String, String> {
    if let Some(action) = given {
        return Ok(action.to_owned());
    }
    let found = builds_of(world, options, component);
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!(
            "no build action of the map builds {component} (a kind=build action on its units, such as rust.build): give one with --build"
        )),
        many => Err(format!(
            "several build actions build {component} ({}): give one with --build",
            many.join(", ")
        )),
    }
}

/// The executables to ship of `component`, by name: its binaries as the
/// map names them, each as the build captured it; or, where the map
/// names none, every executable the build captured (a shared library's
/// capture is none).
fn binaries(
    world: &World,
    component: &str,
    action: &str,
    captures: &BTreeMap<(String, String), String>,
) -> Result<Vec<(String, PathBuf)>, String> {
    let captured: BTreeMap<&str, &str> = captures
        .iter()
        .filter(|((of, key), _)| of == action && !key.starts_with(LIBRARY_CAPTURE))
        .map(|((_, key), value)| (key.as_str(), value.as_str()))
        .collect();
    let named: Vec<&str> = world
        .mapped
        .identities
        .unit(component)
        .map(|unit| unit.binaries().0)
        .unwrap_or_default();
    let names: Vec<&str> = if named.is_empty() {
        captured.keys().copied().collect()
    } else {
        named
    };
    let mut found = Vec::new();
    for name in &names {
        let Some(path) = captured.get(name) else {
            let have: Vec<&str> = captured.keys().copied().collect();
            return Err(format!(
                "{action} captured no executable named {name} (it captured {})",
                if have.is_empty() {
                    "none".to_owned()
                } else {
                    have.join(", ")
                }
            ));
        };
        let path = PathBuf::from(path);
        let path = if path.is_absolute() {
            path
        } else {
            world.root.join(path)
        };
        found.push(((*name).to_owned(), path));
    }
    if found.is_empty() {
        return Err(format!("{action} captured no executable"));
    }
    Ok(found)
}

/// The file made in `work` from what was built.
fn pack(work: &Path, file: &File, packed: &Contents) -> Result<PathBuf, String> {
    let made = work.join(&file.name);
    match file.packing {
        Packing::Binary | Packing::File => {
            let [(name, path)] = packed.binaries.as_slice() else {
                return Err(format!(
                    "a binary artifact ships one executable, and {} has {}",
                    file.component,
                    packed.binaries.len()
                ));
            };
            copy_executable(path, &made).map_err(|error| format!("cannot copy {name}: {error}"))?;
        }
        Packing::Tarball => {
            let names = packed.names();
            for (at, name) in names.iter().enumerate() {
                if names[..at].contains(name) {
                    return Err(format!(
                        "the archive would hold two files named {name}; a binary, a library and an included file each need a name of their own"
                    ));
                }
            }
            let stage = work.join(format!("{}.stage", file.name));
            std::fs::create_dir_all(&stage).map_err(|error| error.to_string())?;
            for (name, path) in &packed.binaries {
                copy_executable(path, &stage.join(name))
                    .map_err(|error| format!("cannot copy {}: {error}", path.display()))?;
            }
            for library in &packed.libraries {
                copy_executable(&library.path, &stage.join(&library.name))
                    .map_err(|error| format!("cannot copy {}: {error}", library.path.display()))?;
            }
            for (name, path) in &packed.includes {
                copy_readable(path, &stage.join(name))
                    .map_err(|error| format!("cannot copy {}: {error}", path.display()))?;
            }
            let status = Command::new("tar")
                .arg("-C")
                .arg(&stage)
                .arg("-czf")
                .arg(&made)
                .args(&names)
                .status()
                .map_err(|error| format!("cannot run tar: {error}"))?;
            if !status.success() {
                return Err(format!("tar could not pack it ({status})"));
            }
        }
    }
    Ok(made)
}

/// The file holds what was packed: each binary answers `--version` with
/// the release's version, each library is a shared object of its target
/// and each included file is the repository's. Returns what it found.
fn check(
    work: &Path,
    file: &File,
    made: &Path,
    packed: &Contents,
    head: Option<&str>,
) -> Result<String, String> {
    let (dir, programs): (PathBuf, Vec<PathBuf>) = match file.packing {
        Packing::Binary | Packing::File => (work.to_path_buf(), vec![made.to_path_buf()]),
        Packing::Tarball => {
            let smoke = work.join(format!("{}.smoke", file.name));
            std::fs::create_dir_all(&smoke).map_err(|error| error.to_string())?;
            let status = Command::new("tar")
                .arg("-C")
                .arg(&smoke)
                .arg("-xzf")
                .arg(made)
                .status()
                .map_err(|error| format!("cannot run tar: {error}"))?;
            if !status.success() {
                return Err(format!("tar could not unpack it ({status})"));
            }
            let mut found: Vec<String> = std::fs::read_dir(&smoke)
                .map_err(|error| error.to_string())?
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            found.sort();
            let mut wanted: Vec<String> = packed.names().into_iter().map(str::to_owned).collect();
            wanted.sort();
            if found != wanted {
                return Err(format!(
                    "it holds {}, not {}",
                    found.join(" "),
                    wanted.join(" ")
                ));
            }
            let programs = packed
                .binaries
                .iter()
                .map(|(name, _)| smoke.join(name))
                .collect();
            (smoke, programs)
        }
    };
    let mut said = Vec::new();
    let mut last = String::new();
    for program in programs {
        let shown = program
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let output = Command::new(&program)
            .arg("--version")
            .output()
            .map_err(|error| format!("cannot run {shown} --version: {error}"))?;
        let line = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !output.status.success() {
            return Err(format!(
                "{shown} --version failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        reports(&line, &file.version, head)
            .map_err(|why| format!("it holds a {shown} that says {line:?}, {why}"))?;
        last = line;
    }
    said.push(format!("--version: {last}"));
    for library in &packed.libraries {
        let what = shared_object(&dir.join(&library.name), &library.target).map_err(|why| {
            format!(
                "it holds a {} (of {}) that is {why}",
                library.name, library.unit
            )
        })?;
        said.push(format!("{}: {what}", library.name));
    }
    for (name, source) in &packed.includes {
        let shipped = std::fs::read(dir.join(name)).map_err(|error| error.to_string())?;
        let original = std::fs::read(source).map_err(|error| error.to_string())?;
        if shipped != original {
            return Err(format!(
                "it holds a {name} that is not {}",
                source.display()
            ));
        }
        said.push(format!("{name}: included"));
    }
    Ok(said.join("; "))
}

/// The file name a shared library named `name` takes on `target`:
/// `libNAME.dylib` on Apple's systems, `NAME.dll` on Windows, else
/// `libNAME.so`.
fn library_file(name: &str, target: &str) -> String {
    if target.contains("-apple-") {
        format!("lib{name}.dylib")
    } else if target.contains("-windows") {
        format!("{name}.dll")
    } else {
        format!("lib{name}.so")
    }
}

/// The machine a target's first part names, as ELF's `e_machine` and
/// Mach-O's `cputype` give it, with its word size: `None` for one relmap
/// does not know.
fn machine(target: &str) -> Option<(&'static str, u16, Option<u32>, u8)> {
    let arch = target.split('-').next().unwrap_or_default();
    Some(match arch {
        "x86_64" => ("x86_64", 62, Some(0x0100_0007), 64),
        "aarch64" | "arm64" => ("aarch64", 183, Some(0x0100_000c), 64),
        "i686" | "i586" | "i386" => ("x86", 3, Some(7), 32),
        "riscv64gc" | "riscv64" => ("riscv64", 243, None, 64),
        "powerpc64le" | "powerpc64" => ("powerpc64", 21, None, 64),
        "s390x" => ("s390x", 22, None, 64),
        "loongarch64" => ("loongarch64", 258, None, 64),
        arm if arm.starts_with("arm") || arm.starts_with("thumb") => ("arm", 40, None, 32),
        _ => return None,
    })
}

/// Whether the file at `path` is a shared library of `target`, read from
/// its header: an ELF shared object of the target's machine, or on an
/// Apple target a Mach-O dynamic library of its CPU. What it is, said.
fn shared_object(path: &Path, target: &str) -> Result<String, String> {
    let Some((arch, elf_machine, macho_cpu, bits)) = machine(target) else {
        return Err(format!(
            "built for {target}, whose machine relmap does not know to check it against"
        ));
    };
    let mut head = [0u8; 64];
    let read = {
        use std::io::Read;
        let mut opened = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let mut read = 0;
        while read < head.len() {
            match opened.read(&mut head[read..]) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(error) => return Err(error.to_string()),
            }
        }
        read
    };
    let head = &head[..read];
    if target.contains("-apple-") {
        let Some(cpu) = macho_cpu else {
            return Err(format!(
                "built for {target}, which has no Mach-O CPU type relmap knows"
            ));
        };
        let word = |at: usize| {
            head.get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let magic = word(0);
        let wanted_magic = if bits == 64 { 0xfeed_facf } else { 0xfeed_face };
        if magic != Some(wanted_magic) {
            return Err("no Mach-O file of the target's word size".to_owned());
        }
        if word(4) != Some(cpu) {
            return Err(format!(
                "a Mach-O file of CPU type {:#x}, not {arch}'s",
                word(4).unwrap_or_default()
            ));
        }
        if word(12) != Some(6) {
            return Err(format!(
                "a Mach-O file of type {}, not a dynamic library (MH_DYLIB)",
                word(12).unwrap_or_default()
            ));
        }
        return Ok(format!("Mach-O {arch} dynamic library"));
    }
    if target.contains("-windows") {
        return Err(format!(
            "built for {target}; relmap checks shared libraries of ELF and Mach-O targets only"
        ));
    }
    if head.len() < 20 || head[..4] != [0x7f, b'E', b'L', b'F'] {
        return Err("no ELF file".to_owned());
    }
    let class = match head[4] {
        1 => 32,
        2 => 64,
        other => return Err(format!("an ELF file of class {other}")),
    };
    if class != bits {
        return Err(format!(
            "a {class}-bit ELF file, not a {bits}-bit one of {arch}"
        ));
    }
    let half = |at: usize| {
        let pair = [head[at], head[at + 1]];
        if head[5] == 2 {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    };
    let kind = half(16);
    if kind != 3 {
        return Err(format!(
            "an ELF file of type {kind}, not a shared object (ET_DYN)"
        ));
    }
    let found = half(18);
    if found != elf_machine {
        return Err(format!(
            "an ELF shared object of machine {found}, not {arch}'s ({elf_machine})"
        ));
    }
    Ok(format!("ELF {class}-bit {arch} shared object"))
}

/// Whether a `--version` line reports `version`: a word is the version
/// (after a `v`, if any), alone or with its commit (`+g`, or `.g` after
/// build metadata, and 12 hex digits), which must be HEAD's.
fn reports(said: &str, version: &str, head: Option<&str>) -> Result<(), String> {
    let separator = if version.contains('+') { ".g" } else { "+g" };
    for word in said.split_whitespace() {
        let word = word.strip_prefix('v').unwrap_or(word);
        if word == version {
            return Ok(());
        }
        let Some(commit) = word
            .strip_prefix(version)
            .and_then(|rest| rest.strip_prefix(separator))
        else {
            continue;
        };
        if commit.len() != 12 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        return match head {
            Some(head) if !head.starts_with(commit) => Err(format!(
                "built from commit {commit}, not from HEAD ({})",
                &head[..12.min(head.len())]
            )),
            _ => Ok(()),
        };
    }
    Err(format!("not version {version}"))
}

/// HEAD of the checkout at `root`, where it has one.
fn git_head(root: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    let head = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !head.is_empty()).then_some(head)
}

/// On an arm64 Mac, the x86_64 build runs under Rosetta 2, which a
/// hosted runner may not have yet: there it is installed, elsewhere its
/// absence is refused.
fn rosetta(host: &Platform, triple: &str) -> Result<(), String> {
    if !(host.os == Os::Macos && host.arch == Arch::Arm64 && triple.starts_with("x86_64-")) {
        return Ok(());
    }
    let runs = || {
        Command::new("arch")
            .args(["-x86_64", "/usr/bin/true"])
            .status()
            .is_ok_and(|status| status.success())
    };
    if runs() {
        return Ok(());
    }
    let hint = "softwareupdate --install-rosetta --agree-to-license";
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return Err(format!(
            "Rosetta 2 is not installed, so the {triple} build cannot run to check its version: {hint}"
        ));
    }
    let installed = Command::new("softwareupdate")
        .args(["--install-rosetta", "--agree-to-license"])
        .status()
        .is_ok_and(|status| status.success());
    if installed && runs() {
        Ok(())
    } else {
        Err(format!("Rosetta 2 could not be installed ({hint})"))
    }
}

/// Copy an executable, made executable by everyone who may read it.
fn copy_executable(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Copy a file, made readable by everyone and writable by its owner.
fn copy_readable(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

/// Move `from` to `to`, copying where they lie on different devices.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)
}
