//! The verdict of a run: counts, state, cause and exit code.
//!
//! Findings are de-duplicated across tasks first; every count is computed
//! from that one list.

use crate::model::Severity;
use crate::outcome::dedup;
use crate::record::{Counts, Finding, SummaryRecord, TaskRecord, TestCounts};
use crate::status::{Cause, RunState, Skip, SkipReason, TaskStatus};

/// The exit code of a usage error; the planner's and resolver's error
/// values map to it, not a verdict.
pub const EXIT_USAGE: u8 = 2;

/// What a run produced.
#[derive(Clone, Debug)]
pub struct RunInput<'a> {
    /// Every task reported, in plan order.
    pub tasks: &'a [TaskRecord],
    /// The findings of every task, in task order.
    pub findings: Vec<Finding>,
    /// Actions that produced no task.
    pub skips: &'a [Skip],
    /// Request paths no action selected.
    pub unselected: &'a [String],
    /// Work tests no task ran, each vacuous (no test name found in it).
    pub vacuous_work: usize,
    /// Files of the run's work-test directories that nothing ran.
    pub skipped_work: usize,
    /// For a work run: what its summary says of it.
    pub work: Option<crate::work::WorkScope>,
    /// The request came from the hook: paths nothing selects are listed
    /// and do not fail it.
    pub hook: bool,
    /// The run was interrupted before every task finished.
    pub interrupted: bool,
    /// The failure threshold; absent: any finding fails.
    pub fail_on: Option<Severity>,
    /// The `map.local/` documents the map was read with.
    pub map_local: &'a [String],
    /// What the suites of the run add to the verdict.
    pub cases: CaseInput,
    /// The ids of the test actions' tasks the request asked for.
    pub test_tasks: Vec<String>,
    /// For `check` and `fix`: the files of the request no action in
    /// effect selects. They do not change the state unless
    /// `withhold_unchecked` says so.
    pub unchecked: Option<usize>,
    /// The map's `unchecked withhold` policy holds for this `check`
    /// (never for the hook): an unchecked file withholds the verdict.
    pub withhold_unchecked: bool,
    /// A test run whose every skip is an action the map disables: when
    /// nothing else planned, ran or withholds, the run is `disabled`.
    pub disabled_only: bool,
    /// A test run of the committed tree (no `--work`) whose map holds it
    /// to no committed test code: a run that executed no test, found
    /// nothing and has nothing else withholding it is
    /// `no-committed-tests`.
    pub no_committed_tests: bool,
}

/// What a run over suites adds to its verdict, beside what its tasks
/// say themselves.
#[derive(Clone, Debug, Default)]
pub struct CaseInput {
    /// Why the selection cannot vouch for the request: a candidate case
    /// left undecided, a changed path nothing attributes, a suite whose
    /// cases are unknown, or nothing selected at all.
    pub selection: Option<Cause>,
    /// A selected case no batch ran, where no task says so itself.
    pub unrun: Option<Cause>,
    /// Suites were candidates and the complete selection holds no case.
    pub empty: bool,
    /// The members the summary record gains, each a key and its JSON.
    pub extra: Vec<(String, String)>,
}

/// The findings to report and the summary record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// De-duplicated, sorted by path, position, rule and message;
    /// findings without a path come last.
    pub findings: Vec<Finding>,
    pub summary: SummaryRecord,
}

/// Sorts findings into their reporting order.
pub fn sort(findings: &mut [Finding]) {
    findings.sort_by(|left, right| {
        let key = |finding: &Finding| {
            (
                finding.path.is_none(),
                finding.path.clone(),
                finding.line,
                finding.column,
                finding.rule.clone(),
                finding.message.clone(),
                finding.action.clone(),
            )
        };
        key(left).cmp(&key(right))
    });
}

/// The exit code that follows from a state and the counts: `0` complete
/// and nothing at or above the threshold, disabled, or no committed
/// tests; `1` complete with findings, or a findings exit the threshold
/// does not judge; `3` any other state.
pub fn exit_code(
    state: RunState,
    counts: &Counts,
    fail_on: Option<Severity>,
    failed_by_exit: bool,
) -> u8 {
    if matches!(state, RunState::Disabled | RunState::NoCommittedTests) {
        0
    } else if state != RunState::Complete {
        3
    } else if counts.at_least(fail_on.unwrap_or(Severity::Hint)) > 0 || failed_by_exit {
        1
    } else {
        0
    }
}

/// A skip that leaves untested nothing of a tree holding no test code:
/// no test found, nothing selected, no configuration, opt-in, given
/// way, or disabled. Not a declared reason: `--allow-skip` makes those.
fn finds_none(reason: &SkipReason) -> bool {
    matches!(
        reason,
        SkipReason::NoCommittedTests
            | SkipReason::NoTargets
            | SkipReason::ConfigMissing
            | SkipReason::OptIn
            | SkipReason::Unscoped
            | SkipReason::Subsumed
            | SkipReason::Superseded
            | SkipReason::Disabled
    )
}

/// Derives the verdict. Precedence of states: an interrupted run is
/// partial; a test run that planned no task because the map disables
/// every test action asked for is disabled; a test run that executed no
/// test where the committed map holds the tree to none, with nothing
/// found and nothing else withholding, is no-committed-tests; a run in
/// which no task got past "skipped" is vacuous; a
/// timeout makes it partial; a tool error, an unverified task, a
/// prominent skip or (outside the hook) a request path nothing selects
/// withholds it; otherwise it is complete. The cause is the first reason
/// found, in task order, for the state reached.
pub fn derive(input: RunInput<'_>) -> Verdict {
    let mut findings = dedup(input.findings);
    sort(&mut findings);
    let counts = Counts::of(&findings);
    let mut tests = TestCounts::default();
    for task in input.tasks {
        tests.add(task.tests);
    }

    let threshold = input.fail_on.unwrap_or(Severity::Hint);
    // A task skipped because a prerequisite failed was not verified.
    // That is no loss when the prerequisite failed with findings that
    // fail the run by themselves at the threshold, as for a gate.
    let failing_prerequisite = |task: &TaskRecord| {
        task.cause == Some(Cause::Skip(SkipReason::PrerequisiteFailed))
            && task
                .detail
                .as_deref()
                .and_then(crate::outcome::failed_prerequisite)
                .and_then(|id| input.tasks.iter().find(|other| other.id == id))
                .is_some_and(|prerequisite| {
                    prerequisite.status == TaskStatus::Findings
                        && findings.iter().any(|finding| {
                            finding.action == prerequisite.action && finding.severity >= threshold
                        })
                })
    };
    let prominent_task = |task: &&TaskRecord| match (&task.status, &task.cause) {
        (TaskStatus::Error | TaskStatus::Unverified, _) => true,
        (TaskStatus::Skipped, Some(Cause::Skip(reason))) => {
            reason.prominent() && !failing_prerequisite(task)
        }
        _ => false,
    };
    let withholding_task = input
        .tasks
        .iter()
        .find(prominent_task)
        .map(|task| task.cause.clone().unwrap_or(Cause::UnexpectedExit));
    let withholding_skip = input
        .skips
        .iter()
        .find(|skip| skip.reason.prominent())
        .map(|skip| Cause::Skip(skip.reason.clone()));
    // A member a gate withheld was not verified by what the gate
    // blocked. That is no loss only when the finding that blocked it
    // fails the run by itself at the threshold.
    let withheld_member = input
        .tasks
        .iter()
        .flat_map(|task| &task.blocked)
        .any(|entry| entry.reported.is_none_or(|severity| severity < threshold))
        .then_some(Cause::Skip(SkipReason::BlockedBy));
    let unselected =
        (!input.unselected.is_empty() && !input.hook).then_some(Cause::Skip(SkipReason::NoTargets));
    let unchecked =
        (input.withhold_unchecked && !input.hook && input.unchecked.is_some_and(|count| count > 0))
            .then_some(Cause::Unchecked);
    let vacuous_work = (input.vacuous_work > 0)
        .then_some(Cause::Vacuous)
        .or((input.skipped_work > 0).then_some(Cause::WorkSkipped));
    let attempted = input
        .tasks
        .iter()
        .any(|task| task.status != TaskStatus::Skipped);
    // Requested test tasks all passed by without failing (a declared
    // skip such as "no tests collected", an opt-in, a disabled action):
    // no test ran, so the run vouches for none.
    let passed_by = |task: &TaskRecord| {
        task.status == TaskStatus::Skipped
            && matches!(&task.cause, Some(Cause::Skip(reason))
                if !reason.prominent() && *reason != SkipReason::BlockedBy)
    };
    let test_records: Vec<&TaskRecord> = input
        .tasks
        .iter()
        .filter(|task| input.test_tasks.contains(&task.id))
        .collect();
    let tested_nothing = (!test_records.is_empty()
        && test_records.iter().all(|task| passed_by(task))
        && tests.passed + tests.failed == 0)
        .then(|| test_records[0].cause.clone().unwrap_or(Cause::NoTasks));
    // A task killed before it finished leaves the run partial, whatever
    // ended it.
    let cut_short = input
        .tasks
        .iter()
        .find(|task| task.partial || task.cause == Some(Cause::Timeout))
        .map(|task| task.cause.clone().unwrap_or(Cause::Timeout));

    let disabled = input.disabled_only
        && input.tasks.is_empty()
        && !input.skips.is_empty()
        && input.unselected.is_empty()
        && input.vacuous_work == 0
        && input.skipped_work == 0
        && input.cases.selection.is_none()
        && input.cases.unrun.is_none()
        && !input.cases.empty;

    // Under a map that holds the tree to no test code, a test run that
    // executed no test, and that nothing else withholds or fails, found
    // what the policy says is there.
    let no_committed_tests = input.no_committed_tests
        && (!test_records.is_empty() || !input.skips.is_empty())
        && (!attempted || tested_nothing.is_some())
        && test_records
            .iter()
            .all(|task| matches!(&task.cause, Some(Cause::Skip(reason)) if finds_none(reason)))
        && input.skips.iter().all(|skip| finds_none(&skip.reason))
        && tests.total() == 0
        && counts.total() == 0
        && withholding_task.is_none()
        && withholding_skip.is_none()
        && withheld_member.is_none()
        && cut_short.is_none()
        && unselected.is_none()
        && unchecked.is_none()
        && vacuous_work.is_none()
        && input.cases.selection.is_none()
        && input.cases.unrun.is_none()
        && !input.cases.empty;

    let (state, cause) = if input.interrupted {
        (RunState::Partial, Some(Cause::Interrupted))
    } else if disabled {
        (RunState::Disabled, None)
    } else if no_committed_tests {
        (RunState::NoCommittedTests, None)
    } else if !attempted {
        let first_task = input.tasks.iter().find_map(|task| task.cause.clone());
        let first_skip = input
            .skips
            .first()
            .map(|skip| Cause::Skip(skip.reason.clone()));
        let cause = withholding_task
            .or(withholding_skip)
            .or(vacuous_work.clone())
            .or(input.cases.selection.clone())
            .or(input.cases.unrun.clone())
            .or(input.cases.empty.then_some(Cause::NothingSelected))
            .or(first_task)
            .or(unselected)
            .or(unchecked.clone())
            .or(first_skip)
            .unwrap_or(Cause::NoTasks);
        (RunState::Vacuous, Some(cause))
    } else if let Some(cause) = tested_nothing {
        (RunState::Vacuous, Some(cause))
    } else if let Some(cause) = cut_short {
        (RunState::Partial, Some(cause))
    } else if let Some(cause) = withholding_task
        .or(withholding_skip)
        .or(vacuous_work)
        .or(withheld_member)
        .or(input.cases.selection.clone())
        .or(input.cases.unrun.clone())
        .or(unselected)
        .or(unchecked)
    {
        (RunState::Withheld, Some(cause))
    } else {
        (RunState::Complete, None)
    };
    // The tasks whose own exit said failure while nothing they reported
    // reaches the threshold, and whose exit the threshold does not
    // judge: its finding is the exit's own, or one outside the request
    // reaches the threshold.
    let failed_by_exit: Vec<String> = input
        .tasks
        .iter()
        .filter(|task| task.failed && !task.below_threshold)
        .filter(|task| {
            !findings
                .iter()
                .any(|finding| finding.action == task.action && finding.severity >= threshold)
        })
        .map(|task| task.id.clone())
        .collect();
    let below_threshold: Vec<String> = input
        .tasks
        .iter()
        .filter(|task| task.below_threshold)
        .map(|task| task.id.clone())
        .collect();
    let exit = exit_code(state, &counts, input.fail_on, !failed_by_exit.is_empty());
    let summary = SummaryRecord {
        counts,
        tests,
        tasks: input.tasks.len() as u64,
        state,
        cause,
        exit,
        skipped: input.skips.to_vec(),
        map_local: input.map_local.to_vec(),
        failed_by_exit,
        below_threshold,
        extra: input.cases.extra,
        work: input.work,
        unchecked: input.unchecked.map(|count| count as u64),
    };
    Verdict { findings, summary }
}
