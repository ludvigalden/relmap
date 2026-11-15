//! The run loop: tools provisioned, then tasks scheduled phase by phase
//! under the limit on live tool processes, with gates narrowing what
//! follows them.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Scope;
use std::time::Duration;

use run_model::gate::{GateState, Narrowing};
use run_model::model::Decls;
use run_model::model::{FormName, Ref};
use run_model::outcome::{self, TaskResult};
use run_model::plan::{self, Role, Task};
use run_model::record::{BlockedMember, Finding, TaskRecord};
use run_model::status::{Cause, SkipReason, TaskStatus};
use tool_store::Store;

use crate::exec::{self, Cx, Finished, ToolState};
use crate::proc::Cancel;
use crate::signals;

/// Resolves every tool the tasks use, at most `max` at a time. A tool
/// that does not resolve becomes the skip of the tasks that use it.
pub(crate) fn provision(
    decls: &Decls,
    store: &Store,
    tasks: &[&Task],
    max: u32,
) -> BTreeMap<Ref, ToolState> {
    let names: BTreeSet<Ref> = tasks
        .iter()
        .flat_map(|task| exec::tool_names(decls, task))
        .collect();
    let names: Vec<Ref> = names.into_iter().collect();
    let next = AtomicUsize::new(0);
    let out: Mutex<BTreeMap<Ref, ToolState>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..(max.max(1) as usize).min(names.len()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::SeqCst);
                    let Some(name) = names.get(at) else { break };
                    if signals::interrupted() {
                        break;
                    }
                    let state = store
                        .resolve(name)
                        .map_err(|unresolved| exec::tool_skip(&unresolved));
                    out.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(name.clone(), state);
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap_or_else(PoisonError::into_inner);
    for name in names {
        out.entry(name).or_insert_with(|| {
            Err((
                SkipReason::ToolMissing,
                "not provisioned: the run was interrupted".to_string(),
            ))
        });
    }
    out
}

/// What one pass over a plan's tasks produced.
pub(crate) struct PassOutput {
    /// One record per task that was reported, in plan order.
    pub records: Vec<TaskRecord>,
    /// The findings of those tasks, in task order.
    pub findings: Vec<Finding>,
    /// The most weighted slots in use at once.
    pub peak: u32,
}

/// A task that is running.
struct Live {
    cancel: Arc<Cancel>,
    weight: u32,
    keys: Vec<String>,
    writer: bool,
    solo: bool,
    /// The task claims memory: no other that does runs beside it.
    memory: bool,
}

struct Pass<'a, 'c> {
    cx: &'a Cx<'c>,
    tasks: Vec<Task>,
    done: Vec<Option<Finished>>,
    blocked: Vec<Vec<BlockedMember>>,
    by_id: BTreeMap<String, usize>,
    gate: GateState,
    peak: u32,
}

fn judged(result: &TaskResult) -> bool {
    match result.status {
        TaskStatus::Clean | TaskStatus::Findings => true,
        TaskStatus::Unverified => result.cause == Some(Cause::OutsideRequest),
        _ => false,
    }
}

impl Pass<'_, '_> {
    fn skip(&mut self, at: usize, result: TaskResult) {
        let mut record = TaskRecord::planned(&self.tasks[at]);
        record.settle(&result);
        record.blocked = self.blocked[at].clone();
        crate::cases::unrun(&self.tasks[at], &mut record);
        self.done[at] = Some(Finished {
            record,
            result,
            discarded: false,
        });
    }

    /// Applies what the gates finished so far withhold. Answers whether
    /// anything is left to run.
    fn admit(&mut self, at: usize) -> bool {
        let cx = self.cx;
        match self.gate.narrow(cx.decls, cx.index, &self.tasks[at]) {
            Narrowing::Unblocked => true,
            Narrowing::Narrowed { members, blocked } => {
                self.tasks[at] =
                    plan::with_members(cx.decls, cx.index, &cx.request, &self.tasks[at], members);
                for entry in blocked {
                    if !self.blocked[at].contains(&entry) {
                        self.blocked[at].push(entry);
                    }
                }
                true
            }
            Narrowing::Blocked { blocked, evidence } => {
                for entry in blocked {
                    if !self.blocked[at].contains(&entry) {
                        self.blocked[at].push(entry);
                    }
                }
                self.skip(at, TaskResult::skipped(SkipReason::BlockedBy, &evidence));
                false
            }
        }
    }

    /// Whether what the task needs delivered; if not, the task is
    /// skipped with the reason.
    fn ready(&mut self, at: usize) -> bool {
        let mut cause = None;
        {
            let mut needs: Vec<(&Task, &TaskResult)> = Vec::new();
            for id in &self.tasks[at].needs {
                let Some(dep) = self.by_id.get(id) else {
                    continue;
                };
                match &self.done[*dep] {
                    Some(finished) => needs.push((&self.tasks[*dep], &finished.result)),
                    None => {
                        cause = Some((SkipReason::PrerequisiteFailed, format!("{id} did not run")));
                    }
                }
            }
            if cause.is_none() {
                cause = outcome::prerequisite_cause(&needs);
            }
        }
        match cause {
            Some((reason, evidence)) => {
                self.skip(at, TaskResult::skipped(reason, &evidence));
                false
            }
            None => true,
        }
    }

    /// The prerequisites the tasks wait for that have not run, theirs
    /// included.
    fn needed(&self, of: &[usize]) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut stack = of.to_vec();
        while let Some(at) = stack.pop() {
            for id in &self.tasks[at].needs {
                if let Some(dep) = self.by_id.get(id)
                    && self.done[*dep].is_none()
                    && self.tasks[*dep].role == Role::Prerequisite
                    && out.insert(*dep)
                {
                    stack.push(*dep);
                }
            }
        }
        out
    }

    /// A task nothing may run beside: a generator compared in place
    /// mutates the tree while it runs.
    fn solo(&self, at: usize) -> bool {
        let task = &self.tasks[at];
        task.mode == plan::Mode::Drift && !exec::drifts_in_copy(self.cx.decls, task)
    }

    fn weight(&self, at: usize) -> u32 {
        self.tasks[at]
            .slots
            .clamp(1, self.cx.options.max_tools.max(1))
    }

    fn fits(&self, at: usize, earlier: &[usize], running: &BTreeMap<usize, Live>) -> bool {
        let task = &self.tasks[at];
        let used: u32 = running.values().map(|live| live.weight).sum();
        let solo = self.solo(at);
        used + self.weight(at) <= self.cx.options.max_tools.max(1)
            && !running.values().any(|live| live.solo)
            && (!solo || running.is_empty())
            && !earlier.iter().any(|other| self.solo(*other))
            && !task
                .exclusive
                .iter()
                .any(|key| running.values().any(|live| live.keys.contains(key)))
            // Writers run one at a time, in plan order.
            && !(task.writer
                && (running.values().any(|live| live.writer)
                    || earlier.iter().any(|other| self.tasks[*other].writer)))
            // What the host has available is read when a task that
            // claims memory starts, so no two of them run at once.
            && !(running.values().any(|live| live.memory)
                && !crate::providers::memory(self.cx, task).is_empty())
    }

    fn start<'scope>(
        &mut self,
        scope: &'scope Scope<'scope, '_>,
        at: usize,
        report: &Sender<(usize, Finished)>,
    ) -> Live
    where
        Self: 'scope,
    {
        let task = self.tasks[at].clone();
        let guards: Vec<(Task, bool)> = if task.writer && task.form == FormName::Fix {
            task.gated_by
                .iter()
                .filter_map(|id| self.by_id.get(id))
                .filter_map(|dep| {
                    let finished = self.done[*dep].as_ref()?;
                    (finished.result.status != TaskStatus::Skipped)
                        .then(|| (self.tasks[*dep].clone(), judged(&finished.result)))
                })
                .collect()
        } else {
            Vec::new()
        };
        let live = Live {
            cancel: Arc::new(Cancel::default()),
            weight: self.weight(at),
            keys: task.exclusive.clone(),
            writer: task.writer,
            solo: self.solo(at),
            memory: !crate::providers::memory(self.cx, &task).is_empty(),
        };
        let cancel = Arc::clone(&live.cancel);
        let report = report.clone();
        let cx = self.cx;
        // A task an earlier run of the invocation finished is taken as
        // it ended there.
        let earlier = cx
            .options
            .earlier
            .as_ref()
            .and_then(|earlier| earlier.take(&task));
        scope.spawn(move || {
            let finished = earlier.unwrap_or_else(|| {
                catch_unwind(AssertUnwindSafe(|| {
                    exec::execute(cx, &task, &guards, &cancel)
                }))
                .unwrap_or_else(|_| {
                    let result =
                        TaskResult::spawn_failed("the engine failed while running the task");
                    let mut record = TaskRecord::planned(&task);
                    record.settle(&result);
                    Finished {
                        record,
                        result,
                        discarded: false,
                    }
                })
            });
            let _ = report.send((at, finished));
        });
        live
    }

    fn enqueue(queue: &mut Vec<usize>, at: usize) {
        if let Err(place) = queue.binary_search(&at) {
            queue.insert(place, at);
        }
    }

    /// Takes a finished task in: its record, what it blocks as a gate,
    /// and what that means for the speculative tasks it gates.
    fn settle(
        &mut self,
        at: usize,
        mut finished: Finished,
        cancelled: bool,
        queue: &mut Vec<usize>,
        running: &BTreeMap<usize, Live>,
    ) {
        let cx = self.cx;
        if (cancelled || finished.discarded) && !signals::interrupted() {
            // Its gate failed while it ran. What the gate leaves of it
            // runs again; the gate's verdict is known now.
            if self.admit(at) {
                Self::enqueue(queue, at);
            }
            return;
        }
        finished.record.blocked = self.blocked[at].clone();
        self.gate
            .learn(cx.decls, cx.index, &self.tasks[at], &finished.result);
        self.done[at] = Some(finished);
        let id = self.tasks[at].id.clone();
        for other in 0..self.tasks.len() {
            let task = &self.tasks[other];
            if !task.speculative
                || !task.gated_by.contains(&id)
                || self.gate.blocked(cx.decls, cx.index, task).is_empty()
            {
                continue;
            }
            if let Some(live) = running.get(&other) {
                live.cancel.set();
            } else if self.done[other]
                .as_ref()
                .is_some_and(|finished| finished.result.status != TaskStatus::Skipped)
            {
                // It ran ahead of its gate: what it found is discarded.
                self.done[other] = None;
                if self.admit(other) {
                    Self::enqueue(queue, other);
                }
            }
        }
    }

    /// Runs a set of tasks with no order between them.
    fn execute(&mut self, set: Vec<usize>) {
        let mut queue = set;
        queue.sort_unstable();
        let mut running: BTreeMap<usize, Live> = BTreeMap::new();
        let (report, reports) = mpsc::channel::<(usize, Finished)>();
        std::thread::scope(|scope| {
            loop {
                if !signals::interrupted() {
                    let mut at_queue = 0;
                    while at_queue < queue.len() {
                        let at = queue[at_queue];
                        // A gate may have finished since the task was
                        // admitted.
                        if self.tasks[at].speculative && !self.admit(at) {
                            queue.remove(at_queue);
                        } else if self.fits(at, &queue[..at_queue], &running) {
                            queue.remove(at_queue);
                            let live = self.start(scope, at, &report);
                            running.insert(at, live);
                            let used: u32 = running.values().map(|live| live.weight).sum();
                            self.peak = self.peak.max(used);
                        } else {
                            at_queue += 1;
                        }
                    }
                }
                if running.is_empty() {
                    break;
                }
                if let Ok((at, finished)) = reports.recv_timeout(Duration::from_millis(50))
                    && let Some(live) = running.remove(&at)
                {
                    self.settle(at, finished, live.cancel.is_set(), &mut queue, &running);
                }
            }
        });
    }

    fn run(&mut self) {
        let phases: BTreeSet<u32> = self.tasks.iter().map(|task| task.phase).collect();
        for phase in phases {
            if signals::interrupted() {
                break;
            }
            let wave: Vec<usize> = (0..self.tasks.len())
                .filter(|at| {
                    let task = &self.tasks[*at];
                    task.phase == phase
                        && task.role != Role::Prerequisite
                        && self.done[*at].is_none()
                })
                .collect();
            let mut candidates = Vec::new();
            for at in wave {
                if self.admit(at) {
                    candidates.push(at);
                }
            }
            // Prerequisites run only now, for the tasks the gates let
            // through, theirs first.
            let mut by_phase: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for at in self.needed(&candidates) {
                by_phase.entry(self.tasks[at].phase).or_default().push(at);
            }
            for group in by_phase.into_values() {
                let mut set = Vec::new();
                for at in group {
                    if self.admit(at) && self.ready(at) {
                        set.push(at);
                    }
                }
                self.execute(set);
            }
            let mut set = Vec::new();
            for at in candidates {
                if self.done[at].is_none() && self.ready(at) {
                    set.push(at);
                }
            }
            self.execute(set);
        }
    }
}

/// Runs the tasks of one plan.
pub(crate) fn run_pass(cx: &Cx<'_>, tasks: Vec<Task>) -> PassOutput {
    let count = tasks.len();
    let by_id = tasks
        .iter()
        .enumerate()
        .map(|(at, task)| (task.id.clone(), at))
        .collect();
    let mut pass = Pass {
        cx,
        tasks,
        done: (0..count).map(|_| None).collect(),
        blocked: vec![Vec::new(); count],
        by_id,
        gate: GateState::new(),
        peak: 0,
    };
    pass.run();
    let interrupted = signals::interrupted();
    let mut output = PassOutput {
        records: Vec::new(),
        findings: Vec::new(),
        peak: pass.peak,
    };
    for at in 0..count {
        if pass.done[at].is_none() {
            // A prerequisite nothing came to need is not run and not
            // reported.
            if pass.tasks[at].role == Role::Prerequisite && !interrupted {
                continue;
            }
            let mut result = TaskResult::skipped(SkipReason::PrerequisiteFailed, "");
            if interrupted {
                result.cause = Some(Cause::Interrupted);
                result.detail = Some("not started: the run was interrupted".to_string());
            } else {
                result.detail = Some("not reached".to_string());
            }
            pass.skip(at, result);
        }
        if let Some(finished) = pass.done[at].take() {
            if let Some(earlier) = &cx.options.earlier {
                earlier.keep(&pass.tasks[at], &finished);
            }
            output.findings.extend(finished.result.findings);
            output.records.push(finished.record);
        }
    }
    output
}
