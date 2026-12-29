//! The run loop: tools provisioned, then each task started as soon as
//! what it is after is done, under the limit on live tool processes,
//! with gates narrowing what follows them.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Scope;
use std::time::{Duration, Instant};

use run_model::gate::{GateState, Narrowing};
use run_model::model::Decls;
use run_model::model::FormName;
use run_model::outcome::{self, TaskResult};
use run_model::plan::{self, Role, Task};
use run_model::record::{Alone, BlockedMember, Finding, TaskRecord};
use run_model::status::{Cause, SkipReason, TaskStatus};
use tool_store::Store;

use crate::exec::{self, Cx, Finished, Reread, ToolKey, ToolState};
use crate::proc::Cancel;
use crate::signals;

/// Resolves every tool the tasks use, at most `max` at a time. A tool
/// that does not resolve becomes the skip of the tasks that use it.
pub(crate) fn provision(
    decls: &Decls,
    store: &Store,
    tasks: &[&Task],
    max: u32,
) -> BTreeMap<ToolKey, ToolState> {
    // Each tool once for each set of options a task uses it with: the
    // request's, or those its action fixes over them.
    let names: BTreeSet<ToolKey> = tasks
        .iter()
        .flat_map(|task| {
            let options = store.options_with(&task.options);
            exec::tool_names(decls, task)
                .into_iter()
                .map(move |name| (name, options.clone()))
        })
        .collect();
    let names: Vec<ToolKey> = names.into_iter().collect();
    let next = AtomicUsize::new(0);
    let out: Mutex<BTreeMap<ToolKey, ToolState>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..(max.max(1) as usize).min(names.len()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::SeqCst);
                    let Some(key) = names.get(at) else { break };
                    if signals::interrupted() {
                        break;
                    }
                    let (name, options) = key;
                    let state = store
                        .resolve_with(name, options)
                        .map_err(|unresolved| exec::tool_skip(&unresolved));
                    out.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(key.clone(), state);
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap_or_else(PoisonError::into_inner);
    for key in names {
        let evidence = format!("{}: not provisioned: the run was interrupted", key.0);
        out.entry(key)
            .or_insert_with(|| Err((SkipReason::ToolMissing, evidence)));
    }
    out
}

/// One line per tool whose newest version was wanted and could not be
/// looked up: what is used instead, and why.
pub(crate) fn unlooked(tools: &BTreeMap<ToolKey, ToolState>) -> Vec<String> {
    let mut lines: Vec<String> = tools
        .values()
        .flatten()
        .filter_map(|tool| Some(format!("{}: {}", tool.tool, tool.unlooked.as_ref()?)))
        .collect();
    lines.dedup();
    lines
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
    /// The keys of `keys` more than one task may hold at once, with how
    /// many.
    counted: Vec<(String, u32)>,
    writer: bool,
    solo: bool,
    /// The memory the task claims, in bytes; `None` when it claims none.
    memory: Option<u64>,
}

struct Pass<'a, 'c> {
    cx: &'a Cx<'c>,
    tasks: Vec<Task>,
    done: Vec<Option<Finished>>,
    blocked: Vec<Vec<BlockedMember>>,
    by_id: BTreeMap<String, usize>,
    gate: GateState,
    peak: u32,
    /// Each task's `after`, by position; tasks outside the pass left out.
    after: Vec<Vec<usize>>,
    /// Each task's `needs`, by position.
    needs: Vec<Vec<usize>>,
    /// Whether the task is to run: every task but a prerequisite, which
    /// is wanted once a task that needs it is about to run.
    wanted: Vec<bool>,
    /// The gates the task is after have been applied to it.
    admitted: Vec<bool>,
    /// Tasks that started while this prerequisite was not wanted, though
    /// they are after it: if it comes to be wanted, it waits for them.
    deferred: Vec<Vec<usize>>,
    /// Queued or running.
    started: Vec<bool>,
    /// What the host had available when the first of the tasks now
    /// running that claim memory started; `None` while none runs, or
    /// where the host does not say.
    memory_base: Option<u64>,
    /// When the pass began: what each task's window is measured from.
    origin: Instant,
    /// When each task that was started ran, in the order they ended; a
    /// task started again after its gate failed has one per run.
    windows: Vec<Window>,
    /// Each task's place in the queue: the longest critical path to an
    /// expected batch first, plan order for the rest and for ties
    /// ([`run_model::expect::ranks`]).
    rank: Vec<usize>,
    /// Every path the writers of the pass wrote so far.
    wrote: BTreeSet<String>,
    /// A writer wrote since the tree was last read: the next writer is
    /// planned over it read again.
    stale: bool,
    /// The tree as the writers of the pass left it, read again, and the
    /// plan over it; or why it could not be read or planned.
    reread: Option<Result<(Reread, plan::Plan), String>>,
    /// The index each task was planned over, where it is not the run's.
    planned_over: Vec<Option<Reread>>,
    /// Tasks left out without a word: a writer that runs only over what
    /// earlier writers wrote, when they wrote nothing it takes.
    quiet: Vec<bool>,
}

/// From when to when one task ran, measured from the pass's start in
/// the thread that ran it: before the scheduler hears of its start, and
/// before it hears of its end.
#[derive(Clone, Copy)]
struct Window {
    at: usize,
    from: Duration,
    to: Duration,
}

/// The milliseconds of a time since the pass began.
fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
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
        let planned = self.planned_over[at].clone();
        let index: &(dyn run_model::index::Index + Sync) = match planned.as_deref() {
            Some(index) => index,
            None => cx.index,
        };
        match self.gate.narrow(cx.decls, index, &self.tasks[at]) {
            Narrowing::Unblocked => true,
            Narrowing::Narrowed { members, blocked } => {
                self.tasks[at] =
                    plan::with_members(cx.decls, index, &cx.request, &self.tasks[at], members);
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

    /// Whether a task another one waits for has ended for good: it is
    /// done, and, if every gate over it is speculative, those gates are
    /// done too, so its result can no longer be discarded and run again.
    fn settled(&self, dep: usize) -> bool {
        self.done[dep].is_some()
            && (!self.tasks[dep].speculative
                || self.tasks[dep]
                    .gated_by
                    .iter()
                    .filter_map(|id| self.by_id.get(id))
                    .all(|gate| self.done[*gate].is_some()))
    }

    /// Whether what the task is after (beside its `needs`) lets it start.
    /// A prerequisite nothing wants does not hold it back: it runs, if
    /// it comes to be wanted, only once the task has ended, as it would
    /// have where its needer comes later.
    fn after_done(&self, at: usize) -> bool {
        self.after[at]
            .iter()
            .all(|dep| self.settled(*dep) || (!self.wanted[*dep] && !self.started[*dep]))
            && self.deferred[at]
                .iter()
                .all(|dep| self.done[*dep].is_some())
    }

    /// Moves every task that can start now onto the queue, in plan order,
    /// and settles those the gates or their prerequisites leave out.
    /// Answers whether anything changed.
    fn advance(&mut self, queue: &mut Vec<usize>) -> bool {
        let mut changed = false;
        loop {
            let mut moved = false;
            for at in 0..self.tasks.len() {
                if self.done[at].is_some() || self.started[at] || !self.wanted[at] {
                    continue;
                }
                if !self.after_done(at) {
                    continue;
                }
                if !self.admitted[at] {
                    self.admitted[at] = true;
                    moved = true;
                    if self.tasks[at].writer && !self.replan(at) {
                        continue;
                    }
                    if !self.admit(at) {
                        continue;
                    }
                }
                // Prerequisites run only for the tasks the gates let
                // through, once such a task is about to run.
                for dep in self.needs[at].clone() {
                    if !self.wanted[dep] && self.tasks[dep].role == Role::Prerequisite {
                        self.wanted[dep] = true;
                        moved = true;
                    }
                }
                if !self.needs[at].iter().all(|dep| self.settled(*dep)) {
                    continue;
                }
                moved = true;
                if !self.ready(at) {
                    continue;
                }
                for dep in self.after[at].clone() {
                    if self.done[dep].is_none() && !self.started[dep] && !self.wanted[dep] {
                        self.deferred[dep].push(at);
                    }
                }
                self.started[at] = true;
                self.enqueue(queue, at);
            }
            if !moved {
                break;
            }
            changed = true;
        }
        changed
    }

    /// Plans a writer over the tree as the writers before it, all ended,
    /// left it. Answers whether it is still to run; if not, it is
    /// settled.
    fn replan(&mut self, at: usize) -> bool {
        let cx = self.cx;
        let Some(reindex) = cx.reindex else {
            return true;
        };
        let after_writes = cx.after_writes.contains(&self.tasks[at].id);
        if self.stale {
            self.stale = false;
            self.reread = Some(match reindex() {
                None => {
                    Err("the map no longer reads after the writers before it wrote".to_string())
                }
                Some(fresh) => {
                    let fresh: Reread = Arc::from(fresh);
                    let replanned = plan::plan(cx.decls, &*fresh, &cx.request);
                    match replanned.errors.first() {
                        Some(error) => Err(format!(
                            "the tree the writers before it left does not plan: {error}"
                        )),
                        None => Ok((fresh, replanned)),
                    }
                }
            });
        }
        let (fresh, replanned) = match &self.reread {
            // Nothing was written before it: the plan stands.
            None if !after_writes => return true,
            None => {
                self.quiet[at] = true;
                self.skip(
                    at,
                    TaskResult::skipped(SkipReason::NoTargets, "nothing was written before it"),
                );
                return false;
            }
            Some(Err(why)) => {
                let why = why.clone();
                self.skip(
                    at,
                    TaskResult::new(String::new()).fail(Cause::MapInvalid, why),
                );
                return false;
            }
            Some(Ok((fresh, replanned))) => (Arc::clone(fresh), replanned),
        };
        let task = &self.tasks[at];
        let same = |other: &Task| {
            other.action == task.action && other.group == task.group && other.form == task.form
        };
        let mut members: BTreeSet<String> = BTreeSet::new();
        let mut extent: BTreeSet<String> = BTreeSet::new();
        let on_paths = !matches!(
            task.on,
            run_model::model::On::Repo | run_model::model::On::Commits
        );
        if on_paths {
            let now: BTreeSet<&String> = replanned
                .tasks
                .iter()
                .filter(|other| same(other))
                .flat_map(|other| &other.members)
                .collect();
            let planned: BTreeSet<&String> = self
                .tasks
                .iter()
                .filter(|other| same(other))
                .flat_map(|other| &other.members)
                .collect();
            members.extend(
                task.members
                    .iter()
                    .filter(|member| now.contains(member))
                    .cloned(),
            );
            // What no part of the writer was planned over goes to its
            // first part.
            if self.tasks.iter().position(same) == Some(at) {
                members.extend(
                    now.iter()
                        .filter(|member| !planned.contains(*member))
                        .map(|member| (*member).clone()),
                );
            }
            extent.extend(
                replanned
                    .tasks
                    .iter()
                    .filter(|other| same(other))
                    .flat_map(|other| other.extent.iter().cloned()),
            );
        } else {
            members.extend(task.members.iter().cloned());
            extent.extend(task.extent.iter().cloned());
        }
        if after_writes {
            members.retain(|member| {
                self.wrote
                    .iter()
                    .any(|path| exec::holds(task.on, member, path))
            });
        }
        let left = if on_paths {
            !members.is_empty()
        } else {
            !after_writes || !self.wrote.is_empty()
        };
        if !left {
            if after_writes {
                self.quiet[at] = true;
                self.skip(
                    at,
                    TaskResult::skipped(SkipReason::NoTargets, "nothing it takes was written"),
                );
            } else {
                self.skip(
                    at,
                    TaskResult::skipped(
                        SkipReason::NoTargets,
                        "the writers before it removed every file it was planned over",
                    ),
                );
            }
            return false;
        }
        let base = Task {
            extent: Arc::new(extent.into_iter().collect()),
            ..task.clone()
        };
        self.tasks[at] = plan::with_members(
            cx.decls,
            &*fresh,
            &cx.request,
            &base,
            members.into_iter().collect(),
        );
        self.planned_over[at] = Some(fresh);
        true
    }

    /// A task nothing may run beside: a generator compared in place
    /// mutates the tree while it runs; a batch claimed exclusive asks
    /// for it. It starts once nothing runs, and holds what queues after.
    fn solo(&self, at: usize) -> bool {
        let task = &self.tasks[at];
        (task.mode == plan::Mode::Drift && !exec::drifts_in_copy(self.cx.decls, task))
            || self.exclusive(at)
    }

    /// A batch its suite or a provider it depends on claims exclusive.
    fn exclusive(&self, at: usize) -> bool {
        self.tasks[at]
            .batch
            .as_ref()
            .is_some_and(|batch| !batch.needs.exclusive_by.is_empty())
    }

    /// What the windows of the pass say of an exclusive task's last run:
    /// the task that ended last of those started before it, the first
    /// started after it, and every one whose window met its own.
    fn alone(&self, at: usize) -> Option<Alone> {
        let own = self.windows.iter().rev().find(|window| window.at == at)?;
        let others = || self.windows.iter().filter(|window| window.at != at);
        let id = |window: &Window| self.tasks[window.at].id.clone();
        let before = others()
            .filter(|window| window.from <= own.from)
            .max_by_key(|window| window.to)
            .map(|window| (id(window), millis(window.to)));
        let after = others()
            .filter(|window| window.from > own.from)
            .min_by_key(|window| window.from)
            .map(|window| (id(window), millis(window.from)));
        let mut overlapped: Vec<String> = Vec::new();
        for window in others().filter(|window| window.from < own.to && window.to > own.from) {
            let task = id(window);
            if !overlapped.contains(&task) {
                overlapped.push(task);
            }
        }
        Some(Alone {
            from_ms: millis(own.from),
            to_ms: millis(own.to),
            before,
            after,
            overlapped,
        })
    }

    fn weight(&self, at: usize) -> u32 {
        self.tasks[at]
            .slots
            .clamp(1, self.cx.options.max_tools.max(1))
    }

    /// Whether the task may start now. What waits ahead of it is judged
    /// by plan order, whatever the queue's: a solo task or a writer the
    /// plan puts first holds it back.
    fn fits(&self, at: usize, queue: &[usize], running: &BTreeMap<usize, Live>) -> bool {
        let earlier: Vec<usize> = queue.iter().copied().filter(|other| *other < at).collect();
        let task = &self.tasks[at];
        let used: u32 = running.values().map(|live| live.weight).sum();
        let solo = self.solo(at);
        used + self.weight(at) <= self.cx.options.max_tools.max(1)
            && !running.values().any(|live| live.solo)
            && (!solo || running.is_empty())
            && !earlier.iter().any(|other| self.solo(*other))
            && task
                .exclusive
                .iter()
                .all(|key| Self::holds_room(task, key, running))
            // Writers run one at a time, in plan order.
            && !(task.writer
                && (running.values().any(|live| live.writer)
                    || earlier.iter().any(|other| self.tasks[*other].writer)))
            && self.memory_fits(task, running)
    }

    /// Whether one more task may hold `key` beside those running that
    /// hold it: fewer of them than the smallest count any of them, or
    /// the task, gives the key; a key without a count has one holder.
    fn holds_room(task: &Task, key: &str, running: &BTreeMap<usize, Live>) -> bool {
        let count = |counted: &[(String, u32)]| {
            counted
                .iter()
                .find(|(counted, _)| counted == key)
                .map_or(1, |(_, count)| *count)
        };
        let mut holders = 0u32;
        let mut room = count(&task.counted);
        for live in running
            .values()
            .filter(|live| live.keys.iter().any(|held| held == key))
        {
            holders += 1;
            room = room.min(count(&live.counted));
        }
        holders < room
    }

    /// Whether a task that claims memory may start beside those running:
    /// alone always; beside others while every claim fits what the host
    /// had when the first started and its own fits what it has now.
    fn memory_fits(&self, task: &Task, running: &BTreeMap<usize, Live>) -> bool {
        let Some(claim) = crate::providers::claimed(self.cx, task) else {
            return true;
        };
        let mut held = running.values().filter_map(|live| live.memory).peekable();
        if held.peek().is_none() {
            return true;
        }
        let held = held.fold(0u64, u64::saturating_add);
        let (Some(base), Some(now)) = (self.memory_base, crate::providers::available(self.cx))
        else {
            return false;
        };
        held.saturating_add(claim) <= base && claim <= now
    }

    fn start<'scope>(
        &mut self,
        scope: &'scope Scope<'scope, '_>,
        at: usize,
        report: &Sender<(usize, Finished, Window)>,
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
            counted: task.counted.clone(),
            writer: task.writer,
            solo: self.solo(at),
            memory: crate::providers::claimed(self.cx, &task),
        };
        let cancel = Arc::clone(&live.cancel);
        let report = report.clone();
        let cx = self.cx;
        // A task an earlier run of the invocation finished is taken as
        // it ended there.
        let earlier = match cx
            .options
            .earlier
            .as_ref()
            .and_then(|earlier| earlier.take(&task))
        {
            Some(Ok(finished)) => Some(finished),
            Some(Err(gone)) => {
                cx.note(format!(
                    "{}: not taken as it ended before: {gone}; it runs again",
                    task.id
                ));
                None
            }
            None => None,
        };
        let origin = self.origin;
        let planned_over = self.planned_over[at].clone();
        scope.spawn(move || {
            let from = origin.elapsed();
            let finished = earlier.unwrap_or_else(|| {
                catch_unwind(AssertUnwindSafe(|| {
                    exec::over(planned_over, || exec::execute(cx, &task, &guards, &cancel))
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
            let window = Window {
                at,
                from,
                to: origin.elapsed(),
            };
            let _ = report.send((at, finished, window));
        });
        live
    }

    fn enqueue(&self, queue: &mut Vec<usize>, at: usize) {
        if let Err(place) = queue.binary_search_by_key(&self.rank[at], |queued| self.rank[*queued])
        {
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
        // What a writer wrote is the tree the writers after it are
        // planned over.
        if self.tasks[at].writer && !finished.record.changed.is_empty() {
            self.wrote.extend(finished.record.changed.iter().cloned());
            self.stale = true;
        }
        if (cancelled || finished.discarded) && !signals::interrupted() {
            // Its gate failed while it ran. What the gate leaves of it
            // runs again; the gate's verdict is known now.
            if self.admit(at) {
                self.enqueue(queue, at);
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
                    self.enqueue(queue, other);
                }
            }
        }
    }

    /// Runs the tasks: each starts once what it is after is done and the
    /// limits let it, until nothing is left that can start.
    fn run(&mut self) {
        let mut queue: Vec<usize> = Vec::new();
        let mut running: BTreeMap<usize, Live> = BTreeMap::new();
        let (report, reports) = mpsc::channel::<(usize, Finished, Window)>();
        std::thread::scope(|scope| {
            loop {
                if !signals::interrupted() {
                    self.advance(&mut queue);
                    let mut at_queue = 0;
                    while at_queue < queue.len() {
                        let at = queue[at_queue];
                        // A gate may have finished since the task was
                        // admitted.
                        if self.tasks[at].speculative && !self.admit(at) {
                            queue.remove(at_queue);
                        } else if self.fits(at, &queue, &running) {
                            queue.remove(at_queue);
                            let live = self.start(scope, at, &report);
                            if live.memory.is_some()
                                && !running.values().any(|other| other.memory.is_some())
                            {
                                self.memory_base = crate::providers::available(self.cx);
                            }
                            running.insert(at, live);
                            let used: u32 = running.values().map(|live| live.weight).sum();
                            self.peak = self.peak.max(used);
                        } else {
                            at_queue += 1;
                        }
                    }
                }
                if running.is_empty() {
                    if signals::interrupted() || queue.is_empty() {
                        break;
                    }
                    continue;
                }
                if let Ok((at, finished, window)) = reports.recv_timeout(Duration::from_millis(50))
                    && let Some(live) = running.remove(&at)
                {
                    self.windows.push(window);
                    if !running.values().any(|other| other.memory.is_some()) {
                        self.memory_base = None;
                    }
                    self.settle(at, finished, live.cancel.is_set(), &mut queue, &running);
                }
            }
        });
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
        after: Vec::new(),
        needs: Vec::new(),
        wanted: Vec::new(),
        admitted: vec![false; count],
        deferred: vec![Vec::new(); count],
        started: vec![false; count],
        memory_base: None,
        origin: Instant::now(),
        windows: Vec::new(),
        rank: Vec::new(),
        wrote: BTreeSet::new(),
        stale: false,
        reread: None,
        planned_over: vec![None; count],
        quiet: vec![false; count],
    };
    pass.rank = run_model::expect::ranks(&pass.tasks);
    let positions = |ids: &[String]| -> Vec<usize> {
        ids.iter()
            .filter_map(|id| pass.by_id.get(id).copied())
            .collect()
    };
    pass.after = pass
        .tasks
        .iter()
        .map(|task| positions(&task.after))
        .collect();
    pass.needs = pass
        .tasks
        .iter()
        .map(|task| positions(&task.needs))
        .collect();
    pass.wanted = pass
        .tasks
        .iter()
        .map(|task| task.role != Role::Prerequisite)
        .collect();
    pass.run();
    // An exclusive batch's record says what ran around it, and one that
    // something ran beside cannot vouch for its cases.
    for at in 0..count {
        if !pass.exclusive(at) {
            continue;
        }
        let Some(alone) = pass.alone(at) else {
            continue;
        };
        let Some(finished) = pass.done[at].as_mut() else {
            continue;
        };
        if !alone.overlapped.is_empty() {
            let detail = format!(
                "claimed exclusive, and {} ran beside it",
                alone.overlapped.join(", ")
            );
            finished
                .record
                .case_errors
                .push((Cause::NotAlone, detail.clone()));
            if finished.result.status != TaskStatus::Error {
                let previous = std::mem::replace(
                    &mut finished.result,
                    TaskResult::new(String::new()).fail(Cause::NotAlone, detail),
                );
                finished.result.findings = previous.findings;
                finished.result.all_findings = previous.all_findings;
                finished.result.tests = previous.tests;
                finished.result.partial = previous.partial;
                finished.result.failure = previous.failure;
                let blocked = std::mem::take(&mut finished.record.blocked);
                finished.record.settle(&finished.result);
                finished.record.blocked = blocked;
            }
        }
        finished.record.alone = Some(alone);
    }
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
        if pass.quiet[at] {
            continue;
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
