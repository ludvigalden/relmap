//! Run declarations as plain data, independent of how they were written.
//! Every [`Ref`] is the full `NS.NAME`, `NS` naming the declaring
//! profile or the repository.

use std::collections::BTreeMap;

/// A qualified name, `NS.NAME`.
pub type Ref = String;

/// The namespace part of a reference (`rust` in `rust.clippy`).
pub fn namespace(name: &str) -> &str {
    name.split_once('.').map_or(name, |(ns, _)| ns)
}

/// The local part of a reference (`clippy` in `rust.clippy`).
pub fn local_name(name: &str) -> &str {
    name.split_once('.').map_or(name, |(_, rest)| rest)
}

/// What an action is for. The declaration order is the order kinds run in
/// when nothing else orders two tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionKind {
    Install,
    Generate,
    Build,
    Typecheck,
    Format,
    Lint,
    Test,
    Run,
    /// Probes and applies a deployment; only `relmap deploy` runs one.
    Deploy,
}

impl ActionKind {
    pub const ALL: [ActionKind; 9] = [
        ActionKind::Install,
        ActionKind::Generate,
        ActionKind::Build,
        ActionKind::Typecheck,
        ActionKind::Format,
        ActionKind::Lint,
        ActionKind::Test,
        ActionKind::Run,
        ActionKind::Deploy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::Install => "install",
            ActionKind::Generate => "generate",
            ActionKind::Build => "build",
            ActionKind::Typecheck => "typecheck",
            ActionKind::Format => "format",
            ActionKind::Lint => "lint",
            ActionKind::Test => "test",
            ActionKind::Run => "run",
            ActionKind::Deploy => "deploy",
        }
    }

    pub fn parse(text: &str) -> Option<ActionKind> {
        ActionKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// Finding severity, ordered from least to most severe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Hint,
    Info,
    Warn,
    Error,
}

impl Severity {
    pub const ALL: [Severity; 4] = [
        Severity::Error,
        Severity::Warn,
        Severity::Info,
        Severity::Hint,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Info => "info",
            Severity::Hint => "hint",
        }
    }

    /// The four canonical spellings, and `warning` for `warn`.
    pub fn parse(text: &str) -> Option<Severity> {
        match text {
            "error" => Some(Severity::Error),
            "warn" | "warning" => Some(Severity::Warn),
            "info" => Some(Severity::Info),
            "hint" => Some(Severity::Hint),
            _ => None,
        }
    }
}

/// The verdict of one test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TestStatus {
    Passed,
    Failed,
    Skipped,
}

impl TestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TestStatus::Passed => "passed",
            TestStatus::Failed => "failed",
            TestStatus::Skipped => "skipped",
        }
    }

    pub fn parse(text: &str) -> Option<TestStatus> {
        match text {
            "passed" => Some(TestStatus::Passed),
            "failed" => Some(TestStatus::Failed),
            "skipped" => Some(TestStatus::Skipped),
            _ => None,
        }
    }
}

/// Which captured stream a parser or an outcome rule reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Stream {
    #[default]
    Stdout,
    Stderr,
    /// stdout, a newline, then stderr.
    Both,
}

/// What a member of an action is (`on …`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum On {
    Files,
    Dirs,
    Units,
    Workspaces,
    #[default]
    Repo,
    /// The commits of a range: each one invocation, with its message in
    /// a file.
    Commits,
}

impl On {
    pub fn as_str(self) -> &'static str {
        match self {
            On::Files => "files",
            On::Dirs => "dirs",
            On::Units => "units",
            On::Workspaces => "workspaces",
            On::Repo => "repo",
            On::Commits => "commits",
        }
    }
}

/// The selector inside `on`. Terms of different names all apply; the
/// values of one term are alternatives. For files and directories a file
/// is selected when its class is one of `classes`, it carries one of
/// `tags` and a glob matches, each term only where it is written, and
/// it carries no `not_tags` tag. For units and workspaces `kinds` and
/// the tags apply to the unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    pub classes: Vec<String>,
    pub tags: Vec<String>,
    pub not_tags: Vec<String>,
    pub kinds: Vec<String>,
    pub globs: Vec<String>,
    /// On commits: the revision range, `{base}` the request's base.
    pub range: Option<String>,
}

/// Invocation grouping (`group …`). Absent: all members together for
/// files, one invocation per member otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Group {
    /// By the directory of the nearest configuration file (`config`).
    Config,
    /// By the nearest unit, else workspace, of the named kind.
    Kind(String),
    /// All members in one invocation at the repository root.
    All,
}

/// `attach "UNIT"… [deps=#false]`: units a repository-level action speaks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attach {
    /// A glob over unit roots.
    pub pattern: String,
    /// The unit stands for everything it is built from (the default).
    pub deps: bool,
}

/// One source a variable is read from; the index does the reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarRead {
    /// `toml`, `json`, `yaml`, `line` or `inherit`.
    pub format: String,
    /// For `inherit`: the format of the manifest the reader before it
    /// names, which the workspace's manifest shares.
    pub via: Option<String>,
    /// For `line`: the group whose text is the value; absent, the whole
    /// match.
    pub capture: Option<String>,
    /// The manifest file, relative to the directory the variable is read
    /// at. For `inherit`: the manifest of the reader before it, read at
    /// the workspace's root.
    pub file: String,
    /// A key path, or for `line` a regular expression with a `value` group.
    pub key: String,
    /// For `inherit`: where the value is inherited from (`workspace`).
    pub from: Option<String>,
}

/// `var NAME { read …; default … }`: a per-group value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    /// Tried in order; the first that yields wins.
    pub reads: Vec<VarRead>,
    pub default: Option<String>,
}

/// A condition on a conditional argument group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    /// A configuration file was resolved for the task.
    Config,
    /// The task runs the `fix` form.
    Fix,
    /// The request is narrower than the task's group.
    Narrowed,
    /// A file exists, relative to the task's working directory.
    File(String),
    /// A comparison against the tool's probed `version` fact (`>=3`).
    Version(String),
    /// The task's variable of this name yielded a value.
    Var(String),
    /// The task runs work tests (`relmap test --work`).
    Work,
    /// The action's claim of this form read a file for the task
    /// (`claim ignore-file`).
    Claim(String),
    /// The request gives the action's option of this name
    /// (`--option NAME[=VALUE]`, `--filter` the option `filter`).
    Option(String),
    /// A value of a JSON, TOML or YAML file: present (and not false or
    /// null), or equal to a value.
    Value(ValueTest),
    /// `not COND`: the condition does not hold.
    Not(Box<Cond>),
    /// `COND and COND…`: every condition holds.
    All(Vec<Cond>),
}

/// `json|toml|yaml FILE POINTER [equals=VALUE]`: a value read from a
/// file of the repository. `{config}` names the action's configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueTest {
    /// `json`, `toml` or `yaml`.
    pub format: String,
    /// From the task's working directory; `{config}` the configuration.
    pub file: String,
    /// A pointer; `*` steps into every element or member.
    pub pointer: String,
    /// The value some value at the pointer must equal; absent, a value
    /// that is neither false nor null must be there.
    pub equals: Option<serde_json::Value>,
}

/// `concern NAME { when COND; rule REGEX }`: what an action serves in
/// tool choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Concern {
    pub name: String,
    /// Absent: the action serves the concern wherever it runs.
    pub when: Option<Cond>,
    /// Findings whose rule matches one of these belong to the concern:
    /// where the action loses the concern but keeps the file, they are
    /// withheld.
    pub rules: Vec<String>,
}

/// How a claim reads the tool's configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimForm {
    IgnoreFile,
    Includes,
    Excludes,
    Switch,
    Extends,
    Probe,
}

impl ClaimForm {
    pub fn as_str(self) -> &'static str {
        match self {
            ClaimForm::IgnoreFile => "ignore-file",
            ClaimForm::Includes => "includes",
            ClaimForm::Excludes => "excludes",
            ClaimForm::Switch => "switch",
            ClaimForm::Extends => "extends",
            ClaimForm::Probe => "probe",
        }
    }
}

/// Where a claim reads from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimBase {
    Repo,
    Config,
    Group,
}

/// What a `claim switch` whose test holds does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimThen {
    /// Claims nothing, or nothing of the classes and patterns named.
    None,
    /// Claims none of the files of the classes and patterns named.
    Drop,
    /// Claims only the files of the classes and patterns named.
    Keep,
}

/// What a `claim switch` tests at its pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchTest {
    /// Some value equals this.
    Equals(serde_json::Value),
    /// Some string value matches this expression.
    Matches(String),
    /// No string value matches this expression.
    Lacks(String),
    /// Some value is there.
    Present,
}

/// `claim FORM …`: what of its selection the tool would really touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub form: ClaimForm,
    /// The ignore file's name, or the pointer into the configuration.
    pub target: String,
    /// ignore-file: the directories the file is looked for in.
    pub at: Vec<ClaimBase>,
    /// includes: `order any` (else last-match).
    pub any: bool,
    /// includes and excludes: what the patterns are relative to.
    pub base: ClaimBase,
    /// Read this file (from the base) instead of the configuration.
    pub file: Option<String>,
    pub test: SwitchTest,
    /// switch: what a test that holds does.
    pub then: ClaimThen,
    pub classes: Vec<String>,
    /// switch: file patterns beside the classes, as an action's `glob`.
    pub globs: Vec<String>,
    /// includes: a `!` entry that matches a directory above the file
    /// excludes it for good.
    pub dirs: bool,
    /// includes: the outermost configuration's list must admit the file
    /// as well.
    pub outermost: bool,
    /// includes: the outermost configuration file itself is never left
    /// out by the list.
    pub spare_config: bool,
    /// probe: the command and its parsers.
    pub probe: Option<Form>,
}

impl Claim {
    pub fn new(form: ClaimForm, target: &str) -> Claim {
        Claim {
            form,
            target: target.to_string(),
            at: Vec::new(),
            any: false,
            base: ClaimBase::Config,
            file: None,
            test: SwitchTest::Present,
            then: ClaimThen::None,
            classes: Vec::new(),
            globs: Vec::new(),
            dirs: false,
            outermost: false,
            spare_config: false,
            probe: None,
        }
    }

    /// Whether the claim reads the action's configuration file.
    pub fn reads_config(&self) -> bool {
        matches!(
            self.form,
            ClaimForm::Includes | ClaimForm::Excludes | ClaimForm::Switch | ClaimForm::Extends
        ) && self.file.is_none()
    }
}

/// `config-key FILE POINTER`: the file is the action's configuration
/// where it holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigKey {
    pub file: String,
    pub pointer: String,
}

/// `choose CONCERN NS.A… { classes … }` in a map or local document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choose {
    pub concern: String,
    /// Empty for `none`.
    pub actions: Vec<Ref>,
    /// Empty: every class.
    pub classes: Vec<String>,
    /// Written under `map.local/`: it outweighs the map's.
    pub local: bool,
    /// Where it is written, as diagnostics show it.
    pub site: String,
}

/// A repository signal a preference reads, strongest kind first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    /// The action's configuration resolves for the file.
    Config,
    /// A dependency source at or above the file names the package.
    Dependency(String),
    /// A script source at or above the file holds a matching command.
    Script(String),
    /// A value of a file at or above the file.
    Value(ValueTest),
    /// A file at or above the file.
    File(String),
}

impl Signal {
    /// How strong the signal is: config > dependency > script > pointer
    /// > file.
    pub fn strength(&self) -> u8 {
        match self {
            Signal::Config => 5,
            Signal::Dependency(_) => 4,
            Signal::Script(_) => 3,
            Signal::Value(_) => 2,
            Signal::File(_) => 1,
        }
    }
}

/// `prefer CONCERN NS.A… { classes …; signal … }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefer {
    pub concern: String,
    pub actions: Vec<Ref>,
    /// Empty: every class.
    pub classes: Vec<String>,
    pub signals: Vec<Signal>,
}

/// `signal-source dependency|script json|toml|yaml FILE POINTER…`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalSource {
    /// Dependency (the keys, or the names a list holds) or script (the
    /// string values).
    pub script: bool,
    pub format: String,
    pub file: String,
    pub pointers: Vec<String>,
}

/// `args NAME "ARG"… [when=…] [unless=…]`: a named argument group, used in
/// argv as `{NAME}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgsGroup {
    pub name: String,
    pub argv: Vec<String>,
    pub when: Option<Cond>,
    pub unless: Option<Cond>,
}

/// `env NAME "VALUE" [when=COND|unless=COND]`: a variable an action's
/// tasks receive, where its condition holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvSet {
    pub name: String,
    pub value: String,
    /// `append=` or `prepend=`: `value` extends what the task has of
    /// the variable instead of replacing it.
    pub join: Option<EnvJoin>,
    pub when: Option<Cond>,
    pub unless: Option<Cond>,
}

/// How an `env NAME append="…"` or `prepend="…"` joins what the task
/// has of the variable (the caller's, or one an earlier layer set) and
/// the value written: the two with `sep` between them, or the value
/// alone where the variable has none (or an empty one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvJoin {
    pub prepend: bool,
    pub sep: String,
}

impl EnvJoin {
    /// The separator of a list variable that names none.
    pub const DEFAULT_SEP: &'static str = ":";

    /// The variable's value after the join.
    pub fn apply(&self, held: Option<&str>, value: &str) -> String {
        match held.filter(|held| !held.is_empty()) {
            None => value.to_owned(),
            Some(held) if self.prepend => format!("{value}{}{held}", self.sep),
            Some(held) => format!("{held}{}{value}", self.sep),
        }
    }
}

/// `option NAME [value=#true] about=TEXT`: an option of the request an
/// action takes; `option NAME fixed=VALUE`, one the action gives its
/// own tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionDecl {
    pub name: String,
    pub about: String,
    /// The option carries a value (`--option NAME=VALUE`); else it is a
    /// switch (`--option NAME`). A fixed option carries one.
    pub value: bool,
    /// The value the action gives the option itself: no option of the
    /// request, which neither changes it nor is taken by the action.
    pub fixed: Option<String>,
}

/// What an outcome rule classifies a run as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutcomeClass {
    Clean,
    Findings,
    Error,
    Skip,
    /// A deploy probe's "nothing is deployed here"; elsewhere clean.
    Absent,
}

/// `outcome CLASS [exit=N] [match=REGEX] [stream=…] [reason=…]`, tried
/// before the exit classes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeRule {
    pub class: OutcomeClass,
    pub exit: Option<i32>,
    pub pattern: Option<String>,
    pub stream: Option<Stream>,
    pub reason: Option<String>,
}

/// Constant fields a parser or one use of it sets on every finding it
/// yields. A value the output itself supplies wins over a constant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Constants {
    pub rule: Option<String>,
    pub severity: Option<Severity>,
    pub message: Option<String>,
    pub fixable: Option<bool>,
    /// A path for every finding; `{name}` is the test's name on findings
    /// that report a failed test.
    pub path: Option<String>,
}

/// `parse NS.P [stream=…] [rule= severity= message= fixable= path=]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseUse {
    pub parser: Ref,
    /// Absent: the form's stream.
    pub stream: Option<Stream>,
    pub constants: Constants,
}

impl ParseUse {
    pub fn new(parser: &str) -> ParseUse {
        ParseUse {
            parser: parser.to_string(),
            stream: None,
            constants: Constants::default(),
        }
    }
}

/// A record filter: every `where` of a parser or capture must hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Where {
    pub path: String,
    /// Some value at the path equals this.
    pub equals: Option<String>,
    /// No value at the path equals this.
    pub differs: Option<String>,
    /// The path yields a value, or yields none.
    pub exists: Option<bool>,
}

/// `capture key="PATH" value="PATH" { where … }`: named values taken from
/// the JSON lines of a form's stdout, for the actions that need them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub key: String,
    pub value: String,
    /// Written before each key read (`cdylib:` of `cdylib:NAME`).
    pub prefix: Option<String>,
    /// Absent: the form's stream.
    pub stream: Option<Stream>,
    pub wheres: Vec<Where>,
}

/// One invocation form of an action (`check`, `fix` or `run`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub argv: Vec<String>,
    /// Exit codes that mean "ran, nothing to report". Absent in the
    /// declaration: `[0]`.
    pub ok: Vec<i32>,
    /// Exit codes that mean "ran, reported findings".
    pub findings: Vec<i32>,
    pub stream: Stream,
    /// Every parser reads the same output; their records add up. Empty:
    /// the exit class is the verdict (the `exit` format).
    pub parses: Vec<ParseUse>,
    pub captures: Vec<Capture>,
    pub outcomes: Vec<OutcomeRule>,
    /// The form needs the network.
    pub network: bool,
    /// `secrets NAME…`: the action's secrets this form's tasks receive;
    /// `None`, every one.
    pub secrets: Option<Vec<String>>,
}

impl Form {
    /// Whether an `outcome absent` of the form holds for an exit and
    /// what the process printed: a deploy probe's "nothing deployed".
    pub fn absent(&self, exit: Option<i32>, stdout: &[u8], stderr: &[u8]) -> bool {
        self.outcomes.iter().any(|outcome| {
            if outcome.class != OutcomeClass::Absent
                || outcome.exit.is_some_and(|code| exit != Some(code))
            {
                return false;
            }
            let Some(pattern) = &outcome.pattern else {
                return true;
            };
            let Ok(regex) = regex::Regex::new(pattern) else {
                return false;
            };
            let holds = |bytes: &[u8]| regex.is_match(&String::from_utf8_lossy(bytes));
            match outcome.stream.unwrap_or(self.stream) {
                Stream::Stdout => holds(stdout),
                Stream::Stderr => holds(stderr),
                Stream::Both => holds(stdout) || holds(stderr),
            }
        })
    }

    pub fn new(argv: &[&str]) -> Form {
        Form {
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            ok: vec![0],
            findings: Vec::new(),
            stream: Stream::Stdout,
            parses: Vec::new(),
            captures: Vec::new(),
            outcomes: Vec::new(),
            network: false,
            secrets: None,
        }
    }
}

/// Where a task runs (`cwd`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum WorkDir {
    /// The directory of the task's group: the default.
    #[default]
    Group,
    /// The repository root.
    Repo,
    /// The root of the unit that holds the group's directory, else the
    /// group's directory.
    Unit,
    /// A directory, from the repository root; placeholders allowed.
    Path(String),
}

/// The forms of a deploy action: `probe` and `apply` required, `plan`
/// and `drift` optional, `destroy` reserved and never run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeployForms {
    pub probe: Option<Form>,
    pub plan: Option<Form>,
    pub apply: Option<Form>,
    pub drift: Option<Form>,
    pub destroy: Option<Form>,
}

/// One form of a deploy action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeployForm {
    Probe,
    Plan,
    Apply,
    Drift,
}

impl DeployForm {
    pub fn as_str(self) -> &'static str {
        match self {
            DeployForm::Probe => "probe",
            DeployForm::Plan => "plan",
            DeployForm::Apply => "apply",
            DeployForm::Drift => "drift",
        }
    }
}

impl DeployForms {
    pub fn form(&self, form: DeployForm) -> Option<&Form> {
        match form {
            DeployForm::Probe => self.probe.as_ref(),
            DeployForm::Plan => self.plan.as_ref(),
            DeployForm::Apply => self.apply.as_ref(),
            DeployForm::Drift => self.drift.as_ref(),
        }
    }
}

/// Which form of an action a task runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormName {
    Check,
    Fix,
    Run,
}

impl FormName {
    pub fn as_str(self) -> &'static str {
        match self {
            FormName::Check => "check",
            FormName::Fix => "fix",
            FormName::Run => "run",
        }
    }
}

/// An acceptance of what an action finds in one file, bound to the
/// SHA-256 of the file's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingAccept {
    /// Repository-relative.
    pub file: String,
    /// Sixty-four lowercase hexadecimal digits.
    pub sha256: String,
    pub reason: String,
    /// Where the acceptance is written, as diagnostics show it.
    pub site: String,
}

/// The input that stands for the files whose change can move the
/// verdict of `relmap versions`: each version file the map declares,
/// and the Cargo files a Cargo manifest's version reaches. The run
/// reads them from the map; nothing else expands it.
pub const VERSION_FILES: &str = "{version-files}";

/// An action: everything the engine runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// `NS.NAME`.
    pub name: Ref,
    pub kind: ActionKind,
    pub tool: Option<Ref>,
    pub about: String,
    /// Where the action is declared, as diagnostics show it:
    /// `path[:line:column]`. Empty when nothing says.
    pub site: String,
    pub on: On,
    pub select: Selector,
    /// Glob patterns over paths the action never selects.
    pub except: Vec<String>,
    /// `accept file= sha256= reason=`: what the action finds in a file
    /// is accepted while the file's bytes have that digest. Only the
    /// acceptances written whole; vet reports the others.
    pub accepts: Vec<FindingAccept>,
    pub group: Option<Group>,
    /// Argv per member; absent in the declaration: `["{path}"]`.
    pub member: Vec<String>,
    /// At most this many members per invocation.
    pub batch: Option<u32>,
    /// Concurrency weight; absent: 1.
    pub slots: Option<u32>,
    /// `narrow skip`: skip instead of widening under a narrower request.
    pub narrow_skip: bool,
    /// `narrow widen` declared: an action on files is given every file
    /// of its group under a narrower request, and its task is widened.
    pub narrow_widen: bool,
    /// Candidate configuration file names, nearest ancestor first.
    pub config: Vec<String>,
    /// Files that are the configuration where they hold a key; looked
    /// for in each directory after the names.
    pub config_keys: Vec<ConfigKey>,
    /// What the action serves in tool choice.
    pub concerns: Vec<Concern>,
    /// What of its selection the tool would really touch.
    pub claims: Vec<Claim>,
    /// For an action on units, workspaces or the repository: the classes
    /// of the files it serves its concerns for.
    pub covers: Vec<String>,
    /// Absence of a configuration file is a `config-missing` skip.
    pub config_required: bool,
    pub vars: Vec<Var>,
    /// Declared environment; values take placeholders, and a variable
    /// may be set only where a condition holds.
    pub env: Vec<EnvSet>,
    pub timeout_secs: Option<u64>,
    /// How long a task's processes get between the request to end and
    /// the kill; absent, the run's own grace.
    pub grace_secs: Option<u64>,
    /// The memory one task needs; `None` also for a claim that does
    /// not read, which vet reports.
    pub memory: Option<crate::providers::Memory>,
    /// Keys of which one holder runs at a time; placeholders allowed.
    pub exclusive: Vec<String>,
    pub subsumes: Vec<Ref>,
    pub needs: Vec<Ref>,
    /// `needs-tool NS.T… [when=COND]`: tools put on a task's PATH beside
    /// its own where the condition holds.
    pub tool_needs: Vec<(Vec<Ref>, Option<Cond>)>,
    /// Preconditions on the tool's probed facts and the group's
    /// variables; unmet, the task is a `tool-unusable` skip.
    pub requires: Vec<Require>,
    pub attach: Vec<Attach>,
    /// File patterns a request for which runs the action; one may be
    /// [`VERSION_FILES`], which the run replaces with the files the
    /// map's version-file declarations name.
    pub inputs: Vec<String>,
    /// `references "KEY"…` (on files): the keys whose values name the
    /// other files a member reads; a request for one of those selects
    /// the member.
    pub references: Vec<String>,
    pub outputs: Vec<String>,
    /// Opt-in labels: the action runs only with `--with LABEL` or when named.
    pub labels: Vec<String>,
    /// `platform linux|macos…`: the platforms its tasks run on, sorted;
    /// empty, every platform. On another, its tasks are an
    /// `other-platform` skip.
    pub platforms: Vec<String>,
    /// The options of the request the action takes.
    pub options: Vec<OptionDecl>,
    /// `scoped #true`: its tasks run only on a request that names paths.
    pub scoped: bool,
    /// `default=off`: not in effect until a repository enables it.
    pub default_on: bool,
    pub args: Vec<ArgsGroup>,
    pub check: Option<Form>,
    pub fix: Option<Form>,
    pub run: Option<Form>,
    /// A deploy action's forms.
    pub deploy: DeployForms,
    /// Every task of the action needs the network.
    pub network: bool,
    /// A run action whose task owns the terminal.
    pub interactive: bool,
    /// An install action check and test run where its probe does not
    /// hold (`provision #true`), as they provision a tool.
    pub provision: bool,
    /// Where its tasks run.
    pub cwd: WorkDir,
    /// The secrets its tasks receive.
    pub secrets: Vec<crate::secret::SecretUse>,
    /// How the action places work tests; absent, it runs none.
    pub work: Option<crate::work::WorkSpec>,
}

impl Action {
    pub fn new(name: &str, kind: ActionKind) -> Action {
        Action {
            name: name.to_string(),
            kind,
            tool: None,
            about: String::new(),
            site: String::new(),
            on: On::Repo,
            select: Selector::default(),
            except: Vec::new(),
            accepts: Vec::new(),
            group: None,
            member: vec!["{path}".to_string()],
            batch: None,
            slots: None,
            narrow_skip: false,
            narrow_widen: false,
            config: Vec::new(),
            config_keys: Vec::new(),
            concerns: Vec::new(),
            claims: Vec::new(),
            covers: Vec::new(),
            config_required: false,
            vars: Vec::new(),
            env: Vec::new(),
            timeout_secs: None,
            grace_secs: None,
            memory: None,
            exclusive: Vec::new(),
            subsumes: Vec::new(),
            needs: Vec::new(),
            tool_needs: Vec::new(),
            requires: Vec::new(),
            attach: Vec::new(),
            inputs: Vec::new(),
            references: Vec::new(),
            outputs: Vec::new(),
            labels: Vec::new(),
            platforms: Vec::new(),
            options: Vec::new(),
            scoped: false,
            default_on: true,
            args: Vec::new(),
            check: None,
            fix: None,
            run: None,
            deploy: DeployForms::default(),
            network: false,
            interactive: false,
            provision: false,
            cwd: WorkDir::Group,
            secrets: Vec::new(),
            work: None,
        }
    }

    /// Whether the action's tasks run on `platform` (`linux`, `macos`).
    pub fn runs_on(&self, platform: &str) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == platform)
    }

    /// Whether running `form` needs the network.
    pub fn needs_network(&self, form: FormName) -> bool {
        self.network || self.form(form).is_some_and(|form| form.network)
    }

    /// The declaring library.
    pub fn library(&self) -> &str {
        namespace(&self.name)
    }

    /// The option of the request of this name the action takes: a
    /// fixed option of the name is none.
    pub fn option(&self, name: &str) -> Option<&OptionDecl> {
        self.options
            .iter()
            .find(|option| option.name == name && option.fixed.is_none())
    }

    /// The options the action's tasks are given, by name: those of the
    /// request it takes, and its fixed ones, each of which wins over
    /// the request's option of its name.
    pub fn given_options(
        &self,
        request: &BTreeMap<String, Option<String>>,
    ) -> BTreeMap<String, Option<String>> {
        self.options
            .iter()
            .filter_map(|option| match &option.fixed {
                Some(fixed) => Some((option.name.clone(), Some(fixed.clone()))),
                None => request
                    .get(&option.name)
                    .map(|given| (option.name.clone(), given.clone())),
            })
            .collect()
    }

    pub fn form(&self, name: FormName) -> Option<&Form> {
        match name {
            FormName::Check => self.check.as_ref(),
            FormName::Fix => self.fix.as_ref(),
            FormName::Run => self.run.as_ref(),
        }
    }

    /// Whether the form hands the task's members to its tool
    /// (`expand::hands_members`). A form the action does not declare
    /// hands nothing; an action on units, workspaces or the repository
    /// is not asked.
    pub fn hands_members(&self, name: FormName) -> bool {
        let Some(form) = self.form(name) else {
            return false;
        };
        let argv: Vec<&str> = form.argv.iter().map(String::as_str).collect();
        let group = |name: &str| {
            self.args
                .iter()
                .find(|group| group.name == name)
                .map(|group| group.argv.clone())
        };
        crate::expand::hands_members(&argv, self.on == On::Files, self.on == On::Dirs, &group)
    }

    /// Whether a request that reaches nothing the action is attached to
    /// still runs it: a repository-level action with no `attach`, `inputs`
    /// or `outputs` runs whenever its verb runs anything.
    pub fn always(&self) -> bool {
        self.on == On::Commits
            || self.on == On::Repo
                && self.attach.is_empty()
                && self.inputs.is_empty()
                && self.outputs.is_empty()
    }
}

/// Output formats a parser can declare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Lines,
    Json,
    Sarif,
    Junit,
    /// The exit class is the verdict, the output tail the detail.
    Exit,
    /// A declared sub-process translates the output into records.
    Adapter,
}

/// How JSON values are laid out in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Framing {
    /// One value; text before it is skipped.
    #[default]
    Document,
    /// One object per line; other lines are skipped.
    Lines,
    /// Values back to back, compact or pretty-printed; other lines are
    /// skipped.
    Stream,
}

/// A finding field a parser can fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Path,
    Line,
    Column,
    EndLine,
    EndColumn,
    Severity,
    Rule,
    Message,
    Detail,
    Fixable,
}

impl Field {
    pub const ALL: [Field; 10] = [
        Field::Path,
        Field::Line,
        Field::Column,
        Field::EndLine,
        Field::EndColumn,
        Field::Severity,
        Field::Rule,
        Field::Message,
        Field::Detail,
        Field::Fixable,
    ];

    /// The name used for regular-expression groups and adapter records.
    pub fn as_str(self) -> &'static str {
        match self {
            Field::Path => "path",
            Field::Line => "line",
            Field::Column => "column",
            Field::EndLine => "end_line",
            Field::EndColumn => "end_column",
            Field::Severity => "severity",
            Field::Rule => "rule",
            Field::Message => "message",
            Field::Detail => "detail",
            Field::Fixable => "fixable",
        }
    }

    pub fn parse(text: &str) -> Option<Field> {
        let text = text.replace('-', "_");
        Field::ALL.into_iter().find(|field| field.as_str() == text)
    }
}

/// How one field's value is obtained and shaped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldSpec {
    /// JSON parsers: where the value is. Lines parsers leave it empty: the
    /// value is the regular-expression group named like the field.
    pub path: String,
    /// The value when the output supplies none, or when `maps`/`likes` are
    /// declared and none applies.
    pub default: Option<String>,
    /// Exact spellings and what they become.
    pub maps: Vec<(String, String)>,
    /// Patterns and what a matching value becomes; tried before `maps`.
    pub likes: Vec<(String, String)>,
    /// The field is true when some value at the path equals this.
    pub contains: Option<String>,
    /// The field is true when the first value at the path equals this.
    pub equals: Option<String>,
    /// The field is true when the path yields a value (or, with `false`,
    /// yields none).
    pub exists: Option<bool>,
    /// Put in front of the value as written: a directory the tool's
    /// paths are relative to (`"sub/dir/"`), or a code's family.
    /// Placeholders of the task are allowed.
    pub prefix: Option<String>,
    /// An identity that qualifies a name, removed from its front: the
    /// value itself becomes `.`, `PREFIX/rest` becomes `rest`.
    /// Placeholders of the task are allowed.
    pub strip_prefix: Option<String>,
}

impl FieldSpec {
    pub fn at(path: &str) -> FieldSpec {
        FieldSpec {
            path: path.to_string(),
            ..FieldSpec::default()
        }
    }
}

/// What a line of text is to a `lines` parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineRule {
    /// The line is a finding; named groups are its fields.
    Match(String),
    /// The line sets fields for the findings that follow.
    Header(String),
    /// The line adds fields to the finding before it.
    Amend(String),
    /// The line is ignored by every other rule.
    Skip(String),
    /// The line, and every line after it, is read by no rule, test or
    /// total of the parser.
    Stop(String),
}

/// `test REGEX { map … }` in a `lines` parser: a verdict line with the
/// groups `name` and `status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineTest {
    pub pattern: String,
    pub maps: Vec<(String, TestStatus)>,
    /// `section REGEX [until=REGEX]`: the lines a test printed, opened
    /// by a line naming it (group `name`).
    pub section: Option<LineSection>,
    /// Where a failed test's section places its failure (groups path,
    /// line, column).
    pub locate: Option<String>,
}

/// A test's section of a `lines` parser's output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineSection {
    pub pattern: String,
    pub until: Option<String>,
}

/// `match "FIELD" REGEX [else=record]` in a JSON parser: positions inside
/// a text field. Every line of the field's text that matches is one
/// finding, its groups laid over the record's fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldMatch {
    pub path: String,
    pub pattern: String,
    /// When no line matches, the record itself is the finding.
    pub else_record: bool,
}

/// `test { key …; status …; … }` in a JSON parser: records sharing a key
/// are one test.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestSpec {
    pub key: Vec<String>,
    pub status: String,
    pub maps: Vec<(String, TestStatus)>,
    /// Accumulated over the test's records.
    pub output: Option<String>,
    /// The directory located paths are relative to, and where an unlocated
    /// failure is reported.
    pub dir: Option<FieldSpec>,
    /// Finds the failure position in the accumulated output: groups
    /// `path`, `line`, `column`.
    pub locate: Option<String>,
}

/// `total { where …; passed "PATH"; … }` in a JSON parser: the tool's
/// own count, summed over the records the conditions keep.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JsonTotal {
    pub wheres: Vec<Where>,
    pub passed: Option<String>,
    pub failed: Option<String>,
    pub skipped: Option<String>,
    pub total: Option<String>,
}

/// A parser: how a tool's output becomes findings and test records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parser {
    pub name: Ref,
    pub format: Format,
    pub framing: Framing,
    /// JSON: the records inside each value. Absent: the value itself, or
    /// its elements when it is an array.
    pub records: Option<String>,
    /// JSON: records taken from the entries of an object, the value's
    /// own (`Some(None)`) or the one at a path: each entry is a record
    /// `{key, value}`, one per element where the value is an array.
    pub entries: Option<Option<String>>,
    pub wheres: Vec<Where>,
    pub fields: Vec<(Field, FieldSpec)>,
    pub matches: Vec<FieldMatch>,
    pub lines: Vec<LineRule>,
    pub line_tests: Vec<LineTest>,
    pub tests: Vec<TestSpec>,
    /// The tool's own count of what it ran: groups `total`, or `passed`,
    /// `failed` and `skipped`, summed over every matching line.
    pub totals: Vec<String>,
    /// The same count read from JSON records.
    pub json_total: Option<JsonTotal>,
    pub constants: Constants,
    /// Every record this parser yields means the rest was not analysed.
    pub incomplete: bool,
    /// `format=adapter`: the translating program's argv; placeholders
    /// allowed.
    pub adapter: Vec<String>,
    /// Variables set for the adapter.
    pub adapter_env: Vec<(String, String)>,
    /// The tool that provides the adapter's program.
    pub adapter_tool: Option<Ref>,
}

impl Parser {
    pub fn new(name: &str, format: Format) -> Parser {
        Parser {
            name: name.to_string(),
            format,
            framing: Framing::Document,
            records: None,
            entries: None,
            wheres: Vec::new(),
            fields: Vec::new(),
            matches: Vec::new(),
            lines: Vec::new(),
            line_tests: Vec::new(),
            tests: Vec::new(),
            totals: Vec::new(),
            json_total: None,
            constants: Constants::default(),
            incomplete: false,
            adapter: Vec::new(),
            adapter_env: Vec::new(),
            adapter_tool: None,
        }
    }

    /// Whether the parser can yield test records.
    pub fn reads_tests(&self) -> bool {
        !self.tests.is_empty()
            || !self.line_tests.is_empty()
            || matches!(self.format, Format::Junit | Format::Adapter)
    }
}

/// `gate KIND { blocks KIND… }`: declared by a library, for its actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    pub library: String,
    pub kind: ActionKind,
    pub blocks: Vec<ActionKind>,
    /// The lowest severity that blocks; absent in the declaration: error.
    pub level: Severity,
    /// Blocked kinds start at once; their results for a member are
    /// discarded if its gate fails.
    pub speculative: bool,
}

/// `require VALUE at-least= at-most= equals= why=`: a precondition on
/// probed facts and, on an action, on the group's variables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Require {
    pub value: String,
    /// The value is this version or a newer one.
    pub at_least: Option<String>,
    /// The value is this version or an older one.
    pub at_most: Option<String>,
    /// The value is exactly this text.
    pub equals: Option<String>,
    pub why: String,
    /// On an action: the requirement applies only where this holds.
    pub when: Option<Cond>,
}

/// The part of a tool declaration planning and interpretation need.
/// Provisioning (pins, recipes, the store) lives elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tool {
    pub name: Ref,
    pub requires: Vec<Require>,
    /// The tools put before this one on a task's PATH.
    pub needs: Vec<Ref>,
    /// The executables the tool's recipes name beside its own.
    pub bins: Vec<String>,
    /// The names of the directories the tool makes for its own output
    /// (`prune`), at any depth.
    pub prune: Vec<String>,
    /// The variables the tool reads credentials from (`secret-name`).
    pub secret_names: Vec<String>,
    /// Where the tool keeps a login of its own.
    pub logins: Vec<crate::secret::Login>,
    /// The repository needs the tool outside its runs (`outside-runs`),
    /// whether or not an action uses it.
    pub outside_runs: bool,
}

/// An action after every layer was applied.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAction {
    pub action: Action,
    /// In effect: default-on or enabled, and not disabled.
    pub enabled: bool,
    /// Taken out of effect by a `disable` (listed as a skip), as opposed
    /// to a `default=off` action nobody enabled (not listed).
    pub disabled: bool,
}

/// The declarations in effect.
#[derive(Clone, Debug, Default)]
pub struct Decls {
    pub actions: BTreeMap<Ref, ResolvedAction>,
    pub parsers: BTreeMap<Ref, Parser>,
    pub tools: BTreeMap<Ref, Tool>,
    pub gates: Vec<Gate>,
    /// The order each library's fixers write in.
    pub fix_orders: BTreeMap<String, Vec<ActionKind>>,
    pub env: Vec<(String, String)>,
    pub fail_on: Option<Severity>,
    /// The map's choices of tool.
    pub chooses: Vec<Choose>,
    /// Preferences, in the order read: the order breaks ties.
    pub prefers: Vec<Prefer>,
    /// Where dependency and script signals look.
    pub signal_sources: Vec<SignalSource>,
    /// The `map.local/` documents the map was read with, sorted; empty
    /// when none applied.
    pub map_local: Vec<String>,
    /// Secret sources, bindings and withheld names.
    pub secrets: crate::secret::Secrets,
    /// The tool that turns a work reference into work-test directories;
    /// absent when nothing declares one.
    pub work_resolver: Option<crate::work::Resolver>,
    /// The marker files each kind of unit or workspace is found by, by
    /// kind: what a work copy takes of the directories above its group.
    pub kind_markers: BTreeMap<String, Vec<String>>,
    /// The ignore lines of the core library's `core.secrets` set, where
    /// it is declared: no file they match is ever copied into a work
    /// copy.
    pub secret_files: Vec<String>,
    /// The suite bound to each suite-bound action, both by `NS.NAME`.
    pub suite_actions: BTreeMap<Ref, Ref>,
    /// The committed map's `committed-tests strict`, with no `tests
    /// allow` exception: the tree holds no test code for a test action
    /// outside a suite to run.
    pub no_committed_tests: bool,
}

impl Decls {
    pub fn action(&self, name: &str) -> Option<&Action> {
        self.actions.get(name).map(|resolved| &resolved.action)
    }

    /// The gate a library declares for a gating kind.
    pub fn gate(&self, library: &str, kind: ActionKind) -> Option<&Gate> {
        self.gates
            .iter()
            .find(|gate| gate.library == library && gate.kind == kind)
    }

    /// The position of a kind in the order fix forms of `library` write
    /// in; kinds the order does not name come last.
    pub fn fix_rank(&self, library: &str, kind: ActionKind) -> usize {
        const DEFAULT: [ActionKind; 3] =
            [ActionKind::Generate, ActionKind::Lint, ActionKind::Format];
        let order: &[ActionKind] = self
            .fix_orders
            .get(library)
            .map_or(&DEFAULT, |order| order.as_slice());
        order
            .iter()
            .position(|candidate| *candidate == kind)
            .unwrap_or(order.len())
    }
}
