//! Run declarations as plain data.
//!
//! Nothing here knows how a declaration was written down: a later layer
//! converts whatever reads the declaration documents into these structs.
//! Every reference ([`Ref`]) is the full `NS.NAME` spelling, where `NS` is
//! the name of the declaring library (a profile or the repository).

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
}

impl ActionKind {
    pub const ALL: [ActionKind; 8] = [
        ActionKind::Install,
        ActionKind::Generate,
        ActionKind::Build,
        ActionKind::Typecheck,
        ActionKind::Format,
        ActionKind::Lint,
        ActionKind::Test,
        ActionKind::Run,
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
}

impl On {
    pub fn as_str(self) -> &'static str {
        match self {
            On::Files => "files",
            On::Dirs => "dirs",
            On::Units => "units",
            On::Workspaces => "workspaces",
            On::Repo => "repo",
        }
    }
}

/// The selector inside `on`. For files and directories a file is selected
/// when its class is listed, it carries a listed tag, or a glob matches
/// (an empty selector selects every file), unless it carries a `not_tags`
/// tag. For units and workspaces `kinds` and the tags apply to the unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    pub classes: Vec<String>,
    pub tags: Vec<String>,
    pub not_tags: Vec<String>,
    pub kinds: Vec<String>,
    pub globs: Vec<String>,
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
    /// The manifest file, relative to the directory the variable is read
    /// at. Empty for `inherit`.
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
    /// The run was given a path request.
    Narrowed,
    /// A file exists, relative to the task's working directory.
    File(String),
    /// A comparison against the tool's probed `version` fact (`>=3`).
    Version(String),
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

/// What an outcome rule classifies a run as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutcomeClass {
    Clean,
    Findings,
    Error,
    Skip,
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
}

impl Form {
    pub fn new(argv: &[&str]) -> Form {
        Form {
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            ok: vec![0],
            findings: Vec::new(),
            stream: Stream::Stdout,
            parses: Vec::new(),
            captures: Vec::new(),
            outcomes: Vec::new(),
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

/// An action: everything the engine runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// `NS.NAME`.
    pub name: Ref,
    pub kind: ActionKind,
    pub tool: Option<Ref>,
    pub about: String,
    pub on: On,
    pub select: Selector,
    /// Glob patterns over paths the action never selects.
    pub except: Vec<String>,
    pub group: Option<Group>,
    /// Argv per member; absent in the declaration: `["{path}"]`.
    pub member: Vec<String>,
    /// At most this many members per invocation.
    pub batch: Option<u32>,
    /// Concurrency weight; absent: 1.
    pub slots: Option<u32>,
    /// `narrow skip`: skip instead of widening under a narrower request.
    pub narrow_skip: bool,
    /// Candidate configuration file names, nearest ancestor first.
    pub config: Vec<String>,
    /// Absence of a configuration file is a `config-missing` skip.
    pub config_required: bool,
    pub vars: Vec<Var>,
    /// Declared environment; values take placeholders.
    pub env: Vec<(String, String)>,
    pub timeout_secs: Option<u64>,
    /// Keys of which one holder runs at a time; placeholders allowed.
    pub exclusive: Vec<String>,
    pub subsumes: Vec<Ref>,
    pub needs: Vec<Ref>,
    pub attach: Vec<Attach>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// Opt-in labels: the action runs only with `--with LABEL` or when named.
    pub labels: Vec<String>,
    /// `default=off`: not in effect until a repository enables it.
    pub default_on: bool,
    pub args: Vec<ArgsGroup>,
    pub check: Option<Form>,
    pub fix: Option<Form>,
    pub run: Option<Form>,
}

impl Action {
    pub fn new(name: &str, kind: ActionKind) -> Action {
        Action {
            name: name.to_string(),
            kind,
            tool: None,
            about: String::new(),
            on: On::Repo,
            select: Selector::default(),
            except: Vec::new(),
            group: None,
            member: vec!["{path}".to_string()],
            batch: None,
            slots: None,
            narrow_skip: false,
            config: Vec::new(),
            config_required: false,
            vars: Vec::new(),
            env: Vec::new(),
            timeout_secs: None,
            exclusive: Vec::new(),
            subsumes: Vec::new(),
            needs: Vec::new(),
            attach: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            labels: Vec::new(),
            default_on: true,
            args: Vec::new(),
            check: None,
            fix: None,
            run: None,
        }
    }

    /// The declaring library.
    pub fn library(&self) -> &str {
        namespace(&self.name)
    }

    pub fn form(&self, name: FormName) -> Option<&Form> {
        match name {
            FormName::Check => self.check.as_ref(),
            FormName::Fix => self.fix.as_ref(),
            FormName::Run => self.run.as_ref(),
        }
    }

    /// Whether a request that reaches nothing the action is attached to
    /// still runs it: a repository-level action with no `attach`, `inputs`
    /// or `outputs` runs whenever its verb runs anything.
    pub fn always(&self) -> bool {
        self.on == On::Repo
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
}

/// `test REGEX { map … }` in a `lines` parser: a verdict line with the
/// groups `name` and `status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineTest {
    pub pattern: String,
    pub maps: Vec<(String, TestStatus)>,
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

/// A parser: how a tool's output becomes findings and test records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parser {
    pub name: Ref,
    pub format: Format,
    pub framing: Framing,
    /// JSON: the records inside each value. Absent: the value itself, or
    /// its elements when it is an array.
    pub records: Option<String>,
    pub wheres: Vec<Where>,
    pub fields: Vec<(Field, FieldSpec)>,
    pub matches: Vec<FieldMatch>,
    pub lines: Vec<LineRule>,
    pub line_tests: Vec<LineTest>,
    pub test: Option<TestSpec>,
    /// The tool's own count of what it ran: groups `total`, or `passed`,
    /// `failed` and `skipped`, summed over every matching line.
    pub totals: Vec<String>,
    pub constants: Constants,
    /// Every record this parser yields means the rest was not analysed.
    pub incomplete: bool,
    /// `format=adapter`: the translating program's argv.
    pub adapter: Vec<String>,
}

impl Parser {
    pub fn new(name: &str, format: Format) -> Parser {
        Parser {
            name: name.to_string(),
            format,
            framing: Framing::Document,
            records: None,
            wheres: Vec::new(),
            fields: Vec::new(),
            matches: Vec::new(),
            lines: Vec::new(),
            line_tests: Vec::new(),
            test: None,
            totals: Vec::new(),
            constants: Constants::default(),
            incomplete: false,
            adapter: Vec::new(),
        }
    }

    /// Whether the parser can yield test records.
    pub fn reads_tests(&self) -> bool {
        self.test.is_some()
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

/// `require LEFT at-least=RIGHT why=…`: a precondition on probed facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Require {
    pub left: String,
    pub at_least: String,
    pub why: String,
}

/// The part of a tool declaration planning and interpretation need.
/// Provisioning (pins, recipes, the store) lives elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tool {
    pub name: Ref,
    pub requires: Vec<Require>,
}

/// An action after every layer was applied.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Fix order per library, and the override of the highest layer that
    /// wrote one.
    pub fix_orders: BTreeMap<String, Vec<ActionKind>>,
    pub fix_order_override: Option<Vec<ActionKind>>,
    pub env: Vec<(String, String)>,
    pub fail_on: Option<Severity>,
    /// Whether a local-layer library contributed anything.
    pub map_local: bool,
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
        let order: &[ActionKind] = match (&self.fix_order_override, self.fix_orders.get(library)) {
            (Some(order), _) => order,
            (None, Some(order)) => order,
            (None, None) => &DEFAULT,
        };
        order
            .iter()
            .position(|candidate| *candidate == kind)
            .unwrap_or(order.len())
    }
}
