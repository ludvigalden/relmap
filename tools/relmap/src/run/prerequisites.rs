//! What a discovery waits for. A discovery command may name what an
//! action its suite's action needs captured: most often the program a
//! build made, which lists the cases. Such an action runs before the
//! listing, once per invocation, as the plan of the suite's action
//! plans it, and reports nothing of its own. A test run takes the
//! finished task over where its batches need it and reports it there,
//! so nothing is built twice.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use run_exec::{Earlier, Options, Session};
use run_model::plan::{self, Role, Verb};
use run_model::scope::Scope;
use test_model::Suite;
use test_model::listing::{self, Captured};
use tool_store::Store;

use super::World;

/// What ran before the discoveries of one invocation, and what it left
/// for them.
#[derive(Default)]
pub(crate) struct Prerequisites {
    /// The finished tasks, for the run that follows; `None` where no
    /// discovery names a capture and nothing ran.
    pub(crate) earlier: Option<Arc<Earlier>>,
    captures: BTreeMap<(String, String), String>,
    /// Each action that did not deliver, with why.
    undelivered: BTreeMap<String, String>,
}

/// The captures the discovery command of `suite` names.
pub(crate) fn named(world: &World, suite: &Suite) -> Vec<Captured> {
    let Some(discovery) = &suite.engine_discovery else {
        return Vec::new();
    };
    let needs = world
        .decls
        .action(&suite.action)
        .map(|action| action.needs.as_slice())
        .unwrap_or_default();
    listing::captures(&discovery.argv, &suite.action, needs)
}

impl Prerequisites {
    /// The value of each capture, by the placeholder that names it; or
    /// why the first that has none has none. Nothing is guessed: a
    /// prerequisite that failed, did not run or captured no such value
    /// leaves the discovery without its command.
    pub(crate) fn values(&self, named: &[Captured]) -> Result<Vec<(String, String)>, String> {
        let mut out = Vec::with_capacity(named.len());
        for capture in named {
            if let Some(why) = self.undelivered.get(&capture.action) {
                return Err(format!("its prerequisite {why}"));
            }
            let Some(value) = self
                .captures
                .get(&(capture.action.clone(), capture.key.clone()))
            else {
                return Err(format!(
                    "its prerequisite {} captured nothing under {}, which {{{}}} names",
                    capture.action, capture.key, capture.placeholder
                ));
            };
            out.push((capture.placeholder.clone(), value.clone()));
        }
        Ok(out)
    }
}

/// Runs the actions the discoveries of `suites` take captures from,
/// each as a prerequisite of its suite's action is planned, with theirs
/// first. Nothing is written to the run's output: what a prerequisite
/// came to is said by the discovery it fails, and by the run that
/// follows where a batch needs it.
pub(crate) fn run(
    world: &World,
    options: &Options,
    store: &Store,
    suites: &[&Suite],
) -> Prerequisites {
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut bound: Vec<String> = Vec::new();
    for suite in suites {
        let named = named(world, suite);
        if !named.is_empty() {
            bound.push(suite.action.clone());
        }
        wanted.extend(named.into_iter().map(|capture| capture.action));
    }
    if wanted.is_empty() {
        return Prerequisites::default();
    }
    // What those actions need is planned with them.
    let mut closure = wanted.clone();
    let mut stack: Vec<String> = wanted.iter().cloned().collect();
    while let Some(name) = stack.pop() {
        for need in world
            .decls
            .action(&name)
            .iter()
            .flat_map(|action| &action.needs)
        {
            if closure.insert(need.clone()) {
                stack.push(need.clone());
            }
        }
    }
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
    // Each suite's action is planned as `run` plans it, which is how
    // any verb plans what an action needs; of each plan only those
    // prerequisites are kept, and they are what is asked for here.
    let mut request = quiet.plan_request(Verb::Run, Scope::whole(), &world.root);
    request.byte_limit = super::byte_limit();
    let mut planned = plan::Plan::default();
    let mut ran = Prerequisites::default();
    for action in &bound {
        request.only = vec![action.clone()];
        let one = plan::plan(&world.decls, &index, &request);
        if let Some(error) = one.errors.first() {
            // The run that follows refuses the same plan and says why
            // in full.
            for action in &wanted {
                ran.undelivered
                    .insert(action.clone(), format!("{action} was not planned: {error}"));
            }
            return ran;
        }
        for mut task in one.tasks {
            if task.role == Role::Prerequisite
                && closure.contains(&task.action)
                && !planned.tasks.iter().any(|kept| kept.id == task.id)
            {
                task.role = Role::Requested;
                planned.tasks.push(task);
            }
        }
        planned.skips.extend(one.skips);
    }
    let session = Session {
        decls: &world.decls,
        index: &index,
        store,
        request: &request,
        repo_root: &world.root,
        options: &quiet,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let outcome = run_exec::run(&session, &planned, &mut out, &mut err);
    earlier.close();
    for action in &wanted {
        let mut tasks = outcome.tasks.iter().filter(|task| &task.action == action);
        let why = match tasks.clone().next() {
            None => {
                let of = |names: &[String]| {
                    planned
                        .skips
                        .iter()
                        .find(|skip| names.contains(&skip.action))
                };
                let skipped = of(std::slice::from_ref(action)).or_else(|| of(&bound));
                Some(match skipped {
                    Some(skip) => format!(
                        "{action} did not run: {} is skipped ({}: {})",
                        skip.id,
                        skip.reason.as_str(),
                        skip.evidence
                    ),
                    None => format!("{action} did not run: the plan holds no task of it"),
                })
            }
            Some(_) => tasks
                .find(|task| !task.status.ran() || task.failed)
                .map(|task| {
                    let cause = task
                        .cause
                        .as_ref()
                        .map_or(String::new(), |cause| format!(", {}", cause.as_str()));
                    let detail = task
                        .detail
                        .as_deref()
                        .and_then(|detail| detail.lines().next())
                        .map_or(String::new(), |line| format!(": {line}"));
                    format!(
                        "{action} did not deliver ({} ended {}{cause}{detail})",
                        task.id,
                        task.status.as_str()
                    )
                }),
        };
        if let Some(why) = why {
            ran.undelivered.insert(action.clone(), why);
        }
    }
    ran.captures = earlier.captures();
    ran.earlier = Some(earlier);
    ran
}
