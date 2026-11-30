//! `relmap map suggest [--check]`: drafts the areas a map should
//! declare from one walk of the repository, or checks that the
//! declared areas still hold everything the walk finds.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use diagnostics::Level;

use run_model::model::On;

use crate::Exit;
use crate::library;
use crate::vet::{self, Surveyed};

/// The files a map is expected to look at: each file a class claims
/// and each file named as a marker, by path. A file of an area
/// declared as fixture data is already looked at, as data.
fn wanted(survey: &Surveyed) -> BTreeSet<&str> {
    survey
        .classified
        .files()
        .filter(|(path, _)| !survey.whole.fixture(path))
        .filter(|(path, placed)| {
            placed.class.is_some()
                || survey
                    .catalog
                    .is_marker_name(path.rsplit('/').next().unwrap_or(path))
        })
        .map(|(path, _)| path)
        .collect()
}

/// The names a directory of test inputs goes by: one so named, or
/// named with one of [`FIXTURE_SUFFIXES`], holds data a check must
/// leave as it is, and is drafted as a fixture area.
const FIXTURE_DIRS: &[&str] = &[
    "fixtures",
    "__fixtures__",
    "testdata",
    "test-data",
    "test_data",
    "__snapshots__",
];

/// The endings of a directory named for the fixtures of something
/// (`parser-fixtures`).
const FIXTURE_SUFFIXES: &[&str] = &["-fixtures", "_fixtures"];

/// Whether a directory's name says it holds test inputs.
fn fixture_name(name: &str) -> bool {
    FIXTURE_DIRS.contains(&name) || FIXTURE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// Print a draft of the map of the repository at `root`. Where the
/// repository has a map: the `area` lines that hold every classified
/// file and marker (each top-level directory holding one, and the files
/// of the root, a whole extension where several files share it and
/// every one of them is wanted; `.` alone when that is everything), a
/// fixture area for each directory named as test inputs are, the run
/// libraries of the ecosystems found that the map does not import, and
/// the opt-in actions whose configuration file the tree holds. Where it
/// has none, a whole map document holding the same, read against every
/// profile of the library.
pub(crate) fn suggest(root: Option<PathBuf>) -> Exit {
    let base = root.clone().unwrap_or_else(|| PathBuf::from("."));
    let has_map = vet::has_map(root.as_deref());
    let survey = if has_map {
        vet::surveyed(root.clone())
    } else {
        vet::surveyed_draft(root.clone())
    };
    let survey = match survey {
        Ok(survey) => survey,
        Err(exit) => return exit,
    };
    let wanted = wanted(&survey);
    let fixtures = fixture_dirs(&survey);
    let in_fixture = |path: &str| {
        survey.whole.fixture(path)
            || fixtures
                .iter()
                .any(|dir| path.starts_with(&format!("{dir}/")))
    };
    // Where there is a map, the files no class of it claims are read
    // against every profile of the library too: one that would claim
    // them is a profile the map should import.
    let library_wide = if has_map {
        vet::surveyed_draft(root).ok()
    } else {
        None
    };
    let drafted = draft(
        &base,
        &survey,
        library_wide.as_ref(),
        &wanted,
        &in_fixture,
        has_map,
    );
    // A file a drafted profile would claim is wanted as much as one the
    // map's classes claim.
    let mut wanted = wanted;
    wanted.extend(drafted.claimed.iter().copied());
    let patterns = area_patterns(&survey, &wanted, &|path| {
        survey.whole.fixture(path)
            || fixtures
                .iter()
                .filter(|dir| !dir.contains('/'))
                .any(|dir| path.starts_with(&format!("{dir}/")))
    });
    if patterns.is_empty() {
        eprintln!(
            "relmap: map suggest found no classified file and no marker to draft an area from"
        );
        return Exit::Findings;
    }
    let mut lines = vec![line(patterns.iter().map(String::as_str), false)];
    let mut fixture_areas: Vec<&str> = survey
        .model
        .areas()
        .filter(|(_, fixture)| *fixture)
        .map(|(pattern, _)| pattern)
        .collect();
    fixture_areas.extend(fixtures.iter().map(String::as_str));
    if !fixture_areas.is_empty() {
        lines.push(line(fixture_areas.into_iter(), true));
    }
    for import in &drafted.imports {
        lines.push(format!("import \"{import}\""));
    }
    if !drafted.enables.is_empty() {
        lines.push(format!("enable {}", drafted.enables.join(" ")));
    }
    if has_map {
        // Configuration files a library declares that the map does not
        // own yet, where adopting them reproduces what they hold.
        lines.extend(crate::files::suggest(&base));
        for text in &lines {
            outln!("{text}");
        }
    } else {
        // A whole document: the imports first, as a map is written.
        let name = repo_name(&base);
        outln!("// A first map, drafted from one walk of the repository: the run");
        outln!("// library of each profile its files or units take, and its areas.");
        outln!("repo {name} {{");
        let (imports, rest): (Vec<&String>, Vec<&String>) =
            lines.iter().partition(|text| text.starts_with("import "));
        for text in imports.into_iter().chain(rest) {
            outln!("    {text}");
        }
        // The git files the core library owns: one the repository writes
        // by hand stays its own, so the first check does not fail on it;
        // one it lacks relmap writes.
        let (kept, absent): (Vec<&str>, Vec<&str>) = [".gitignore", ".gitattributes"]
            .into_iter()
            .partition(|file| base.join(file).exists());
        if !kept.is_empty() {
            outln!(
                "    // {} written by hand: relmap leaves {} alone; `relmap files adopt PATH` takes one over as it is.",
                kept.join(" and "),
                if kept.len() == 1 { "it" } else { "them" }
            );
            let names: Vec<String> = kept
                .iter()
                .map(|file| format!("core.{}", file.trim_start_matches('.')))
                .collect();
            outln!("    disable {}", names.join(" "));
        }
        if !absent.is_empty() {
            outln!(
                "    // relmap writes {}: run `relmap files` once before the first check.",
                absent.join(" and ")
            );
        }
        outln!("}}");
    }
    Exit::Clean
}

/// The area patterns that hold every wanted file outside the fixture
/// data `fixture` says a path is.
fn area_patterns(
    survey: &Surveyed,
    wanted: &BTreeSet<&str>,
    fixture: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut dirs: BTreeSet<&str> = BTreeSet::new();
    let mut other_dirs: BTreeSet<&str> = BTreeSet::new();
    // Each extension of a root file, with how many root files have it
    // and whether every one of them is wanted.
    let mut extensions: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
    let mut files: Vec<&str> = Vec::new();
    let mut other_files = false;
    for path in survey.whole.files().filter(|path| !fixture(path)) {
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
    patterns
}

/// Outermost test-input directories (`fixtures`, `testdata`, …) that
/// hold a file and lie in no declared fixture area. A unit named for
/// fixtures (`parser-fixtures`) is a harness, not data.
fn fixture_dirs(survey: &Surveyed) -> Vec<String> {
    let units: BTreeSet<&str> = survey
        .classified
        .components()
        .map(|(path, _)| path)
        .chain(survey.classified.workspaces().map(|(path, _)| path))
        .collect();
    let mut found: Vec<String> = Vec::new();
    for path in survey.whole.files() {
        if survey.whole.fixture(path) {
            continue;
        }
        let segments: Vec<&str> = path.split('/').collect();
        let Some(at) = (0..segments.len() - 1).find(|at| {
            let name = segments[*at];
            FIXTURE_DIRS.contains(&name)
                || (fixture_name(name) && !units.contains(segments[..=*at].join("/").as_str()))
        }) else {
            continue;
        };
        let dir = segments[..=at].join("/");
        if !found.contains(&dir) {
            found.push(dir);
        }
    }
    found.sort();
    found
}

/// What a map of the surveyed tree would import and enable that the
/// map does not (everything, where there is no map).
struct Drafted<'s> {
    imports: Vec<String>,
    enables: Vec<String>,
    /// The files no class of the map claims that a drafted profile
    /// would.
    claimed: Vec<&'s str>,
}

/// The classes, their tags and the unit kinds of the wanted files
/// outside fixture data: what an action of a drafted library would
/// select.
struct Found<'s> {
    files: Vec<&'s str>,
    /// Each class found, with its tags and the files it claims.
    classes: BTreeMap<&'s str, (BTreeSet<String>, Vec<&'s str>)>,
    kinds: BTreeSet<&'s str>,
}

impl Found<'_> {
    /// Whether `action` selects anything found: for an action on files
    /// or directories, the files it selects; for one on units or
    /// workspaces, none, as for one on the repository.
    fn selected(&self, action: &run_model::model::Action) -> Option<Vec<&str>> {
        let select = &action.select;
        match action.on {
            On::Files | On::Dirs => {
                if select.classes.is_empty() && select.tags.is_empty() {
                    return Some(self.files.clone());
                }
                let hits: Vec<&str> = self
                    .classes
                    .iter()
                    .filter(|(class, (tags, _))| {
                        (select.classes.is_empty() || select.classes.iter().any(|c| c == *class))
                            && (select.tags.is_empty()
                                || select.tags.iter().any(|tag| tags.contains(tag)))
                    })
                    .flat_map(|(_, (_, files))| files.iter().copied())
                    .collect();
                (!hits.is_empty()).then_some(hits)
            }
            On::Units | On::Workspaces => (select.kinds.is_empty()
                || select
                    .kinds
                    .iter()
                    .any(|kind| self.kinds.contains(kind.as_str())))
            .then(Vec::new),
            On::Repo | On::Commits => Some(Vec::new()),
        }
    }

    /// Whether a file named as one of `configs` lies at or above one of
    /// `selected` other than itself: the configuration an action of
    /// that `config` would find.
    fn configured(&self, configs: &[String], selected: &[&str]) -> bool {
        self.files.iter().any(|path| {
            let Some(config) = configs
                .iter()
                .find(|config| *path == config.as_str() || path.ends_with(&format!("/{config}")))
            else {
                return false;
            };
            let dir = &path[..path.len() - config.len()];
            let dir = dir.trim_end_matches('/');
            let is_unit_action = selected.is_empty();
            is_unit_action
                || selected.iter().any(|file| {
                    file != path && (dir.is_empty() || file.starts_with(&format!("{dir}/")))
                })
        })
    }
}

/// The libraries and opt-in actions a map of the surveyed tree takes:
/// a profile's `tools.kdl` where its actions select something, else its
/// `profile.kdl`; an opt-in action where it selects something below its
/// configuration.
fn draft<'s>(
    base: &std::path::Path,
    survey: &'s Surveyed,
    library_wide: Option<&'s Surveyed>,
    wanted: &BTreeSet<&'s str>,
    fixture: &dyn Fn(&str) -> bool,
    has_map: bool,
) -> Drafted<'s> {
    let mut classes: BTreeMap<&str, (BTreeSet<String>, Vec<&str>)> = BTreeMap::new();
    let mut claimed: Vec<&str> = Vec::new();
    let mut detected: BTreeMap<&str, bool> = BTreeMap::new();
    for path in wanted.iter().copied().filter(|path| !fixture(path)) {
        let Some(class) = survey
            .classified
            .file(path)
            .and_then(|placed| placed.class.as_deref())
        else {
            continue;
        };
        classes
            .entry(class)
            .or_insert_with(|| (survey.catalog.class_tags(class), Vec::new()))
            .1
            .push(path);
        // A class read from one directory alone (`in-dir`) names a
        // layout, which a unit of its profile must confirm.
        if let Some(profile) = survey
            .catalog
            .class_profile(class)
            .filter(|_| !survey.catalog.class_in_dir(class))
        {
            detected.entry(profile).or_insert(false);
        }
    }
    if let Some(wide) = library_wide {
        let walked: BTreeSet<&str> = survey.whole.files().collect();
        for (path, placed) in wide.classified.files() {
            let unclaimed = survey
                .classified
                .file(path)
                .is_none_or(|placed| placed.class.is_none());
            let Some(class) = placed.class.as_deref() else {
                continue;
            };
            let Some(profile) = wide
                .catalog
                .class_profile(class)
                .filter(|_| !wide.catalog.class_in_dir(class))
            else {
                continue;
            };
            if !unclaimed || fixture(path) || !walked.contains(path) {
                continue;
            }
            classes
                .entry(class)
                .or_insert_with(|| (wide.catalog.class_tags(class), Vec::new()))
                .1
                .push(path);
            claimed.push(path);
            detected.entry(profile).or_insert(false);
        }
    }
    for (profile, reasons) in survey.classified.profiles() {
        if reasons.iter().any(|why| {
            why.strip_prefix("marker ")
                .is_some_and(|marker| !fixture(marker))
        }) {
            detected.insert(profile, true);
        }
    }
    detected.remove("core");
    let kinds: BTreeSet<&str> = survey
        .classified
        .components()
        .flat_map(|(_, component)| component.kinds())
        .chain(survey.classified.workspaces().flat_map(|(_, kinds)| kinds))
        .collect();
    let found = Found {
        files: survey.whole.files().filter(|path| !fixture(path)).collect(),
        classes,
        kinds,
    };
    let imported_tools: BTreeSet<&str> = survey.declared.library_namespaces().collect();
    let imported: BTreeSet<&str> = survey
        .classified
        .profiles()
        .filter(|(_, reasons)| reasons.iter().any(|why| why == "import"))
        .map(|(profile, _)| profile)
        .collect();
    // Every candidate library read at once, with what the map imports.
    let mut candidates: Vec<String> = std::iter::once("core")
        .chain(detected.keys().copied())
        .chain(imported_tools.iter().copied())
        .filter_map(library::library_import)
        .collect();
    candidates.sort();
    candidates.dedup();
    let declared = vet::declared_draft(
        Some(base.to_path_buf()),
        library::draft_entry("suggest", &candidates),
    )
    .unwrap_or_default();
    let decls = run_model::convert::decls(&declared, &survey.catalog);
    // The opt-in actions to enable, and the namespaces with an action
    // that would run on something found.
    let mut enables: Vec<String> = Vec::new();
    let mut running: BTreeSet<String> = BTreeSet::new();
    for (name, resolved) in &decls.actions {
        let action = &resolved.action;
        if action.kind == run_model::model::ActionKind::Run || !action.labels.is_empty() {
            continue;
        }
        let Some(selected) = found.selected(action) else {
            continue;
        };
        let state = declared.state(name);
        let on = state == Some(run_model::State::On)
            && (!action.config_required || found.configured(&action.config, &selected));
        let enable = state == Some(run_model::State::OptIn)
            && !action.config.is_empty()
            && found.configured(&action.config, &selected)
            && survey
                .declared
                .state(name)
                .is_none_or(|state| state == run_model::State::OptIn);
        if enable {
            enables.push(name.clone());
        }
        if on || enable {
            running.insert(run_model::namespace_of(name).to_owned());
        }
    }
    let mut imports = Vec::new();
    for profile in std::iter::once("core").chain(detected.keys().copied()) {
        let tools = format!("$relmap/profiles/{profile}/tools.kdl");
        let whole = profile == "core"
            || running.contains(profile)
            || imported_tools.contains(profile)
            || (detected.get(profile) == Some(&true)
                && library::library_import(profile).as_deref() == Some(tools.as_str()));
        let import = if whole {
            library::library_import(profile)
        } else {
            library::profile_import(profile)
        };
        let Some(import) = import else {
            continue;
        };
        let already = if import.ends_with("/tools.kdl") {
            imported_tools.contains(profile)
        } else {
            imported.contains(profile) || detected.get(profile) == Some(&true)
        };
        if !has_map || !already {
            imports.push(import);
        }
    }
    Drafted {
        imports,
        enables,
        claimed,
    }
}

/// The name a drafted map gives the repository: its directory's name,
/// spelled as a KDL identifier, never one a library is named.
fn repo_name(root: &std::path::Path) -> String {
    let name = root
        .canonicalize()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches('-').to_ascii_lowercase();
    let starts_well = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    if !starts_well {
        return "repo".to_owned();
    }
    if library::library_import(&name).is_some() {
        return format!("{name}-repo");
    }
    name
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
        outln!("failed: map suggest --check areas=0");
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
    outln!(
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
