//! `relmap release init`: give a repository the caller workflow of
//! relmap's reusable release workflow, the map entries it needs and the
//! delivery of its lines' binaries, then derive the version files and
//! run doctor.

use std::path::{Path, PathBuf};

use map_kdl::types::{ArtifactKind, TargetKind};

use crate::Exit;

/// The caller relmap ships, as `.github/caller/relmap.yml` holds it.
const CALLER: &str = include_str!("../../../.github/caller/relmap.yml");

/// Where the caller is written.
const TARGET: &str = ".github/workflows/relmap.yml";

/// What to set up, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) build: Option<String>,
    pub(crate) write: bool,
}

/// The run action of relmap's own release build.
pub(crate) const BUILT_IN: &str = "core.release-build";

/// The platforms a binary's archives are built for when the map names
/// none: Linux and macOS, on x86_64 and arm64.
const PLATFORMS: [&str; 4] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
];

pub(crate) fn run(args: Args) -> Exit {
    let root = match crate::paths::open_root(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let mut steps = crate::preflight::Steps::default();
    let shipped = shipped(&root);
    let build = args.build.clone().or_else(|| {
        shipped
            .as_ref()
            .is_ok_and(|shipped| !shipped.platforms.is_empty())
            .then(|| BUILT_IN.to_owned())
    });
    let runners = match (&build, &shipped) {
        (Some(build), Ok(shipped)) if build == BUILT_IN => runners(&shipped.platforms),
        _ => None,
    };
    let exit = workflow(&root, &args, build.as_deref(), runners.as_deref());
    steps.record("workflow", exit);
    let exit = map_entries(&root, args.write);
    steps.record("map-entries", exit);
    let exit = delivery(&root, &shipped, args.write);
    steps.record("delivery", exit);
    if args.write {
        steps.run("init", "map", &root, &["map".to_owned()]);
    }
    steps.run("init", "doctor", &root, &["doctor".to_owned()]);
    let what = if args.write { "written" } else { "dry-run" };
    steps.close("init", what)
}

/// Add the map entries doctor's `github-untracked` and
/// `workflow-lint-off` findings ask for, where the map lacks them.
fn map_entries(root: &Path, write: bool) -> Exit {
    let plan = match crate::release_map::plan(root) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("relmap: {error}; no map entry was added");
            return Exit::Withheld;
        }
    };
    if plan.entries.is_empty() {
        outln!(
            "init step map-entries kept (map/ tracks .github/ and enables the workflow lint tasks)"
        );
        return Exit::Clean;
    }
    let verb = if write { "added" } else { "would-add" };
    for entry in &plan.entries {
        let new = if entry.creates { " (new file)" } else { "" };
        outln!(
            "init step map-entries {verb} {}{new}: {}",
            entry.file,
            entry.line
        );
    }
    if !write {
        outln!("init step map-entries rerun with --write to add them");
        return Exit::Clean;
    }
    let mut written = Vec::new();
    for (file, text) in &plan.writes {
        if let Err(error) = std::fs::write(root.join(file), text) {
            eprintln!("relmap: cannot write {file}: {error}");
            return Exit::Withheld;
        }
        written.push(file.clone());
    }
    // Laid out as the repository's format actions hold map/ to.
    crate::run::format_written(root, &written, "release init");
    Exit::Clean
}

/// The caller with the build action and its runners filled in, when
/// they are named.
fn caller(build: Option<&str>, runners: Option<&str>) -> Result<String, ()> {
    let mut text = CALLER.to_owned();
    if let Some(action) = build {
        let default = "      # release-build: \"\"\n";
        if !text.contains(default) {
            return Err(());
        }
        text = text.replacen(default, &format!("      release-build: {action}\n"), 1);
    }
    if let Some(runners) = runners {
        let default = "      # release-build-runs-on: \"\"\n";
        if !text.contains(default) {
            return Err(());
        }
        text = text.replacen(
            default,
            &format!("      release-build-runs-on: '{runners}'\n"),
            1,
        );
    }
    Ok(text)
}

/// Write the caller unless a workflow already calls the reusable one.
fn workflow(root: &Path, args: &Args, build: Option<&str>, runners: Option<&str>) -> Exit {
    if let Some(file) = existing(root) {
        outln!(
            "init step workflow kept (.github/workflows/{file} calls relmap's reusable workflow)"
        );
        return Exit::Clean;
    }
    let Ok(text) = caller(build, runners) else {
        eprintln!("relmap: the embedded caller has no release-build line to fill in");
        return Exit::Withheld;
    };
    if !args.write {
        outln!("init step workflow would-write {TARGET} (rerun with --write)");
        out!("{text}");
        return Exit::Clean;
    }
    let path = root.join(TARGET);
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    match written {
        Ok(()) => {
            outln!("init step workflow written {TARGET}");
            Exit::Clean
        }
        Err(error) => {
            eprintln!("relmap: cannot write {TARGET}: {error}");
            Exit::Withheld
        }
    }
}

/// The workflow file that already calls relmap's reusable workflow.
fn existing(root: &Path) -> Option<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(".github/workflows"))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    files.into_iter().find_map(|path| {
        let text = std::fs::read_to_string(&path).ok()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        text.contains(crate::doctor::REUSABLE).then_some(name)
    })
}

/// What the map's lines ship as binaries: the platforms of the archives
/// declared or to be declared, and the artifacts to add.
struct Shipped {
    /// The platforms of every tarball or binary artifact, declared or
    /// added, in the order first met.
    platforms: Vec<String>,
    /// The target to add, where the map has no GitHub release target.
    target: Option<String>,
    /// The artifacts to add, as written.
    artifacts: Vec<String>,
    /// Why no artifact can be added, where one is wanted.
    blocked: Option<String>,
}

/// The binaries of the map's lines (of every component, with no line):
/// an artifact for each that ships nothing yet, and the GitHub release
/// target of origin where the map has none.
fn shipped(root: &Path) -> Result<Shipped, String> {
    let mapped = crate::vet::classified(Some(root.to_path_buf()))
        .map_err(|_| "the map does not read".to_owned())?;
    let model = &mapped.model;
    let mut platforms: Vec<String> = Vec::new();
    for artifact in model.artifacts() {
        if matches!(artifact.kind, ArtifactKind::Tarball | ArtifactKind::Binary) {
            for platform in &artifact.platforms {
                if !platforms.contains(platform) {
                    platforms.push(platform.clone());
                }
            }
        }
    }
    let lines: Vec<&str> = model
        .lines()
        .flat_map(|line| line.components.iter().map(String::as_str))
        .collect();
    let components: Vec<&str> = if lines.is_empty() {
        model
            .components()
            .filter(|path| {
                !path.split('/').any(|part| {
                    matches!(part, "tests" | "test" | "examples" | "benches" | "fixtures")
                })
            })
            .collect()
    } else {
        lines
    };
    let shipping: Vec<(&str, String)> = components
        .into_iter()
        .filter(|path| {
            !model
                .artifacts()
                .any(|a| a.component.as_deref() == Some(*path))
        })
        .filter_map(|path| binary_of(root, &mapped, path).map(|binary| (path, binary)))
        .collect();
    let mut shipped = Shipped {
        platforms,
        target: None,
        artifacts: Vec::new(),
        blocked: None,
    };
    if shipping.is_empty() {
        return Ok(shipped);
    }
    let target = model
        .targets()
        .find(|target| target.kind == TargetKind::GithubRelease)
        .map(|target| short(target.name.as_str()).to_owned());
    let target = match target {
        Some(target) => target,
        None => match crate::doctor::github_repo(root) {
            Some(repo) => {
                let name = if model.targets().any(|t| short(t.name.as_str()) == "github") {
                    "github-release"
                } else {
                    "github"
                };
                shipped.target = Some(format!(
                    "target {name} kind=github-release repo={}",
                    quoted(&repo)
                ));
                name.to_owned()
            }
            None => {
                shipped.blocked = Some(format!(
                    "{} build(s) binaries, and origin is not on GitHub: declare their artifacts and the target they go to in map/delivery.kdl",
                    shipping
                        .iter()
                        .map(|(path, _)| *path)
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
                return Ok(shipped);
            }
        },
    };
    for platform in PLATFORMS {
        if !shipped.platforms.iter().any(|p| p == platform) {
            shipped.platforms.push(platform.to_owned());
        }
    }
    let list = PLATFORMS.map(quoted);
    for (path, binary) in shipping {
        shipped.artifacts.push(format!(
            "artifact {binary}-archive component={} kind=tarball {{\n    name {}\n    checksum sha256\n    platforms {} {} \\\n            {} {}\n    to {target}\n}}",
            quoted(path),
            quoted(&format!("{binary}-{{version}}-{{triple}}.tar.gz")),
            list[0],
            list[1],
            list[2],
            list[3],
        ));
    }
    Ok(shipped)
}

/// The binary `path` builds, where it builds one: the first the map
/// declares, else the one a Rust crate's bin target or a Go main
/// package makes.
fn binary_of(root: &Path, mapped: &crate::vet::Mapped, path: &str) -> Option<String> {
    let unit = mapped.identities.unit(path)?;
    if let Some(declared) = &unit.declared_binaries {
        return declared.first().cloned();
    }
    let dir = root.join(path);
    unit.claims.iter().find_map(|claim| {
        let builds = match claim.kind.as_str() {
            "rust-crate" => {
                dir.join("src/main.rs").is_file()
                    || dir.join("src/bin").is_dir()
                    || std::fs::read_to_string(dir.join("Cargo.toml"))
                        .is_ok_and(|text| text.lines().any(|line| line.trim() == "[[bin]]"))
            }
            "go-binary" => true,
            _ => false,
        };
        builds.then(|| claim.binaries.first().cloned()).flatten()
    })
}

/// The runners of relmap's reusable workflow that build `platforms`, as
/// the caller's release-build-runs-on: none where one has no runner.
fn runners(platforms: &[String]) -> Option<String> {
    let mut runners: Vec<&str> = Vec::new();
    for platform in platforms {
        let runner = if platform.ends_with("-apple-darwin") {
            "macos-15"
        } else if platform.starts_with("x86_64-unknown-linux-") {
            "ubuntu-22.04"
        } else if platform.starts_with("aarch64-unknown-linux-") {
            "ubuntu-22.04-arm"
        } else {
            return None;
        };
        if !runners.contains(&runner) {
            runners.push(runner);
        }
    }
    if runners.is_empty() {
        return None;
    }
    let quoted: Vec<String> = runners
        .iter()
        .map(|runner| format!("\"{runner}\""))
        .collect();
    Some(format!("[{}]", quoted.join(", ")))
}

/// Add the target and the artifacts of the binaries the map ships
/// nothing of yet.
fn delivery(root: &Path, shipped: &Result<Shipped, String>, write: bool) -> Exit {
    let shipped = match shipped {
        Ok(shipped) => shipped,
        Err(why) => {
            outln!("init step delivery skipped ({why})");
            return Exit::Withheld;
        }
    };
    if let Some(why) = &shipped.blocked {
        outln!("init step delivery skipped ({why})");
        return Exit::Clean;
    }
    if shipped.artifacts.is_empty() {
        outln!("init step delivery kept (each binary of the map's lines has an artifact)");
        return Exit::Clean;
    }
    let plan =
        match crate::release_map::delivery(root, shipped.target.clone(), shipped.artifacts.clone())
        {
            Ok(plan) => plan,
            Err(error) => {
                eprintln!("relmap: {error}; no delivery was added");
                return Exit::Withheld;
            }
        };
    let verb = if write { "added" } else { "would-add" };
    for entry in &plan.entries {
        let new = if entry.creates { " (new file)" } else { "" };
        let head = entry.line.lines().next().unwrap_or_default();
        let head = head.strip_suffix(" {").unwrap_or(head);
        outln!("init step delivery {verb} {}{new}: {head}", entry.file);
    }
    if !write {
        outln!("init step delivery rerun with --write to add them");
        return Exit::Clean;
    }
    for (file, text) in &plan.writes {
        if let Err(error) = std::fs::write(root.join(file), text) {
            eprintln!("relmap: cannot write {file}: {error}");
            return Exit::Withheld;
        }
    }
    let written: Vec<String> = plan.writes.iter().map(|(file, _)| file.clone()).collect();
    crate::run::format_written(root, &written, "release init");
    Exit::Clean
}

/// A declaration's name without its repository's qualification.
fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    kdlith_parse::write_string(&mut out, text);
    out
}
