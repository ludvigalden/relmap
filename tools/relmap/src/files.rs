//! `relmap files`: owned files written, checked, adopted and explained,
//! shared with `check`, `fix` and pre-commit. An existing file that
//! differs is left alone (`RELMAP-FILE004`) until adopted or forced.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use diagnostics::{Code, Level};
use file_model::{Body, Format, Value};
use run_model::Declarations;
use run_model::mapped::MapIndex;
use run_model::owned::{self, Context, EffectiveFile, Instance, Owner, Rendered};

use crate::Exit;
use crate::vet::{self, Mapped};

/// What `relmap files` is asked to do.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) paths: Vec<String>,
    pub(crate) check: bool,
    pub(crate) diff: bool,
    pub(crate) force: bool,
    pub(crate) prune: bool,
}

/// How one owned file stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Current,
    Missing,
    /// It exists and holds other values.
    Stale,
    /// It exists and does not read in its format.
    Unreadable(String),
    /// Something exists at its path that is not readable as text (not
    /// UTF-8, a pipe, unreadable): never written without --force.
    NotText(String),
    /// Several of its path alternatives exist.
    Alternatives(Vec<String>),
    /// A `.gitignore` whose rendering reads the files git tracks, where
    /// git's list is not at hand: neither written nor checked. It says
    /// why.
    NeedsGit(String),
    /// It could not be rendered.
    Broken,
}

/// One owned file in effect at one place, rendered and compared.
pub(crate) struct Item {
    pub(crate) file: EffectiveFile,
    pub(crate) instance: Instance,
    pub(crate) rendered: Result<Rendered, owned::RenderError>,
    pub(crate) existing: Option<String>,
    /// Something exists at its path, text or not.
    pub(crate) present: bool,
    /// git tracks its path.
    pub(crate) tracked: bool,
    pub(crate) status: Status,
}

impl Item {
    /// Whether relmap may overwrite the file: adopted, neither committed
    /// nor tracked, or forced. A tracked path is taken over as a
    /// committed one, whatever the declaration says.
    fn writable(&self, force: bool) -> bool {
        force
            || self.file.adopted
            || (!self.file.commit && !self.tracked)
            || (self.status == Status::Stale && self.only_lacks().is_some())
    }

    /// The declared lines the file lacks, when that is all that differs:
    /// its non-blank lines are the rendering's, in order, so writing adds
    /// lines and takes none (a new `track`). `None` where it holds a
    /// line of its own, or out of order.
    fn only_lacks(&self) -> Option<Vec<String>> {
        let existing = self.existing.as_deref()?;
        let rendered = self.rendered.as_ref().ok()?;
        let mut wanted = rendered.text.lines();
        let mut lacking = Vec::new();
        for line in existing.lines().filter(|line| !line.trim().is_empty()) {
            loop {
                let next = wanted.next()?;
                if next == line {
                    break;
                }
                if !next.trim().is_empty() {
                    lacking.push(next.to_owned());
                }
            }
        }
        lacking.extend(
            wanted
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned),
        );
        Some(lacking)
    }

    /// Whether a run verb writes it before it plans: it is declared not
    /// committed and git does not track it.
    fn implicit(&self) -> bool {
        !self.file.commit && !self.tracked
    }
}

/// An `each` file whose unit is gone.
pub(crate) struct Orphan {
    pub(crate) path: String,
    pub(crate) file: String,
    pub(crate) root: String,
}

/// One finding of the survey.
pub(crate) struct Problem {
    pub(crate) code: &'static Code,
    pub(crate) message: String,
    /// A path from the root, or a declaration's site.
    pub(crate) at: String,
}

impl Problem {
    pub(crate) fn render(&self) -> String {
        diagnostics::render(self.code.level(), self.code, &self.message, &self.at, None)
    }
}

/// Every owned file in effect, rendered and compared with the tree.
pub(crate) struct Survey {
    pub(crate) root: PathBuf,
    pub(crate) items: Vec<Item>,
    pub(crate) orphans: Vec<Orphan>,
    /// The files out of effect, each with why.
    pub(crate) idle: Vec<(String, String)>,
    /// What the generated `.gitignore` says of the files git tracks.
    pub(crate) git: Vec<Problem>,
    /// Why the tracked files were not checked, when they were not.
    pub(crate) git_note: Option<String>,
}

/// The map's owned files against the tree at `root`.
pub(crate) fn survey(mapped: &Mapped, root: &Path) -> Survey {
    let index = MapIndex::new(&mapped.index, root);
    let context = context(mapped, &index, root);
    survey_in(&context, &mapped.declared, root)
}

/// The context owned files are decided and rendered in.
fn context<'a>(mapped: &'a Mapped, index: &'a MapIndex<'a>, root: &'a Path) -> Context<'a> {
    context_of(
        &mapped.declared,
        &mapped.model,
        &mapped.catalog,
        index,
        root,
    )
}

/// The context of the declarations, the model and the catalog of a map.
fn context_of<'a>(
    declared: &'a Declarations,
    model: &map_model::Model,
    catalog: &map_model::Catalog,
    index: &'a MapIndex<'a>,
    root: &'a Path,
) -> Context<'a> {
    let mut context = Context::new(declared, index, root);
    for (_, file) in declared.files() {
        for kind in file.value.each.iter().flat_map(|each| &each.kinds) {
            let kind = kind.written().to_owned();
            let markers = catalog.kind_markers(&kind);
            context.kind_markers.insert(kind, markers);
        }
    }
    let classes: Vec<String> = context.style.classes.keys().cloned().collect();
    for class in classes {
        context
            .class_globs
            .insert(class.clone(), catalog.class_globs(&class));
    }
    context.git = git_inputs(declared, model, catalog, index, root);
    // What the `lfs` rules read besides: the files git would add, and
    // which tracked files they take the index holds as pointers.
    let rules = context.lfs_rules();
    if !rules.is_empty()
        && let Some(tracked) = &context.git.tracked
    {
        let taken: BTreeSet<&str> = tracked
            .iter()
            .filter(|path| rules.iter().any(|rule| rule.takes(path)))
            .map(String::as_str)
            .collect();
        context.git.lfs_pointers = git_lfs_pointers(root, &taken);
        context.git.others = git_others(root);
    }
    context
}

/// What the git files read besides declarations: what git tracks, the
/// areas, the untracked paths, the classes in effect that set
/// attributes, the generators' outputs and the hand-written
/// `.gitignore` files below the root.
fn git_inputs(
    declared: &Declarations,
    model: &map_model::Model,
    catalog: &map_model::Catalog,
    index: &MapIndex<'_>,
    root: &Path,
) -> run_model::gitfiles::GitInputs {
    use run_model::gitfiles::{AreaDecl, AttrValue, ClassDecl, GitInputs};
    let tracked = git_tracked(root);
    let nested = tracked
        .iter()
        .flatten()
        .filter(|path| path.ends_with("/.gitignore"))
        .filter_map(|path| {
            let text = file_model::read_regular(&root.join(path))?;
            let dir = path.strip_suffix("/.gitignore")?.to_owned();
            Some((dir, text.lines().map(str::to_owned).collect()))
        })
        .collect();
    let areas = model
        .area_declarations()
        .map(|(patterns, fixture, site)| AreaDecl {
            patterns: patterns.to_vec(),
            fixture,
            site: site.clone(),
        })
        .collect();
    let named = model.named_profiles();
    let mut classes = Vec::new();
    for name in catalog.class_names() {
        let in_effect = match catalog.class_profile(name) {
            None => true,
            Some(profile) => profile == "core" || named.contains(profile),
        };
        let attributes = catalog.class_attributes(name);
        if !in_effect || (attributes.is_empty() && catalog.class_overrides(name).is_none()) {
            continue;
        }
        let attributes = attributes
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    map_kdl::Value::Bool(flag) => AttrValue::Bool(*flag),
                    other => AttrValue::Text(match run_model::owned::value_of(other) {
                        file_model::Value::String(text) => text,
                        value => value.scalar_text().unwrap_or_default(),
                    }),
                };
                (key.clone(), value)
            })
            .collect();
        classes.push(ClassDecl {
            name: name.to_owned(),
            globs: catalog.class_globs(name),
            overrides: catalog.class_overrides(name).map(str::to_owned),
            by_content: catalog.class_by_content(name),
            attributes,
            site: catalog
                .class_site(name)
                .cloned()
                .unwrap_or_else(|| map_model::Site::new(String::new(), None)),
        });
    }
    let decls = run_model::convert::decls(declared, catalog);
    let mut generated: Vec<String> = run_model::plan::generated_outputs(&decls, index)
        .into_iter()
        .map(|(_, pattern)| pattern)
        .filter(|pattern| !pattern.contains('{'))
        .collect();
    generated.sort();
    generated.dedup();
    GitInputs {
        tracked,
        areas,
        untracked: model
            .untracked_paths()
            .map(|(path, _)| path.to_owned())
            .collect(),
        classes,
        generated,
        nested,
        crlf: Vec::new(),
        others: Vec::new(),
        lfs_pointers: BTreeSet::new(),
    }
}

/// The files git tracks under each root, asked once per process: every
/// survey, vet and check of the run reads the same answer. `None`
/// outside a git work tree.
fn git_facts(root: &Path) -> std::sync::Arc<Option<Vec<String>>> {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Known = Mutex<BTreeMap<PathBuf, Arc<Option<Vec<String>>>>>;
    static KNOWN: OnceLock<Known> = OnceLock::new();
    let known = KNOWN.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut known = known
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(facts) = known.get(root) {
        return Arc::clone(facts);
    }
    let facts = Arc::new(ask_git(root));
    known.insert(root.to_path_buf(), Arc::clone(&facts));
    facts
}

fn ask_git(root: &Path) -> Option<Vec<String>> {
    // Run from the root, git names the files from it.
    let output = crate::git::command(root)
        .args(["ls-files", "-z", "--cached", "--", "."])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let mut tracked: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    tracked.sort();
    tracked.dedup();
    Some(tracked)
}

/// The untracked files git would add under `root` (`git ls-files
/// --others --exclude-standard`), from it; none outside a git work
/// tree.
fn git_others(root: &Path) -> Vec<String> {
    let output = crate::git::command(root)
        .args([
            "ls-files",
            "-z",
            "--others",
            "--exclude-standard",
            "--",
            ".",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let mut others: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    others.sort();
    others.dedup();
    others
}

/// The files of `paths` whose entry in the index is a git-lfs pointer.
/// git lists the index's blobs; only those small enough to be a pointer
/// are read.
fn git_lfs_pointers(root: &Path, paths: &BTreeSet<&str>) -> BTreeSet<String> {
    if paths.is_empty() {
        return BTreeSet::new();
    }
    let Some(staged) = git_output(root, &["ls-files", "-z", "--stage", "--", "."], &[]) else {
        return BTreeSet::new();
    };
    // `MODE OBJECT STAGE\tPATH`: regular files only, as git-lfs stores.
    let mut blobs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for record in String::from_utf8_lossy(&staged).split('\0') {
        let Some((info, path)) = record.split_once('\t') else {
            continue;
        };
        let mut info = info.split(' ');
        let (Some(mode), Some(object)) = (info.next(), info.next()) else {
            continue;
        };
        if matches!(mode, "100644" | "100755") && paths.contains(path) {
            blobs
                .entry(object.to_owned())
                .or_default()
                .push(path.to_owned());
        }
    }
    let objects: String = blobs.keys().map(|object| format!("{object}\n")).collect();
    // `OBJECT TYPE SIZE` per object.
    let Some(sizes) = git_output(root, &["cat-file", "--batch-check"], objects.as_bytes()) else {
        return BTreeSet::new();
    };
    let small: String = String::from_utf8_lossy(&sizes)
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            let (object, kind, size) = (words.next()?, words.next()?, words.next()?);
            let size: u64 = size.parse().ok()?;
            (kind == "blob" && size <= run_model::gitfiles::LFS_POINTER_MAX)
                .then(|| format!("{object}\n"))
        })
        .collect();
    if small.is_empty() {
        return BTreeSet::new();
    }
    // `OBJECT TYPE SIZE\nCONTENT\n` per object.
    let Some(contents) = git_output(root, &["cat-file", "--batch"], small.as_bytes()) else {
        return BTreeSet::new();
    };
    let mut pointers = BTreeSet::new();
    let mut rest = contents.as_slice();
    while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let mut words = header.split(' ');
        let (Some(object), Some(_), Some(size)) = (words.next(), words.next(), words.next()) else {
            break;
        };
        let Ok(size) = size.parse::<usize>() else {
            break;
        };
        let Some(blob) = rest.get(..size) else {
            break;
        };
        if run_model::gitfiles::lfs_pointer(blob)
            && let Some(paths) = blobs.get(object)
        {
            pointers.extend(paths.iter().cloned());
        }
        rest = rest.get(size + 1..).unwrap_or_default();
    }
    pointers
}

/// What git prints to `args` given `input` on its standard input,
/// written from a thread of its own so neither side waits on the other;
/// `None` when it fails.
fn git_output(root: &Path, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = crate::git::command(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = input.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    output.status.success().then_some(output.stdout)
}

/// The files git tracks under `root`, from it; `None` outside a git
/// work tree.
fn git_tracked(root: &Path) -> Option<Vec<String>> {
    git_facts(root).as_ref().clone()
}

/// The tracked files whose index content has CRLF endings (`git
/// ls-files --eol`). Git reads every blob it is asked of, so only files
/// whose work-tree copy holds a CRLF are asked about.
fn git_crlf(root: &Path) -> Vec<String> {
    let candidates: Vec<String> = git_tracked(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|path| {
            std::fs::symlink_metadata(root.join(path)).is_ok_and(|meta| meta.is_file())
                && std::fs::read(root.join(path)).is_ok_and(|bytes| {
                    // Most files hold no CR at all: found by memchr first.
                    bytes.contains(&b'\r') && bytes.windows(2).any(|pair| pair == b"\r\n")
                })
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let output = crate::git::command(root)
        .args(["ls-files", "-z", "--eol", "--"])
        .args(&candidates)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter_map(|record| {
            let (info, path) = record.split_once('\t')?;
            let index = info.split_whitespace().next()?;
            matches!(index, "i/crlf" | "i/mixed").then(|| path.to_owned())
        })
        .collect()
}

fn survey_in(context: &Context<'_>, declared: &Declarations, root: &Path) -> Survey {
    let mut items = Vec::new();
    let mut idle = Vec::new();
    let mut orphans = Vec::new();
    for (name, _) in declared.files() {
        let Some(file) = declared.file(name) else {
            continue;
        };
        if let Some(why) = context.out_of_effect(&file) {
            idle.push((name.to_owned(), why));
            continue;
        }
        let instances = context.instances(&file);
        if file.each.is_some() {
            orphans.extend(orphans_of(context, &file, &instances, root));
        }
        for instance in instances {
            let generated = generators::generate(context, &file, &instance);
            let rendered = owned::render(context, &file, &instance, generated);
            let (existing, not_text) = match file_model::on_disk(&root.join(&instance.path)) {
                file_model::OnDisk::Absent => (None, None),
                file_model::OnDisk::Text(text) => (Some(text), None),
                file_model::OnDisk::Unreadable(why) => (None, Some(why)),
            };
            let present = existing.is_some() || not_text.is_some();
            let tracked = context
                .git
                .tracked
                .as_ref()
                .is_some_and(|tracked| tracked.binary_search(&instance.path).is_ok());
            let needs_git = match file.format {
                Format::Gitignore => context.gitignore_needs_git(),
                Format::Gitattributes => context.gitattributes_needs_git(),
                _ => None,
            };
            let status = if instance.present.len() > 1 {
                Status::Alternatives(instance.present.clone())
            } else if let Some(why) = needs_git {
                Status::NeedsGit(why)
            } else {
                match (&rendered, &existing) {
                    (Err(_), _) => Status::Broken,
                    (Ok(_), None) => match not_text {
                        Some(why) => Status::NotText(why),
                        None => Status::Missing,
                    },
                    (Ok(rendered), Some(text)) => {
                        if file_model::current(file.format, text, &rendered.body, &rendered.text) {
                            Status::Current
                        } else if file.format.structured()
                            && let Err(why) = file.format.read(text)
                        {
                            Status::Unreadable(why)
                        } else {
                            Status::Stale
                        }
                    }
                }
            };
            items.push(Item {
                file: file.clone(),
                instance,
                rendered,
                existing,
                present,
                tracked,
                status,
            });
        }
    }
    let mut survey = Survey {
        root: root.to_path_buf(),
        items,
        orphans,
        idle,
        git: Vec::new(),
        git_note: None,
    };
    let (git, note) = git_problems(context, &survey);
    survey.git = git;
    survey.git_note = note;
    survey
}

/// The tracked files at an `each` file's path below a directory that
/// is no longer a unit or workspace of its kinds: no instance is
/// there, and none of the kinds' markers is.
fn orphans_of(
    context: &Context<'_>,
    file: &EffectiveFile,
    instances: &[Instance],
    root: &Path,
) -> Vec<Orphan> {
    let Some(each) = &file.each else {
        return Vec::new();
    };
    let roots: BTreeSet<&str> = instances
        .iter()
        .map(|instance| instance.root.as_str())
        .collect();
    let markers = markers_of(context, &each.kinds);
    let mut found = Vec::new();
    for tracked in git_tracked(root).unwrap_or_default() {
        for alternative in &file.paths {
            let Some(dir) = tracked
                .strip_suffix(alternative.as_str())
                .and_then(|rest| rest.strip_suffix('/'))
            else {
                continue;
            };
            if roots.contains(dir) || dir.is_empty() {
                continue;
            }
            // A directory that still holds a marker of the kinds is a
            // unit the map does not take, not a unit that is gone.
            if markers
                .iter()
                .any(|marker| root.join(dir).join(marker).exists())
            {
                continue;
            }
            found.push(Orphan {
                path: tracked.clone(),
                file: file.name.clone(),
                root: dir.to_owned(),
            });
        }
    }
    found
}

/// The marker files the units and workspaces of `kinds` are found by.
fn markers_of(context: &Context<'_>, kinds: &[String]) -> BTreeSet<String> {
    kinds
        .iter()
        .filter_map(|kind| context.kind_markers.get(kind))
        .flatten()
        .cloned()
        .collect()
}

/// What a committed file that only lacks declared lines is told: the
/// lines (the first few), and that `relmap files` writes them.
fn lacks(path: &str, lacking: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut shown: Vec<String> = lacking
        .iter()
        .take(SHOWN)
        .map(|line| format!("`{line}`"))
        .collect();
    if lacking.len() > SHOWN {
        shown.push(format!("and {} more", lacking.len() - SHOWN));
    }
    let count = lacking.len();
    let (lines, them) = if count == 1 {
        ("line", "it")
    } else {
        ("lines", "them")
    };
    format!(
        "{path} lacks {count} {lines} the map declares ({}) and holds nothing else of its own: relmap files writes {them}",
        shown.join(", ")
    )
}

/// The findings of a survey: what `relmap files --check` and the
/// `files` task report.
pub(crate) fn problems(survey: &Survey) -> Vec<Problem> {
    let mut found = Vec::new();
    for item in &survey.items {
        let path = item.instance.path.clone();
        match &item.status {
            Status::Current | Status::NeedsGit(_) => {}
            Status::Missing => found.push(Problem {
                code: &diagnostics::FILE_MISSING,
                message: format!("{path} is missing"),
                at: path,
            }),
            Status::Stale if item.writable(false) => found.push(Problem {
                code: &diagnostics::FILE_STALE,
                message: match item.only_lacks().filter(|_| item.file.commit || item.tracked) {
                    Some(lacking) if !lacking.is_empty() => lacks(&path, &lacking),
                    _ => format!("{path} is not what the map declares"),
                },
                at: path,
            }),
            Status::Stale | Status::Unreadable(_) if !item.writable(false) => found.push(Problem {
                code: &diagnostics::FILE_TAKE_OVER,
                message: format!(
                    "{path} holds content the map does not declare: adopt it (relmap files adopt {path}), disable {}, or pass --force",
                    item.file.name
                ),
                at: path,
            }),
            Status::Stale => {}
            Status::NotText(why) => found.push(Problem {
                code: &diagnostics::FILE_TAKE_OVER,
                message: format!(
                    "{path} holds content the map does not declare and relmap cannot read ({why}): disable {}, or pass --force to replace it",
                    item.file.name
                ),
                at: path,
            }),
            Status::Unreadable(why) => found.push(Problem {
                code: &diagnostics::FILE_UNREADABLE,
                message: format!("{path} does not read as {}: {why}", item.file.format.as_str()),
                at: path,
            }),
            Status::Alternatives(present) => found.push(Problem {
                code: &diagnostics::FILE_ALTERNATIVES,
                message: format!(
                    "{} both exist; the tool reads only one of them, so remove the other",
                    present.join(" and ")
                ),
                at: path,
            }),
            Status::Broken => {
                if let Err(error) = &item.rendered {
                    let code = if error.version {
                        &diagnostics::FILE_TOOL_VERSION
                    } else if error.placeholder {
                        &diagnostics::FILE_PLACEHOLDER
                    } else if error.message.contains("does not read") {
                        &diagnostics::FILE_UNREADABLE
                    } else {
                        &diagnostics::FILE_OPERATION
                    };
                    found.push(Problem {
                        code,
                        message: error.message.clone(),
                        at: site(&survey.root, &error.site),
                    });
                }
            }
        }
    }
    for problem in &survey.git {
        found.push(Problem {
            code: problem.code,
            message: problem.message.clone(),
            at: problem.at.clone(),
        });
    }
    for orphan in &survey.orphans {
        found.push(Problem {
            code: &diagnostics::FILE_ORPHAN,
            message: format!(
                "{} is {} of {}, which is no longer a unit of its kinds; relmap files --prune removes it",
                orphan.path, orphan.file, orphan.root
            ),
            at: orphan.path.clone(),
        });
    }
    found
}

fn site(root: &Path, site: &map_model::Site) -> String {
    let prefix = format!("{}/", root.display());
    let path = site.path().strip_prefix(&prefix).unwrap_or(site.path());
    match site.position() {
        Some((line, column)) => format!("{path}:{line}:{column}"),
        None => path.to_owned(),
    }
}

// ---- writing --------------------------------------------------------------

/// What a write did to one file.
pub(crate) enum Wrote {
    /// Written whole: a formatter should lay it out.
    Rendered(String),
    /// Changed in place.
    Edited(String),
}

/// The text `item` is written with: the existing file edited in place
/// where its format allows, else the rendering.
fn new_text(item: &Item) -> Result<(String, bool), String> {
    let Ok(rendered) = &item.rendered else {
        return Err("it does not render".to_owned());
    };
    if let Some(existing) = &item.existing
        && item.file.format.edits_in_place()
        && let Some(edited) = file_model::edit_in_place(item.file.format, existing, &rendered.body)
        && let Ok(edited) = edited
    {
        return Ok((edited, true));
    }
    Ok((rendered.text.clone(), false))
}

/// Whether relmap may write the item, its state alone considered.
fn allowed(item: &Item, force: bool) -> bool {
    match &item.status {
        Status::Current | Status::Broken | Status::Alternatives(_) | Status::NeedsGit(_) => false,
        Status::Missing => true,
        Status::Stale | Status::Unreadable(_) => item.writable(force),
        // What relmap cannot read it never replaces unasked.
        Status::NotText(_) => force,
    }
}

/// The paths `relmap fix` would write (no `--force`): what its state
/// allows, unless git shows it modified and unstaged.
fn fix_writes(survey: &Survey) -> BTreeSet<String> {
    survey
        .items
        .iter()
        .filter(|item| allowed(item, false))
        .filter(|item| !(item.present && unstaged(&survey.root, &item.instance.path)))
        .filter(|item| item.rendered.is_ok())
        .map(|item| item.instance.path.clone())
        .collect()
}

/// One write relmap may make: the item, the text it is written with,
/// and whether that edits the existing file in place.
struct Pending<'a> {
    item: &'a Item,
    text: String,
    edited: bool,
}

/// The writes of every item `wanted` selects that relmap may write,
/// and the problems that stop the others: what `write` does, done
/// nowhere.
fn pending<'a>(
    survey: &'a Survey,
    force: bool,
    wanted: &dyn Fn(&Item) -> bool,
) -> (Vec<Pending<'a>>, Vec<Problem>) {
    let mut writes = Vec::new();
    let mut problems = Vec::new();
    for item in survey.items.iter().filter(|item| wanted(item)) {
        let path = &item.instance.path;
        if !allowed(item, force) {
            continue;
        }
        if item.present && !force && unstaged(&survey.root, path) {
            problems.push(Problem {
                code: &diagnostics::FILE_UNSTAGED,
                message: format!(
                    "{path} has changes git has not staged; relmap writes it only with --force"
                ),
                at: path.clone(),
            });
            continue;
        }
        let (text, edited) = match new_text(item) {
            Ok(found) => found,
            Err(_) => continue,
        };
        if let Err(why) = inside(&survey.root, path) {
            problems.push(Problem {
                code: &diagnostics::FILE_NOT_REGULAR,
                message: format!("{path} cannot be written: {why}"),
                at: path.clone(),
            });
            continue;
        }
        writes.push(Pending { item, text, edited });
    }
    (writes, problems)
}

/// Writes every item `wanted` selects that relmap may write; the
/// problems that stopped a write, and what was written.
pub(crate) fn write(
    survey: &Survey,
    force: bool,
    wanted: &dyn Fn(&Item) -> bool,
) -> (Vec<Wrote>, Vec<Problem>) {
    let (writes, mut problems) = pending(survey, force, wanted);
    let mut wrote = Vec::new();
    for Pending { item, text, edited } in writes {
        let path = &item.instance.path;
        match replace(&survey.root.join(path), text.as_bytes()) {
            Ok(()) => wrote.push(if edited {
                Wrote::Edited(path.clone())
            } else {
                Wrote::Rendered(path.clone())
            }),
            Err(error) => problems.push(Problem {
                code: &diagnostics::FILE_STALE,
                message: format!("{path} cannot be written: {error}"),
                at: path.clone(),
            }),
        }
    }
    (wrote, problems)
}

/// What one write of an owned file changes, line by line: what a run
/// says of a file it writes before it plans, and what a plan lists.
pub(crate) struct Change {
    pub(crate) path: String,
    /// The owned file's `NS.NAME`.
    pub(crate) file: String,
    /// Nothing was at the path.
    pub(crate) created: bool,
    /// The lines the file holds and the write drops, blank lines aside,
    /// each once, in the file's order.
    pub(crate) removed: Vec<String>,
    /// The lines the write brings that the file does not hold.
    pub(crate) added: Vec<String>,
    /// The whole difference, as a unified diff.
    pub(crate) diff: String,
}

impl Change {
    fn of(item: &Item, text: &str) -> Self {
        let old = item.existing.as_deref().unwrap_or_default();
        let only = |from: &str, against: &str| -> Vec<String> {
            let others: BTreeSet<&str> = against.lines().map(str::trim_end).collect();
            let mut seen = BTreeSet::new();
            from.lines()
                .map(str::trim_end)
                .filter(|line| !line.is_empty() && !others.contains(line) && seen.insert(*line))
                .map(str::to_owned)
                .collect()
        };
        Self {
            path: item.instance.path.clone(),
            file: item.file.name.clone(),
            created: !item.present,
            removed: only(old, text),
            added: only(text, old),
            diff: file_model::diff::unified(&item.instance.path, old, text),
        }
    }

    /// One line of what the write changes: `done` says it of a write
    /// made (`removed secret/; added nothing`), else of one to make
    /// (`removes secret/; adds nothing`).
    pub(crate) fn summary(&self, done: bool) -> String {
        if self.created {
            return if done { "created it" } else { "creates it" }.to_owned();
        }
        if self.removed.is_empty() && self.added.is_empty() {
            return if done {
                "changed only the order or spacing of its lines"
            } else {
                "changes only the order or spacing of its lines"
            }
            .to_owned();
        }
        format!(
            "{} {}; {} {}",
            if done { "removed" } else { "removes" },
            listed(&self.removed),
            if done { "added" } else { "adds" },
            listed(&self.added)
        )
    }

    /// The JSON record of the write, `"type":"write"`: in a run's
    /// records once made (`done`), in a plan's before.
    pub(crate) fn record(&self, done: bool) -> serde_json::Value {
        serde_json::json!({
            "type": "write",
            "path": self.path,
            "file": self.file,
            "done": done,
            "created": self.created,
            "summary": self.summary(done),
            "removed": self.removed,
            "added": self.added,
            "diff": self.diff,
        })
    }
}

/// A few lines named, and how many more there are.
fn listed(lines: &[String]) -> String {
    const SHOWN: usize = 5;
    if lines.is_empty() {
        return "nothing".to_owned();
    }
    let mut text = lines
        .iter()
        .take(SHOWN)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if lines.len() > SHOWN {
        text.push_str(&format!(" and {} more", lines.len() - SHOWN));
    }
    text
}

/// Whether relmap may write or remove `path`: a regular file or absent,
/// with every existing directory on the way a real one inside the
/// repository. Nothing else is written, renamed over or deleted.
fn inside(root: &Path, path: &str) -> Result<(), String> {
    let mut here = root.to_path_buf();
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for (at, part) in parts.iter().enumerate() {
        if *part == ".." || *part == "." {
            return Err("the path leaves the repository".to_owned());
        }
        here.push(part);
        let last = at + 1 == parts.len();
        match std::fs::symlink_metadata(&here) {
            Err(_) => return Ok(()),
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "{} is a symbolic link; relmap writes only regular files in the repository",
                    if last { "it" } else { "a directory on its way" }
                ));
            }
            Ok(meta) if last && !meta.is_file() => {
                return Err(
                    "it is not a regular file; relmap writes only regular files in the repository"
                        .to_owned(),
                );
            }
            Ok(meta) if !last && !meta.is_dir() => {
                return Err("a path on its way is not a directory".to_owned());
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

/// Writes `bytes` to `path` as [`crate::paths::write_replacing`] does.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::paths::write_replacing(path, bytes)
}

/// git's lines of output, split on NUL, empty without git.
fn git_lines(root: &Path, args: &[&str]) -> Vec<String> {
    let output = crate::git::command(root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match output {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether git shows `path` modified in the work tree and not staged.
fn unstaged(root: &Path, path: &str) -> bool {
    crate::git::command(root)
        .args(["diff", "--quiet", "--", path])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.code() == Some(1))
}

/// Whether git tracks `path` and it is unchanged from the index.
fn tracked_clean(root: &Path, path: &str) -> bool {
    !git_lines(root, &["ls-files", "-z", "--", path]).is_empty()
        && !unstaged(root, path)
        && crate::git::command(root)
            .args(["diff", "--cached", "--quiet", "--", path])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
}

/// Whether `path` lies under one of `paths` (every path when none).
fn requested(paths: &[String], path: &str) -> bool {
    paths.is_empty()
        || paths.iter().any(|wanted| {
            let wanted = wanted.trim_start_matches("./").trim_end_matches('/');
            wanted == "."
                || wanted.is_empty()
                || path == wanted
                || path.starts_with(&format!("{wanted}/"))
        })
}

/// Whether a problem's place is a declaration's site rather than a
/// file's path.
fn is_site(at: &str) -> bool {
    at.contains(':') || at.starts_with('$')
}

/// The paths a request typed in the current directory names, from the
/// root.
fn from_root(root: &Path, paths: &[String]) -> Vec<String> {
    let here = std::env::current_dir()
        .and_then(|dir| dir.canonicalize())
        .unwrap_or_else(|_| root.to_path_buf());
    paths
        .iter()
        .map(|path| {
            let absolute = here.join(path);
            let absolute = absolute.canonicalize().unwrap_or(absolute);
            crate::paths::shown(root, &absolute)
        })
        .collect()
}

fn open(root: Option<PathBuf>) -> Result<(PathBuf, Mapped), Exit> {
    let root = root.unwrap_or_else(|| {
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        here.ancestors()
            .find(|dir| dir.join("map").is_dir())
            .map(Path::to_path_buf)
            .unwrap_or(here)
    });
    let root = crate::paths::canonical_root(&root)?;
    let mapped = vet::classified(Some(root.clone()))?;
    Ok((root, mapped))
}

/// `relmap files [PATH…] [--check] [--diff] [--force] [--prune]`.
pub(crate) fn run(args: Args) -> Exit {
    let (root, mapped) = match open(args.root) {
        Ok(opened) => opened,
        Err(exit) => return exit,
    };
    let paths = from_root(&root, &args.paths);
    let survey = survey(&mapped, &root);
    let selected = |item: &Item| {
        requested(&paths, &item.instance.path) || paths.iter().any(|path| path == &item.file.name)
    };
    if args.diff {
        for item in survey.items.iter().filter(|item| selected(item)) {
            if matches!(item.status, Status::Current) {
                continue;
            }
            if let Ok((text, _)) = new_text(item) {
                let old = item.existing.clone().unwrap_or_default();
                out!(
                    "{}",
                    file_model::diff::unified(&item.instance.path, &old, &text)
                );
            }
        }
    }
    // A problem of a declaration (its site, `PATH:LINE:COLUMN`) is
    // reported whatever paths are named.
    let mut found: Vec<Problem> = problems(&survey)
        .into_iter()
        .filter(|problem| requested(&paths, &problem.at) || is_site(&problem.at))
        .collect();
    // `--diff` is a check that also prints the difference: it never
    // writes.
    if args.check || args.diff {
        if let Some(note) = &survey.git_note {
            eprintln!("{note}");
        }
        for problem in &found {
            eprintln!("{}", problem.render());
        }
        let failing = found
            .iter()
            .any(|problem| problem.code.level() == Level::Error);
        let count = survey.items.iter().filter(|item| selected(item)).count();
        outln!(
            "{}: files checked={count} differing={}",
            if failing { "failed" } else { "ok" },
            found.len()
        );
        return if failing { Exit::Findings } else { Exit::Clean };
    }
    if let Some(note) = &survey.git_note {
        eprintln!("{note}");
    }
    let (wrote, refused) = write(&survey, args.force, &selected);
    let written: BTreeSet<String> = wrote
        .iter()
        .map(|wrote| match wrote {
            Wrote::Rendered(path) | Wrote::Edited(path) => path.clone(),
        })
        .collect();
    found.retain(|problem| {
        !(written.contains(&problem.at)
            && (problem.code == &diagnostics::FILE_MISSING
                || problem.code == &diagnostics::FILE_STALE
                || problem.code == &diagnostics::FILE_TAKE_OVER
                || problem.code == &diagnostics::FILE_UNREADABLE))
    });
    // A path that is no regular file is reported as that alone.
    let not_regular: BTreeSet<String> = refused
        .iter()
        .filter(|problem| problem.code == &diagnostics::FILE_NOT_REGULAR)
        .map(|problem| problem.at.clone())
        .collect();
    found.retain(|problem| !not_regular.contains(&problem.at));
    found.extend(refused);
    for wrote in &wrote {
        match wrote {
            Wrote::Rendered(path) => outln!("wrote {path}"),
            Wrote::Edited(path) => outln!("edited {path}"),
        }
    }
    if args.prune {
        for orphan in &survey.orphans {
            if !requested(&paths, &orphan.path) {
                continue;
            }
            if inside(&root, &orphan.path).is_ok() && tracked_clean(&root, &orphan.path) {
                match std::fs::remove_file(root.join(&orphan.path)) {
                    Ok(()) => {
                        outln!("removed {}", orphan.path);
                        found.retain(|problem| problem.at != orphan.path);
                    }
                    Err(error) => eprintln!("relmap: cannot remove {}: {error}", orphan.path),
                }
            } else {
                eprintln!(
                    "relmap: {} is kept: git does not track it unmodified",
                    orphan.path
                );
            }
        }
    }
    // What was written whole is laid out by the formatter that formats
    // it today.
    let rendered: Vec<String> = wrote
        .iter()
        .filter_map(|wrote| match wrote {
            Wrote::Rendered(path) => Some(path.clone()),
            Wrote::Edited(_) => None,
        })
        .collect();
    if !rendered.is_empty() {
        crate::run::format_written(&root, &rendered, "files");
    }
    for problem in &found {
        eprintln!("{}", problem.render());
    }
    let failing = found
        .iter()
        .any(|problem| problem.code.level() == Level::Error);
    outln!(
        "{}: files written={} current={}",
        if failing { "failed" } else { "ok" },
        wrote.len(),
        survey
            .items
            .iter()
            .filter(|item| selected(item) && item.status == Status::Current)
            .count()
    );
    if failing { Exit::Findings } else { Exit::Clean }
}

// ---- run verbs ------------------------------------------------------------

/// How a run verb treats the uncommitted owned files before it plans.
#[derive(Clone, Debug, Default)]
pub(crate) struct Prepare {
    /// `--no-owned-writes`: write none of them.
    pub(crate) leave: bool,
    /// Write a `write` record of each write to stdout.
    pub(crate) json: bool,
    /// The paths, from the root, a `files` task of the run reports on
    /// (every path when empty); `None` when no such task runs.
    pub(crate) covered: Option<Vec<String>>,
}

/// The uncommitted owned files a run verb writes before it plans,
/// saying what each write changes; the paths written. With `leave`,
/// none is written, and each one a write would change that no `files`
/// task reports is said as not current.
pub(crate) fn prepare(mapped: &Mapped, root: &Path, how: &Prepare) -> Vec<String> {
    let survey = survey(mapped, root);
    let (writes, _) = pending(&survey, false, &Item::implicit);
    let mut written = Vec::new();
    for Pending { item, text, .. } in writes {
        let change = Change::of(item, &text);
        let path = &change.path;
        if how.leave {
            if !how
                .covered
                .as_ref()
                .is_some_and(|paths| requested(paths, path))
            {
                let (code, state) = if change.created {
                    (&diagnostics::FILE_MISSING, "is missing")
                } else {
                    (&diagnostics::FILE_STALE, "is not what the map declares")
                };
                eprintln!(
                    "{}",
                    diagnostics::render(
                        Level::Warning,
                        code,
                        &format!(
                            "{path} {state}: writing it {}; --no-owned-writes leaves it as it is",
                            change.summary(false)
                        ),
                        path,
                        None,
                    )
                );
            }
            continue;
        }
        if let Err(error) = replace(&survey.root.join(path), text.as_bytes()) {
            eprintln!("relmap: cannot write {path}: {error}");
            continue;
        }
        eprintln!(
            "note: wrote {path}, which the map declares and git does not keep: {}",
            change.summary(true)
        );
        if how.json {
            outln!("{}", change.record(true));
        }
        written.push(change.path);
    }
    written
}

/// The writes a run verb would make before it plans: what `relmap plan`
/// lists.
pub(crate) fn planned_writes(mapped: &Mapped, root: &Path) -> Vec<Change> {
    let survey = survey(mapped, root);
    let (writes, _) = pending(&survey, false, &Item::implicit);
    writes
        .iter()
        .map(|write| Change::of(write.item, &write.text))
        .collect()
}

/// What `relmap fix` does before its fixers: every owned file it may
/// write is written; the paths written.
pub(crate) fn fix(mapped: &Mapped, root: &Path, paths: &[String]) -> Vec<String> {
    let survey = survey(mapped, root);
    let (wrote, refused) = write(&survey, false, &|item| {
        requested(paths, &item.instance.path)
    });
    for problem in refused {
        eprintln!("{}", problem.render());
    }
    wrote
        .into_iter()
        .map(|wrote| match wrote {
            Wrote::Rendered(path) | Wrote::Edited(path) => {
                eprintln!("files: wrote {path}");
                path
            }
        })
        .collect()
}

/// The `files` task of `relmap check`: its findings, those under
/// `paths` (every one when none is named), and the paths among them
/// `relmap fix` would write.
pub(crate) fn task_findings(
    mapped: &Mapped,
    root: &Path,
    paths: &[String],
) -> (usize, Vec<Problem>, BTreeSet<String>) {
    let survey = survey(mapped, root);
    let checked = survey
        .items
        .iter()
        .filter(|item| requested(paths, &item.instance.path))
        .count();
    let found = problems(&survey)
        .into_iter()
        .filter(|problem| requested(paths, &problem.at) || is_site(&problem.at))
        .collect();
    (checked, found, fix_writes(&survey))
}

/// The paths the pre-commit check of owned files watches: every owned
/// file's paths, and the files their variables read.
/// These are the paths of the instances a survey would hold, read
/// without generating or rendering any file.
pub(crate) fn watched(mapped: &Mapped, root: &Path) -> BTreeSet<String> {
    let index = MapIndex::new(&mapped.index, root);
    let context = context(mapped, &index, root);
    let declared = &mapped.declared;
    let mut paths = BTreeSet::new();
    for (name, _) in declared.files() {
        let Some(file) = declared.file(name) else {
            continue;
        };
        if context.out_of_effect(&file).is_some() {
            continue;
        }
        for instance in context.instances(&file) {
            paths.insert(instance.path.clone());
            for alternative in &file.paths {
                paths.insert(owned::joined(&instance.root, alternative));
            }
            for var in &file.vars {
                for read in &var.reads {
                    if !read.file.is_empty() {
                        paths.insert(owned::joined(&instance.root, &read.file));
                    }
                }
            }
        }
    }
    paths
}

/// A finding as a run's record shows it: fixable where `relmap fix`
/// writes the file (`fixed`, the paths it would write), which it does
/// not for a file git shows modified and unstaged, nor for a committed
/// file the map has not adopted.
pub(crate) fn as_finding(
    problem: &Problem,
    fixed: &BTreeSet<String>,
) -> run_model::record::Finding {
    let mut finding = run_model::record::Finding::new("files", None);
    finding.rule = Some(problem.code.code().to_owned());
    finding.severity = match problem.code.level() {
        Level::Error => run_model::model::Severity::Error,
        Level::Warning => run_model::model::Severity::Warn,
        _ => run_model::model::Severity::Info,
    };
    finding.message = problem.message.clone();
    finding.path = (!is_site(&problem.at)).then(|| problem.at.clone());
    finding.fixable = matches!(problem.code.code(), "RELMAP-FILE001" | "RELMAP-FILE002")
        && fixed.contains(&problem.at);
    finding
}

// ---- adopt ----------------------------------------------------------------

/// The item at `path`, or the first item of the file `path` names.
fn find<'a>(survey: &'a Survey, path: &str) -> Option<&'a Item> {
    survey.items.iter().find(|item| {
        item.instance.path == path
            || item.instance.present.iter().any(|present| present == path)
            || item.file.name == path
    })
}

/// A KDL string literal holding `text`: a raw multi-line string when
/// it spans lines, else a quoted one.
fn kdl_string(text: &str, indent: &str) -> String {
    if !text.contains('\n') {
        return kdl_quote(text);
    }
    let mut hashes = "#".to_owned();
    while text.contains(&format!("\"\"\"{hashes}")) {
        hashes.push('#');
    }
    let mut out = format!("{hashes}\"\"\"\n");
    // The line break before the closing quotes is not part of the
    // string: a text that ends with one gets an empty line more.
    for line in text.split('\n') {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(&format!("{indent}    {line}\n"));
        }
    }
    out.push_str(&format!("{indent}    \"\"\"{hashes}"));
    out
}

fn kdl_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A scalar as a KDL value; `None` for a collection.
fn kdl_value(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => "#null".to_owned(),
        Value::Bool(true) => "#true".to_owned(),
        Value::Bool(false) => "#false".to_owned(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => file_model::value::float_text(*number),
        Value::String(text) | Value::Datetime(text) => kdl_quote(text),
        Value::Array(_) | Value::Object(_) => return None,
    })
}

/// A value written as a fragment of `format`.
fn fragment(format: Format, value: &Value) -> Result<String, String> {
    file_model::render(format, &Body::Value(value.clone()), None)
}

/// The members of a patch that delete, as pointers, taken out of it.
fn take_deletes(patch: &mut Value, path: &mut Vec<String>, deletes: &mut Vec<String>) {
    if let Value::Object(members) = patch {
        members.retain_mut(|(key, value)| {
            path.push(key.clone());
            let keep = if matches!(value, Value::Null) {
                deletes.push(file_model::value::pointer_of(path));
                false
            } else {
                take_deletes(value, path, deletes);
                true
            };
            path.pop();
            keep
        });
    }
}

/// The operations that reproduce a file over its rendering, as the
/// lines of a configure block; `None` and why where they cannot.
pub(crate) fn adoption(item: &Item) -> Result<Vec<String>, String> {
    let Ok(rendered) = &item.rendered else {
        return Err(match &item.rendered {
            Err(error) => format!("its declarations do not render: {}", error.message),
            Ok(_) => "its declarations do not render".to_owned(),
        });
    };
    let Some(existing) = &item.existing else {
        return Err(match &item.status {
            Status::NotText(why) => format!("it cannot be read as text: {why}"),
            _ => "it does not exist".to_owned(),
        });
    };
    let format = item.file.format;
    let mut lines = Vec::new();
    match &rendered.body {
        Body::Value(base) => {
            let held = format
                .read(existing)
                .map_err(|why| format!("it does not read as {}: {why}", format.as_str()))?;
            let (base, held) = comparable(format, base, &held);
            lines.extend(value_diff(format, &base, &held)?.lines);
        }
        Body::Lines(rendered_lines)
            if matches!(format, Format::Gitignore | Format::Gitattributes) =>
        {
            lines.extend(git_adoption(format, rendered_lines, existing));
        }
        Body::Lines(rendered_lines) => {
            let held: Vec<&str> = existing.lines().collect();
            let missing: Vec<String> = held
                .iter()
                .filter(|line| !rendered_lines.iter().any(|have| have == *line))
                .map(|line| (*line).to_owned())
                .collect();
            let extra: Vec<&String> = rendered_lines
                .iter()
                .filter(|line| !line.is_empty() && !held.contains(&line.as_str()))
                .collect();
            // `lines` adds what is missing, once and at the end: where
            // that does not give the file's bytes (repeated or blank
            // lines, another order), the file's text is the content.
            let mut built = file_model::Body::Lines(rendered_lines.clone());
            let mut adds = Vec::new();
            if !missing.is_empty() {
                adds.push(file_model::Edit::Lines(missing.clone()));
            }
            let mut exact = true;
            for edit in &adds {
                exact &= file_model::apply(format, &mut built, edit).is_ok();
            }
            let text =
                file_model::render(format, &built, item.file.header.as_deref()).unwrap_or_default();
            if exact && text == *existing {
                if !missing.is_empty() {
                    let quoted: Vec<String> = missing.iter().map(|line| kdl_quote(line)).collect();
                    lines.push(format!("lines {}", quoted.join(" ")));
                }
            } else {
                lines.push(format!("content {}", kdl_string(existing, "    ")));
            }
            for line in extra {
                lines.push(format!("// rendered, not in the file: {line}"));
            }
        }
        Body::Text(text) => {
            if text != existing {
                lines.push(format!("content {}", kdl_string(existing, "    ")));
            }
        }
    }
    Ok(lines)
}

/// The values of a structured file as adoption compares them: those of
/// a format whose values are text (ini) normalized.
fn comparable(format: Format, base: &Value, held: &Value) -> (Value, Value) {
    if format.textual_values() {
        (
            file_model::ini::normalize(base),
            file_model::ini::normalize(held),
        )
    } else {
        (base.clone(), held.clone())
    }
}

/// The operations that turn `base` into `held`, as configure lines, and
/// laid over another value: a merge patch, `delete` for members `held`
/// lacks, `append` for array elements it adds, `set … #null` for null
/// members.
struct ValueDiff {
    lines: Vec<String>,
    patch: Option<Value>,
    deletes: Vec<String>,
    appends: Vec<(String, Vec<Value>)>,
    sets: Vec<(String, Value)>,
}

impl ValueDiff {
    /// The operations laid over `value`, in the order the lines say them.
    fn apply(&self, value: &mut Value) -> Result<(), String> {
        if let Some(patch) = &self.patch {
            file_model::ops::merge(value, patch);
        }
        for pointer in &self.deletes {
            file_model::ops::delete(value, pointer)?;
        }
        for (pointer, values) in &self.appends {
            file_model::ops::append(value, pointer, values)?;
        }
        for (pointer, set) in &self.sets {
            file_model::ops::set(value, pointer, set.clone())?;
        }
        Ok(())
    }
}

/// [`ValueDiff`] of `base` and `held`, proved: laid over `base` it
/// gives `held`'s values.
fn value_diff(format: Format, base: &Value, held: &Value) -> Result<ValueDiff, String> {
    let mut lines = Vec::new();
    let mut difference = file_model::ops::difference(base, held);
    // Appends of collections are said by the patch instead.
    let (scalar, nested): (Vec<_>, Vec<_>) = difference
        .appends
        .drain(..)
        .partition(|(_, values)| values.iter().all(|value| kdl_value(value).is_some()));
    for (pointer, _) in nested {
        let whole = held.pointer(&pointer).cloned().unwrap_or(Value::Null);
        let mut patch = difference.patch.take().unwrap_or_else(Value::object);
        let segments = file_model::value::segments(&pointer).unwrap_or_default();
        let mut wrapped = whole;
        for segment in segments.iter().rev() {
            wrapped = Value::Object(vec![(segment.clone(), wrapped)]);
        }
        file_model::ops::merge(&mut patch, &wrapped);
        difference.patch = Some(patch);
    }
    difference.appends = scalar;
    let mut deletes = Vec::new();
    if let Some(patch) = &mut difference.patch {
        take_deletes(patch, &mut Vec::new(), &mut deletes);
        if matches!(patch, Value::Object(members) if members.is_empty()) {
            difference.patch = None;
        }
    }
    if let Some(patch) = &difference.patch {
        let text = fragment(format, patch)?;
        lines.push(format!("merge {}", kdl_string(&text, "    ")));
    }
    for pointer in &deletes {
        lines.push(format!("delete {}", kdl_quote(pointer)));
    }
    for (pointer, values) in &difference.appends {
        let values: Vec<String> = values.iter().filter_map(kdl_value).collect();
        lines.push(format!(
            "append {} {}",
            kdl_quote(pointer),
            values.join(" ")
        ));
    }
    for (pointer, value) in &difference.sets {
        lines.push(format!(
            "set {} {}",
            kdl_quote(pointer),
            kdl_value(value).unwrap_or_else(|| "#null".to_owned())
        ));
    }
    let diff = ValueDiff {
        lines,
        patch: difference.patch,
        deletes,
        appends: difference.appends,
        sets: difference.sets,
    };
    // Proof: the operations laid over the rendering give the file's
    // values.
    let mut check = base.clone();
    diff.apply(&mut check)?;
    if !check.same(held) {
        return Err("the operations found do not reproduce its values".to_owned());
    }
    Ok(diff)
}

/// A structured file's format, the values the declarations give and
/// the values it holds.
type Compared = (Format, Value, Value);

/// The configure lines that make an `each` file render every unit's
/// file as it is: shared operations, a `unit` block per set of units
/// differing alike, and `absent #true` for units without the file.
fn each_adoption(items: &[&Item]) -> Result<Vec<String>, String> {
    let mut absent: Vec<String> = Vec::new();
    let mut present: Vec<&Item> = Vec::new();
    for item in items {
        match (&item.existing, &item.status) {
            (None, Status::Missing) => absent.push(item.instance.root.clone()),
            (None, _) => {
                return Err(format!(
                    "{} cannot be read: {}",
                    item.instance.path,
                    match &item.status {
                        Status::NotText(why) => why.clone(),
                        _ => "it does not exist".to_owned(),
                    }
                ));
            }
            (Some(_), _) => present.push(item),
        }
    }
    // Per unit: what the file holds against what the declarations give.
    let mut units: Vec<(String, Vec<String>, Option<Compared>)> = Vec::new();
    for item in &present {
        let lines = adoption(item).map_err(|why| format!("{}: {why}", item.instance.path))?;
        let values = match (&item.rendered, &item.existing) {
            (Ok(rendered), Some(existing)) => match &rendered.body {
                Body::Value(base) => item.file.format.read(existing).ok().map(|held| {
                    let (base, held) = comparable(item.file.format, base, &held);
                    (item.file.format, base, held)
                }),
                _ => None,
            },
            _ => None,
        };
        units.push((item.instance.root.clone(), lines, values));
    }
    // The operations the most units' files take, every unit's: the
    // first such set in root order where several tie.
    let mut counts: BTreeMap<&Vec<String>, usize> = BTreeMap::new();
    for (_, lines, _) in &units {
        *counts.entry(lines).or_default() += 1;
    }
    let shared: Option<Vec<String>> = units
        .iter()
        .map(|(_, lines, _)| lines)
        .max_by(|a, b| {
            counts[a]
                .cmp(&counts[b])
                // max_by keeps the last of equals: prefer the earlier.
                .then(std::cmp::Ordering::Greater)
        })
        .cloned();
    let mut out: Vec<String> = Vec::new();
    let mut blocks: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    let all_values = units.iter().all(|(_, _, values)| values.is_some());
    match shared {
        // Structured files: the shared operations for every unit, and
        // what each other unit's file differs from them by.
        Some(shared) if all_values => {
            let (format, top) = {
                let (_, _, values) = units
                    .iter()
                    .find(|(_, lines, _)| *lines == shared)
                    .expect("a unit has the shared lines");
                let (format, base, held) = values.as_ref().expect("all values");
                (*format, value_diff(*format, base, held)?)
            };
            out.extend(top.lines.iter().cloned());
            for (root, lines, values) in &units {
                if *lines == shared {
                    continue;
                }
                let (_, base, held) = values.as_ref().expect("all values");
                let mut laid = base.clone();
                top.apply(&mut laid).map_err(|why| {
                    format!("the shared operations do not apply at {root}: {why}")
                })?;
                let own = value_diff(format, &laid, held)?;
                if !own.lines.is_empty() {
                    blocks.entry(own.lines).or_default().push(root.clone());
                }
            }
        }
        // Line-based and text files: each unit's own operations, where
        // it has any.
        _ => {
            for (root, lines, _) in &units {
                if !lines.is_empty() {
                    blocks.entry(lines.clone()).or_default().push(root.clone());
                }
            }
        }
    }
    let mut ordered: Vec<(Vec<String>, Vec<String>)> = blocks
        .into_iter()
        .map(|(lines, roots)| (roots, lines))
        .collect();
    ordered.sort();
    for (roots, lines) in ordered {
        let quoted: Vec<String> = roots.iter().map(|root| kdl_quote(root)).collect();
        out.push(format!("unit {} {{", quoted.join(" ")));
        // One level deeper: every line of a multi-line string with it,
        // so the string reads the same.
        for line in lines {
            let deeper: Vec<String> = line
                .split('\n')
                .map(|part| {
                    if part.is_empty() {
                        String::new()
                    } else {
                        format!("    {part}")
                    }
                })
                .collect();
            out.push(deeper.join("\n"));
        }
        out.push("}".to_owned());
    }
    if !absent.is_empty() {
        let quoted: Vec<String> = absent.iter().map(|root| kdl_quote(root)).collect();
        out.push(format!("unit {} {{", quoted.join(" ")));
        out.push("    absent #true".to_owned());
        out.push("}".to_owned());
    }
    Ok(out)
}

/// A git file's lines its rendering lacks, as map lines (`ignore`,
/// `track`, `attributes`), then as comments the rendered lines the file
/// lacks, for the author to resolve.
fn git_adoption(format: Format, rendered: &[String], existing: &str) -> Vec<String> {
    let meaningful = |line: &str| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with('#')
    };
    let held: Vec<&str> = existing
        .lines()
        .map(str::trim)
        .filter(|line| meaningful(line))
        .collect();
    let mut out = Vec::new();
    // A directory written with or without its trailing slash is the
    // same line to a reader.
    // `/*` is the allowlist head as `/?*` is (`run_model::gitfiles::
    // ALLOWLIST_HEAD`).
    // An attributes line is the same in any order of its words.
    fn words(line: &str) -> Option<(String, BTreeSet<&str>)> {
        file_model::git::attribute_pattern(line)
            .map(|(pattern, rest)| (pattern, rest.split_whitespace().collect()))
    }
    let same = |a: &str, b: &str| {
        a == b
            || (format == Format::Gitattributes && words(a).is_some() && words(a) == words(b))
            || (format == Format::Gitignore
                && (a.trim_end_matches('/') == b.trim_end_matches('/')
                    || run_model::gitfiles::is_allowlist_head(a)
                        && run_model::gitfiles::is_allowlist_head(b)))
    };
    // A per-path git-lfs line whose file the rendering already sends
    // through git-lfs (an `lfs` rule's line, or a broader one) is no
    // declaration the map lacks.
    let rendered_attributes = (format == Format::Gitattributes)
        .then(|| file_model::git::Attributes::new(&rendered.join("\n")));
    let lfs_already = |line: &str| {
        let Some(attributes) = &rendered_attributes else {
            return false;
        };
        let Some((pattern, rest)) = file_model::git::attribute_pattern(line) else {
            return false;
        };
        let words: BTreeSet<&str> = rest.split_whitespace().collect();
        let lfs: BTreeSet<&str> = run_model::gitfiles::LFS.iter().copied().collect();
        words == lfs
            && literal_path(&pattern)
                .is_some_and(|path| run_model::gitfiles::stored_by_lfs(attributes, &path))
    };
    for line in &held {
        if rendered.iter().any(|have| same(have.trim(), line)) || lfs_already(line) {
            continue;
        }
        match format {
            Format::Gitignore => match line.strip_prefix('!') {
                // As written: a leading `/` anchors it at the root, a
                // bare name matches at any depth, as in the file.
                Some(negated) => out.push(format!("track {}", kdl_quote(negated))),
                None => out.push(format!("ignore {}", kdl_quote(line))),
            },
            _ => {
                let mut words = line.split_whitespace();
                let pattern = words.next().unwrap_or_default();
                let mut attributes: Vec<String> = words.map(str::to_owned).collect();
                // git-lfs's four attributes, in any order, are `lfs`.
                let lfs = run_model::gitfiles::LFS;
                if lfs
                    .iter()
                    .all(|word| attributes.iter().any(|held| held == word))
                {
                    attributes.retain(|held| !lfs.contains(&held.as_str()));
                    attributes.insert(0, "lfs".to_owned());
                }
                let quoted: Vec<String> = attributes.iter().map(|word| kdl_quote(word)).collect();
                out.push(format!(
                    "attributes {} {}",
                    kdl_quote(pattern),
                    quoted.join(" ")
                ));
            }
        }
    }
    if format == Format::Gitignore
        && !held
            .iter()
            .any(|line| run_model::gitfiles::is_allowlist_head(line))
        && rendered
            .iter()
            .any(|line| run_model::gitfiles::is_allowlist_head(line))
    {
        out.push(
            "// the file ignores nothing by default: gitignore { mode denylist; } keeps it so"
                .to_owned(),
        );
    }
    for line in rendered.iter().filter(|line| meaningful(line)) {
        if !held.iter().any(|have| same(have, line.trim())) {
            out.push(format!("// rendered, not in the file: {line}"));
        }
    }
    out
}

/// The one file an anchored `.gitattributes` pattern without wildcards
/// names, its escapes undone; `None` for any other pattern.
fn literal_path(pattern: &str) -> Option<String> {
    let mut path = String::new();
    let mut chars = pattern.strip_prefix('/')?.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => path.push(chars.next()?),
            '*' | '?' | '[' => return None,
            c => path.push(c),
        }
    }
    (!path.is_empty()).then_some(path)
}

/// The `adopt` line and the configure block that adopt `item`; for a
/// git file, the declarations themselves, which belong to the map and
/// not to a configure block.
fn adoption_block(item: &Item, lines: &[String]) -> String {
    let name = &item.file.name;
    if matches!(item.file.format, Format::Gitignore | Format::Gitattributes) {
        let mut out = format!("adopt {name}\n");
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
        return out;
    }
    let mut out = format!("adopt {name}\n");
    if !lines.is_empty() {
        out.push_str(&format!("configure {name} {{\n"));
        for line in lines {
            out.push_str(&format!("    {line}\n"));
        }
        out.push_str("}\n");
    }
    out
}

/// `relmap files adopt PATH [--write FILE]`.
pub(crate) fn adopt(root: Option<PathBuf>, path: &str, write: Option<PathBuf>) -> Exit {
    let (root, mapped) = match open(root) {
        Ok(opened) => opened,
        Err(exit) => return exit,
    };
    let wanted = from_root(&root, &[path.to_owned()])
        .pop()
        .unwrap_or_default();
    let survey = survey(&mapped, &root);
    let Some(item) = find(&survey, &wanted).or_else(|| find(&survey, path)) else {
        let idle = survey.idle.iter().find(|(name, _)| {
            mapped
                .declared
                .file(name)
                .is_some_and(|file| file.paths.iter().any(|alternative| alternative == &wanted))
        });
        let message = match idle {
            Some((name, why)) => {
                format!("{wanted} is {name}, which is not in effect: {why}; enable it first")
            }
            None => format!("{wanted} is no owned file the map declares"),
        };
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::FILE_UNKNOWN_NAME,
                &message,
                &wanted,
                None
            )
        );
        return Exit::Usage;
    };
    // Compared with a rendering whose placeholders that cannot expand
    // stay as written: the operations found may replace them.
    let index = MapIndex::new(&mapped.index, &root);
    let context = context(&mapped, &index, &root);
    let leniently = |item: &Item| {
        let generated = generators::generate(&context, &item.file, &item.instance);
        Item {
            rendered: owned::render_with(&context, &item.file, &item.instance, generated, true),
            file: item.file.clone(),
            instance: item.instance.clone(),
            existing: item.existing.clone(),
            present: item.present,
            tracked: item.tracked,
            status: item.status.clone(),
        }
    };
    let lenient = leniently(item);
    let item = &lenient;
    // A file written per unit is adopted as a whole: every unit's file
    // as it is, the operations they share for all and a unit block for
    // each that differs or has none.
    let siblings: Vec<Item> = if item.file.each.is_some() {
        survey
            .items
            .iter()
            .filter(|other| other.file.name == item.file.name)
            .map(leniently)
            .collect()
    } else {
        Vec::new()
    };
    let adopted = if item.file.each.is_some() {
        each_adoption(&siblings.iter().collect::<Vec<_>>())
    } else {
        adoption(item)
    };
    let lines = match adopted {
        Ok(lines) => lines,
        Err(why) => {
            let what = if item.file.each.is_some() {
                format!("{} (written per unit)", item.file.name)
            } else {
                item.instance.path.clone()
            };
            eprintln!("relmap: {what} cannot be adopted: {why}");
            return Exit::Findings;
        }
    };
    let block = adoption_block(item, &lines);
    if item.file.format.line_based()
        || matches!(item.rendered.as_ref().map(|r| &r.body), Ok(Body::Lines(_)))
    {
        eprintln!(
            "note: lines the rendering holds and {} lacks are listed as comments; resolve them by hand",
            item.instance.path
        );
    }
    match write {
        None => {
            out!("{block}");
            Exit::Clean
        }
        Some(document) => {
            let document = if document.is_absolute() {
                document
            } else {
                root.join(document)
            };
            // What the document held, put back when the block does not
            // reproduce the file: a refused adoption writes nothing.
            let before = std::fs::read(&document).ok();
            let restore = || match &before {
                Some(bytes) => std::fs::write(&document, bytes),
                None => std::fs::remove_file(&document),
            };
            match append_block(&document, &block, &mapped) {
                Ok(()) => {
                    let shown = crate::paths::shown(&root, &document);
                    let again = match vet::classified(Some(root.clone())) {
                        Ok(again) => again,
                        Err(exit) => {
                            let _ = restore();
                            eprintln!(
                                "relmap: {shown} is left as it was: the map does not read with the block"
                            );
                            return exit;
                        }
                    };
                    let after = self::survey(&again, &root);
                    let again_item = after
                        .items
                        .iter()
                        .find(|other| other.instance.path == item.instance.path);
                    // A git file is rendered from declarations in its own
                    // order: adopted, it must decide every path as the
                    // file does, or the adoption is refused.
                    if matches!(item.file.format, Format::Gitignore | Format::Gitattributes) {
                        let held = item.existing.clone().unwrap_or_default();
                        let differs = match again_item.map(|other| &other.rendered) {
                            Some(Ok(rendered)) => {
                                semantic_differences(&root, item.file.format, &held, &rendered.text)
                            }
                            _ => vec!["(the adopted declarations do not render)".to_owned()],
                        };
                        if !differs.is_empty() {
                            let _ = restore();
                            eprintln!(
                                "relmap: {} cannot be adopted with --write: rendered from the declarations it would decide {} path(s) otherwise than it does, so {shown} is left as it was:",
                                item.instance.path,
                                differs.len()
                            );
                            for line in differs.iter().take(50) {
                                eprintln!("  {line}");
                            }
                            if differs.len() > 50 {
                                eprintln!("  … and {} more", differs.len() - 50);
                            }
                            return Exit::Findings;
                        }
                        format_adopted(&root, &document);
                        outln!("wrote {shown}");
                        eprintln!(
                            "note: {} is adopted; relmap files writes it from the declarations",
                            item.instance.path
                        );
                        return Exit::Clean;
                    }
                    // The block was computed over every layer read now;
                    // it reproduces the file only where it applies after
                    // them.
                    let current = if item.file.each.is_some() {
                        // Every unit's file as it is, and none written
                        // where a unit has none.
                        let instances: Vec<&Item> = after
                            .items
                            .iter()
                            .filter(|other| other.file.name == item.file.name)
                            .collect();
                        instances.len()
                            == siblings
                                .iter()
                                .filter(|other| other.existing.is_some())
                                .count()
                            && instances
                                .iter()
                                .all(|other| other.status == Status::Current)
                    } else {
                        again_item.is_some_and(|other| other.status == Status::Current)
                    };
                    if current {
                        format_adopted(&root, &document);
                        outln!("wrote {shown}");
                        Exit::Clean
                    } else {
                        let _ = restore();
                        let later: Vec<String> = item
                            .file
                            .layers
                            .iter()
                            .filter(|layer| layer.layer.is_some())
                            .map(|layer| site(&root, &layer.site))
                            .collect();
                        eprintln!(
                            "relmap: {shown} is read before another configure of {} ({}), so its operations apply first and {} does not render as it is; {shown} is left as it was: write the block to the last of those documents",
                            item.file.name,
                            later.join(", "),
                            item.instance.path
                        );
                        Exit::Findings
                    }
                }
                Err(error) => {
                    eprintln!("relmap: cannot write {}: {error}", document.display());
                    Exit::Findings
                }
            }
        }
    }
}

/// Lays out the map document an adoption wrote its block into, by the
/// formatter `relmap check` holds it to.
fn format_adopted(root: &Path, document: &Path) {
    if let Ok(relative) = document.strip_prefix(root) {
        let path = relative.to_string_lossy().replace('\\', "/");
        crate::run::format_written(root, &[path], "files adopt");
    }
}

/// Every tree path that the git file's text `held` and the rendering
/// `rendered` decide differently (ignored, or each named attribute),
/// with both decisions.
fn semantic_differences(root: &Path, format: Format, held: &str, rendered: &str) -> Vec<String> {
    let mut files: BTreeSet<String> = git_lines(root, &["ls-files", "-z", "--cached", "--others"])
        .into_iter()
        .collect();
    if files.is_empty() {
        walk_files(root, ".", &mut files);
    }
    let mut out = Vec::new();
    if format == Format::Gitignore {
        let held: Vec<&str> = held.lines().collect();
        let rendered: Vec<&str> = rendered.lines().collect();
        let (held, rendered) = (
            file_model::git::Ignores::root(&held),
            file_model::git::Ignores::root(&rendered),
        );
        let mut paths: BTreeSet<(String, bool)> = BTreeSet::new();
        for file in &files {
            let mut dir = file.as_str();
            while let Some((up, _)) = dir.rsplit_once('/') {
                paths.insert((up.to_owned(), true));
                dir = up;
            }
            paths.insert((file.clone(), false));
        }
        let said = |ignored: bool| if ignored { "ignored" } else { "kept" };
        for (path, dir) in paths {
            let (was, now) = (held.ignored(&path, dir), rendered.ignored(&path, dir));
            if was != now {
                out.push(format!(
                    "{path}{}: {} by the file, {} by the rendering",
                    if dir { "/" } else { "" },
                    said(was),
                    said(now)
                ));
            }
        }
        return out;
    }
    let names = |text: &str| -> BTreeSet<String> {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .flat_map(|line| line.split_whitespace().skip(1))
            .flat_map(|word| file_model::git::states(&[word]))
            .map(|(name, _)| name)
            .collect()
    };
    let mut attributes = names(held);
    attributes.extend(names(rendered));
    let (held, rendered) = (
        file_model::git::Attributes::new(held),
        file_model::git::Attributes::new(rendered),
    );
    let shown = |state: Option<file_model::git::State>| match state {
        None => "unspecified".to_owned(),
        Some(file_model::git::State::Set) => "set".to_owned(),
        Some(file_model::git::State::Unset) => "unset".to_owned(),
        Some(file_model::git::State::Value(value)) => format!("={value}"),
        Some(file_model::git::State::Unspecified) => "unspecified".to_owned(),
    };
    for file in &files {
        for name in &attributes {
            let (was, now) = (held.of(file, name), rendered.of(file, name));
            if was != now {
                out.push(format!(
                    "{file}: {name} {} by the file, {} by the rendering",
                    shown(was),
                    shown(now)
                ));
            }
        }
    }
    out
}

/// Every file below `dir` of the tree at `root`, from the root, `.git`
/// left out and links not followed.
fn walk_files(root: &Path, dir: &str, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(if dir == "." {
        root.to_path_buf()
    } else {
        root.join(dir)
    }) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let path = if dir == "." {
            name
        } else {
            format!("{dir}/{name}")
        };
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk_files(root, &path, out),
            Ok(_) => {
                out.insert(path);
            }
            Err(_) => {}
        }
    }
}

/// Adds `block` inside the `repo` node of the map document at `path`,
/// creating the document when it does not exist.
fn append_block(path: &Path, block: &str, mapped: &Mapped) -> std::io::Result<()> {
    let indented: String = block
        .lines()
        .map(|line| {
            if line.is_empty() {
                "\n".to_owned()
            } else {
                format!("    {line}\n")
            }
        })
        .collect();
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return Err(std::io::Error::other(
            "it is not a regular file; relmap writes only regular files in the repository",
        ));
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => {
            let Some(close) = text.rfind('}') else {
                return Err(std::io::Error::other(
                    "the document holds no repo node to add to",
                ));
            };
            let mut out = text[..close].trim_end().to_owned();
            out.push_str("\n\n");
            out.push_str(&indented);
            out.push_str(&text[close..]);
            out
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let index = MapIndex::new(&mapped.index, Path::new("."));
            let name = Context::new(
                &mapped.declared,
                &index,
                path.parent()
                    .and_then(Path::parent)
                    .unwrap_or(Path::new(".")),
            )
            .repo;
            format!("repo {name} {{\n{indented}}}\n")
        }
        Err(error) => return Err(error),
    };
    replace(path, text.as_bytes())
}

/// What `relmap map suggest` adds for owned files: for each file the
/// map does not have in effect whose path exists, `enable` and `adopt`
/// with the configure block adoption needs, where adoption reproduces
/// the file.
pub(crate) fn suggest(root: &Path) -> Vec<String> {
    let Ok(mapped) = vet::classified(Some(root.to_path_buf())) else {
        return Vec::new();
    };
    let index = MapIndex::new(&mapped.index, root);
    let context = context(&mapped, &index, root);
    let mut out = Vec::new();
    for (name, _) in mapped.declared.files() {
        let Some(mut file) = mapped.declared.file(name) else {
            continue;
        };
        if file.state != run_model::State::OptIn || file.adopted {
            continue;
        }
        // As if the map enabled it.
        file.state = run_model::State::On;
        let instances = context.instances(&file);
        let existing: Vec<&Instance> = instances
            .iter()
            .filter(|instance| !instance.present.is_empty())
            .collect();
        if existing.is_empty() || instances.iter().any(|instance| instance.present.len() > 1) {
            continue;
        }
        let item_of = |instance: &Instance| {
            let generated = generators::generate(&context, &file, instance);
            let existing = (!instance.present.is_empty())
                .then(|| file_model::read_regular(&root.join(&instance.path)))
                .flatten();
            Item {
                rendered: owned::render_with(&context, &file, instance, generated, true),
                present: existing.is_some(),
                status: if existing.is_some() {
                    Status::Stale
                } else {
                    Status::Missing
                },
                existing,
                tracked: false,
                file: file.clone(),
                instance: instance.clone(),
            }
        };
        // A file written per unit is adopted once for all of them: the
        // operations they share, a unit block for each that differs,
        // and `absent` for each without the file; suggested where most
        // units have it.
        if file.each.is_some() && existing.len() * 2 <= instances.len() {
            continue;
        }
        let lines = if file.each.is_some() {
            let items: Vec<Item> = instances.iter().map(item_of).collect();
            match each_adoption(&items.iter().collect::<Vec<_>>()) {
                Ok(lines) => lines,
                Err(_) => continue,
            }
        } else {
            match existing
                .first()
                .map(|instance| adoption(&item_of(instance)))
            {
                Some(Ok(lines)) => lines,
                _ => continue,
            }
        };
        out.push(format!("enable {name}"));
        out.push(format!("adopt {name}"));
        if !lines.is_empty() {
            out.push(format!("configure {name} {{"));
            for line in lines {
                for part in line.lines() {
                    out.push(format!("    {part}"));
                }
            }
            out.push("}".to_owned());
        }
    }
    out
}

// ---- explain --------------------------------------------------------------

/// `relmap files explain PATH`: each layer's contribution, the
/// placeholders' values, the action configured, and how the file
/// stands.
pub(crate) fn explain(root: Option<PathBuf>, path: &str) -> Exit {
    let (root, mapped) = match open(root) {
        Ok(opened) => opened,
        Err(exit) => return exit,
    };
    let wanted = from_root(&root, &[path.to_owned()])
        .pop()
        .unwrap_or_default();
    let index = MapIndex::new(&mapped.index, &root);
    let context = context(&mapped, &index, &root);
    let survey = survey_in(&context, &mapped.declared, &root);
    let item = find(&survey, &wanted).or_else(|| find(&survey, path));
    let Some(item) = item else {
        for (name, why) in &survey.idle {
            let Some(file) = mapped.declared.file(name) else {
                continue;
            };
            if file.paths.iter().any(|alternative| alternative == &wanted) || name == path {
                outln!("{wanted}: {name}, not in effect: {why}");
                return Exit::Clean;
            }
        }
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::FILE_UNKNOWN_NAME,
                &format!("{wanted} is no owned file the map declares"),
                &wanted,
                None
            )
        );
        return Exit::Usage;
    };
    let file = &item.file;
    outln!("{}: {}", item.instance.path, file.name);
    outln!("  format {}", file.format.as_str());
    outln!("  declared at {}", site(&root, &file.site));
    if let Some(about) = &file.about {
        outln!("  about {about}");
    }
    outln!(
        "  paths {}",
        file.paths
            .iter()
            .map(|alternative| owned::joined(&item.instance.root, alternative))
            .collect::<Vec<_>>()
            .join(" ")
    );
    match &item.instance.owner {
        Owner::Repo => {}
        Owner::Unit(unit) => outln!("  for unit {} ({})", unit.root, unit.kinds.join(" ")),
        Owner::Workspace(workspace) => outln!(
            "  for workspace {} ({})",
            workspace.root,
            workspace.kinds.join(" ")
        ),
    }
    if let Some(target) = &file.configures {
        let state = if context.actions.contains(target) || context.tools.contains(target) {
            "in effect"
        } else {
            "not in effect; the map enables the file itself"
        };
        outln!("  configures {target} ({state})");
        if let Some(action) = mapped.declared.action(target)
            && let Some(config) = &action.action.config
        {
            outln!(
                "  {target} finds its config among {}",
                config.names.join(" ")
            );
        }
        for (name, _) in mapped.declared.actions() {
            if mapped.declared.state(name) == Some(run_model::State::On)
                && let Some(action) = mapped.declared.action(name)
                && action
                    .action
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.written() == target)
                && let Some(config) = &action.action.config
                && config
                    .names
                    .iter()
                    .any(|config| file.paths.contains(config))
            {
                outln!("  {name} reads it as its config");
            }
        }
    }
    outln!("  commit {}", if file.commit { "#true" } else { "#false" });
    outln!(
        "  adopted {}",
        if file.adopted { "#true" } else { "#false" }
    );
    for when in &file.when {
        let holds = context.holds(file, when, &item.instance.root);
        outln!(
            "  when {when:?}: {}",
            match holds {
                Ok(true) => "holds".to_owned(),
                Ok(false) => "does not hold".to_owned(),
                Err(why) => why,
            }
        );
    }
    outln!("  layers:");
    // A unit block of another unit does not apply here.
    for layer in file
        .layers
        .iter()
        .filter(|layer| layer.applies(&item.instance.root))
    {
        let label = match (layer.layer, &layer.unit) {
            (None, _) => "declaration".to_owned(),
            (Some(layer), None) => format!("configure ({})", layer.as_str()),
            (Some(layer), Some(unit)) => format!("configure ({}) unit {unit}", layer.as_str()),
        };
        outln!("    {label} at {}", site(&root, &layer.site));
        for edit in &layer.edits {
            outln!("      {}", describe(edit));
        }
    }
    let names = placeholder_names(item);
    if !names.is_empty() {
        outln!("  placeholders:");
        let resolver = owned::Placeholders {
            context: &context,
            file,
            instance: &item.instance,
        };
        for name in names {
            use file_model::placeholder::Resolve;
            match resolver.resolve(&name) {
                Ok(value) => outln!("    {{{name}}} = {value}"),
                Err(why) => outln!("    {{{name}}}: {why}"),
            }
        }
    }
    let state = match &item.status {
        Status::Current => "current".to_owned(),
        Status::Missing => "missing".to_owned(),
        Status::Stale if item.writable(false) => match item.only_lacks() {
            Some(lacking) if !lacking.is_empty() && !item.file.adopted => format!(
                "lacks {} line(s) the map declares; relmap files writes them",
                lacking.len()
            ),
            _ => "not current; relmap files writes it".to_owned(),
        },
        Status::Stale => "differs and is not adopted (RELMAP-FILE004)".to_owned(),
        Status::Unreadable(why) => format!("does not read: {why}"),
        Status::NotText(why) => format!("cannot be read as text: {why}"),
        Status::NeedsGit(why) => {
            format!("not rendered: this is no git work tree, and {why}")
        }
        Status::Alternatives(present) => {
            format!("several alternatives exist: {}", present.join(" "))
        }
        Status::Broken => match &item.rendered {
            Err(error) => format!("does not render: {}", error.message),
            Ok(_) => "does not render".to_owned(),
        },
    };
    outln!("  status {state}");
    Exit::Clean
}

fn describe(edit: &file_model::Edit) -> String {
    use file_model::Edit;
    let short = |text: &str| {
        let line = text.trim().lines().next().unwrap_or_default().to_owned();
        if text.trim().lines().count() > 1 {
            format!("{line} …")
        } else {
            line
        }
    };
    match edit {
        Edit::Content(text) => format!("content {}", short(text)),
        Edit::Merge(text) => format!("merge {}", short(text)),
        Edit::Set(pointer, value) => format!(
            "set {pointer} {}",
            kdl_value(value).unwrap_or_else(|| value.kind().to_owned())
        ),
        Edit::Delete(pointer) => format!("delete {pointer}"),
        Edit::Append(pointer, values) => format!(
            "append {pointer} {}",
            values
                .iter()
                .filter_map(kdl_value)
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Edit::Remove(pointer, values) => format!(
            "remove {pointer} {}",
            values
                .iter()
                .filter_map(kdl_value)
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Edit::Patch(value) => format!("merge {}", value.kind()),
        Edit::AppendItems(pointer, items) => format!(
            "append {pointer} {}",
            items
                .iter()
                .map(|item| short(item))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Edit::RemoveItems(pointer, items) => format!(
            "remove {pointer} {}",
            items
                .iter()
                .map(|item| short(item))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Edit::Lines(lines) => format!("lines {}", lines.join(" ")),
        Edit::DropLines(lines) => format!("drop-lines {}", lines.join(" ")),
    }
}

/// The placeholder names a file's operations write, before expansion.
fn placeholder_names(item: &Item) -> Vec<String> {
    let edits: Vec<file_model::Edit> = item
        .file
        .layers
        .iter()
        .filter(|layer| layer.applies(&item.instance.root))
        .flat_map(|layer| layer.edits.iter().cloned())
        .collect();
    let Ok(body) = file_model::build(item.file.format, &edits) else {
        return Vec::new();
    };
    let mut names: Vec<String> = match &body {
        Body::Value(value) => file_model::placeholder::names_in_value(value),
        Body::Lines(lines) => lines
            .iter()
            .flat_map(|line| {
                file_model::placeholder::find_template(line)
                    .into_iter()
                    .map(|(_, _, name)| name.to_owned())
            })
            .collect(),
        Body::Text(text) => file_model::placeholder::find_template(text)
            .into_iter()
            .map(|(_, _, name)| name.to_owned())
            .collect(),
    };
    names.sort();
    names.dedup();
    names
}

/// Vet's findings for owned files: the declarations', then, for the
/// git files, the tracked files the generated `.gitignore` would hide
/// and the files the generated `.gitattributes` would renormalise.
pub(crate) fn vet_findings(
    declared: &Declarations,
    model: &map_model::Model,
    catalog: &map_model::Catalog,
    index: &map_model::Index,
    root: &Path,
) -> Vec<map_model::Finding> {
    let index = MapIndex::new(index, root);
    let mut context = context_of(declared, model, catalog, &index, root);
    let mut findings = owned::vet(declared, &context);
    findings.extend(run_model::gitfiles::vet(declared, &context));
    let survey = survey_in(&context, declared, root);
    if let Some(note) = &survey.git_note {
        eprintln!("{note}");
    }
    for problem in &survey.git {
        findings.push(map_model::Finding::new(
            problem.code,
            problem.message.clone(),
            map_model::Site::new(problem.at.clone(), None),
        ));
    }
    context.git.crlf = git_crlf(root);
    for item in &survey.items {
        if item.file.format != Format::Gitattributes {
            continue;
        }
        let Ok(rendered) = &item.rendered else {
            continue;
        };
        for path in run_model::gitfiles::crlf_normalised(&context, &rendered.text) {
            findings.push(map_model::Finding::new(
                &diagnostics::FILE_CRLF_INDEX,
                format!(
                    "{path} holds CRLF line endings in the index, which the generated .gitattributes normalises: git add --renormalize would rewrite it"
                ),
                map_model::Site::new(path, None),
            ));
        }
    }
    findings
}

/// Tracked files the `.gitignore` would ignore (`RELMAP-FILE011`), and
/// files an `lfs` rule sends through git-lfs that the index holds as
/// plain blobs (`RELMAP-FILE023`); outside git, a note and nothing more.
fn git_problems(context: &Context<'_>, survey: &Survey) -> (Vec<Problem>, Option<String>) {
    let mut found = Vec::new();
    let mut notes = Vec::new();
    for item in &survey.items {
        if !matches!(item.file.format, Format::Gitignore | Format::Gitattributes)
            || item.instance.root != "."
        {
            continue;
        }
        let Ok(rendered) = &item.rendered else {
            continue;
        };
        if let Status::NeedsGit(why) = &item.status {
            notes.push(format!(
                "note: this is no git work tree: {} is neither checked nor written, because its rendering reads the files git tracks ({why})",
                item.instance.path
            ));
            continue;
        }
        if item.file.format == Format::Gitattributes {
            found.extend(lfs_blobs(context, &item.instance.path));
            continue;
        }
        if context.git.tracked.is_none() {
            notes.push(format!(
                "note: this is no git work tree: the tracked files the generated {} would ignore are not checked",
                item.instance.path
            ));
            continue;
        }
        let Body::Lines(lines) = &rendered.body else {
            continue;
        };
        let rules = file_model::git::Ignores::root(lines);
        for path in run_model::gitfiles::hidden_tracked(context, lines) {
            let at = rules
                .ignored_at(&path, false)
                .map(|(at, dir)| format!("{at}{}", if dir { "/" } else { "" }))
                .unwrap_or_else(|| "a hand-written .gitignore below the root".to_owned());
            found.push(Problem {
                code: &diagnostics::FILE_TRACKED_IGNORED,
                message: format!(
                    "git tracks {path}, which the generated {} ignores (it ignores {at}); track it, or stop committing it (git rm --cached {path})",
                    item.instance.path
                ),
                at: path,
            });
        }
    }
    let note = (!notes.is_empty()).then(|| notes.join("\n"));
    (found, note)
}

/// The tracked files the `lfs` rules send through git-lfs, by the
/// generated `.gitattributes` at `file`, that the index holds as plain
/// blobs: committed so, git-lfs never stores them.
fn lfs_blobs(context: &Context<'_>, file: &str) -> Vec<Problem> {
    let Some(tracked) = &context.git.tracked else {
        return Vec::new();
    };
    context
        .lfs_files()
        .unwrap_or_default()
        .into_iter()
        .filter(|path| tracked.binary_search(path).is_ok())
        .filter(|path| !context.git.lfs_pointers.contains(path))
        .map(|path| Problem {
            code: &diagnostics::FILE_LFS_BLOB,
            message: format!(
                "git has {path} as a plain blob, and an lfs rule sends it through git-lfs: write {file} (relmap files), then git add --renormalize {path}"
            ),
            at: path,
        })
        .collect()
}

// ---- generators -----------------------------------------------------------

/// Computed formats (the git files): a generator returns the body the
/// file's own operations are laid over.
pub(crate) mod generators {
    use file_model::{Body, Format};
    use run_model::owned::{Context, EffectiveFile, Instance};

    /// One computed format.
    pub(crate) trait Generator {
        fn format(&self) -> Format;
        /// The body of `file` at `instance`, from declarations and the
        /// files they name; never from a walk of the classified tree.
        fn generate(
            &self,
            context: &Context<'_>,
            file: &EffectiveFile,
            instance: &Instance,
        ) -> Body;
    }

    /// Every generator relmap has.
    pub(crate) const GENERATORS: &[&dyn Generator] = &[&Editorconfig, &Gitignore, &Gitattributes];

    /// `.gitignore`: the allowlist head and the tracked set, the ignore
    /// sets, relmap's local state, the map's own lines and the rescues.
    struct Gitignore;

    impl Generator for Gitignore {
        fn format(&self) -> Format {
            Format::Gitignore
        }

        fn generate(
            &self,
            context: &Context<'_>,
            file: &EffectiveFile,
            _instance: &Instance,
        ) -> Body {
            Body::Lines(run_model::gitfiles::gitignore(context, file))
        }
    }

    /// `.gitattributes`: the libraries' lines, fixture areas, the
    /// classes' attributes, the generators' outputs and the map's lines.
    struct Gitattributes;

    impl Generator for Gitattributes {
        fn format(&self) -> Format {
            Format::Gitattributes
        }

        fn generate(
            &self,
            context: &Context<'_>,
            file: &EffectiveFile,
            instance: &Instance,
        ) -> Body {
            Body::Lines(run_model::gitfiles::gitattributes(context, file, instance))
        }
    }

    /// `.editorconfig`: `root = true`, the default style for every
    /// file, then one section per class whose style differs from the
    /// default, its globs from the class.
    struct Editorconfig;

    /// The style names an `.editorconfig` holds, by its own keys.
    const KEYS: &[(&str, &str)] = &[
        ("indent-style", "indent_style"),
        ("indent-width", "indent_size"),
        ("end-of-line", "end_of_line"),
        ("final-newline", "insert_final_newline"),
        ("trim-whitespace", "trim_trailing_whitespace"),
        ("line-width", "max_line_length"),
    ];

    /// A section name for a class's globs: one glob as it is, several
    /// as `{A,B}`.
    fn section(globs: &[String]) -> String {
        match globs {
            [one] => one.clone(),
            many => format!("{{{}}}", many.join(",")),
        }
    }

    impl Generator for Editorconfig {
        fn format(&self) -> Format {
            Format::Editorconfig
        }

        fn generate(
            &self,
            context: &Context<'_>,
            _file: &EffectiveFile,
            _instance: &Instance,
        ) -> Body {
            use file_model::Value;
            let mut root = Value::object();
            root.insert("root", Value::String("true".to_owned()));
            let mut all = Value::object();
            for (name, key) in KEYS {
                if let Some(value) = context.style.get(name) {
                    all.insert(key, Value::String(value.to_owned()));
                }
            }
            root.insert("*", all);
            for (class, differs) in context.style.differing() {
                let globs = context.class_globs.get(class).cloned().unwrap_or_default();
                if globs.is_empty() {
                    continue;
                }
                let mut values = Value::object();
                for (name, key) in KEYS {
                    if let Some(value) = differs.get(name) {
                        values.insert(key, Value::String((*value).to_owned()));
                    }
                }
                if matches!(&values, Value::Object(members) if !members.is_empty()) {
                    root.insert(&section(&globs), values);
                }
            }
            Body::Value(root)
        }
    }

    /// The generated body of `file`, when its format has a generator.
    pub(crate) fn generate(
        context: &Context<'_>,
        file: &EffectiveFile,
        instance: &Instance,
    ) -> Option<Body> {
        GENERATORS
            .iter()
            .find(|generator| generator.format() == file.format)
            .map(|generator| generator.generate(context, file, instance))
    }
}
