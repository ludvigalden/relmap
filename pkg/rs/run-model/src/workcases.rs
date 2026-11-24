//! Work cases found by a suite's discovery in a work-test directory:
//! each batch becomes a task holding its work files, an unrun file gets
//! its reason, and a file's row comes from its cases' records. Pure.

use std::collections::{BTreeMap, BTreeSet};

use crate::cases::{CaseRecord, CaseStatus};
use crate::model::{ActionKind, Ref};
use crate::plan::{Cx, Plan, Role, Task};
use crate::record::TestCounts;
use crate::scope::Scope;
use crate::work::{
    PlaceMethod, Standing, Unrun, WorkFile, WorkIndex, WorkItem, WorkRequest, WorkRow, WorkSpec,
    WorkStatus, WorkTask, standing,
};

/// The origin a work case's records carry.
pub const ORIGIN: &str = "work";

/// Where work cases of one suite are defined in a work-test directory:
/// a file, or the directory of a directory-shaped case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseSite {
    /// As its work-test directory is written: from the repository root,
    /// else absolute.
    pub path: String,
    /// The repository path it mirrors: the cases' definition site.
    pub mirror: String,
    /// The work-test directory it lies in.
    pub dir: String,
    pub suite: Ref,
    /// The suite's bound action.
    pub action: Ref,
    /// The cases it defines, by id.
    pub ids: Vec<String>,
    /// The work files that make it up: the file itself, or every file
    /// of the directory.
    pub files: Vec<String>,
    /// Why its suite takes no work case, where it takes none.
    pub left: Option<(Unrun, String)>,
}

/// What the suites' discoveries find in the files of a work run.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WorkCases {
    /// A suite of the map takes work cases at all: the run reports its
    /// cases beside its work tests.
    pub taken: bool,
    pub sites: Vec<CaseSite>,
    /// The work files that lie where a suite's cases are defined and
    /// are part of no case, each with why.
    pub strays: BTreeMap<String, (Unrun, String)>,
}

impl WorkCases {
    /// Whether a work file lies where a suite's cases are defined, as
    /// a case or as a file that should hold one: such a file is never
    /// a batch's companion.
    pub fn claims(&self, path: &str) -> bool {
        self.strays.contains_key(path)
            || self
                .sites
                .iter()
                .any(|site| site.files.iter().any(|file| file == path))
    }

    /// Whether a work file is for a suite that takes work cases to
    /// run, or to refuse: only a task that runs it accounts for it.
    /// What a suite that takes none would have made of a file leaves
    /// the file to whatever else takes it.
    pub fn runs(&self, path: &str) -> bool {
        self.strays.contains_key(path)
            || self
                .sites
                .iter()
                .filter(|site| site.left.is_none())
                .any(|site| site.files.iter().any(|file| file == path))
    }
}

/// Whether a task of the plan runs a work file a suite claims: a batch
/// that is handed it, or a test action that runs it as its work test.
/// Being another task's companion runs nothing of it.
pub(crate) fn ran(plan: &Plan, path: &str) -> bool {
    plan.tasks.iter().any(|task| {
        task.work.as_deref().is_some_and(|work| {
            work.items
                .iter()
                .any(|item| item.source == path && (task.batch.is_some() || item.test))
        })
    })
}

fn item(source: &str, mirror: &str, names: Option<Vec<String>>) -> WorkItem {
    WorkItem {
        source: source.to_owned(),
        mirror: mirror.to_owned(),
        // A template places nothing: the engine reads the file where it
        // lies.
        placed: source.to_owned(),
        test: names.is_some(),
        names: names.unwrap_or_default(),
        base: ".".to_owned(),
        vars: BTreeMap::new(),
        edits: Vec::new(),
        qualified: None,
        files: Vec::new(),
    }
}

/// The tasks that run the work cases of a work run: one per batch the
/// caller made for a suite-bound action that takes them, holding the
/// definition sites of the batch's cases and, as companions, the other
/// files of the same work-test directories. An action the request or
/// the map leaves out makes none; [`unrun`] says why for each file.
pub(crate) fn drafts(
    cx: &Cx<'_>,
    request: &WorkRequest,
    want: &[ActionKind],
    plan: &mut Plan,
    hits: &mut BTreeSet<String>,
) -> Vec<Task> {
    let mut by_action: BTreeMap<&str, Vec<&CaseSite>> = BTreeMap::new();
    for site in request
        .cases
        .sites
        .iter()
        .filter(|site| site.left.is_none())
    {
        by_action
            .entry(site.action.as_str())
            .or_default()
            .push(site);
    }
    let files: BTreeMap<&str, &WorkFile> = request
        .index
        .files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    // A work test of a test action is that action's, never a suite's
    // companion.
    let specs: Vec<&WorkSpec> = cx
        .decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled && resolved.action.kind == ActionKind::Test)
        .filter_map(|resolved| resolved.action.work.as_ref())
        .collect();
    // Nor is a file of a work project, which its own task is handed.
    let projects = crate::work::project_dirs(
        &request.index,
        &crate::work::project_markers(cx.decls),
    );
    let mut out = Vec::new();
    for (name, sites) in by_action {
        let Some(resolved) = cx.decls.actions.get(name) else {
            continue;
        };
        if !matches!(standing(cx, name, resolved, want), Standing::Runs) {
            continue;
        }
        let action = &resolved.action;
        let Some(rule) = action.work.as_ref().and_then(|spec| {
            spec.places
                .iter()
                .find(|rule| rule.method == PlaceMethod::Template)
        }) else {
            continue;
        };
        let batches = cx
            .req
            .suites
            .get(name)
            .map(|run| run.batches.as_slice())
            .unwrap_or_default();
        let Some((form, mode)) = crate::plan::pick_form(cx.req.verb, action) else {
            continue;
        };
        if batches.is_empty() {
            continue;
        }
        let made = cx.drafts(
            action,
            (form, mode, Role::Requested),
            &Scope::whole(),
            &mut plan.skips,
            hits,
        );
        let Some(draft) = made.into_iter().next() else {
            continue;
        };
        for batch in batches {
            let handed: BTreeSet<&str> = batch.cases.iter().map(|case| case.id.as_str()).collect();
            let mut items: Vec<WorkItem> = Vec::new();
            let mut held: BTreeSet<&str> = BTreeSet::new();
            let mut dirs: BTreeSet<&str> = BTreeSet::new();
            for site in &sites {
                let ids: Vec<String> = site
                    .ids
                    .iter()
                    .filter(|id| handed.contains(id.as_str()))
                    .cloned()
                    .collect();
                if ids.is_empty() {
                    continue;
                }
                dirs.insert(site.dir.as_str());
                held.insert(site.path.as_str());
                items.push(item(&site.path, &site.mirror, Some(ids)));
                // The files of a directory-shaped case are handed with
                // it.
                for path in site.files.iter().filter(|path| **path != site.path) {
                    if let Some(file) = files.get(path.as_str())
                        && held.insert(file.path.as_str())
                    {
                        items.push(item(&file.path, &file.mirror, None));
                    }
                }
            }
            // Companions come only from the work-test directories of
            // the cases the batch runs.
            for file in &request.index.files {
                if held.contains(file.path.as_str())
                    || !dirs.contains(file.dir.as_str())
                    || request.cases.claims(&file.path)
                    || crate::work::project_of(&projects, &file.path).is_some()
                    || WorkIndex::is_test(file, specs.iter().copied())
                {
                    continue;
                }
                items.push(item(&file.path, &file.mirror, None));
            }
            items.sort_by(|left, right| left.source.cmp(&right.source));
            out.push(Task {
                batch: Some(Box::new(batch.clone())),
                work: Some(Box::new(WorkTask {
                    method: PlaceMethod::Template,
                    items,
                    mapping: None,
                    files: rule.files.clone(),
                    source_dir: None,
                })),
                ..draft.clone()
            });
        }
    }
    out
}

/// Why no batch runs a work file that is a suite's: what its suite or
/// its discovery says of it, else how the suite's action stands to the
/// run. `None` for a file no suite claims.
pub(crate) fn unrun(
    cx: &Cx<'_>,
    request: &WorkRequest,
    want: &[ActionKind],
    file: &WorkFile,
) -> Option<(Unrun, String)> {
    // A case of one suite comes before what another suite makes of the
    // same file, and a suite that takes it before one that takes none.
    let of = |taking: bool| {
        request
            .cases
            .sites
            .iter()
            .find(|site| site.left.is_none() == taking && site.files.contains(&file.path))
    };
    let Some(site) = of(true) else {
        return request
            .cases
            .strays
            .get(&file.path)
            .cloned()
            .or_else(|| of(false).and_then(|site| site.left.clone()));
    };
    let name = site.action.as_str();
    let resolved = cx.decls.actions.get(name)?;
    Some(match standing(cx, name, resolved, want) {
        Standing::Left(reason, why) => (reason, why),
        Standing::Never => (
            Unrun::NoWorkBlock,
            format!("{name}, which runs {}, takes no work case", site.suite),
        ),
        Standing::Runs => (
            Unrun::NoWorkBlock,
            format!("no task of {name} runs the cases of {}", site.suite),
        ),
    })
}

/// The rows of a batch's work files, each read from the records of the
/// cases the file defines, by exact id: a file is `passed` only when
/// every case it defines has a record of its own that passed. A case
/// the engine reported under another id, however alike, is none of the
/// file's.
pub fn rows(task: &Task, cases: &[CaseRecord]) -> Vec<WorkRow> {
    let Some(work) = task.work.as_deref() else {
        return Vec::new();
    };
    let by_id: BTreeMap<&str, &CaseRecord> = cases
        .iter()
        .filter(|case| case.origin == ORIGIN)
        .map(|case| (case.case.as_str(), case))
        .collect();
    work.tests()
        .map(|item| {
            let mut tests = TestCounts::default();
            let mut errored: Vec<&str> = Vec::new();
            let mut lacking: Vec<&str> = Vec::new();
            for id in &item.names {
                match by_id.get(id.as_str()).map(|record| record.status) {
                    Some(CaseStatus::Passed) => tests.passed += 1,
                    Some(CaseStatus::Failed) => tests.failed += 1,
                    Some(CaseStatus::Skipped) => {
                        tests.skipped += 1;
                        lacking.push(id);
                    }
                    Some(CaseStatus::Errored) => errored.push(id),
                    Some(CaseStatus::NotRun) | None => lacking.push(id),
                }
            }
            let executed = tests.passed + tests.failed;
            let (status, detail) = if tests.failed > 0 {
                (WorkStatus::Failed, None)
            } else if !errored.is_empty() {
                (
                    WorkStatus::Error,
                    Some(format!("could not be judged: {}", errored.join(", "))),
                )
            } else if executed == 0 {
                (
                    WorkStatus::Vacuous,
                    Some(format!(
                        "no case it defines ran ({})",
                        item.names.join(", ")
                    )),
                )
            } else if !lacking.is_empty() {
                (
                    WorkStatus::Error,
                    Some(format!(
                        "{} of the {} case(s) it defines did not run: {}",
                        lacking.len(),
                        item.names.len(),
                        lacking.join(", ")
                    )),
                )
            } else {
                (WorkStatus::Passed, None)
            };
            WorkRow {
                path: item.source.clone(),
                mirror: item.mirror.clone(),
                placed: item.placed.clone(),
                method: Some(work.method),
                status,
                tests,
                detail,
                reason: None,
            }
        })
        .collect()
}
