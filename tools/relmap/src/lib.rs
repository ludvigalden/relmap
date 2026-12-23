//! relmap: release and rebuild decisions from declared maps and
//! changelogs. git is read for commit refs, coverage and remote tags,
//! the index only for hook hygiene; relmap never fetches, builds or
//! publishes, but for `sources place`.

#![warn(clippy::print_stdout)]

#[macro_use]
mod out;

mod affected;
mod areas;
mod as_if_merged;
mod built;
mod changes;
mod checkout;
mod classify;
mod commit;
mod config;
mod coverage;
mod decide;
mod deploy;
mod derive;
mod discovery;
mod doctor;
mod explain;
mod export;
mod files;
mod fingerprint;
mod force;
mod git;
mod hook;
mod identity;
mod latest;
mod library;
mod list;
mod lock;
mod map;
mod paths;
mod pending;
mod preflight;
mod publish;
mod publish_github;
mod reach;
mod refs;
mod release_build;
mod release_init;
mod release_map;
mod release_records;
mod repositories;
mod rewrites;
mod roots;
mod run;
mod secrets;
mod session;
mod sources;
mod suggest;
mod test_layer;
mod version;
mod versions;
mod vet;

use std::path::PathBuf;

use changelog_model::Families;
use clap::{Parser, Subcommand};

use vet::Family;

/// The process exit strata: `0` clean, `1` findings or a load failure,
/// `2` a usage error (clap's own, or an argument naming no usable path),
/// `3` a run whose result cannot vouch for what was asked: a tool
/// failed, was missing, or the run did not finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Clean,
    Findings,
    Usage,
    Withheld,
}

impl Exit {
    /// The exit status.
    pub(crate) fn code(self) -> u8 {
        match self {
            Exit::Clean => 0,
            Exit::Findings => 1,
            Exit::Usage => 2,
            Exit::Withheld => 3,
        }
    }

    /// The stratum a failure of this exit ends a run in; `Clean` is no
    /// failure and reads as findings.
    pub(crate) fn class(self) -> diagnostics::ExitClass {
        match self {
            Exit::Usage => diagnostics::ExitClass::Usage,
            Exit::Withheld => diagnostics::ExitClass::Withheld,
            Exit::Clean | Exit::Findings => diagnostics::ExitClass::Findings,
        }
    }

    /// The stratum of a run's exit status.
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            0 => Exit::Clean,
            1 => Exit::Findings,
            2 => Exit::Usage,
            _ => Exit::Withheld,
        }
    }
}

/// A failure ends the run in its stratum, its diagnostic written to
/// stderr unless it was written already.
impl From<diagnostics::Failure> for Exit {
    fn from(failure: diagnostics::Failure) -> Self {
        if let Some(line) = failure.rendered() {
            eprintln!("{line}");
        }
        match failure.class() {
            diagnostics::ExitClass::Usage => Exit::Usage,
            diagnostics::ExitClass::Withheld => Exit::Withheld,
            _ => Exit::Findings,
        }
    }
}

/// An exit whose diagnostics were written is a failure already said.
impl From<Exit> for diagnostics::Failure {
    fn from(exit: Exit) -> Self {
        diagnostics::Failure::reported(exit.class())
    }
}

impl From<Exit> for std::process::ExitCode {
    fn from(exit: Exit) -> Self {
        match exit {
            Exit::Clean => Self::SUCCESS,
            other => Self::from(other.code()),
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "relmap",
    version,
    about = "Release and rebuild decisions from declared maps and changelogs"
)]
pub struct Cli {
    /// Index the changelog with this many workers (default: the
    /// available parallelism); written before a verb that reads the
    /// changelog
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..))]
    jobs: Option<u16>,
    /// Trace the changelog index to stderr: each phase, each document
    /// with the worker that read it, and a summary; written before a
    /// verb that reads the changelog
    #[arg(long)]
    trace: bool,
    #[command(subcommand)]
    command: Command,
}

/// How the changelog is indexed: the worker count, and whether the
/// index is traced.
pub(crate) struct Indexing {
    pub(crate) jobs: usize,
    pub(crate) trace: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a declaration family against its schema
    #[command(subcommand)]
    Vet(VetCommand),
    /// List what the map model holds
    #[command(subcommand)]
    List(ListCommand),
    /// Follow every commit ref of the changelog through the rewrites
    /// and the repository's history
    #[command(subcommand)]
    Refs(RefsCommand),
    /// Draft the change records of a branch from its uncovered commits,
    /// and file change records under the date of their commits
    #[command(subcommand)]
    Changes(ChangesCommand),
    /// Write the rewrite records that re-point commit refs a squash,
    /// rebase or amend left dangling
    #[command(subcommand)]
    Rewrites(RewritesCommand),
    /// Show where each named path sits in the map: its class, part,
    /// components, workspaces, and inputs; every file when none is named
    Classify(ClassifyArgs),
    /// Show the public identifiers of each component and part: the one
    /// in effect, where it comes from, and what each kind reads, by
    /// dimension; every component and part when none is named
    Identity(IdentityArgs),
    /// Show where a change to each named path goes: every unit the walk
    /// over the dependency graph reaches, with its effective impact, its
    /// line, and the path that brought it, and every edge it stopped at
    Reach(ReachArgs),
    /// Show what one change means for every unit (release or rebuild,
    /// impact, bump, next version, and why), each line's verdict, the
    /// release set, and the stale artifacts; a declared change by id, or
    /// a hypothetical one by the paths it touches
    Affected(AffectedArgs),
    /// Show a component's buildprint: a hash over the declared changes
    /// that reach it, the edges its build reads through, and its
    /// identifiers, which an undeclared edit never moves
    Fingerprint(FingerprintArgs),
    /// Run each line's fingerprint and show its built digest beside the
    /// one its current release was written with
    Built(BuiltArgs),
    /// Show the changelog configuration in effect: the repository's
    /// changelog/config.kdl merged over the built-in core layer, with the
    /// layer each value was taken from
    Config(ConfigArgs),
    /// Show the newest release record of each line, per channel, and
    /// the coverage boundary, found by a descending walk over the
    /// release records alone
    Latest(LatestArgs),
    /// Show the changes no release record includes, optionally narrowed
    /// to the ones reaching one line
    Pending(PendingArgs),
    /// Check every version file a line declares, and the Cargo.lock
    /// entries a Cargo manifest's version governs, against the line's
    /// latest release; --write writes that version into each that
    /// disagrees
    Versions(VersionsArgs),
    /// Show the version a build of one component presents: its line's
    /// newest release on the channel, unknown while a change it needs is
    /// unreleased or a commit on its line undeclared (or git is absent),
    /// dirty while forced on this device
    Version(VersionArgs),
    /// Show every commit since each line's last sealed release, or of
    /// REF..HEAD with --base, that no declared change accounts for, and
    /// fail when one is uncovered under the error policy; reads git
    Coverage(CoverageArgs),
    /// Regenerate the per-version files under changelog/versions/
    /// and the markdown changelog from the map, changelog and git;
    /// `map suggest` drafts the map's area lines
    Map(MapArgs),
    /// Write the owned files the map declares (configuration files,
    /// .editorconfig, ...) that are missing, not committed, or adopted
    /// and not current; a file that exists, differs and is not adopted
    /// is left alone and reported
    Files(FilesArgs),
    /// Decide, for each line and each channel the branch may publish on,
    /// whether CD releases its latest version, does nothing, or is
    /// blocked; reads git and the remote's tags, and never fetches,
    /// tags, builds or publishes
    Decide(DecideArgs),
    /// Report the traps of the release pipeline in this repository,
    /// each with its fix: a trigger that starts no release, .github/
    /// untracked, stale derived files, tags not fetched, a private
    /// reusable workflow called from a public repository
    Doctor(DoctorArgs),
    /// Check a release before it is merged: the pipeline's traps, the map
    /// and changelog, the derived files, the workflows' checks, and the
    /// decision with its plan, of HEAD or of a merge
    #[command(subcommand)]
    Release(ReleaseCommand),
    /// Publish source-tag releases as the release workflow does: gate
    /// HEAD with install, check and test, ask decide, then mint and
    /// push each release's annotated tag
    Publish(PublishArgs),
    /// Judge, probe and apply deployments: for each artifact delivered
    /// to an environment of a deployment target, the published release
    /// it should run, what is live, and whether to deploy it now
    #[command(subcommand)]
    Deploy(deploy::Command),
    /// Explain what is behind each decision decide makes for a line,
    /// or behind one version file: the changes, commits, edges, bump,
    /// remote tag, and any uncovered commits
    Explain(ExplainArgs),
    /// Type-check, lint, check the formatting and the generated files
    /// of the named paths, or of everything under the current
    /// directory; writes nothing tracked
    Check(CheckRunArgs),
    /// Apply what the generators, linters and formatters of the named
    /// paths can fix, then check again; the second check is the verdict
    Fix(FixArgs),
    /// Run the tests of the named paths, the suites attached to what
    /// they are built from included; with --work, the work tests under
    /// them and nothing else
    Test(TestArgs),
    /// Run the engine discovery of the named suites, or all under here,
    /// in the relmap-cases protocol; listings are checked, cached and
    /// compared with declared relations. Runs repository code, unlike
    /// `plan`, `list` and `vet`
    Discover(DiscoverArgs),
    /// Run one declared action by name, whatever its kind
    Run(RunActionArgs),
    /// Install the project's dependencies: each install action runs
    /// where its probe says it is needed. Tools are not installed here;
    /// every verb provisions the tools it uses
    Install(RunArgs),
    /// Show the tasks a verb would run and why, the actions it would
    /// skip and why, and how many files in scope no action selects;
    /// runs no action
    Plan(PlanArgs),
    /// Show what each repository offers, running nothing: what it is a
    /// checkout of, its map and lock, what each verb plans, the actions
    /// run by name or label, its tools and the repositories it needs
    Env(run::EnvArgs),
    /// Show the tools the map pins and what this host resolved, install
    /// them, or say why one cannot be had
    #[command(subcommand)]
    Tools(run::ToolsCommand),
    /// Show and keep the store installed tools live in
    #[command(subcommand)]
    Store(run::StoreCommand),
    /// Place the trees a kdlith.lock pins in kdlith's store, checked
    /// against their pins, so that kdlith, which never fetches, reads
    /// the schemas a `use` names; or check what the store holds
    #[command(subcommand)]
    Sources(sources::SourcesCommand),
    /// Run one git hook, or install all five; in the repository a hook
    /// writes only changelog records, per-version files and locks that
    /// already stand, and it never commits; its checks install the
    /// pinned tools they lack into the store
    #[command(subcommand)]
    Hook(HookCommand),
    /// Judge a commit message and the identities a commit would be made
    /// as against the map's commit policy and scan, before anything is
    /// staged, or state the policy for a tool that makes commits
    #[command(subcommand)]
    Commit(CommitCommand),
    /// Write changelog data for pipelines and embedding tools: the
    /// selected targets, one file each, under an output directory; reads
    /// no git
    Export(ExportArgs),
    /// Manage the rkyv lock of a changelog period: a committed
    /// archive that serves as one period's index and contents and is
    /// re-created from its sources whenever it is truncated, corrupt,
    /// incompatible or stale
    Lock(LockArgs),
    /// Inspect the schemas and profile library built into this binary
    #[command(subcommand)]
    Library(LibraryCommand),
}

#[derive(Debug, Subcommand)]
enum HookCommand {
    /// Run one hook as git calls it: pre-commit validates and refreshes;
    /// commit-msg runs the checks on commits against the message;
    /// post-rewrite records rewrites; post-merge refreshes; pre-push
    /// judges the identities of the pushed commits
    Run(HookRunArgs),
    /// Write the five hook scripts into git's hooks directory
    /// (core.hooksPath respected); a hook relmap did not write is never
    /// overwritten
    Install(HookInstallArgs),
}

#[derive(Debug, Subcommand)]
enum CommitCommand {
    /// Check a message (a file, or - for stdin) against the commit
    /// policy and the scan, and the author and committer against the
    /// identity lists; exit 0 when all hold, 1 when any does not
    Check(CommitCheckArgs),
    /// State the commit policy in effect for the commit being made: the
    /// message's rules, the trailers, the identity lists of both layers
    /// and the scan's patterns by name
    Policy(CommitPolicyArgs),
}

#[derive(Debug, clap::Args)]
struct CommitCheckArgs {
    /// The repository root holding map/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The message to check, as written to the file git commits (- for
    /// standard input); without it only the identities are checked
    #[arg(long, value_name = "FILE")]
    message: Option<String>,
    /// The author, as `Name <email>` (default: the identity git would
    /// author the next commit as, GIT_AUTHOR_* respected)
    #[arg(long, value_name = "IDENT")]
    author: Option<String>,
    /// The committer, as `Name <email>` (default: the identity git
    /// would commit as, GIT_COMMITTER_* respected)
    #[arg(long, value_name = "IDENT")]
    committer: Option<String>,
    /// Write one JSON document to stdout instead of diagnostics
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct CommitPolicyArgs {
    /// The repository root holding map/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document to stdout
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct RunArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// The files and directories to work on, from the current
    /// directory (default: everything under it)
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct CheckRunArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// Report committed test code as the strict committed-tests policy
    /// would, as warnings that fail nothing: what the default leaves
    /// alone because it was there before the change
    #[arg(long)]
    strict_tests: bool,
    /// The files and directories to work on, from the current
    /// directory (default: everything under it)
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct TestArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// Run only the work tests of the named work-test directories, placed
    /// where their tools run them. Each argument is an absolute directory
    /// mirroring the repository, or a reference the map's resolver answers
    #[arg(long, value_name = "DIR|REF", num_args = 0..)]
    work: Option<Vec<String>>,
    /// Run only the tests this expression selects, in the syntax of each
    /// test action's own filter (go test -run's regular expression for
    /// go.test): the option `filter`, which the actions that have a
    /// filter take
    #[arg(long, value_name = "EXPR")]
    filter: Option<String>,
    #[command(flatten)]
    suites: run::SuiteFlags,
    /// The files and directories to test, from the current directory
    /// (default: everything under it)
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct DiscoverArgs {
    #[command(flatten)]
    flags: run::DiscoverFlags,
    /// The suites to discover, each by its NS.SUITE (default: every
    /// suite under the current directory)
    #[arg(value_name = "NS.SUITE")]
    suites: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct FixArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// Keep what a fixer wider than the request writes outside it,
    /// instead of putting those files back
    #[arg(long)]
    widen: bool,
    /// The files and directories to fix, from the current directory
    /// (default: everything under it)
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct RunActionArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// The action, by its NS.NAME
    #[arg(value_name = "NS.ACTION")]
    action: String,
    /// Arguments appended to the action's command line, after `--`
    #[arg(value_name = "ARG", last = true)]
    args: Vec<String>,
}

/// The verbs `plan` plans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum PlanVerb {
    Check,
    Fix,
    Test,
    Install,
    Run,
}

#[derive(Debug, clap::Args)]
struct PlanArgs {
    #[command(flatten)]
    flags: run::RunFlags,
    /// Plan fix as with its --widen
    #[arg(long)]
    widen: bool,
    /// At most this many members per invocation, whatever each action
    /// declares: a tool whose verdict changes with it does not report
    /// per member
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    batch: Option<u32>,
    /// Also show, file by file inside the request, what each claim took
    /// out of an action's selection and who serves each concern
    #[arg(long)]
    explain: bool,
    /// Plan test as with its --work, after the verb: the work tests
    /// of the directories its arguments name, each task's placements,
    /// placed paths, test names and filter
    #[arg(long, value_name = "DIR|REF", num_args = 0..)]
    work: Option<Vec<String>>,
    /// Plan test as with its --filter: the option `filter`
    #[arg(long, value_name = "EXPR")]
    filter: Option<String>,
    #[command(flatten)]
    select: run::SelectFlags,
    /// The verb to plan
    #[arg(value_name = "VERB")]
    verb: PlanVerb,
    /// The paths the verb would be given; for run, the action's NS.NAME
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
    /// After `--`: for run, the arguments appended to the action's
    /// command line, as `relmap run NS.NAME -- ARGS` appends them; for
    /// the other verbs, more paths
    #[arg(value_name = "ARG", last = true)]
    args: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct HookRunArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Run the checks related to the staged paths, on the working
    /// tree, installing the tools they lack (pre-commit); the default.
    /// The tests they select run too where the map's policy says
    /// hook-tests staged
    #[arg(long, conflicts_with = "no_checks")]
    checks: bool,
    /// Leave out the checks, and the tests, related to the staged
    /// paths (pre-commit)
    #[arg(long)]
    no_checks: bool,
    /// The hook git is running
    #[arg(value_name = "HOOK")]
    hook: hook::Which,
    /// The arguments git passes the hook
    #[arg(value_name = "ARG", trailing_var_arg = true)]
    args: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct HookInstallArgs {
    /// The repository root (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write the scripts to stdout instead; nothing is installed
    #[arg(long)]
    print: bool,
    /// Have pre-commit run the checks related to the staged paths (and
    /// the tests, under the map's hook-tests staged), as it does by
    /// default, and say so in its script
    #[arg(long, conflicts_with = "no_checks")]
    checks: bool,
    /// Have pre-commit leave out the checks, and the tests, related to
    /// the staged paths
    #[arg(long)]
    no_checks: bool,
}

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
struct LockArgs {
    /// Judge every standing lock against its sources and fail when any
    /// must be re-created; writes nothing and reads no git
    #[arg(long, required = true)]
    check: bool,
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per lock
    #[arg(long)]
    json: bool,
    #[command(subcommand)]
    command: Option<LockCommand>,
}

#[derive(Debug, Subcommand)]
enum LockCommand {
    /// Write the locks of the named family periods from their sources,
    /// or re-create every standing lock; a re-run that changes nothing
    /// writes nothing, a period with no documents keeps no lock, and a
    /// year lock replaces its year's month locks
    Regenerate(LockRegenerateArgs),
    /// List the closed periods no lock covers yet, at the configured
    /// granularity, and why every other period is not closed; writes
    /// nothing; reads git
    Suggest(LockSuggestArgs),
}

#[derive(Debug, clap::Args)]
struct LockRegenerateArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Re-create every lock that stands, instead of naming them
    #[arg(long, conflicts_with = "targets")]
    all: bool,
    /// The family periods to lock, as `changes/2026/09` or
    /// `changes/2026`
    #[arg(value_name = "FAMILY/PERIOD", required_unless_present = "all")]
    targets: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct LockSuggestArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per period
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ExportArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The directory the files are written to
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// A target to write: ndjson, index (with the ndjson it indexes),
    /// metadata, markdown, graph or delivery; repeat or separate with
    /// commas. With none, the four changelog targets are written
    #[arg(long = "target", value_name = "TARGET")]
    targets: Vec<String>,
    /// Keep the changes no release includes yet (ndjson and index)
    #[arg(long)]
    include_pending: bool,
    /// The state of the build the export is embedded in: the output of
    /// relmap version --json
    #[arg(long, value_name = "FILE")]
    state: Option<PathBuf>,
    /// Keep only the records that reach this component (ndjson, index
    /// and markdown); repeatable. With no --state, one component also names
    /// the build whose state is computed, without git
    #[arg(long = "component", value_name = "COMPONENT")]
    components: Vec<String>,
    /// With --component, keep only changes that touch a named component
    /// themselves, not through a dependency (ndjson, index and markdown)
    #[arg(long)]
    direct_only: bool,
    /// The branch the export is built on; never detected. A preview
    /// release cut on it can be the current release of its line
    #[arg(long, value_name = "BRANCH")]
    branch: Option<String>,
    /// Also write each release CHANGELOG.md keeps to
    /// changelog/<line>/<version>.md, in full (markdown)
    #[arg(long)]
    tree: bool,
}

#[derive(Debug, clap::Args)]
struct DecideArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The branch CD builds; it selects the channels by their branch
    #[arg(long, value_name = "BRANCH")]
    branch: String,
    /// The remote whose tags say what is published: a configured remote
    /// or a URL
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    remote: String,
    /// A commit, HEAD or an ancestor of it, where an earlier run
    /// already checked coverage: only the commits after it are walked
    #[arg(long, value_name = "COMMIT")]
    assume_covered: Option<String>,
    /// Decide as the pipeline would once this branch or commit is merged
    /// into --branch: merge it in a scratch worktree, decide there and
    /// add the release plan (which releases publish, which wait)
    #[arg(long, value_name = "REF")]
    as_if_merged: Option<String>,
    /// After the decisions, the release plan as the pipeline's plan step
    /// would make it at HEAD: which releases publish, and which wait,
    /// with why and the way out
    #[arg(long)]
    explain: bool,
    /// With --as-if-merged or --explain: a commit that has a green run of
    /// the gating workflow, so a release built from it is not held;
    /// repeatable (GitHub is not asked)
    #[arg(long, value_name = "COMMIT")]
    green: Vec<String>,
    /// Write one JSON document instead of one line per decision
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Subcommand)]
enum ReleaseCommand {
    /// Run what the release workflow's plan job would find, before a
    /// merge: doctor, vet, map --check, check .github and decide
    /// --explain (or --as-if-merged); the worst exit is the answer
    Preflight(PreflightArgs),
    /// Prepare a release in one step: draft records for uncovered
    /// commits (with --base), write each line's next release record,
    /// derive the per-version files, write the version files, then
    /// vet and check them
    Prepare(PrepareArgs),
    /// Give the repository the caller workflow that runs relmap's
    /// reusable release workflow, unless one calls it, and the map
    /// entries it needs (.github/ tracked, the workflow lint tasks
    /// enabled), then derive the version files and run doctor
    Init(InitArgs),
    /// Build, pack and version-check the files of a planned release that
    /// this runner's platform builds, into RELEASE_DIR (the release
    /// workflow's built-in release-build, core.release-build)
    Build(BuildArgs),
}

#[derive(Debug, clap::Args)]
struct BuildArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Where the files are written (default: RELEASE_DIR)
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    /// Build this line's release only; repeatable (default: the one
    /// RELEASE_DECISION holds, else every release decide plans)
    #[arg(long = "line", value_name = "LINE")]
    lines: Vec<String>,
    /// Without RELEASE_DECISION, the branch decide plans the releases of
    #[arg(long, value_name = "BRANCH", default_value = "main")]
    branch: String,
    /// Build the files of this target triple; repeatable (default: the
    /// targets of this runner's system and architecture, and on an arm64
    /// Mac the x86_64 macOS one)
    #[arg(long = "target", value_name = "TRIPLE")]
    targets: Vec<String>,
    /// The build action of the release's components (default: the one
    /// kind=build action of the map that builds each)
    #[arg(long, value_name = "ACTION")]
    build: Option<String>,
}

#[derive(Debug, clap::Args)]
struct InitArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The run action that builds a release's files, set as the
    /// caller's release-build input
    #[arg(long, value_name = "ACTION")]
    build: Option<String>,
    /// Write the workflow, the map entries and the derived files;
    /// without it, show what it would write
    #[arg(long)]
    write: bool,
}

#[derive(Debug, clap::Args)]
struct PrepareArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Draft records for the commits of BASE..HEAD no record covers
    #[arg(long, value_name = "REF")]
    base: Option<String>,
    /// With --base, draft records that name no commit
    #[arg(long, requires = "base")]
    no_commits: bool,
    /// Release this line only; repeatable (default: every line whose
    /// changes wait)
    #[arg(long = "line", value_name = "LINE")]
    lines: Vec<String>,
    /// The channel to release on, for a line with several
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// The summary of every release record written
    #[arg(long, value_name = "TEXT")]
    summary: Option<String>,
    /// The paragraph of every release record written
    #[arg(long, value_name = "TEXT")]
    paragraph: Option<String>,
    /// The YYYY/MM/DD date directory of the release records
    #[arg(long, value_name = "DATE")]
    date: Option<String>,
    /// Write the drafts, the records, the derived files and the version
    /// files; without it each step only shows what it would write
    #[arg(long)]
    write: bool,
}

#[derive(Debug, clap::Args)]
struct PreflightArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The branch CD builds
    #[arg(long, value_name = "BRANCH")]
    branch: String,
    /// The remote whose tags say what is published
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    remote: String,
    /// Decide as the pipeline would once this branch or commit is merged
    /// into --branch, in place of HEAD as it stands
    #[arg(long, value_name = "REF")]
    as_if_merged: Option<String>,
    /// A commit that has a green run of the gating workflow; repeatable
    #[arg(long, value_name = "COMMIT")]
    green: Vec<String>,
    /// Also build each planned release that ships files with this run
    /// action, as the release workflow's build job does, publishing
    /// nothing
    #[arg(long, value_name = "ACTION")]
    build: Option<String>,
    /// Where the builds write their files (default: a directory under
    /// the system's temporary directory)
    #[arg(long, value_name = "DIR", requires = "build")]
    build_dir: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
struct DoctorArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
struct PublishArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The branch whose releases are published (default: the branch
    /// checked out); HEAD must be its tip on the remote
    #[arg(long, value_name = "BRANCH")]
    branch: Option<String>,
    /// The remote the tags are read from and pushed to
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    remote: String,
    /// Passed to check and test, as the workflow passes the platforms
    /// its host cannot run
    #[arg(long, value_name = "PLATFORMS")]
    allow_skip: Option<String>,
    /// Also run the actions that carry this label in check and test;
    /// repeatable, or comma-separated
    #[arg(long, value_name = "LABEL", value_delimiter = ',')]
    with: Vec<String>,
    /// Gate and decide, and say what would be minted; mint nothing
    #[arg(long)]
    dry_run: bool,
    /// Write one JSON document instead of one line per tag
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ExplainArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Only this channel's decision of the line
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// The branch CD builds; required to explain a line's decisions
    #[arg(long, value_name = "BRANCH")]
    branch: Option<String>,
    /// The remote whose tags say what is published: a configured remote
    /// or a URL
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    remote: String,
    /// A commit, HEAD or an ancestor of it, where an earlier run
    /// already checked coverage, as decide takes it
    #[arg(long, value_name = "COMMIT")]
    assume_covered: Option<String>,
    /// Write one JSON document instead of one line per fact
    #[arg(long)]
    json: bool,
    /// A line; or, with a version, a component by key or path
    #[arg(value_name = "LINE|COMPONENT")]
    target: String,
    /// The version whose file to explain
    #[arg(value_name = "VERSION")]
    version: Option<String>,
}

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct MapArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write nothing; fail naming every file that differs from what
    /// the changelog derives, is missing, or is no longer derived
    #[arg(long)]
    check: bool,
    #[command(subcommand)]
    command: Option<MapCommand>,
}

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct FilesArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write nothing; fail naming every owned file in effect that is
    /// missing or not what the map declares
    #[arg(long)]
    check: bool,
    /// Print what writing would change, as a unified diff, and write
    /// nothing; fail as --check does when a file differs
    #[arg(long)]
    diff: bool,
    /// Write a file that differs although the map has not adopted it,
    /// and one git shows modified and unstaged
    #[arg(long)]
    force: bool,
    /// Remove each file written per unit whose unit no longer exists,
    /// where git tracks it unmodified
    #[arg(long)]
    prune: bool,
    /// The owned files to write, by path from the current directory or
    /// by NS.NAME (default: every one)
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
    #[command(subcommand)]
    command: Option<FilesCommand>,
}

#[derive(Debug, Subcommand)]
enum FilesCommand {
    /// Print the configure block and the adopt line that make the map
    /// render an existing file as it is; for line-based files, the lines
    /// the rendering lacks and the rendered lines the file lacks
    Adopt(FilesAdoptArgs),
    /// Show where an owned file comes from: each layer's operations, the
    /// placeholders' values, the action it configures, and how it stands
    Explain(FilesExplainArgs),
}

#[derive(Debug, clap::Args)]
struct FilesAdoptArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Add the block to this map document instead of printing it
    #[arg(long, value_name = "FILE")]
    write: Option<PathBuf>,
    /// The file to adopt, by path or by NS.NAME
    #[arg(value_name = "PATH")]
    path: String,
}

#[derive(Debug, clap::Args)]
struct FilesExplainArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The file to explain, by path or by NS.NAME
    #[arg(value_name = "PATH")]
    path: String,
}

#[derive(Debug, Subcommand)]
enum MapCommand {
    /// Draft the area lines of the map from one walk of the whole
    /// repository: each top-level directory holding a classified file
    /// or a marker, and the root files; writes nothing
    Suggest(MapSuggestArgs),
}

#[derive(Debug, clap::Args)]
struct MapSuggestArgs {
    /// The repository root holding map/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Draft nothing; fail naming every classified file and marker
    /// that lies outside every area the map declares
    #[arg(long)]
    check: bool,
}

#[derive(Debug, Subcommand)]
enum RefsCommand {
    /// Resolve every ref and report the ones that do not, each with the
    /// `relmap rewrites add` command that writes its correction, and
    /// every change record filed under another directory than its
    /// commits date it; reads git
    Check(CheckArgs),
}

#[derive(Debug, Subcommand)]
enum ChangesCommand {
    /// Propose a change record per distinct unit set the uncovered
    /// commits of BASE..HEAD change: commits, units as touches, date
    /// directory and an empty summary; it vets once edited; reads git
    Draft(ChangesDraftArgs),
    /// List every change record filed under another directory than the
    /// UTC day of the newest commit it names, with where it belongs;
    /// with --write, move them and re-create the standing locks of the
    /// periods they moved between; reads git
    Place(ChangesPlaceArgs),
    /// Write the next open release record of each line whose changes
    /// wait: the version its largest bump gives, including every change
    /// the line needs and no release of it carries; summary and
    /// paragraph empty unless given
    Release(ChangesReleaseArgs),
    /// Drop the commit lines of change records whose pull request
    /// merge accounts for them, besides only commits coverage exempts;
    /// --write refuses unless coverage, identities and decide stay the
    /// same; reads git
    Derive(ChangesDeriveArgs),
    /// Seal the open release records HEAD committed at HEAD, refusing a
    /// dirty changelog/, a record another commit wrote and one that
    /// leaves a change its line needs unaccounted; --no-commit writes a
    /// bare `sealed`; reads git
    Seal(ChangesSealArgs),
}

#[derive(Debug, clap::Args)]
struct ChangesReleaseArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write records for this line only; repeat for several (default:
    /// every line)
    #[arg(long = "line", value_name = "LINE")]
    lines: Vec<String>,
    /// The channel to release on, for a line with several channels
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// The summary of every record written
    #[arg(long, value_name = "TEXT")]
    summary: Option<String>,
    /// The paragraph of every record written
    #[arg(long, value_name = "TEXT")]
    paragraph: Option<String>,
    /// The YYYY/MM/DD date directory (default: today, UTC)
    #[arg(long, value_name = "DATE")]
    date: Option<String>,
    /// Write each record; a path that exists is refused and nothing is
    /// written. With --summary and --paragraph the version files are
    /// regenerated too
    #[arg(long)]
    write: bool,
    /// Write one JSON document instead of the records as text
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ChangesSealArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Seal each record; without it, list what would be sealed
    #[arg(long)]
    write: bool,
    /// Write a bare `sealed` that names no commit, so the record may be
    /// sealed before it is committed, in the same commit: relmap takes
    /// the commit that wrote the seal on the first-parent history
    #[arg(long)]
    no_commit: bool,
    /// Write one JSON document instead of one line per record
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ChangesDeriveArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Only the change records at or under these paths (default: every
    /// change record)
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Drop the commit lines and regenerate the version files; nothing
    /// is written when coverage, an identity or decide would differ.
    /// Without it, list what would be migrated and what is skipped
    #[arg(long)]
    write: bool,
    /// The branch decide is compared on
    #[arg(long, value_name = "BRANCH", default_value = "main")]
    branch: String,
    /// The remote whose tags decide is compared with (default: the
    /// repository's own tags)
    #[arg(long, value_name = "REMOTE", default_value = ".")]
    remote: String,
    /// Write one JSON document instead of one line per record
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ChangesDraftArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Draft for the commits of REF..HEAD: those no merge base of HEAD
    /// and REF reaches
    #[arg(long, value_name = "REF")]
    base: String,
    /// Write each draft to its path, creating its date directory; a
    /// path that exists is refused and nothing is written
    #[arg(long)]
    write: bool,
    /// Write one JSON document instead of the drafts as text
    #[arg(long)]
    json: bool,
    /// Name no commit in the drafts: each record takes the commits of
    /// the pull request that adds it
    #[arg(long)]
    no_commits: bool,
}

#[derive(Debug, clap::Args)]
struct ChangesPlaceArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Move each misfiled record to its date directory, remove a date
    /// directory the move emptied, and re-create the standing locks
    /// whose sources moved; stages and commits nothing
    #[arg(long)]
    write: bool,
    /// Write one JSON document instead of one line per record
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Subcommand)]
enum RewritesCommand {
    /// Write the rewrite record NAME under changelog/rewrites/, filed by
    /// its newest replacing commit: replace pairs, or a fallback for every
    /// unresolved ref of the named changes; reads git
    Add(RewritesAddArgs),
}

#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("mode").required(true).args(["replace", "fallback"])))]
struct RewritesAddArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// A replaced commit, by its full hash, and the commit that
    /// replaces it; repeat or list several. Writes a manual record
    #[arg(long, value_name = "OLD=NEW", num_args = 1.., conflicts_with_all = ["fallback", "changes"])]
    replace: Vec<String>,
    /// The commit every unresolved ref of the --changes re-points to.
    /// Writes a fallback record
    #[arg(long, value_name = "NEW", requires = "changes")]
    fallback: Option<String>,
    /// The change slugs or slug patterns (`*` for any run of
    /// characters) the fallback covers
    #[arg(long, value_name = "PATTERN", num_args = 1.., requires = "fallback")]
    changes: Vec<String>,
    /// The committer timestamp (YYYY-MM-DDTHH:MM:SSZ) of a replaced
    /// commit the repository no longer holds, which git cannot date
    #[arg(long, value_name = "HASH=TIMESTAMP", num_args = 1..)]
    committed: Vec<String>,
    /// The record's reason (default: one naming this verb)
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// The record's slug, which names its file
    #[arg(value_name = "NAME")]
    name: String,
}

#[derive(Debug, Subcommand)]
enum ListCommand {
    /// Every part, with each component that contains it
    Parts(RootArgs),
    /// Every component, with the kinds placed at it
    Components(RootArgs),
    /// Every built-in profile, and why it is in effect
    Profiles(RootArgs),
    /// Every unit selector the map writes, with the components it picks
    Selectors(RootArgs),
    /// Every dependency edge, with its kind and each source stating it
    Edges(RootArgs),
    /// Every file or directory an area matches, with its role and the
    /// files read under it
    Areas(RootArgs),
    /// Every unit of the index, with its kinds, identifier, workspaces
    /// and tags
    Units(RootArgs),
    /// Every action the map and its libraries declare, with its kind,
    /// whether it is in effect, its tool, and the layers that
    /// configure it
    Actions(RootArgs),
    /// Every tool the map and its libraries declare, with how it is
    /// provided, the directories it creates, the layers that
    /// configure it, how many hints it declares, and whether the map
    /// needs it outside its runs
    Tools(RootArgs),
    /// Every repository the map says this one needs, and its checkout
    /// here: present, other (another origin), absent, or unchecked (none
    /// declared; nothing is fetched). Exit 1 when a required one is
    /// absent or other; reads git
    Repositories(RepositoriesArgs),
    /// Every secret name the map binds or an action receives, with
    /// where it is looked for, in order, and the actions that receive
    /// it; runs no source and reads no value
    Secrets(SecretsArgs),
    /// Every suite of the test layer, with the action it binds, how its
    /// cases are found, what its engine can be told to run, its roots,
    /// the providers it requires and its whole-suite policy
    Suites(RootArgs),
    /// Every provider of the test layer, with its kind, what it needs,
    /// its claims, its state scopes and its inputs
    Providers(RootArgs),
    /// Every case relmap knows without running anything: the cases a
    /// suite's static enumerator finds, each with where it is defined
    /// and what it depends on; a suite only its engine can list is
    /// named as not discovered
    Cases(CasesArgs),
    /// What each named path selects in the index: its files, the
    /// directories holding them, their units and workspaces, and the
    /// inputs they are part of
    Targets(TargetsArgs),
    /// Every document the changelog index holds, with its family, date
    /// directory and identity, then each family's count
    Changelog(RootArgs),
    /// Every line's release records, newest first: by date directory,
    /// then by version within a day; with each record's date, channel
    /// and seal
    Releases(RootArgs),
    /// Every commit ref the changelog writes, followed through the
    /// rewrite records and resolved in the repository's git history,
    /// with the committer dates the records store; reads git
    Refs(RootArgs),
}

#[derive(Debug, clap::Args)]
struct ReachArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The impact the change has where it is made
    #[arg(long, value_name = "IMPACT", default_value = "public")]
    impact: String,
    /// Write one JSON document instead of one line per entry
    #[arg(long)]
    json: bool,
    /// Files, components, or inputs (`input:<name>`) the change touches
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct AffectedArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// A path the hypothetical change touches; repeat for several
    #[arg(long = "path", value_name = "PATH", conflicts_with = "change")]
    paths: Vec<String>,
    /// The change's impact (default: the declared change's, else the
    /// configuration's default)
    #[arg(long, value_name = "IMPACT")]
    impact: Option<String>,
    /// The change's category (default: the declared change's, else the
    /// configuration's default)
    #[arg(long, value_name = "CATEGORY")]
    category: Option<String>,
    /// A change declared under changelog/changes/, by id
    #[arg(value_name = "CHANGE", required_unless_present = "paths")]
    change: Option<String>,
}

#[derive(Debug, clap::Args)]
struct FingerprintArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line
    #[arg(long)]
    json: bool,
    /// The component, by path
    #[arg(value_name = "COMPONENT")]
    component: String,
}

#[derive(Debug, clap::Args)]
struct BuiltArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Judge against the line's current release on this channel
    /// (default: its current release over every channel)
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// Write one JSON document instead of one line per line
    #[arg(long)]
    json: bool,
    /// Judge the digests only: a changed build that no pending change
    /// reaches is not RELMAP-REL007
    #[arg(long)]
    no_reach: bool,
    /// The lines, by name (default: every line that declares a
    /// fingerprint)
    #[arg(value_name = "LINE")]
    lines: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct ConfigArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per value
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct LatestArgs {
    /// The repository root holding changelog/ and map/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// A channel the walk stops at the line's first record of
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// Write one JSON document instead of one line per row
    #[arg(long)]
    json: bool,
    /// A release line; every line the map declares with a release
    /// record when none is named
    #[arg(value_name = "LINE")]
    line: Option<String>,
}

#[derive(Debug, clap::Args)]
struct PendingArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Only the changes the walk of which reaches this line
    #[arg(long, value_name = "LINE")]
    line: Option<String>,
    /// Only releases of this channel include a change
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// Write one JSON document instead of one line per change
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct VersionsArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write the changelog's version into each version file that
    /// disagrees, its formatting and comments kept, and into the
    /// Cargo.lock entries of the packages a Cargo manifest's version
    /// governs
    #[arg(long, conflicts_with = "plan")]
    write: bool,
    /// Show what --write would write were VERSION the line's latest
    /// release, and write nothing; repeatable (release prepare's dry run
    /// names the releases it would write)
    #[arg(long, value_name = "LINE=VERSION", value_parser = line_version)]
    plan: Vec<(String, String)>,
}

/// A `LINE=VERSION` pair.
fn line_version(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((line, version)) if !line.is_empty() && !version.is_empty() => {
            Ok((line.to_owned(), version.to_owned()))
        }
        _ => Err(format!("{text} is no LINE=VERSION")),
    }
}

#[derive(Debug, clap::Args)]
struct VersionArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The channel the build targets (default: the line's only channel,
    /// else stable when the line releases on it)
    #[arg(long, value_name = "CHANNEL")]
    channel: Option<String>,
    /// Write one JSON document instead of the version
    #[arg(long)]
    json: bool,
    /// Present this device's builds of the component as dirty until a
    /// newly declared change needs its release
    #[arg(long)]
    force: bool,
    /// The component, by path
    #[arg(value_name = "COMPONENT")]
    component: String,
}

#[derive(Debug, clap::Args)]
struct CoverageArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per fact
    #[arg(long)]
    json: bool,
    /// Judge only the commits of REF..HEAD: those no merge base of
    /// HEAD and REF reaches
    #[arg(long, value_name = "REF")]
    base: Option<String>,
}

#[derive(Debug, clap::Args)]
struct CheckArgs {
    /// The repository root holding changelog/ (default: the current
    /// directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per ref
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ClassifyArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Paths relative to the root
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct IdentityArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per entry
    #[arg(long)]
    json: bool,
    /// Component or part paths, as `relmap list` prints them
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, Subcommand)]
enum LibraryCommand {
    /// Compare the built-in library with a directory holding its source
    /// (the profiles/ and schemas/ trees); any difference fails
    Check {
        /// The directory to compare with
        #[arg(value_name = "DIR")]
        dir: PathBuf,
    },
}

#[derive(Debug, clap::Args)]
struct TargetsArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Files or directories, relative to the root
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct CasesArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The suites to list, by NS.NAME (default: every suite)
    #[arg(value_name = "NS.SUITE")]
    suites: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct RootArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
struct SecretsArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document, with each source's arguments, instead
    /// of one line per name
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct RepositoriesArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per repository
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Subcommand)]
enum VetCommand {
    /// Validate every document under map/
    Map(VetMapArgs),
    /// Validate every document under changelog/; named files are checked
    /// as part of the whole set, so link and duplicate checks always run
    Changelog(VetArgs),
}

#[derive(Debug, clap::Args)]
struct VetMapArgs {
    #[command(flatten)]
    vet: VetArgs,
    /// Also run each action's claim probe, which asks the tool what it
    /// would touch, and compare that with what its declared claims keep
    #[arg(long)]
    probe: bool,
}

#[derive(Debug, clap::Args)]
struct VetArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Documents of the family to name; the whole family is still read
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,
}

/// Run a parsed command line.
/// Take over SIGINT, SIGTERM and SIGHUP for the run verbs: while a run
/// is under way a signal ends it in order, with a record; at any other
/// time it ends the process as it always did. Call it first in `main`.
pub fn install_signals() {
    run_exec::signals::install();
}

/// Whether a command reads the changelog index, the one thing `--jobs`
/// and `--trace` steer.
fn indexes(command: &Command) -> bool {
    match command {
        Command::Vet(_)
        | Command::Refs(_)
        | Command::Changes(_)
        | Command::Rewrites(_)
        | Command::Affected(_)
        | Command::Fingerprint(_)
        | Command::Built(_)
        | Command::Pending(_)
        | Command::Versions(_)
        | Command::Version(_)
        | Command::Coverage(_)
        | Command::Decide(_)
        | Command::Publish(_)
        | Command::Deploy(_)
        | Command::Explain(_)
        | Command::Export(_) => true,
        Command::List(list) => matches!(
            list,
            ListCommand::Changelog(_) | ListCommand::Releases(_) | ListCommand::Refs(_)
        ),
        Command::Map(args) => !matches!(args.command, Some(MapCommand::Suggest(_))),
        Command::Hook(hook) => matches!(hook, HookCommand::Run(_)),
        Command::Lock(args) => matches!(args.command, Some(LockCommand::Suggest(_))),
        _ => false,
    }
}

/// The verb of the command line `args`, and whether it only reads: it
/// runs no action and writes nothing tracked. A line clap refuses
/// (`--help` and `--version` too) only says so, and reads.
pub(crate) fn verb_reads(args: &[std::ffi::OsString]) -> (String, bool) {
    let line = std::iter::once(std::ffi::OsString::from("relmap")).chain(args.iter().cloned());
    let Ok(matches) = roots::command().try_get_matches_from(line) else {
        return ("relmap".to_owned(), true);
    };
    let mut words: Vec<&str> = Vec::new();
    let mut at = &matches;
    while let Some((word, below)) = at.subcommand() {
        words.push(word);
        at = below;
    }
    let reads = matches!(
        words.as_slice(),
        [
            "vet" | "list" | "classify" | "identity" | "reach" | "affected" | "fingerprint",
            ..
        ] | [
            "config" | "latest" | "pending" | "versions" | "version" | "coverage",
            ..
        ] | ["decide" | "explain" | "plan", ..]
            | ["refs", "check"]
            | ["commit", "check" | "policy"]
            | ["tools", "list" | "doctor"]
    );
    (words.join(" "), reads)
}

/// Run the command line `args`, the program's name first: in this
/// process when it names at most one root, else once per root, each in
/// a process of its own (`--root` repeated, `--roots PATTERN`).
pub fn run_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Exit {
    roots::dispatch(args.into_iter().collect())
}

/// Whether `--jobs` or `--trace` is written before a verb that never
/// indexes the changelog, which `run` refuses before anything else.
pub(crate) fn misplaced_steering(cli: &Cli) -> bool {
    (cli.jobs.is_some() || cli.trace) && !indexes(&cli.command)
}

pub fn run(cli: Cli) -> Exit {
    if (cli.jobs.is_some() || cli.trace) && !indexes(&cli.command) {
        let flag = if cli.jobs.is_some() {
            "--jobs"
        } else {
            "--trace"
        };
        eprintln!(
            "relmap: {flag} steers the changelog index, which this verb never runs; it applies to vet, list changelog, list releases, list refs, refs, changes, rewrites, affected, fingerprint, pending, versions, version, coverage, map, decide, explain, export, lock suggest and hook run"
        );
        return Exit::Usage;
    }
    let indexing = Indexing {
        jobs: cli.jobs.map_or_else(
            || std::thread::available_parallelism().map_or(1, usize::from),
            usize::from,
        ),
        trace: cli.trace,
    };
    if let Some((root, families)) = session_of(&cli.command) {
        let session = session::Session::new(root, &indexing, families);
        let exit = decide_verb(cli.command, &session);
        session.trace();
        return exit;
    }
    match cli.command {
        Command::Map(MapArgs {
            command: Some(MapCommand::Suggest(args)),
            ..
        }) => {
            if args.check {
                areas::check(args.root)
            } else {
                areas::suggest(args.root)
            }
        }
        Command::List(ListCommand::Cases(args)) => test_layer::list_cases(args.root, &args.suites),
        Command::Files(FilesArgs {
            command: Some(FilesCommand::Adopt(args)),
            ..
        }) => files::adopt(args.root, &args.path, args.write),
        Command::Files(FilesArgs {
            command: Some(FilesCommand::Explain(args)),
            ..
        }) => files::explain(args.root, &args.path),
        Command::Files(args) => files::run(files::Args {
            root: args.root,
            paths: args.paths,
            check: args.check,
            diff: args.diff,
            force: args.force,
            prune: args.prune,
        }),
        Command::Doctor(args) => doctor::run(doctor::Args { root: args.root }),
        Command::Release(ReleaseCommand::Preflight(args)) => preflight::run(preflight::Args {
            root: args.root,
            branch: args.branch,
            remote: args.remote,
            as_if_merged: args.as_if_merged,
            green: args.green,
            build: args.build,
            build_dir: args.build_dir,
        }),
        Command::Release(ReleaseCommand::Init(args)) => release_init::run(release_init::Args {
            root: args.root,
            build: args.build,
            write: args.write,
        }),
        Command::Release(ReleaseCommand::Build(args)) => release_build::run(release_build::Args {
            root: args.root,
            out: args.out,
            lines: args.lines,
            branch: args.branch,
            targets: args.targets,
            build: args.build,
        }),
        Command::Release(ReleaseCommand::Prepare(args)) => {
            preflight::prepare(preflight::PrepareArgs {
                root: args.root,
                base: args.base,
                no_commits: args.no_commits,
                lines: args.lines,
                channel: args.channel,
                summary: args.summary,
                paragraph: args.paragraph,
                date: args.date,
                write: args.write,
            })
        }
        Command::Hook(HookCommand::Run(args)) => {
            hook::run(args.hook, args.root, args.args, !args.no_checks, &indexing)
        }
        Command::Hook(HookCommand::Install(args)) => {
            let duty = match (args.checks, args.no_checks) {
                (true, _) => hook::ChecksDuty::Asked,
                (_, true) => hook::ChecksDuty::Off,
                _ => hook::ChecksDuty::Default,
            };
            hook::install(args.root, args.print, duty)
        }
        Command::Commit(CommitCommand::Check(args)) => commit::check(
            args.root,
            args.message,
            args.author,
            args.committer,
            args.json,
        ),
        Command::Commit(CommitCommand::Policy(args)) => commit::policy(args.root, args.json),
        Command::Check(args) => run::check(
            &args.flags,
            run::Request {
                verb: run::Verb::Check,
                paths: args.paths,
                action: None,
                extra: Vec::new(),
                widen: false,
                work: false,
                suites: run::SuiteFlags::default(),
            },
            args.strict_tests,
        ),
        Command::Fix(args) => run::run(
            &args.flags,
            run::Request {
                verb: run::Verb::Fix,
                paths: args.paths,
                action: None,
                extra: Vec::new(),
                widen: args.widen,
                work: false,
                suites: run::SuiteFlags::default(),
            },
        ),
        Command::Test(args) if args.work.is_some() && args.suites.select.any() => {
            work_filter_refusal()
        }
        Command::Test(args) if args.work.is_some() && args.filter.is_some() => {
            work_test_filter_refusal()
        }
        Command::Test(mut args) => {
            if let Err(exit) = filter_option(&mut args.flags, args.filter.take()) {
                return exit;
            }
            let (paths, work) = match run::work_arguments(args.flags.json, args.work, args.paths) {
                Ok(request) => request,
                Err(exit) => return exit,
            };
            run::run(
                &args.flags,
                run::Request {
                    verb: run::Verb::Test,
                    paths,
                    action: None,
                    extra: Vec::new(),
                    widen: false,
                    work,
                    suites: args.suites,
                },
            )
        }
        Command::Discover(args) => run::discover(&args.flags, &args.suites),
        Command::Install(args) => run::run(
            &args.flags,
            run::Request {
                verb: run::Verb::Install,
                paths: args.paths,
                action: None,
                extra: Vec::new(),
                widen: false,
                work: false,
                suites: run::SuiteFlags::default(),
            },
        ),
        Command::Run(args) => run::run(
            &args.flags,
            run::Request {
                verb: run::Verb::Run,
                paths: Vec::new(),
                action: Some(args.action),
                extra: args.args,
                widen: false,
                work: false,
                suites: run::SuiteFlags::default(),
            },
        ),
        Command::Plan(args) => {
            let verb = match args.verb {
                PlanVerb::Check => run::Verb::Check,
                PlanVerb::Fix => run::Verb::Fix,
                PlanVerb::Test => run::Verb::Test,
                PlanVerb::Install => run::Verb::Install,
                PlanVerb::Run => run::Verb::Run,
            };
            if args.work.is_some() && verb != run::Verb::Test {
                eprintln!("relmap: plan --work plans test only: relmap plan test --work ARG…");
                return Exit::Usage;
            }
            if args.select.any() && verb != run::Verb::Test {
                eprintln!(
                    "relmap: cases, suites and changes are selected for test only: relmap plan test …"
                );
                return Exit::Usage;
            }
            if args.select.any() && args.work.is_some() {
                return work_filter_refusal();
            }
            if args.filter.is_some() && verb != run::Verb::Test {
                eprintln!("relmap: --filter selects tests: relmap plan test --filter EXPR …");
                return Exit::Usage;
            }
            if args.filter.is_some() && args.work.is_some() {
                return work_test_filter_refusal();
            }
            let mut args = args;
            if let Err(exit) = filter_option(&mut args.flags, args.filter.take()) {
                return exit;
            }
            // What follows `--` is the action's for run, as `relmap run`
            // takes it; for the other verbs, paths, as they take them.
            let mut given = args.paths;
            let extra = if verb == run::Verb::Run {
                args.args
            } else {
                given.extend(args.args);
                Vec::new()
            };
            let (mut paths, work) = match run::work_arguments(args.flags.json, args.work, given) {
                Ok(request) => request,
                Err(exit) => return exit,
            };
            let action = if verb == run::Verb::Run {
                if paths.is_empty() {
                    eprintln!("relmap: plan run takes the action to run, by its NS.NAME");
                    return Exit::Usage;
                }
                Some(paths.remove(0))
            } else {
                None
            };
            run::plan(
                &args.flags,
                run::Request {
                    verb,
                    paths,
                    action,
                    extra,
                    widen: args.widen,
                    work,
                    suites: run::SuiteFlags {
                        select: args.select,
                        ..run::SuiteFlags::default()
                    },
                },
                args.batch,
                args.explain,
            )
        }
        Command::Env(args) => run::env(args),
        Command::Tools(command) => run::tools_command(command),
        Command::Store(command) => run::store(command),
        Command::Sources(command) => sources::run(command),
        Command::Lock(LockArgs {
            command: Some(LockCommand::Regenerate(args)),
            ..
        }) => lock::regenerate(lock::RegenerateArgs {
            root: args.root,
            all: args.all,
            targets: args.targets,
        }),
        Command::Lock(args) => lock::check(args.root, args.json),
        Command::Library(LibraryCommand::Check { dir }) => library::check(&dir),
        _ => unreachable!("every deciding verb runs over its session"),
    }
}

/// The root and the changelog families of a verb that decides from the
/// map and the changelog, which runs over one loaded session; `None`
/// for any other verb.
fn session_of(command: &Command) -> Option<(Option<PathBuf>, Families)> {
    let all = Families::All;
    let without = Families::WithoutRewrites;
    Some(match command {
        Command::Vet(VetCommand::Map(args)) => (args.vet.root.clone(), all),
        Command::Vet(VetCommand::Changelog(args)) => (args.root.clone(), all),
        Command::List(list) => match list {
            ListCommand::Cases(_) => return None,
            ListCommand::Targets(args) => (args.root.clone(), all),
            ListCommand::Repositories(args) => (args.root.clone(), all),
            ListCommand::Secrets(args) => (args.root.clone(), all),
            ListCommand::Changelog(args)
            | ListCommand::Releases(args)
            | ListCommand::Refs(args)
            | ListCommand::Parts(args)
            | ListCommand::Components(args)
            | ListCommand::Profiles(args)
            | ListCommand::Selectors(args)
            | ListCommand::Edges(args)
            | ListCommand::Areas(args)
            | ListCommand::Units(args)
            | ListCommand::Actions(args)
            | ListCommand::Tools(args)
            | ListCommand::Suites(args)
            | ListCommand::Providers(args) => (args.root.clone(), all),
        },
        Command::Refs(RefsCommand::Check(args)) => (args.root.clone(), all),
        Command::Changes(ChangesCommand::Draft(args)) => (args.root.clone(), all),
        Command::Changes(ChangesCommand::Place(args)) => (args.root.clone(), all),
        Command::Changes(ChangesCommand::Derive(args)) => (args.root.clone(), all),
        Command::Changes(ChangesCommand::Release(args)) => (args.root.clone(), all),
        Command::Changes(ChangesCommand::Seal(args)) => (args.root.clone(), all),
        Command::Rewrites(RewritesCommand::Add(args)) => (args.root.clone(), all),
        Command::Classify(args) => (args.root.clone(), all),
        Command::Identity(args) => (args.root.clone(), all),
        Command::Reach(args) => (args.root.clone(), all),
        // These read the declarations alone: rewrite records are never
        // read, so an unreadable one cannot stop them.
        Command::Affected(args) => (args.root.clone(), without),
        Command::Fingerprint(args) => (args.root.clone(), without),
        Command::Built(args) => (args.root.clone(), without),
        Command::Pending(args) => (args.root.clone(), without),
        Command::Versions(args) => (args.root.clone(), without),
        Command::Config(args) => (args.root.clone(), all),
        Command::Latest(args) => (args.root.clone(), all),
        Command::Version(args) => (args.root.clone(), all),
        Command::Coverage(args) => (args.root.clone(), all),
        Command::Map(MapArgs {
            command: Some(MapCommand::Suggest(_)),
            ..
        }) => return None,
        Command::Map(args) => (args.root.clone(), all),
        Command::Decide(args) => (args.root.clone(), all),
        Command::Publish(args) => (args.root.clone(), all),
        Command::Deploy(command) => (
            match command {
                deploy::Command::Plan(args) => args.common.root.clone(),
                deploy::Command::Probe(args) => args.common.root.clone(),
                deploy::Command::Apply(args) => args.common.root.clone(),
            },
            all,
        ),
        Command::Explain(args) => (args.root.clone(), all),
        Command::Export(args) => (args.root.clone(), all),
        Command::Lock(LockArgs {
            command: Some(LockCommand::Suggest(args)),
            ..
        }) => (args.root.clone(), all),
        _ => return None,
    })
}

/// Run a deciding verb over `session`.
fn decide_verb(command: Command, session: &session::Session<'_>) -> Exit {
    match command {
        Command::Vet(VetCommand::Map(args)) => {
            let root = args.vet.root.clone();
            let exit = vet::run(session, Family::Map, &args.vet.files);
            if args.probe && exit == Exit::Clean {
                run::probe(root)
            } else {
                exit
            }
        }
        Command::Vet(VetCommand::Changelog(args)) => {
            vet::run(session, Family::Changelog, &args.files)
        }
        Command::List(ListCommand::Parts(_)) => list::parts(session),
        Command::List(ListCommand::Components(_)) => list::components(session),
        Command::List(ListCommand::Profiles(_)) => list::profiles(session),
        Command::List(ListCommand::Selectors(_)) => list::selectors(session),
        Command::List(ListCommand::Edges(_)) => list::edges(session),
        Command::List(ListCommand::Areas(_)) => list::areas(session),
        Command::List(ListCommand::Units(_)) => list::units(session),
        Command::List(ListCommand::Actions(_)) => list::actions(session),
        Command::List(ListCommand::Tools(_)) => list::tools(session),
        Command::List(ListCommand::Repositories(args)) => repositories::run(session, args.json),
        Command::List(ListCommand::Secrets(args)) => secrets::run(session, args.json),
        Command::List(ListCommand::Suites(_)) => list::suites(session),
        Command::List(ListCommand::Providers(_)) => list::providers(session),
        Command::List(ListCommand::Targets(args)) => list::targets(session, &args.paths),
        Command::List(ListCommand::Changelog(_)) => list::changelog(session),
        Command::List(ListCommand::Releases(_)) => list::releases(session),
        Command::List(ListCommand::Refs(_)) => refs::run(session),
        Command::Refs(RefsCommand::Check(args)) => {
            refs::check(session, refs::CheckArgs { json: args.json })
        }
        Command::Changes(ChangesCommand::Draft(args)) => changes::draft(
            session,
            &changes::DraftArgs {
                base: args.base,
                write: args.write,
                json: args.json,
                no_commits: args.no_commits,
            },
        ),
        Command::Changes(ChangesCommand::Derive(args)) => derive::run(
            session,
            &derive::Args {
                write: args.write,
                json: args.json,
                paths: args.paths,
                branch: args.branch,
                remote: args.remote,
            },
        ),
        Command::Changes(ChangesCommand::Place(args)) => changes::place(
            session,
            &changes::PlaceArgs {
                write: args.write,
                json: args.json,
            },
        ),
        Command::Changes(ChangesCommand::Release(args)) => release_records::release(
            session,
            &release_records::ReleaseArgs {
                lines: args.lines,
                channel: args.channel,
                summary: args.summary,
                paragraph: args.paragraph,
                date: args.date,
                write: args.write,
                json: args.json,
            },
        ),
        Command::Changes(ChangesCommand::Seal(args)) => release_records::seal(
            session,
            &release_records::SealArgs {
                write: args.write,
                no_commit: args.no_commit,
                json: args.json,
            },
        ),
        Command::Rewrites(RewritesCommand::Add(args)) => rewrites::add(
            session,
            &rewrites::AddArgs {
                name: args.name,
                replace: args.replace,
                fallback: args.fallback,
                changes: args.changes,
                committed: args.committed,
                reason: args.reason,
            },
        ),
        Command::Classify(args) => classify::run(session, &args.paths),
        Command::Identity(args) => identity::run(session, args.json, &args.paths),
        Command::Reach(args) => reach::run(session, &args.impact, args.json, &args.paths),
        Command::Affected(args) => affected::run(
            session,
            affected::Args {
                change: args.change,
                paths: args.paths,
                impact: args.impact,
                category: args.category,
            },
        ),
        Command::Fingerprint(args) => fingerprint::run(session, &args.component, args.json),
        Command::Built(args) => built::run(
            session,
            &built::Args {
                lines: args.lines,
                channel: args.channel,
                json: args.json,
                reach: !args.no_reach,
            },
        ),
        Command::Config(args) => config::run(session, args.json),
        Command::Latest(args) => latest::run(
            session,
            latest::Args {
                line: args.line,
                channel: args.channel,
                json: args.json,
            },
        ),
        Command::Pending(args) => pending::run(
            session,
            pending::Args {
                line: args.line,
                channel: args.channel,
                json: args.json,
            },
        ),
        Command::Versions(args) => versions::run(
            session,
            &versions::Args {
                write: args.write,
                plan: args.plan.clone(),
            },
        ),
        Command::Version(args) => version::run(
            session,
            version::Args {
                component: args.component,
                channel: args.channel,
                json: args.json,
                force: args.force,
            },
        ),
        Command::Coverage(args) => coverage::run(
            session,
            coverage::Args {
                json: args.json,
                base: args.base,
            },
        ),
        Command::Map(args) => map::run(session, map::Args { check: args.check }),
        Command::Decide(args) => {
            let decide_args = decide::Args {
                branch: args.branch,
                remote: args.remote,
                assume_covered: args.assume_covered,
                json: args.json,
                explain: args.explain.then(|| args.green.clone()),
            };
            if !args.explain && args.as_if_merged.is_none() && !args.green.is_empty() {
                eprintln!("relmap: --green needs --explain or --as-if-merged");
                return Exit::Usage;
            }
            match args.as_if_merged {
                Some(merged) => as_if_merged::run(session, decide_args, &merged, &args.green),
                None => decide::run(session, decide_args),
            }
        }
        Command::Publish(args) => publish::run(
            session,
            publish::Args {
                branch: args.branch,
                remote: args.remote,
                allow_skip: args.allow_skip,
                with: args.with,
                dry_run: args.dry_run,
                json: args.json,
            },
        ),
        Command::Deploy(command) => deploy::run(session, command),
        Command::Explain(args) => explain::run(
            session,
            explain::Args {
                target: args.target,
                version: args.version,
                channel: args.channel,
                branch: args.branch,
                remote: args.remote,
                assume_covered: args.assume_covered,
                json: args.json,
            },
        ),
        Command::Export(args) => export::run(
            session,
            export::Args {
                out: args.out,
                targets: args.targets,
                include_pending: args.include_pending,
                components: args.components,
                direct_only: args.direct_only,
                state: args.state,
                branch: args.branch,
                tree: args.tree,
            },
        ),
        Command::Lock(LockArgs {
            command: Some(LockCommand::Suggest(args)),
            ..
        }) => suggest::run(session, suggest::Args { json: args.json }),
        _ => unreachable!("session_of names every deciding verb"),
    }
}

/// A work run selects by path only: its cases are those of the
/// directories it names.
/// `--filter EXPR` is the option `filter`; given both ways, the
/// request is refused.
fn filter_option(flags: &mut run::RunFlags, filter: Option<String>) -> Result<(), Exit> {
    let Some(filter) = filter else {
        return Ok(());
    };
    if flags.options.iter().any(|(name, _)| name == "filter") {
        eprintln!("relmap: --filter is the option filter: give it once, as --filter EXPR");
        return Err(Exit::Usage);
    }
    flags.options.push(("filter".to_owned(), Some(filter)));
    Ok(())
}

/// `--filter` with `--work`: a work run selects its tests by the work
/// tests' own names.
fn work_test_filter_refusal() -> Exit {
    eprintln!(
        "{}",
        diagnostics::render(
            diagnostics::Level::Error,
            &diagnostics::WORK_FILTER_UNSUPPORTED,
            "--filter does not go with --work: a work run runs exactly the tests its work files name",
            "the request",
            None,
        )
    );
    Exit::Usage
}

fn work_filter_refusal() -> Exit {
    eprintln!(
        "{}",
        diagnostics::render(
            diagnostics::Level::Error,
            &diagnostics::WORK_FILTER_UNSUPPORTED,
            "--work runs the work tests under its paths and nothing else: it takes no --case, --suite, --tag, --covers, --exclude, --changed or --paths-from",
            "the request",
            None,
        )
    );
    Exit::Usage
}
