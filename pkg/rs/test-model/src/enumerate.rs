//! The static enumerators: matchers of paths and lines over the walked
//! tree. They run nothing, parse no repository's own case format, and
//! give the same cases for the same tree whatever order it was made in.

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;
use run_model::convert::file_pattern;
use run_model::glob::{Glob, GlobSet, join, parent, relative, under};

use crate::cases::{Case, Fault, Knowledge, Origin, Problem, Rel, Source, SuiteIndex, id_fault};
use crate::model::{Enumerator, FileId, Suite};

/// The tree an enumerator reads.
pub struct Walked<'a> {
    /// Every file under the suite's roots, repository-relative, as the
    /// walk found them: nothing git ignores, no symbolic link.
    pub files: &'a BTreeSet<String>,
    /// The text of a repository file; `None` when it cannot be read.
    pub read: &'a dyn Fn(&str) -> Option<String>,
}

/// One case as an enumerator found it, before it is known to be the
/// only one of its id.
struct Found {
    id: String,
    at: String,
    line: Option<u32>,
    uses: Vec<String>,
}

/// The files under `root` with their paths from it.
fn below<'a>(
    files: &'a BTreeSet<String>,
    root: &'a str,
) -> impl Iterator<Item = (&'a str, String)> {
    files
        .iter()
        .filter(move |file| under(file, root) && file.as_str() != root)
        .map(move |file| (file.as_str(), relative(file, root)))
}

fn patterns(written: &[String]) -> GlobSet {
    let anchored: Vec<String> = written
        .iter()
        .map(|pattern| file_pattern(pattern))
        .collect();
    GlobSet::new(&anchored)
}

fn dirs(
    suite: &Suite,
    walked: &Walked<'_>,
    marker: Option<&str>,
    depth: Option<u32>,
    found: &mut Vec<Found>,
) {
    for root in &suite.roots {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (_, inside) in below(walked.files, root) {
            let segments: Vec<&str> = inside.split('/').collect();
            let dir = match marker {
                Some(marker) => {
                    if segments.last() != Some(&marker) || segments.len() < 2 {
                        continue;
                    }
                    if depth.is_some_and(|depth| segments.len() - 1 != depth as usize) {
                        continue;
                    }
                    segments[..segments.len() - 1].join("/")
                }
                None => {
                    let depth = depth.unwrap_or(1) as usize;
                    if segments.len() <= depth {
                        continue;
                    }
                    segments[..depth].join("/")
                }
            };
            if seen.insert(dir.clone()) {
                found.push(Found {
                    at: join(root, &dir),
                    id: dir,
                    line: None,
                    uses: Vec::new(),
                });
            }
        }
    }
}

fn files(
    suite: &Suite,
    walked: &Walked<'_>,
    wanted: &[String],
    except: &[String],
    id: FileId,
    found: &mut Vec<Found>,
) {
    let (wanted, except) = (patterns(wanted), patterns(except));
    for root in &suite.roots {
        for (file, inside) in below(walked.files, root) {
            if wanted.matches(&inside) && !except.matches(&inside) {
                found.push(Found {
                    id: match id {
                        FileId::Path => inside,
                        FileId::Stem => stem(&inside).to_owned(),
                    },
                    at: file.to_owned(),
                    line: None,
                    uses: Vec::new(),
                });
            }
        }
    }
}

/// A file's name up to its last `.`; a name whose only `.` leads it
/// is kept whole.
fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

fn lines(
    walked: &Walked<'_>,
    file: &str,
    case: &str,
    deps: &[crate::model::DepRule],
    found: &mut Vec<Found>,
) -> Result<(), String> {
    let text = (walked.read)(file).ok_or_else(|| format!("{file} cannot be read"))?;
    let case = Regex::new(case).map_err(|error| error.to_string())?;
    let mut rules = Vec::new();
    for dep in deps {
        rules.push((
            Regex::new(&dep.pattern).map_err(|error| error.to_string())?,
            dep.prefix.as_str(),
        ));
    }
    let mut open: Option<Found> = None;
    for (at, line) in text.lines().enumerate() {
        if let Some(id) = case.captures(line).and_then(|captures| captures.name("id")) {
            found.extend(open.take());
            open = Some(Found {
                id: id.as_str().to_owned(),
                at: file.to_owned(),
                line: Some(at as u32 + 1),
                uses: Vec::new(),
            });
            continue;
        }
        let Some(case) = open.as_mut() else { continue };
        for (rule, prefix) in &rules {
            if let Some(path) = rule
                .captures(line)
                .and_then(|captures| captures.name("path"))
            {
                let path = format!("{prefix}{}", path.as_str());
                if !case.uses.contains(&path) {
                    case.uses.push(path);
                }
            }
        }
    }
    found.extend(open);
    Ok(())
}

/// The scalar at the top-level `key` of a marker file's document.
fn marker_id(path: &str, text: &str, key: &str) -> Result<String, String> {
    use map_kdl::types::ExtractMethod;
    let method = if path.ends_with(".json") {
        ExtractMethod::Json
    } else {
        ExtractMethod::Yaml
    };
    let document = map_model::document(method, text)?;
    match document.get(key) {
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        Some(serde_json::Value::Number(number)) => Ok(number.to_string()),
        Some(serde_json::Value::Bool(flag)) => Ok(flag.to_string()),
        Some(_) => Err(format!("its key {key} holds no scalar")),
        None => Err(format!("it has no top-level key {key}")),
    }
}

fn markers(
    suite: &Suite,
    walked: &Walked<'_>,
    wanted: &[String],
    key: &str,
    found: &mut Vec<Found>,
    problems: &mut Vec<Problem>,
) {
    let wanted = patterns(wanted);
    for root in &suite.roots {
        for (file, inside) in below(walked.files, root) {
            if !wanted.matches(&inside) {
                continue;
            }
            let id = (walked.read)(file)
                .ok_or_else(|| "it cannot be read".to_owned())
                .and_then(|text| marker_id(file, &text, key));
            match id {
                Ok(id) => found.push(Found {
                    id,
                    at: file.to_owned(),
                    line: None,
                    uses: Vec::new(),
                }),
                Err(reason) => problems.push(Problem {
                    fault: Fault::Load,
                    subject: Some(file.to_owned()),
                    message: format!("discovery of {}: {file}: {reason}", suite.name),
                }),
            }
        }
    }
}

/// The cases the suite's static enumerator finds in the walked tree,
/// sorted by id, each with the relations the enumerator itself reads.
/// A suite without one is not discovered here.
pub fn enumerate(suite: &Suite, walked: &Walked<'_>) -> SuiteIndex {
    let mut index = SuiteIndex::unknown(&suite.name);
    let Some(enumerator) = &suite.enumerator else {
        return index;
    };
    let source = format!("static:{}", enumerator.as_str());
    let mut found: Vec<Found> = Vec::new();
    let mut problems: Vec<Problem> = Vec::new();
    match enumerator {
        Enumerator::Dirs { marker, depth } => {
            dirs(suite, walked, marker.as_deref(), *depth, &mut found);
        }
        Enumerator::Files {
            patterns,
            except,
            id,
        } => {
            files(suite, walked, patterns, except, *id, &mut found);
        }
        Enumerator::Lines { file, case, deps } => {
            if let Err(reason) = lines(walked, file, case, deps, &mut found) {
                index.fault(
                    Fault::Failed,
                    None,
                    format!("discovery of {}: {reason}", suite.name),
                );
                return index;
            }
        }
        Enumerator::Markers { patterns, key } => {
            markers(suite, walked, patterns, key, &mut found, &mut problems);
        }
    }
    index.source = Some(Source::Static);
    index.knowledge = Knowledge::Partial;
    let mut sites: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for case in &found {
        let site = match case.line {
            Some(line) => format!("{}:{line}", case.at),
            None => case.at.clone(),
        };
        sites.entry(case.id.clone()).or_default().push(site);
    }
    for case in found {
        if let Some(fault) = id_fault(&case.id) {
            problems.push(Problem {
                fault: Fault::Protocol,
                subject: Some(case.id.clone()),
                message: format!(
                    "{}: {:?} at {} is no case id: {fault}",
                    suite.name, case.id, case.at
                ),
            });
            continue;
        }
        if sites.get(&case.id).is_some_and(|sites| sites.len() > 1) {
            continue;
        }
        let mut read = Case {
            id: case.id.clone(),
            at: case.at,
            line: case.line,
            origin: Origin::Committed,
            ..Case::default()
        };
        for path in &case.uses {
            read.depend(Rel::Uses, path, None, &source);
        }
        index.cases.insert(case.id, read);
    }
    for (id, sites) in &sites {
        if sites.len() > 1 {
            problems.push(Problem {
                fault: Fault::Duplicate,
                subject: Some(id.clone()),
                message: format!(
                    "discovery of {} found the case {id} more than once: {}",
                    suite.name,
                    sites.join(", ")
                ),
            });
        }
    }
    if sites.is_empty() && !problems.iter().any(|problem| problem.fault == Fault::Load) {
        problems.push(Problem {
            fault: Fault::Empty,
            subject: None,
            message: format!("discovery of {} found no case", suite.name),
        });
    }
    problems.sort();
    for problem in problems {
        index.fault(problem.fault, problem.subject.as_deref(), problem.message);
    }
    index
}

/// The directory of a case's definition: the directory itself for a
/// directory case, else the one holding its file.
pub fn definition_dir(case: &Case, is_dir: &dyn Fn(&str) -> bool) -> String {
    if is_dir(&case.at) {
        case.at.clone()
    } else {
        parent(&case.at).to_owned()
    }
}

/// Whether a case id matches a `cases` pattern of its suite.
pub fn case_matches(pattern: &str, id: &str) -> bool {
    pattern == id || Glob::new(pattern).matches(id)
}

/// What a suite's enumerator finds in the mirrored tree of one
/// work-test directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkFound {
    /// Every case found, sorted by id and site, each with the origin
    /// `work` and its definition site at the path it mirrors. An id
    /// found twice is here twice: whether it may stand is the caller's
    /// to say.
    pub cases: Vec<Case>,
    /// The files that hold no case and should: the mirrored path, and
    /// what is wrong with it.
    pub unread: Vec<(String, String)>,
}

/// The work cases of a suite in one work-test directory: its static
/// enumerator applied to the directory's mirrored tree in place of the
/// repository. `walked` holds the mirrored paths of the directory's
/// files and reads a file by the path it mirrors. A `lines` enumerator
/// reads every work file of the directory its manifest mirrors: a work
/// run adds case lines beside a manifest, it never replaces it. A suite
/// without a static enumerator has no work case here.
pub fn enumerate_work(suite: &Suite, walked: &Walked<'_>) -> WorkFound {
    let mut out = WorkFound::default();
    let Some(enumerator) = &suite.enumerator else {
        return out;
    };
    let source = format!("static:{}", enumerator.as_str());
    let mut found: Vec<Found> = Vec::new();
    let mut problems: Vec<Problem> = Vec::new();
    match enumerator {
        Enumerator::Dirs { marker, depth } => {
            dirs(suite, walked, marker.as_deref(), *depth, &mut found);
        }
        Enumerator::Files {
            patterns,
            except,
            id,
        } => {
            files(suite, walked, patterns, except, *id, &mut found);
        }
        Enumerator::Lines { file, case, deps } => {
            let beside = parent(file);
            for fragment in walked.files.iter().filter(|path| parent(path) == beside) {
                if let Err(reason) = lines(walked, fragment, case, deps, &mut found) {
                    out.unread.push((fragment.clone(), reason));
                }
            }
        }
        Enumerator::Markers { patterns, key } => {
            markers(suite, walked, patterns, key, &mut found, &mut problems);
        }
    }
    for problem in problems {
        if let Some(subject) = problem.subject {
            out.unread.push((subject, problem.message));
        }
    }
    for case in found {
        if let Some(fault) = id_fault(&case.id) {
            out.unread
                .push((case.at, format!("{:?} is no case id: {fault}", case.id)));
            continue;
        }
        let mut read = Case {
            id: case.id,
            at: case.at,
            line: case.line,
            origin: Origin::Work,
            ..Case::default()
        };
        for path in &case.uses {
            read.depend(Rel::Uses, path, None, &source);
        }
        out.cases.push(read);
    }
    out.cases.sort_by(|left, right| {
        (&left.id, &left.at, left.line).cmp(&(&right.id, &right.at, right.line))
    });
    out.unread.sort();
    out
}
