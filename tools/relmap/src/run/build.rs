//! The builder of a `provide build`: the map's build action runs in the
//! checkout, as `relmap run NS.ACTION` would, each time the tool is
//! resolved; what it built before never stands in.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use run_exec::{Earlier, Options, Session};
use run_model::plan::{self, Verb};
use run_model::scope::Scope;
use tool_store::{Builder, Store};

use super::World;

/// The builder for the repository at `root`, running its builds with
/// the options of the command that opened the store.
pub(crate) fn builder(root: PathBuf, options: Options) -> Builder {
    Arc::new(move |store: &Store, action: &str, capture: &str| {
        build(&root, &options, store, action, capture)
    })
}

/// Runs `action` and its prerequisites in the checkout at `root` and
/// answers the path its tasks captured under `capture`. A build that
/// does not deliver has its report written to stderr, which is where
/// the compiler's own words are.
fn build(
    root: &Path,
    options: &Options,
    store: &Store,
    action: &str,
    capture: &str,
) -> Result<PathBuf, String> {
    let world = World::open(Some(root.to_path_buf()), false)
        .map_err(|_| format!("the map at {} does not read", root.display()))?;
    let captures = run_capturing(&world, options, store, action, Scope::whole(), None)?;
    let Some(value) = captures.get(&(action.to_owned(), capture.to_owned())) else {
        let keys: Vec<&str> = captures
            .keys()
            .filter(|(of, _)| of == action)
            .map(|(_, key)| key.as_str())
            .collect();
        return Err(format!(
            "the build captured nothing under {capture} (it captured {})",
            if keys.is_empty() {
                "nothing".to_owned()
            } else {
                keys.join(", ")
            }
        ));
    };
    let path = PathBuf::from(value);
    Ok(if path.is_absolute() {
        path
    } else {
        world.root.join(path)
    })
}

/// The kind=build actions in effect whose plan over `component` holds a
/// task with the component among its members: the builds of it.
pub(crate) fn builds_of(world: &World, options: &Options, component: &str) -> Vec<String> {
    let index = world.index();
    let mut found = Vec::new();
    for (name, resolved) in &world.decls.actions {
        if !resolved.enabled || resolved.action.kind != run_model::model::ActionKind::Build {
            continue;
        }
        let mut request = options.plan_request(
            Verb::Run,
            Scope {
                paths: vec![component.to_owned()],
            },
            &world.root,
        );
        request.byte_limit = super::byte_limit();
        request.only = vec![name.clone()];
        request.options.clear();
        let planned = plan::plan(&world.decls, &index, &request);
        if planned
            .tasks
            .iter()
            .any(|task| &task.action == name && task.members.iter().any(|m| m == component))
        {
            found.push(name.clone());
        }
    }
    found
}

/// Runs `action` and its prerequisites over `scope` in the checkout of
/// `world`, and answers what its tasks captured, by action and key. Its
/// report goes to `report` where one is given; otherwise a build that
/// does not deliver has its report written to stderr, which is where
/// the compiler's own words are.
pub(crate) fn run_capturing(
    world: &World,
    options: &Options,
    store: &Store,
    action: &str,
    scope: Scope,
    report: Option<&mut dyn Write>,
) -> Result<BTreeMap<(String, String), String>, String> {
    let earlier = Arc::new(Earlier::collecting());
    let quiet = Options {
        only: Vec::new(),
        kinds: Vec::new(),
        dependents: false,
        keep_scratch: false,
        interactive: false,
        notes: Vec::new(),
        json: false,
        hook: false,
        cases_only: false,
        prelude: Vec::new(),
        suites: BTreeMap::new(),
        cases: None,
        evidence: None,
        postlude: None,
        earlier: Some(Arc::clone(&earlier)),
        ..options.clone()
    };
    let index = world.index();
    let mut request = quiet.plan_request(Verb::Run, scope, &world.root);
    request.byte_limit = super::byte_limit();
    request.only = vec![action.to_owned()];
    let planned = plan::plan(&world.decls, &index, &request);
    if let Some(error) = planned.errors.first() {
        return Err(format!("the build was not planned: {error}"));
    }
    if !planned.tasks.iter().any(|task| task.action == action) {
        let why = planned
            .skips
            .iter()
            .find(|skip| skip.action == action)
            .map_or_else(
                || "the plan holds no task of it".to_owned(),
                |skip| {
                    format!(
                        "{} is skipped ({}: {})",
                        skip.id,
                        skip.reason.as_str(),
                        skip.evidence
                    )
                },
            );
        return Err(format!("the build did not run: {why}"));
    }
    let session = Session {
        decls: &world.decls,
        index: &index,
        store,
        request: &request,
        repo_root: &world.root,
        options: &quiet,
        reindex: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let outcome = match report {
        Some(report) => {
            let outcome = run_exec::run(&session, &planned, report, &mut err);
            let _ = report.write_all(&err);
            err.clear();
            outcome
        }
        None => run_exec::run(&session, &planned, &mut out, &mut err),
    };
    earlier.close();
    let failed = outcome
        .tasks
        .iter()
        .find(|task| !task.status.ran() || task.failed);
    if let Some(task) = failed {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(&err);
        let _ = stderr.flush();
        let cause = task
            .cause
            .as_ref()
            .map_or(String::new(), |cause| format!(", {}", cause.as_str()));
        return Err(format!(
            "the build failed: {} ended {}{cause}; nothing it built before is used",
            task.id,
            task.status.as_str()
        ));
    }
    Ok(earlier.captures())
}
