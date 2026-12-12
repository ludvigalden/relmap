//! `relmap release init`: give a repository the caller workflow of
//! relmap's reusable release workflow and the map entries it needs,
//! then derive the version files and run doctor.

use std::path::{Path, PathBuf};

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

pub(crate) fn run(args: Args) -> Exit {
    let root = match crate::paths::open_root(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let mut steps = crate::preflight::Steps::default();
    let exit = workflow(&root, &args);
    steps.record("workflow", exit);
    let exit = map_entries(&root, args.write);
    steps.record("map-entries", exit);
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

/// The caller with the build action filled in, when one is named.
fn caller(build: Option<&str>) -> Result<String, ()> {
    let Some(action) = build else {
        return Ok(CALLER.to_owned());
    };
    let default = "      # release-build: \"\"\n";
    if !CALLER.contains(default) {
        return Err(());
    }
    Ok(CALLER.replacen(default, &format!("      release-build: {action}\n"), 1))
}

/// Write the caller unless a workflow already calls the reusable one.
fn workflow(root: &Path, args: &Args) -> Exit {
    if let Some(file) = existing(root) {
        outln!(
            "init step workflow kept (.github/workflows/{file} calls relmap's reusable workflow)"
        );
        return Exit::Clean;
    }
    let Ok(text) = caller(args.build.as_deref()) else {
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
