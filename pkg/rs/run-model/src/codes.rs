//! The registered diagnostic code of every cause a run reports. The
//! cause tokens records carry stay as they are; a code names the same
//! condition where it is written for a person.

use diagnostics::Code;

use crate::plan::PlanError;
use crate::scope::ScopeError;
use crate::status::{Cause, SkipReason};

/// What a tool failure calls itself in a skip's evidence, with the code
/// of each. A failure whose name is its skip reason is listed too.
const TOOL_FAILURES: [(&str, &Code); 17] = [
    ("tool-missing", &diagnostics::TOOL_MISSING),
    ("tool-pin-mismatch", &diagnostics::TOOL_PIN_MISMATCH),
    ("tool-unusable", &diagnostics::TOOL_UNUSABLE),
    ("tool-offline-refused", &diagnostics::TOOL_OFFLINE_REFUSED),
    ("tool-lock-mismatch", &diagnostics::TOOL_LOCK_MISMATCH),
    (
        "tool-checksum-mismatch",
        &diagnostics::TOOL_CHECKSUM_MISMATCH,
    ),
    ("tool-store-corrupt", &diagnostics::TOOL_STORE_CORRUPT),
    ("tool-install-failed", &diagnostics::TOOL_INSTALL_FAILED),
    ("tool-declaration", &diagnostics::TOOL_DECLARATION),
    ("tool-licence-refused", &diagnostics::TOOL_LICENCE_REFUSED),
    (
        "tool-signature-invalid",
        &diagnostics::TOOL_SIGNATURE_INVALID,
    ),
    ("tool-verifier-missing", &diagnostics::TOOL_VERIFIER_MISSING),
    ("tool-no-version", &diagnostics::TOOL_NO_VERSION),
    ("tool-pin-unresolved", &diagnostics::TOOL_PIN_UNRESOLVED),
    ("tool-input-undeclared", &diagnostics::TOOL_INPUT_UNDECLARED),
    ("tool-build-failed", &diagnostics::TOOL_BUILD_FAILED),
    ("tool-digest-untrusted", &diagnostics::TOOL_DIGEST_UNTRUSTED),
];

/// The code of a tool failure by its name.
pub fn of_tool_failure(name: &str) -> Option<&'static Code> {
    TOOL_FAILURES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, code)| *code)
}

/// The code of a skip reason that withholds a verdict; `None` for a
/// reason that is only listed. `evidence` is the skip's own line: a
/// tool that could not be had names its failure there.
pub fn of_skip(reason: &SkipReason, evidence: &str) -> Option<&'static Code> {
    let named = || {
        TOOL_FAILURES
            .iter()
            .find(|(name, _)| evidence.contains(&format!(": {name}: ")))
            .map(|(_, code)| *code)
    };
    match reason {
        SkipReason::PrerequisiteFailed => Some(&diagnostics::PREREQUISITE_FAILED),
        SkipReason::NeedsInstall => Some(&diagnostics::NEEDS_INSTALL),
        SkipReason::ToolMissing => Some(named().unwrap_or(&diagnostics::TOOL_MISSING)),
        SkipReason::ToolUnusable => Some(named().unwrap_or(&diagnostics::TOOL_UNUSABLE)),
        SkipReason::ToolPinMismatch => Some(&diagnostics::TOOL_PIN_MISMATCH),
        SkipReason::NetworkDenied => Some(&diagnostics::NETWORK_DENIED),
        SkipReason::CredentialsMissing => Some(&diagnostics::CREDENTIALS_MISSING),
        SkipReason::OtherPlatform => Some(&diagnostics::OTHER_PLATFORM),
        SkipReason::ProviderUnavailable => Some(&diagnostics::PROVIDER_UNAVAILABLE),
        SkipReason::PreconditionUnsupported => Some(&diagnostics::PRECONDITION_UNSUPPORTED),
        SkipReason::ResourceUnavailable => Some(&diagnostics::RESOURCE_UNAVAILABLE),
        SkipReason::ResourceBusy => Some(&diagnostics::RESOURCE_BUSY),
        _ => None,
    }
}

/// The code of a cause; `None` for a skip that is only listed.
pub fn of_cause(cause: &Cause, evidence: &str) -> Option<&'static Code> {
    Some(match cause {
        Cause::UnexpectedExit => &diagnostics::UNEXPECTED_EXIT,
        Cause::NonzeroNoFindings => &diagnostics::NONZERO_NO_FINDINGS,
        Cause::UnparseableOutput => &diagnostics::UNPARSEABLE_OUTPUT,
        Cause::Vacuous => &diagnostics::VACUOUS,
        Cause::TestCountMismatch => &diagnostics::TEST_COUNT_MISMATCH,
        Cause::Incomplete => &diagnostics::INCOMPLETE,
        Cause::Timeout => &diagnostics::TIMEOUT,
        Cause::Killed => &diagnostics::KILLED,
        Cause::SpawnFailed => &diagnostics::SPAWN_FAILED,
        Cause::OutsideRequest => &diagnostics::OUTSIDE_REQUEST,
        Cause::FixEscape => &diagnostics::FIX_ESCAPE,
        Cause::GenerateEscape => &diagnostics::GENERATE_ESCAPE,
        Cause::WriterFailed => &diagnostics::WRITER_FAILED,
        Cause::FixReverted => &diagnostics::FIX_REVERTED,
        Cause::OutcomeError => &diagnostics::OUTCOME_ERROR,
        Cause::ParserInvalid => &diagnostics::PARSER_INVALID,
        Cause::UnresolvedPlaceholder => &diagnostics::UNRESOLVED_PLACEHOLDER,
        Cause::Interrupted => &diagnostics::INTERRUPTED,
        Cause::OutputTruncated => &diagnostics::OUTPUT_TRUNCATED,
        Cause::SecretInArgv => &diagnostics::SECRET_IN_ARGV,
        Cause::NoTasks => &diagnostics::NO_TASKS,
        Cause::WorkPlacedExists => &diagnostics::WORK_PLACED_EXISTS,
        Cause::WorkCompile => &diagnostics::WORK_NOT_COMPILED,
        Cause::WorkPlacement => &diagnostics::WORK_PLACEMENT_FAILED,
        Cause::CaseMissing => &diagnostics::CASE_MISSING,
        Cause::CaseUnexpected => &diagnostics::CASE_UNEXPECTED,
        Cause::CaseDuplicate => &diagnostics::CASE_DUPLICATE,
        Cause::CaseErrored => &diagnostics::CASE_ERRORED,
        Cause::CaseSkipped => &diagnostics::CASE_SKIPPED,
        Cause::CaseVacuous => &diagnostics::CASE_VACUOUS,
        Cause::CheckNotRun => &diagnostics::CHECK_NOT_RUN,
        Cause::ProviderFailed => &diagnostics::PROVIDER_FAILED,
        Cause::TeardownFailed => &diagnostics::TEARDOWN_FAILED,
        Cause::PreconditionLost => &diagnostics::PRECONDITION_LOST,
        Cause::NotAlone => &diagnostics::NOT_ALONE,
        Cause::TreeModified => &diagnostics::TREE_MODIFIED,
        Cause::SelectionRejected => &diagnostics::SELECTION_REJECTED,
        Cause::ProtocolViolation => &diagnostics::PROTOCOL_VIOLATION,
        Cause::SelectionUnresolved => &diagnostics::SELECTION_UNRESOLVED,
        Cause::SeedUnattributed => &diagnostics::SEED_UNATTRIBUTED,
        Cause::NothingSelected => &diagnostics::NOTHING_SELECTED,
        Cause::BatchSkipped => &diagnostics::BATCH_SKIPPED,
        Cause::PartitionImpossible => &diagnostics::PARTITION_UNPLANNABLE,
        // What kept a discovery from being used is said where it is
        // found, with its own code.
        Cause::Discovery(_) => return None,
        Cause::WorkSkipped => &diagnostics::WORK_SKIPPED,
        Cause::WorkUnavailable => &diagnostics::WORK_UNAVAILABLE,
        Cause::WorkResolveProtocol => &diagnostics::WORK_RESOLVE_PROTOCOL,
        Cause::Unchecked => &diagnostics::UNCHECKED,
        // The request's own errors are said where they are found.
        Cause::Usage | Cause::MapInvalid => return None,
        Cause::Skip(SkipReason::NoTargets) => &diagnostics::NO_TARGETS,
        Cause::Skip(reason) => return of_skip(reason, evidence),
    })
}

/// The code of a request the planner cannot honour.
pub fn of_plan_error(error: &PlanError) -> &'static Code {
    match error {
        PlanError::UnknownAction(_) | PlanError::RunNeedsOneAction => &diagnostics::UNKNOWN_ACTION,
        PlanError::AmbiguousTool { .. } => &diagnostics::AMBIGUOUS_TOOL,
        PlanError::KindNotRun { .. } | PlanError::KindLeftOut { .. } => &diagnostics::KIND_NOT_RUN,
        PlanError::NoForm { .. } => &diagnostics::NO_FORM,
        PlanError::ChoiceConflict { .. } => &diagnostics::CHOICE_CONFLICT,
        PlanError::Cycle(_) => &diagnostics::TASK_CYCLE,
        PlanError::OptionNotTaken { .. } => &diagnostics::OPTION_NOT_TAKEN,
        PlanError::OptionValue { .. } => &diagnostics::OPTION_VALUE,
        PlanError::Unscoped(_) => &diagnostics::UNSCOPED,
    }
}

/// The code of a request path that cannot be honoured.
pub fn of_scope_error(error: &ScopeError) -> &'static Code {
    match error {
        ScopeError::OutsideRepository(_) => &diagnostics::PATH_OUTSIDE_REPOSITORY,
        ScopeError::Missing(_) => &diagnostics::PATH_MISSING,
        ScopeError::OutsideAreas(_) => &diagnostics::PATH_OUTSIDE_AREAS,
    }
}
