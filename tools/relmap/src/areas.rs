//! `relmap map suggest [--check]`: the areas a map should declare,
//! drafted from one walk of the whole repository, and the check that
//! the areas a map declares still hold everything such a walk finds.
//! The walk leaves out what every walk does: what git ignores, what
//! the map excludes or declares untracked, the directories tools
//! create, another repository's work tree, and symbolic links.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use diagnostics::Level;

use crate::Exit;
use crate::vet::{self, Surveyed};

/// The files a map is expected to look at: each file a class claims
/// and each file named as a marker, by path. A file of an area
/// declared as fixture data is already looked at, as data.
fn wanted(survey: &Surveyed) -> BTreeSet<&str> {
    let markers = survey.catalog.marker_names();
    survey
        .classified
        .files()
        .filter(|(path, _)| !survey.whole.fixture(path))
        .filter(|(path, placed)| {
            placed.class.is_some() || markers.contains(path.rsplit('/').next().unwrap_or(path))
        })
        .map(|(path, _)| path)
        .collect()
}

/// Print the `area` lines that hold every classified file and marker
/// of the repository at `root`: each top-level directory holding one,
/// and the files of the root, a whole extension where several files
/// share it and every one of them is wanted; `.` alone when that is
/// everything.
pub(crate) fn suggest(root: Option<PathBuf>) -> Exit {
    let draft = !vet::has_map(root.as_deref());
    let name = repo_name(root.as_deref());
    let survey = match if draft {
        vet::surveyed_draft(root)
    } else {
        vet::surveyed(root)
    } {
        Ok(survey) => survey,
        Err(exit) => return exit,
    };
    let wanted = wanted(&survey);
    let mut dirs: BTreeSet<&str> = BTreeSet::new();
    let mut other_dirs: BTreeSet<&str> = BTreeSet::new();
    // Each extension of a root file, with how many root files have it
    // and whether every one of them is wanted.
    let mut extensions: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
    let mut files: Vec<&str> = Vec::new();
    let mut other_files = false;
    for path in survey
        .whole
        .files()
        .filter(|path| !survey.whole.fixture(path))
    {
        let is_wanted = wanted.contains(path);
        match path.split_once('/') {
            Some((dir, _)) => {
                if is_wanted {
                    dirs.insert(dir);
                } else {
                    other_dirs.insert(dir);
                }
            }
            None => {
                if let Some(extension) = extension(path) {
                    let entry = extensions.entry(extension).or_insert((0, true));
                    entry.0 += 1;
                    entry.1 &= is_wanted;
                }
                if is_wanted {
                    files.push(path);
                } else {
                    other_files = true;
                }
            }
        }
    }
    let everything = !other_files && other_dirs.iter().all(|dir| dirs.contains(dir));
    let mut patterns: Vec<String> = Vec::new();
    if everything && !(dirs.is_empty() && files.is_empty()) {
        patterns.push(".".to_owned());
    } else {
        patterns.extend(dirs.iter().map(|dir| (*dir).to_owned()));
        let mut named: BTreeSet<String> = BTreeSet::new();
        for file in files {
            let collapses = |extension: &&str| {
                extensions
                    .get(extension)
                    .is_some_and(|(count, all)| *count > 1 && *all)
            };
            match extension(file).filter(collapses) {
                Some(extension) => named.insert(format!("*.{extension}")),
                None => named.insert(file.to_owned()),
            };
        }
        // Whole extensions first, then single files, each in byte order.
        patterns.extend(named.iter().filter(|name| name.starts_with('*')).cloned());
        patterns.extend(named.iter().filter(|name| !name.starts_with('*')).cloned());
    }
    if patterns.is_empty() {
        eprintln!(
            "relmap: map suggest found no classified file and no marker to draft an area from"
        );
        return Exit::Findings;
    }
    if draft {
        // A repository with no map yet: a whole first document, the
        // libraries of the profiles whose classes or kinds its files
        // take, then its areas.
        println!("// A first map, drafted from one walk of the repository: the run");
        println!("// library of each profile its files or units take, and its areas.");
        println!("repo {name} {{");
        for import in drafted_imports(&survey) {
            println!("    import \"$relmap/profiles/{import}\"");
        }
        println!("    {}", line(patterns.iter().map(String::as_str), false));
        println!("}}");
        return Exit::Clean;
    }
    println!("{}", line(patterns.iter().map(String::as_str), false));
    let fixtures: Vec<&str> = survey
        .model
        .areas()
        .filter(|(_, fixture)| *fixture)
        .map(|(pattern, _)| pattern)
        .collect();
    if !fixtures.is_empty() {
        println!("{}", line(fixtures.into_iter(), true));
    }
    Exit::Clean
}

/// The documents a first map imports: the core run library, then for
/// each other profile that declares a class some file takes, or a kind
/// some unit or workspace is, its run library where it has one, else
/// its profile. A class read from one directory alone (`in-dir`) names
/// a layout, which a unit of its profile must confirm.
fn drafted_imports(survey: &Surveyed) -> Vec<String> {
    let catalog = &survey.catalog;
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for (_, placed) in survey.classified.files() {
        if let Some(profile) = placed
            .class
            .as_deref()
            .filter(|class| !catalog.class_in_dir(class))
            .and_then(|class| catalog.class_profile(class))
        {
            used.insert(profile);
        }
    }
    for (_, component) in survey.classified.components() {
        used.extend(
            component
                .kinds()
                .filter_map(|kind| catalog.kind_profile(kind)),
        );
    }
    for (_, kinds) in survey.classified.workspaces() {
        used.extend(kinds.filter_map(|kind| catalog.kind_profile(kind)));
    }
    let libraries: BTreeMap<&str, bool> = crate::library::profile_names().into_iter().collect();
    let document = |profile: &str| {
        if libraries.get(profile).copied().unwrap_or(false) {
            format!("{profile}/tools.kdl")
        } else {
            format!("{profile}/profile.kdl")
        }
    };
    let mut imports = vec![document("core")];
    imports.extend(
        used.into_iter()
            .filter(|profile| *profile != "core")
            .map(document),
    );
    imports
}

/// The name a drafted map gives the repository: its directory's, as a
/// bare word where KDL allows one, else quoted.
fn repo_name(root: Option<&std::path::Path>) -> String {
    let dir = root
        .unwrap_or_else(|| std::path::Path::new("."))
        .canonicalize()
        .ok()
        .and_then(|dir| {
            dir.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "repository".to_owned());
    let bare = dir
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && dir
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if bare {
        dir
    } else {
        format!("\"{}\"", dir.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// Fail when a classified file or a marker of the repository at `root`
/// lies outside every area its map declares: one finding per directory
/// that no area reaches into, and one per file beside an area.
pub(crate) fn check(root: Option<PathBuf>) -> Exit {
    let survey = match vet::surveyed(root) {
        Ok(survey) => survey,
        Err(exit) => return exit,
    };
    let declared = survey.model.areas().count();
    if declared == 0 {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::NO_AREAS,
                "the map declares no area, so no file is read; add area lines to a map document (relmap map suggest drafts them)",
                "map",
                None,
            )
        );
        println!("failed: map suggest --check areas=0");
        return Exit::Findings;
    }
    let roots: Vec<&str> = survey.areas.roots().map(|(root, _)| root).collect();
    // Each path outside every area that stands for what lies at or
    // below it, with the wanted files it stands for.
    let mut outside: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for path in wanted(&survey) {
        if survey.areas.in_area(path) {
            continue;
        }
        outside
            .entry(outermost(path, &roots))
            .or_default()
            .push(path);
    }
    for (at, held) in &outside {
        let what = match held.as_slice() {
            [only] if only == at => "no area holds the file".to_owned(),
            [only] => format!("no area reaches {only}"),
            _ => format!(
                "no area reaches the {} classified files and markers below it, {} among them",
                held.len(),
                held[0]
            ),
        };
        let pattern = at;
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::OUTSIDE_AREAS,
                &format!("{at} lies outside every area: {what}; add area \"{pattern}\""),
                at,
                None,
            )
        );
    }
    let verdict = if outside.is_empty() { "ok" } else { "failed" };
    println!(
        "{verdict}: map suggest --check areas={declared} outside={}",
        outside.len()
    );
    if outside.is_empty() {
        Exit::Clean
    } else {
        Exit::Findings
    }
}

/// The shortest prefix of `path` that no area root lies at or below:
/// the directory, or the file itself, that a new area would name.
fn outermost(path: &str, roots: &[&str]) -> String {
    let segments: Vec<&str> = path.split('/').collect();
    for end in 1..=segments.len() {
        let prefix = segments[..end].join("/");
        let reaches = roots
            .iter()
            .any(|root| *root == prefix || root.starts_with(&format!("{prefix}/")));
        if !reaches {
            return prefix;
        }
    }
    path.to_owned()
}

/// The extension of a root file's name: what follows its last dot,
/// when the name does not start with it.
fn extension(name: &str) -> Option<&str> {
    name.rsplit_once('.')
        .filter(|(stem, extension)| !stem.is_empty() && !extension.is_empty())
        .map(|(_, extension)| extension)
}

/// One `area` node holding `patterns`.
fn line<'a>(patterns: impl Iterator<Item = &'a str>, fixture: bool) -> String {
    let quoted: Vec<String> = patterns.map(|pattern| format!("\"{pattern}\"")).collect();
    let role = if fixture { " role=fixture" } else { "" };
    format!("area {}{role}", quoted.join(" "))
}
