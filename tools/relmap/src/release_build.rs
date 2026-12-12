//! `relmap release build`: the release workflow's build, by relmap. Each
//! file of a release this runner builds is made by its component's build
//! action, packed, and kept once its binaries report the version.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use run_exec::Options;
use run_model::scope::Scope;
use serde_json::Value;
use tool_store::{Arch, Os, Platform};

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
    /// A gzipped tar archive with the binaries at its top level.
    Tarball,
    /// The one binary itself, under the file's name.
    Binary,
}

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
    for (name, triple) in &skipped {
        outln!("release build skip {name} ({triple} is built on another runner)");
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
/// name and target.
type Wanted = (Vec<File>, Vec<(String, String)>);

/// The files of `decisions` this runner builds, and those it leaves to
/// another runner; a file of a kind relmap does not make is refused.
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
                    if let Some(triple) = &triple
                        && !builds_here(host, targets, triple)
                    {
                        skipped.push((name, triple.clone()));
                        continue;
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

/// Build, pack and check every file, each component once per target.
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
    let mut groups: BTreeMap<(&str, Option<&str>), Vec<&File>> = BTreeMap::new();
    for file in files {
        groups
            .entry((
                paths[file.component.as_str()].as_str(),
                file.triple.as_deref(),
            ))
            .or_default()
            .push(file);
    }
    let mut actions: BTreeMap<&str, String> = BTreeMap::new();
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
        let Some(resolved) = world.decls.actions.get(&action) else {
            eprintln!("relmap: no action {action} is in effect in the map");
            return Exit::Usage;
        };
        let takes = |name: &str| {
            resolved
                .action
                .options
                .iter()
                .any(|option| option.name == name && option.value && option.fixed.is_none())
        };
        let mut given = BTreeMap::new();
        if let Some(triple) = triple
            && triple != host_triple
        {
            if !takes("target") {
                eprintln!(
                    "relmap: {action} takes no target option, so this {host_triple} runner cannot build {triple} with it"
                );
                return Exit::Usage;
            }
            given.insert("target".to_owned(), Some(triple.to_owned()));
        }
        if takes("profile") {
            given.insert("profile".to_owned(), Some("release".to_owned()));
        }
        let run_options = Options {
            options: given,
            ..options.clone()
        };
        let target = triple.unwrap_or(host_triple.as_str());
        eprintln!("relmap: building {component} for {target} with {action}");
        let mut report = std::io::stderr();
        let captures = match run_capturing(
            &world,
            &run_options,
            &store,
            &action,
            Scope {
                paths: vec![component.to_owned()],
            },
            Some(&mut report),
        ) {
            Ok(captures) => captures,
            Err(why) => {
                eprintln!("relmap: {component} for {target}: {why}");
                return Exit::Withheld;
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
            let made = match pack(work, file, &binaries) {
                Ok(made) => made,
                Err(why) => {
                    eprintln!("relmap: {}: {why}", file.name);
                    return Exit::Withheld;
                }
            };
            let said = match check(work, file, &made, head.as_deref()) {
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
                "release build wrote {} ({} of {component} by {action} for {target}; --version: {said})",
                file.name,
                file.artifact,
            );
        }
    }
    Exit::Clean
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
/// names none, every executable the build captured.
fn binaries(
    world: &World,
    component: &str,
    action: &str,
    captures: &BTreeMap<(String, String), String>,
) -> Result<Vec<(String, PathBuf)>, String> {
    let captured: BTreeMap<&str, &str> = captures
        .iter()
        .filter(|((of, _), _)| of == action)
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
fn pack(work: &Path, file: &File, binaries: &[(String, PathBuf)]) -> Result<PathBuf, String> {
    let made = work.join(&file.name);
    match file.packing {
        Packing::Binary => {
            let [(name, path)] = binaries else {
                return Err(format!(
                    "a binary artifact ships one executable, and {} has {}",
                    file.component,
                    binaries.len()
                ));
            };
            copy_executable(path, &made).map_err(|error| format!("cannot copy {name}: {error}"))?;
        }
        Packing::Tarball => {
            let stage = work.join(format!("{}.stage", file.name));
            std::fs::create_dir_all(&stage).map_err(|error| error.to_string())?;
            for (name, path) in binaries {
                copy_executable(path, &stage.join(name))
                    .map_err(|error| format!("cannot copy {}: {error}", path.display()))?;
            }
            let status = Command::new("tar")
                .arg("-C")
                .arg(&stage)
                .arg("-czf")
                .arg(&made)
                .args(binaries.iter().map(|(name, _)| name))
                .status()
                .map_err(|error| format!("cannot run tar: {error}"))?;
            if !status.success() {
                return Err(format!("tar could not pack it ({status})"));
            }
        }
    }
    Ok(made)
}

/// Each binary of the file, unpacked from it, answers `--version` with
/// the release's version; what the last one said.
fn check(work: &Path, file: &File, made: &Path, head: Option<&str>) -> Result<String, String> {
    let programs: Vec<PathBuf> = match file.packing {
        Packing::Binary => vec![made.to_path_buf()],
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
            let mut found: Vec<PathBuf> = std::fs::read_dir(&smoke)
                .map_err(|error| error.to_string())?
                .flatten()
                .map(|entry| entry.path())
                .collect();
            found.sort();
            found
        }
    };
    let mut last = String::new();
    for program in programs {
        let shown = program
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let output = Command::new(&program)
            .arg("--version")
            .output()
            .map_err(|error| format!("cannot run {shown} --version: {error}"))?;
        let said = String::from_utf8_lossy(&output.stdout)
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
        reports(&said, &file.version, head)
            .map_err(|why| format!("it holds a {shown} that says {said:?}, {why}"))?;
        last = said;
    }
    Ok(last)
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

/// Move `from` to `to`, copying where they lie on different devices.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)
}
