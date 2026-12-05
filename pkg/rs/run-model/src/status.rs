//! The closed vocabularies of a run: task statuses, skip reasons, cause
//! tokens and run states.

use std::fmt;

/// What became of one task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskStatus {
    /// Ran; nothing to report.
    Clean,
    /// Ran; reported findings.
    Findings,
    /// A write form ran and changed files.
    Changed,
    /// The tool failed: neither a finding nor a pass.
    Error,
    /// Did not run; the cause says why.
    Skipped,
    /// Ran wider than the request and cannot vouch for it.
    Unverified,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Clean => "clean",
            TaskStatus::Findings => "findings",
            TaskStatus::Changed => "changed",
            TaskStatus::Error => "error",
            TaskStatus::Skipped => "skipped",
            TaskStatus::Unverified => "unverified",
        }
    }

    /// The task ran to a verdict of its own.
    pub fn ran(self) -> bool {
        matches!(
            self,
            TaskStatus::Clean | TaskStatus::Findings | TaskStatus::Changed
        )
    }
}

/// Why an action in effect produced no task, or a task did not run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    NoTargets,
    Disabled,
    Subsumed,
    ConfigMissing,
    CannotNarrow,
    BlockedBy,
    OptIn,
    PrerequisiteFailed,
    NeedsInstall,
    ToolMissing,
    ToolUnusable,
    ToolPinMismatch,
    /// The task needs the network, and the run is offline.
    NetworkDenied,
    /// A secret the task requires is yielded by no source, and its tool
    /// keeps no login.
    CredentialsMissing,
    /// The action's tasks run on other platforms than the one planned
    /// for.
    OtherPlatform,
    /// An action on commits has no base to start its range from.
    NoBase,
    /// Tool choice gave everything the task would serve to another
    /// action.
    Superseded,
    /// A suite runs only when asked for: a hook plans none.
    Deliberate,
    /// A provider the batch requires is not ready.
    ProviderUnavailable,
    /// A provider does not exist on this platform, or a claim cannot be
    /// checked here.
    PreconditionUnsupported,
    /// The batch claims more memory than is available.
    ResourceUnavailable,
    /// A lock the batch claims is held.
    ResourceBusy,
    /// A scoped action, on a request that names no path.
    Unscoped,
    /// An action bound to no platform, under `--platform`.
    Unbound,
    /// A test task outside a suite that executed no test, in a
    /// repository whose committed map holds the tree to no committed
    /// test code: it found what the policy says is there.
    NoCommittedTests,
    /// A reason an `outcome skip` rule declares.
    Declared(String),
}

impl SkipReason {
    pub fn as_str(&self) -> &str {
        match self {
            SkipReason::NoTargets => "no-targets",
            SkipReason::Disabled => "disabled",
            SkipReason::Subsumed => "subsumed",
            SkipReason::ConfigMissing => "config-missing",
            SkipReason::CannotNarrow => "cannot-narrow",
            SkipReason::BlockedBy => "blocked-by",
            SkipReason::OptIn => "opt-in",
            SkipReason::PrerequisiteFailed => "prerequisite-failed",
            SkipReason::NeedsInstall => "needs-install",
            SkipReason::ToolMissing => "tool-missing",
            SkipReason::ToolUnusable => "tool-unusable",
            SkipReason::ToolPinMismatch => "tool-pin-mismatch",
            SkipReason::NetworkDenied => "network-denied",
            SkipReason::CredentialsMissing => "credentials-missing",
            SkipReason::OtherPlatform => "other-platform",
            SkipReason::NoBase => "no-base",
            SkipReason::Superseded => "superseded",
            SkipReason::Deliberate => "deliberate",
            SkipReason::ProviderUnavailable => "provider-unavailable",
            SkipReason::PreconditionUnsupported => "precondition-unsupported",
            SkipReason::ResourceUnavailable => "resource-unavailable",
            SkipReason::ResourceBusy => "resource-busy",
            SkipReason::Unscoped => "unscoped",
            SkipReason::Unbound => "unbound",
            SkipReason::NoCommittedTests => "no-committed-tests",
            SkipReason::Declared(reason) => reason,
        }
    }

    /// A prominent skip: the result cannot vouch for the scope, so the
    /// verdict is withheld.
    pub fn prominent(&self) -> bool {
        matches!(
            self,
            SkipReason::PrerequisiteFailed
                | SkipReason::NeedsInstall
                | SkipReason::ToolMissing
                | SkipReason::ToolUnusable
                | SkipReason::ToolPinMismatch
                | SkipReason::NetworkDenied
                | SkipReason::CredentialsMissing
                | SkipReason::OtherPlatform
                // No base names where the commits to judge start: what
                // was asked is not checked, and is never guessed at.
                | SkipReason::NoBase
                | SkipReason::ProviderUnavailable
                | SkipReason::PreconditionUnsupported
                | SkipReason::ResourceUnavailable
                | SkipReason::ResourceBusy
        )
    }
}

/// Why a task is not clean, or a run not complete: one token from a
/// closed set.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// An exit code listed neither as `ok` nor as `findings`.
    UnexpectedExit,
    /// A `findings` exit with nothing parsed.
    NonzeroNoFindings,
    /// Output the declared parser cannot read.
    UnparseableOutput,
    /// A test action that executed zero tests.
    Vacuous,
    /// Fewer or more verdicts read than the tool says it ran.
    TestCountMismatch,
    /// The tool reported it could not analyse what it was given.
    Incomplete,
    /// Killed at its time limit.
    Timeout,
    /// Ended by a signal.
    Killed,
    /// The process could not be started.
    SpawnFailed,
    /// Every finding lies outside the request while the exit says failure.
    OutsideRequest,
    /// A fixer wrote outside what it was given.
    FixEscape,
    /// A generator wrote outside its declared outputs.
    GenerateEscape,
    /// A write form exited with a failure.
    WriterFailed,
    /// A fixer broke a member that had passed its gate; the member was
    /// put back.
    FixReverted,
    /// An `outcome error` rule matched.
    OutcomeError,
    /// A parser declaration cannot be used (a pattern does not compile,
    /// a parser is not declared, an adapter produced no output).
    ParserInvalid,
    /// An argument names a value nothing provides.
    UnresolvedPlaceholder,
    /// The run was interrupted.
    Interrupted,
    /// The output is not all there: longer than relmap reads back, or
    /// a stream whose spill file could not be written.
    OutputTruncated,
    /// An argument would carry a secret's value; the task was not
    /// started.
    SecretInArgv,
    /// Nothing was planned.
    NoTasks,
    /// The map cannot be planned from (exit 2): it does not read or vet,
    /// or its declarations conflict (two formatters over one file, a
    /// circular order, an action with no form for the verb).
    MapInvalid,
    /// The request itself is malformed (exit 2): an unknown action, a
    /// kind the verb does not run, a path that cannot be honoured.
    Usage,
    /// A work test would be placed over a file that exists.
    WorkPlacedExists,
    /// A work test does not compile.
    WorkCompile,
    /// A work test could not be placed.
    WorkPlacement,
    /// A case handed to the engine has no record.
    CaseMissing,
    /// The engine reported a case it was not handed.
    CaseUnexpected,
    /// The engine reported one case more than once.
    CaseDuplicate,
    /// A case could not be judged.
    CaseErrored,
    /// The engine skipped a case it was handed.
    CaseSkipped,
    /// A case passed with no check executed.
    CaseVacuous,
    /// A standing check of a batch errored or did not run.
    CheckNotRun,
    /// The engine's environment could not be set up.
    ProviderFailed,
    /// The engine's environment was not torn down, or left residue.
    TeardownFailed,
    /// A precondition held before a batch and not after it.
    PreconditionLost,
    /// A batch claimed exclusive had another task of its run beside it.
    NotAlone,
    /// The run changed the work tree.
    TreeModified,
    /// The engine refused the cases it was handed.
    SelectionRejected,
    /// The engine's records break the case protocol.
    ProtocolViolation,
    /// A candidate suite's cases are unknown: the label of what kept
    /// its discovery from being used.
    Discovery(&'static str),
    /// The selection could not decide every candidate case.
    SelectionUnresolved,
    /// A changed path nothing says how to test.
    SeedUnattributed,
    /// A complete selection that holds no case.
    NothingSelected,
    /// Selected cases whose batch an action-level skip removed.
    BatchSkipped,
    /// The required split of cases is one the engine cannot be handed.
    PartitionImpossible,
    /// A file of a work-test directory of the run was run by nothing.
    WorkSkipped,
    /// The resolver says the store of a work reference is not on this
    /// device.
    WorkUnavailable,
    /// The resolver's answer is not one relmap reads.
    WorkResolveProtocol,
    /// A file of a `check` request no action in effect selects, under
    /// the map's `unchecked withhold` policy.
    Unchecked,
    /// A skip, with its reason.
    Skip(SkipReason),
}

impl Cause {
    pub fn as_str(&self) -> &str {
        match self {
            Cause::UnexpectedExit => "unexpected-exit",
            Cause::NonzeroNoFindings => "nonzero-no-findings",
            Cause::UnparseableOutput => "unparseable-output",
            Cause::Vacuous => "vacuous",
            Cause::TestCountMismatch => "test-count-mismatch",
            Cause::Incomplete => "incomplete",
            Cause::Timeout => "timeout",
            Cause::Killed => "killed",
            Cause::SpawnFailed => "spawn-failed",
            Cause::OutsideRequest => "outside-request",
            Cause::FixEscape => "fix-escape",
            Cause::GenerateEscape => "generate-escape",
            Cause::WriterFailed => "writer-failed",
            Cause::FixReverted => "fix-reverted",
            Cause::OutcomeError => "outcome-error",
            Cause::ParserInvalid => "parser-invalid",
            Cause::UnresolvedPlaceholder => "unresolved-placeholder",
            Cause::Interrupted => "interrupted",
            Cause::OutputTruncated => "output-truncated",
            Cause::SecretInArgv => "secret-in-argv",
            Cause::NoTasks => "no-tasks",
            Cause::MapInvalid => "map-invalid",
            Cause::Usage => "usage",
            Cause::WorkPlacedExists => "work-placed-exists",
            Cause::WorkCompile => "work-not-compiled",
            Cause::WorkPlacement => "work-placement-failed",
            Cause::CaseMissing => "case-missing",
            Cause::CaseUnexpected => "case-unexpected",
            Cause::CaseDuplicate => "case-duplicate",
            Cause::CaseErrored => "case-errored",
            Cause::CaseSkipped => "case-skipped",
            Cause::CaseVacuous => "case-vacuous",
            Cause::CheckNotRun => "check-not-run",
            Cause::ProviderFailed => "provider-failed",
            Cause::TeardownFailed => "teardown-failed",
            Cause::PreconditionLost => "precondition-lost",
            Cause::NotAlone => "not-alone",
            Cause::TreeModified => "tree-modified",
            Cause::SelectionRejected => "selection-rejected",
            Cause::ProtocolViolation => "protocol-violation",
            Cause::Discovery(label) => label,
            Cause::SelectionUnresolved => "selection-unresolved",
            Cause::SeedUnattributed => "seed-unattributed",
            Cause::NothingSelected => "nothing-selected",
            Cause::BatchSkipped => "batch-skipped",
            Cause::PartitionImpossible => "partition-impossible",
            Cause::WorkSkipped => "work-skipped",
            Cause::WorkUnavailable => "work-unavailable",
            Cause::WorkResolveProtocol => "work-resolve-protocol",
            Cause::Unchecked => "unchecked",
            Cause::Skip(reason) => reason.as_str(),
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}

/// Whether the result can vouch for the scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunState {
    /// Everything planned ran.
    Complete,
    /// Interrupted or timed out; what ran is reported.
    Partial,
    /// A tool error or prominent skip withholds the verdict.
    Withheld,
    /// Nothing ran.
    Vacuous,
    /// A test run in which the map disabled every test action asked
    /// for: nothing ran, and the repository said so.
    Disabled,
    /// A test run that executed no test in a repository whose
    /// committed map holds the tree to no committed test code: what
    /// ran found what the policy says is there, and nothing withholds.
    NoCommittedTests,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Complete => "complete",
            RunState::Partial => "partial",
            RunState::Withheld => "withheld",
            RunState::Vacuous => "vacuous",
            RunState::Disabled => "disabled",
            RunState::NoCommittedTests => "no-committed-tests",
        }
    }
}

/// An action, or one group of it, that produced no task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    /// `NS.A`, or `NS.A@group` when one group of the action is skipped.
    pub id: String,
    pub action: String,
    pub reason: SkipReason,
    /// One line saying what the reason rests on.
    pub evidence: String,
}
