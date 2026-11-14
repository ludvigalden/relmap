//! Planning: a verb and a scope in, a pure [`Plan`] out.
//!
//! For each action in effect whose kind the verb runs, the planner
//! selects its targets inside the scope, groups them into invocations,
//! splits groups into batches and expands argv. Prerequisites (`needs`)
//! and gating actions are added; `subsumes` and formatter ownership
//! remove what another task covers; every action that produced no task
//! is listed with a reason.

use std::collections::{BTreeMap, BTreeSet};

use crate::expand::{self, Arg, ExpandError, Late, Lookup};
use crate::glob::{GlobSet, join, parent, relative, under};
use crate::index::{self, Index};
use crate::model::{
    Action, ActionKind, Cond, Decls, FormName, Gate, Group, On, Ref, Require, WorkDir, local_name,
    namespace,
};
use crate::scope::Scope;
use crate::status::{Skip, SkipReason};

/// What the caller asked relmap to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// typecheck, lint, format and generate in their check form.
    Check,
    /// generate, lint and format in their write form.
    Fix,
    /// test actions.
    Test,
    /// install actions: probe, run, probe again.
    Install,
    /// One action by name, whatever its kind.
    Run,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Verb::Check => "check",
            Verb::Fix => "fix",
            Verb::Test => "test",
            Verb::Install => "install",
            Verb::Run => "run",
        }
    }

    /// The kinds the verb runs. `build` actions run only as prerequisites.
    pub fn kinds(self) -> &'static [ActionKind] {
        match self {
            Verb::Check => &[
                ActionKind::Generate,
                ActionKind::Typecheck,
                ActionKind::Format,
                ActionKind::Lint,
            ],
            Verb::Fix => &[ActionKind::Generate, ActionKind::Format, ActionKind::Lint],
            Verb::Test => &[ActionKind::Test],
            Verb::Install => &[ActionKind::Install],
            Verb::Run => &ActionKind::ALL,
        }
    }
}

/// The request a plan is made for.
#[derive(Clone, Debug)]
pub struct PlanRequest {
    pub verb: Verb,
    pub scope: Scope,
    /// `--only NS.A`; for [`Verb::Run`] exactly the action to run.
    pub only: Vec<Ref>,
    /// `--kind K`: narrows the verb's kinds.
    pub kinds: Vec<ActionKind>,
    /// `--with LABEL`.
    pub with: Vec<String>,
    /// `--dependents`: also everything built from the requested units.
    pub dependents: bool,
    /// `--widen`: a fixer wider than the request keeps what it writes.
    pub widen: bool,
    /// Arguments after `--` for [`Verb::Run`], appended to argv.
    pub extra_args: Vec<String>,
    /// The most bytes of member arguments one invocation may carry; the
    /// caller derives it from the platform's argument-size limit.
    pub byte_limit: usize,
    /// `plan --batch N`: overrides every action's `batch`.
    pub batch: Option<u32>,
    /// The repository root as an absolute path, for `{repo}` and
    /// `{group.root}`.
    pub repo_root: String,
    /// Probed facts per tool, when the caller resolved tools before
    /// planning. Facts not given stay late-bound.
    pub facts: BTreeMap<Ref, BTreeMap<String, String>>,
    /// Executable paths per tool, when already resolved.
    pub tools: BTreeMap<Ref, String>,
    /// Paths of the other executables a tool's recipes name, by tool and
    /// executable name, when already resolved.
    pub bins: BTreeMap<(Ref, String), String>,
    /// Files left out of every file and directory selection: the hook
    /// passes the files that hold conflict markers.
    pub leave_out: BTreeSet<String>,
    /// `--offline`: an action that needs the network is skipped.
    pub offline: bool,
    /// The request comes from the pre-commit hook: actions on commits
    /// are not planned.
    pub hook: bool,
    /// The revision `{base}` names: `--base`, else the merge base the
    /// caller found.
    pub base: Option<String>,
    /// The commits of each range an action on commits names (with
    /// `{base}` replaced), oldest first, as the caller listed them.
    pub commits: BTreeMap<String, Vec<String>>,
    /// The file each listed commit's message was written to.
    pub commit_files: BTreeMap<String, String>,
    /// The commit-msg hook: the one message every action on commits
    /// checks, in place of a range.
    pub message: Option<String>,
    /// `test --work`: the work tests to place and run, in place of the
    /// scope's own targets.
    pub work: Option<crate::work::WorkRequest>,
}

/// The commit a message being committed stands for: none yet.
pub const UNBORN_COMMIT: &str = "0000000000000000000000000000000000000000";

/// The value of a variable that read several: one per line of this
/// separator.
pub const MANY: char = '\u{1f}';

/// An action's range with `{base}` replaced; `None` without a base.
pub fn commit_range(action: &Action, base: Option<&str>) -> Option<String> {
    let range = action.select.range.as_deref().unwrap_or("{base}..HEAD");
    if range.contains("{base}") {
        Some(range.replace("{base}", base?))
    } else {
        Some(range.to_string())
    }
}

impl PlanRequest {
    pub fn new(verb: Verb, scope: Scope) -> PlanRequest {
        PlanRequest {
            verb,
            scope,
            only: Vec::new(),
            kinds: Vec::new(),
            with: Vec::new(),
            dependents: false,
            widen: false,
            extra_args: Vec::new(),
            byte_limit: 96_000,
            batch: None,
            repo_root: String::new(),
            facts: BTreeMap::new(),
            tools: BTreeMap::new(),
            bins: BTreeMap::new(),
            leave_out: BTreeSet::new(),
            offline: false,
            hook: false,
            base: None,
            commits: BTreeMap::new(),
            commit_files: BTreeMap::new(),
            message: None,
            work: None,
        }
    }
}

/// How the executor treats a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Run the form; classify the output.
    Normal,
    /// An install action's check form, run only to learn whether what
    /// other tasks need is installed: the exit class is the answer.
    Probe,
    /// A generator without a compare mode: snapshot its outputs, run it,
    /// compare, and leave the tree as it was.
    Drift,
    /// `install`: probe (`probe_argv`, when declared), run when not
    /// satisfied, probe again.
    Install,
}

/// Why a task is in the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The verb runs its kind and the scope selects it.
    Requested,
    /// It gates a planned task and nothing planned stands in for it.
    Gate,
    /// A planned task needs it. It runs when a task that needs it is
    /// about to run; if none does, it is not run and not reported.
    Prerequisite,
}

/// One invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// `action@group[#n]`.
    pub id: String,
    pub action: Ref,
    pub tool: Option<Ref>,
    pub kind: ActionKind,
    pub on: On,
    pub form: FormName,
    pub mode: Mode,
    pub role: Role,
    /// The group's directory, repository-relative: the task's identity
    /// and working directory.
    pub group: String,
    /// The batch number within the group, when the group was split.
    pub part: Option<u32>,
    pub cwd: String,
    /// Files, directories, unit roots or workspace roots; for a
    /// repository-level action the units it is attached to.
    pub members: Vec<String>,
    /// For an action on files: every file the action selects in the
    /// group, whatever the request asked for. A fixer may write these;
    /// those outside the request are put back.
    pub extent: Vec<String>,
    /// For a repository-level action: the attached units and everything
    /// they are built from.
    pub cover: Vec<String>,
    /// The tool runs on more than the request asked for; findings are
    /// filtered to the request afterwards.
    pub widened: bool,
    /// A fix form wider than the request: files outside the request that
    /// it changes are put back.
    pub restore_outside_request: bool,
    /// The configuration file resolved for the group.
    pub config: Option<String>,
    pub vars: BTreeMap<String, String>,
    /// The action's outputs with the task's variables expanded, one
    /// pattern per value of a variable that holds several.
    pub outputs: Vec<String>,
    pub argv: Vec<Arg>,
    /// [`Mode::Install`]: the probe form's argv.
    pub probe_argv: Option<Vec<Arg>>,
    pub env: Vec<(String, Arg)>,
    pub timeout_secs: Option<u64>,
    /// Concurrency weight.
    pub slots: u32,
    /// Keys of which one holder runs at a time.
    pub exclusive: Vec<String>,
    /// The task writes tracked files: writers run one at a time, in plan
    /// order.
    pub writer: bool,
    /// Tasks that must have run, and succeeded, first.
    pub needs: Vec<String>,
    /// Tasks whose findings may withhold members of this one.
    pub gated_by: Vec<String>,
    /// The (library, kind) pairs the task gates as: its own, and those of
    /// the actions it subsumes.
    pub gate_keys: Vec<(String, ActionKind)>,
    /// Every gate over this task is speculative: it may start at once,
    /// and its results for a member are discarded if the gate fails.
    pub speculative: bool,
    /// Tasks of one phase have no order between them; a phase starts
    /// when the phases before it are done.
    pub phase: u32,
    /// The task uses `{scratch}`.
    pub scratch: bool,
    /// Placeholders nothing provides: the task cannot run as declared.
    pub errors: Vec<ExpandError>,
    /// One-line remarks for the report.
    pub notes: Vec<String>,
    /// The work tests the task places, under `test --work`.
    pub work: Option<Box<crate::work::WorkTask>>,
}

impl Task {
    /// The late-bound values the task's arguments and environment need.
    pub fn lates(&self) -> Vec<Late> {
        let mut out: Vec<Late> = self
            .argv
            .iter()
            .chain(self.probe_argv.iter().flatten())
            .chain(self.env.iter().map(|(_, value)| value))
            .flat_map(|arg| arg.lates().cloned())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// A request the planner cannot honour as given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// `--only`, or `run`, names no declared action.
    UnknownAction(String),
    /// `--only`, or `run`, names a tool several `run` actions run.
    AmbiguousTool { tool: String, actions: Vec<String> },
    /// `run` was given no action, or more than one.
    RunNeedsOneAction,
    /// The verb does not run the kind (`--kind`), or the kind of an
    /// action named with `--only`.
    KindNotRun {
        verb: &'static str,
        kind: &'static str,
        action: Option<String>,
    },
    /// An action named with `--only` is of a kind the verb runs, but
    /// not of the kinds `--kind` asks for.
    KindLeftOut {
        action: String,
        kind: &'static str,
        kinds: Vec<&'static str>,
    },
    /// The action declares no form the verb can run.
    NoForm { action: String, verb: &'static str },
    /// Two formatters select the same files and it is not the case that
    /// exactly one of them resolves a configuration file.
    FormatterConflict {
        first: String,
        second: String,
        files: usize,
        example: String,
    },
    /// `needs` or gates order tasks in a circle.
    Cycle(String),
}

impl PlanError {
    /// Whether the error is the request's rather than the
    /// declarations'. Both exit 2; the cause tells them apart (`usage`,
    /// `map-invalid`).
    pub fn is_usage(&self) -> bool {
        !matches!(
            self,
            PlanError::FormatterConflict { .. } | PlanError::Cycle(_)
        )
    }
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::UnknownAction(name) => write!(out, "no action is named {name}"),
            PlanError::AmbiguousTool { tool, actions } => write!(
                out,
                "{tool} is a tool that several actions run ({}); name one",
                actions.join(", ")
            ),
            PlanError::RunNeedsOneAction => write!(out, "run takes exactly one action"),
            PlanError::KindNotRun {
                verb,
                kind,
                action: Some(action),
            } => {
                write!(
                    out,
                    "{action} is a {kind} action; {verb} does not run that kind"
                )
            }
            PlanError::KindNotRun {
                verb,
                kind,
                action: None,
            } => write!(out, "{verb} does not run {kind} actions"),
            PlanError::KindLeftOut {
                action,
                kind,
                kinds,
            } => write!(
                out,
                "{action} is a {kind} action, and --kind {} leaves that kind out; drop --kind or add --kind {kind}",
                kinds.join(" --kind ")
            ),
            PlanError::NoForm { action, verb } => {
                write!(out, "{action} declares no form {verb} can run")
            }
            PlanError::FormatterConflict {
                first,
                second,
                files,
                example,
            } => {
                write!(
                    out,
                    "{first} and {second} both format {files} file(s), such as {example}"
                )
            }
            PlanError::Cycle(id) => write!(out, "the order of tasks is circular at {id}"),
        }
    }
}

/// The tasks a verb would run, and why not the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// In a deterministic order: by phase, then kind (fix order for
    /// writers), then id.
    pub tasks: Vec<Task>,
    pub skips: Vec<Skip>,
    pub errors: Vec<PlanError>,
    /// Request paths that exist but that no action selects.
    pub unselected: Vec<String>,
}

pub(crate) struct Cx<'a> {
    pub(crate) decls: &'a Decls,
    pub(crate) index: &'a dyn Index,
    pub(crate) req: &'a PlanRequest,
    generated: GlobSet,
}

struct Selection {
    groups: BTreeMap<String, Vec<String>>,
    /// For an action on files: every file selected in each group, inside
    /// the scope or not.
    extents: BTreeMap<String, Vec<String>>,
    cover: Vec<String>,
    orphans: usize,
    hits: BTreeSet<String>,
}

impl Cx<'_> {
    pub(crate) fn action(&self, name: &str) -> &Action {
        &self.decls.actions[name].action
    }

    /// A requested task of the action at a group, with nothing expanded.
    pub(crate) fn skeleton(
        &self,
        action: &Action,
        group: &str,
        cwd: &str,
        members: Vec<String>,
        config: Option<String>,
        vars: BTreeMap<String, String>,
    ) -> Task {
        Task {
            id: String::new(),
            action: action.name.clone(),
            tool: action.tool.clone(),
            kind: action.kind,
            on: action.on,
            form: FormName::Run,
            mode: Mode::Normal,
            role: Role::Requested,
            group: group.to_string(),
            part: None,
            cwd: cwd.to_string(),
            members,
            extent: Vec::new(),
            cover: Vec::new(),
            widened: false,
            restore_outside_request: false,
            config,
            outputs: Vec::new(),
            vars,
            argv: Vec::new(),
            probe_argv: None,
            env: Vec::new(),
            timeout_secs: action.timeout_secs,
            slots: action.slots.unwrap_or(1),
            exclusive: Vec::new(),
            writer: false,
            needs: Vec::new(),
            gated_by: Vec::new(),
            gate_keys: gate_keys(self.decls, action),
            speculative: false,
            phase: 0,
            scratch: false,
            errors: Vec::new(),
            notes: Vec::new(),
            work: None,
        }
    }

    pub(crate) fn tags_of(&self, path: &str, tags: &[String]) -> Vec<String> {
        let mut tags = tags.to_vec();
        if self.generated.matches(path) && !tags.iter().any(|tag| tag == "generated") {
            tags.push("generated".to_string());
        }
        tags
    }

    fn selects_file(&self, action: &Action, globs: &GlobSet, except: &GlobSet, path: &str) -> bool {
        let Some(file) = self.index.file(path) else {
            return false;
        };
        if self.req.leave_out.contains(path) {
            return false;
        }
        let select = &action.select;
        let tags = self.tags_of(path, &file.tags);
        // Every term written must hold; a selector with no term
        // selects nothing.
        let any_term =
            !(select.classes.is_empty() && select.tags.is_empty() && select.globs.is_empty());
        let hit = any_term
            && (select.classes.is_empty()
                || file
                    .class
                    .as_ref()
                    .is_some_and(|class| select.classes.contains(class)))
            && (select.tags.is_empty() || tags.iter().any(|tag| select.tags.contains(tag)))
            && (select.globs.is_empty() || globs.matches(path));
        hit && !tags.iter().any(|tag| select.not_tags.contains(tag)) && !except.matches(path)
    }

    /// The group a file, directory or unit root belongs to.
    pub(crate) fn group_of(&self, action: &Action, path: &str, dir: &str) -> Option<String> {
        match &action.group {
            None => Some(match action.on {
                On::Files | On::Repo | On::Commits => ".".to_string(),
                On::Dirs | On::Units | On::Workspaces => path.to_string(),
            }),
            Some(Group::All) => Some(".".to_string()),
            Some(Group::Config) => Some(
                self.index
                    .nearest_config(dir, &action.config)
                    .map_or(".".to_string(), |file| parent(&file).to_string()),
            ),
            Some(Group::Kind(kind)) => index::unit_of(self.index, path, Some(kind))
                .map(|unit| unit.root.clone())
                .or_else(|| {
                    index::workspace_of(self.index, path, Some(kind)).map(|ws| ws.root.clone())
                })
                .or_else(|| {
                    matches!(action.on, On::Units | On::Workspaces).then(|| path.to_string())
                }),
        }
    }

    fn is_file(&self, path: &str) -> bool {
        self.index.file(path).is_some() || (self.index.exists(path) && !self.index.is_dir(path))
    }

    /// Whether a request path reaches something the patterns name.
    fn patterns_hit(&self, patterns: &GlobSet, path: &str) -> bool {
        if patterns.is_empty() {
            return false;
        }
        if !self.index.is_dir(path) {
            return patterns.matches(path);
        }
        let inside = format!("{path}/x");
        patterns.globs().iter().any(|glob| {
            glob.matches(&inside) || (glob.prefix() != "." && under(glob.prefix(), path))
        }) || self
            .index
            .files()
            .iter()
            .any(|file| under(&file.path, path) && patterns.matches(&file.path))
    }

    /// The units a request reaches through `--dependents`.
    fn reach(&self, scope: &Scope) -> BTreeSet<String> {
        if scope.is_whole() || !self.req.dependents {
            return BTreeSet::new();
        }
        let mut start: BTreeSet<String> = self
            .index
            .units()
            .iter()
            .filter(|unit| scope.touches(&unit.root))
            .map(|unit| unit.root.clone())
            .collect();
        for path in &scope.paths {
            start.extend(self.index.inputs_at(path));
        }
        index::dependents(self.index, &start)
    }

    fn in_reach(&self, reach: &BTreeSet<String>, path: &str) -> bool {
        !reach.is_empty()
            && index::unit_of(self.index, path, None).is_some_and(|unit| reach.contains(&unit.root))
    }

    fn select(&self, action: &Action, scope: &Scope) -> Selection {
        let mut out = Selection {
            groups: BTreeMap::new(),
            extents: BTreeMap::new(),
            cover: Vec::new(),
            orphans: 0,
            hits: BTreeSet::new(),
        };
        let except = GlobSet::new(&action.except);
        let globs = GlobSet::new(&action.select.globs);
        let inputs = GlobSet::new(&action.inputs);
        let reach = self.reach(scope);
        match action.on {
            On::Files => {
                let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for file in self.index.files() {
                    if !self.selects_file(action, &globs, &except, &file.path) {
                        continue;
                    }
                    match self.group_of(action, &file.path, parent(&file.path)) {
                        Some(group) => all.entry(group).or_default().push(file.path.clone()),
                        None if scope.contains(&file.path) => out.orphans += 1,
                        None => {}
                    }
                }
                for (group, members) in &all {
                    let picked: Vec<String> = members
                        .iter()
                        .filter(|path| scope.contains(path) || self.in_reach(&reach, path))
                        .cloned()
                        .collect();
                    for path in &scope.paths {
                        if picked.iter().any(|member| under(member, path)) {
                            out.hits.insert(path.clone());
                        }
                    }
                    if !picked.is_empty() {
                        out.groups.insert(group.clone(), picked);
                    }
                }
                // A request for one of the action's inputs runs the group
                // that input belongs to.
                for path in &scope.paths {
                    if !self.patterns_hit(&inputs, path) {
                        continue;
                    }
                    let dir = if self.index.is_dir(path) {
                        path.as_str()
                    } else {
                        parent(path)
                    };
                    if let Some(group) = self.group_of(action, path, dir)
                        && let Some(members) = all.get(&group)
                    {
                        out.groups.insert(group, members.clone());
                        out.hits.insert(path.clone());
                    }
                }
                out.extents = all;
            }
            On::Dirs => {
                let mut targets: BTreeMap<String, String> = BTreeMap::new();
                for file in self.index.files() {
                    if !self.selects_file(action, &globs, &except, &file.path) {
                        continue;
                    }
                    let dir = parent(&file.path);
                    if targets.contains_key(dir) {
                        continue;
                    }
                    match self.group_of(action, dir, dir) {
                        Some(group) => {
                            targets.insert(dir.to_string(), group);
                        }
                        None if scope.contains(&file.path) => out.orphans += 1,
                        None => {}
                    }
                }
                let nearest = |from: &str| -> Option<String> {
                    let mut dir = from;
                    loop {
                        if targets.contains_key(dir) {
                            return Some(dir.to_string());
                        }
                        if dir == "." {
                            return None;
                        }
                        dir = parent(dir);
                    }
                };
                let mut picked: BTreeSet<String> = BTreeSet::new();
                if scope.is_whole() {
                    picked.extend(targets.keys().cloned());
                }
                for path in &scope.paths {
                    let below: Vec<String> = targets
                        .keys()
                        .filter(|dir| under(dir, path))
                        .cloned()
                        .collect();
                    let mut hit = !below.is_empty();
                    picked.extend(below);
                    // A requested file selects the nearest target directory
                    // at or above it, when it is one of the action's own
                    // files or one of its declared inputs.
                    let above = if self.is_file(path) {
                        let own = self.selects_file(action, &globs, &except, path);
                        (own || inputs.matches(path))
                            .then(|| nearest(parent(path)))
                            .flatten()
                    } else if self.index.is_dir(path) {
                        (!hit && self.patterns_hit(&inputs, path))
                            .then(|| nearest(path))
                            .flatten()
                    } else if targets.contains_key(parent(path)) {
                        // A path that no longer exists (a staged deletion)
                        // changed the target directory that held it.
                        Some(parent(path).to_string())
                    } else {
                        inputs
                            .matches(path)
                            .then(|| nearest(parent(path)))
                            .flatten()
                    };
                    if let Some(dir) = above {
                        picked.insert(dir);
                        hit = true;
                    }
                    if hit {
                        out.hits.insert(path.clone());
                    }
                }
                picked.extend(
                    targets
                        .keys()
                        .filter(|dir| self.in_reach(&reach, dir))
                        .cloned(),
                );
                for dir in picked {
                    out.groups
                        .entry(targets[&dir].clone())
                        .or_default()
                        .push(dir);
                }
            }
            On::Units | On::Workspaces => {
                let select = &action.select;
                let candidates: Vec<(String, &[String])> = if action.on == On::Units {
                    self.index
                        .units()
                        .iter()
                        .filter(|unit| {
                            (select.tags.is_empty()
                                || unit.tags.iter().any(|tag| select.tags.contains(tag)))
                                && !unit.tags.iter().any(|tag| select.not_tags.contains(tag))
                        })
                        .map(|unit| (unit.root.clone(), unit.kinds.as_slice()))
                        .collect()
                } else {
                    self.index
                        .workspaces()
                        .iter()
                        .map(|ws| (ws.root.clone(), ws.kinds.as_slice()))
                        .collect()
                };
                let matching: Vec<String> = candidates
                    .into_iter()
                    .filter(|(root, kinds)| {
                        (select.kinds.is_empty()
                            || kinds.iter().any(|kind| select.kinds.contains(kind)))
                            && !except.matches(root)
                    })
                    .map(|(root, _)| root)
                    .collect();
                // A request for one of the action's inputs that lies in no
                // member selects the members of the group it belongs to.
                let outside: Vec<(&String, Option<String>)> = scope
                    .paths
                    .iter()
                    .filter(|path| {
                        !matching
                            .iter()
                            .any(|root| under(path, root) || under(root, path))
                    })
                    .filter(|path| self.patterns_hit(&inputs, path))
                    .map(|path| {
                        let group = match &action.group {
                            Some(Group::Kind(_)) => self
                                .group_of(action, path, path)
                                .filter(|group| group != path),
                            _ => None,
                        };
                        (path, group)
                    })
                    .collect();
                for root in &matching {
                    // A requested path inside a member selects the nearest
                    // member at or above it, not every member around it.
                    let mut wanted = scope.is_whole() || reach.contains(root);
                    for (path, group) in &outside {
                        if group.is_none() || *group == self.group_of(action, root, root) {
                            out.hits.insert((*path).clone());
                            wanted = true;
                        }
                    }
                    for path in &scope.paths {
                        let nearest = matching
                            .iter()
                            .filter(|candidate| under(path, candidate))
                            .max_by_key(|candidate| candidate.len());
                        if under(root, path) || nearest == Some(root) {
                            out.hits.insert(path.clone());
                            wanted = true;
                        }
                    }
                    if wanted && let Some(group) = self.group_of(action, root, root) {
                        out.groups.entry(group).or_default().push(root.clone());
                    }
                }
            }
            On::Commits => {
                if self.req.hook && self.req.message.is_none() {
                    return out;
                }
                let commits: Vec<String> = if self.req.message.is_some() {
                    vec![UNBORN_COMMIT.to_string()]
                } else {
                    commit_range(action, self.req.base.as_deref())
                        .and_then(|range| self.req.commits.get(&range).cloned())
                        .unwrap_or_default()
                };
                // One invocation per commit, each its own group, in the
                // order of the history (oldest first): the group's key
                // leads with the commit's position, never its hash, so
                // tasks are planned and numbered the same on every run.
                for (position, commit) in commits.into_iter().enumerate() {
                    out.groups
                        .insert(format!("{position:08}:{commit}"), vec![commit]);
                }
            }
            On::Repo => {
                if action.always() {
                    out.groups.insert(".".to_string(), Vec::new());
                    return out;
                }
                let mut units: Vec<String> = Vec::new();
                let mut cover: BTreeSet<String> = BTreeSet::new();
                for attach in &action.attach {
                    let pattern = GlobSet::new(std::slice::from_ref(&attach.pattern));
                    let matched: BTreeSet<String> = self
                        .index
                        .units()
                        .iter()
                        .filter(|unit| pattern.matches(&unit.root))
                        .map(|unit| unit.root.clone())
                        .collect();
                    if attach.deps {
                        cover.extend(index::dependencies(self.index, &matched));
                    } else {
                        cover.extend(matched.iter().cloned());
                    }
                    units.extend(matched);
                }
                units.sort();
                units.dedup();
                let mut patterns: Vec<String> = action.inputs.clone();
                patterns.extend(action.outputs.iter().cloned());
                let patterns = GlobSet::new(&patterns);
                for path in &scope.paths {
                    let hit = cover.iter().any(|unit| {
                        !unit.starts_with("input:") && (under(unit, path) || under(path, unit))
                    }) || self
                        .index
                        .inputs_at(path)
                        .iter()
                        .any(|input| cover.contains(input))
                        || self.patterns_hit(&patterns, path);
                    if hit {
                        out.hits.insert(path.clone());
                    }
                }
                if scope.is_whole() || !out.hits.is_empty() {
                    out.groups.insert(".".to_string(), units);
                    out.cover = cover
                        .into_iter()
                        .filter(|unit| !unit.starts_with("input:"))
                        .collect();
                }
            }
        }
        out
    }

    /// The values of an action's variables read at a directory.
    pub(crate) fn read_vars(
        &self,
        action: &Action,
        group: &str,
        member: Option<&str>,
    ) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for var in &action.vars {
            // Without a group of a named kind there is no manifest
            // directory to read at: use the nearest directory at or above
            // the member that holds the first file the variable reads.
            let mut dir = group.to_string();
            // A unit or workspace member holds its own manifest: read it
            // there, whatever group the member is invoked in; members
            // grouped by their nearest configuration share the manifest
            // beside it, the project that configuration makes.
            if matches!(action.on, On::Units | On::Workspaces)
                && !matches!(action.group, Some(Group::Config))
                && let Some(member) = member
            {
                dir = member.to_string();
            }
            let anchored = matches!(action.group, Some(Group::Kind(_)))
                || !matches!(action.on, On::Files | On::Dirs);
            if !anchored
                && let Some(member) = member
                && let Some(read) = var.reads.iter().find(|read| !read.file.is_empty())
            {
                let start = if action.on == On::Files {
                    parent(member)
                } else {
                    member
                };
                if let Some(found) = self
                    .index
                    .nearest_config(start, std::slice::from_ref(&read.file))
                {
                    dir = parent(&found).to_string();
                }
            }
            let value = var
                .reads
                .iter()
                .find_map(|read| self.index.read_var(read, &dir))
                .or_else(|| var.default.clone());
            if let Some(value) = value {
                out.insert(var.name.clone(), value);
            }
        }
        out
    }

    /// The outputs placed by its groups (`./PATTERN`, `{unit.path}`) a
    /// generator owns across the whole repository: each pattern under
    /// each group the action selects, where its configuration resolves.
    fn owned_outputs(&self, action: &Action) -> Vec<String> {
        let anchored: Vec<String> = action
            .outputs
            .iter()
            .filter(|pattern| group_placed(pattern))
            .cloned()
            .collect();
        if anchored.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (group, members) in self.select(action, &Scope::whole()).groups {
            if action.config_required && self.index.nearest_config(&group, &action.config).is_none()
            {
                continue;
            }
            let mut parts: Vec<BTreeMap<String, String>> = Vec::new();
            if action.vars.is_empty() || members.is_empty() {
                parts.push(self.read_vars(action, &group, None));
            } else {
                for member in &members {
                    parts.push(self.read_vars(action, &group, Some(member)));
                }
            }
            for vars in parts {
                let vars: Vec<(String, String)> = vars.into_iter().collect();
                for pattern in anchor_outputs(expand_outputs(&anchored, &vars, &group), &group) {
                    if !out.contains(&pattern) {
                        out.push(pattern);
                    }
                }
            }
        }
        out
    }

    /// The task skeletons of one action over a scope, one per group and
    /// variable partition, not yet batched or expanded.
    fn drafts(
        &self,
        action: &Action,
        how: (FormName, Mode, Role),
        scope: &Scope,
        skips: &mut Vec<Skip>,
        hits: &mut BTreeSet<String>,
    ) -> Vec<Task> {
        let (form, mode, role) = how;
        let listed = role == Role::Requested;
        let mut skip = |id: String, reason: SkipReason, evidence: String| {
            skips.push(Skip {
                id,
                action: action.name.clone(),
                reason,
                evidence,
            });
        };
        if self.req.offline && action.needs_network(form) {
            skip(
                action.name.clone(),
                SkipReason::NetworkDenied,
                format!(
                    "the {} form needs the network and the run is offline",
                    form.as_str()
                ),
            );
            return Vec::new();
        }
        if action.on == On::Commits
            && self.req.message.is_none()
            && !(self.req.hook)
            && commit_range(action, self.req.base.as_deref()).is_none()
        {
            skip(
                action.name.clone(),
                SkipReason::NoBase,
                "no --base was given and the branch has no upstream or origin/HEAD to start from"
                    .to_string(),
            );
            return Vec::new();
        }
        let selection = self.select(action, scope);
        if selection.orphans > 0 && listed {
            let kind = match &action.group {
                Some(Group::Kind(kind)) => kind.as_str(),
                _ => "group",
            };
            skip(
                action.name.clone(),
                SkipReason::NoTargets,
                format!("{} file(s) lie under no {kind}", selection.orphans),
            );
        }
        let reach = self.reach(scope);
        let mut out = Vec::new();
        let extents = selection.extents;
        for (group, mut members) in selection.groups {
            members.sort();
            members.dedup();
            let id = format!("{}@{group}", action.name);
            let mut notes = Vec::new();
            if form == FormName::Fix && action.on == On::Units && !self.generated.is_empty() {
                // A unit a generator owns entirely is the generator's to write.
                let owned = |unit: &String| {
                    let mut files = self
                        .index
                        .files()
                        .iter()
                        .filter(|file| under(&file.path, unit))
                        .peekable();
                    files.peek().is_some() && files.all(|file| self.generated.matches(&file.path))
                };
                let left_out: Vec<String> =
                    members.iter().filter(|unit| owned(unit)).cloned().collect();
                if !left_out.is_empty() {
                    members.retain(|unit| !left_out.contains(unit));
                    notes.push(format!(
                        "left out generated unit(s) {}",
                        left_out.join(", ")
                    ));
                    if members.is_empty() {
                        continue;
                    }
                }
            }
            let config = if action.config.is_empty() {
                None
            } else {
                self.index.nearest_config(&group, &action.config)
            };
            if config.is_none() && action.config_required {
                skip(
                    id,
                    SkipReason::ConfigMissing,
                    format!("no {} at or above {group}", action.config.join(", ")),
                );
                continue;
            }
            let widened = matches!(action.on, On::Dirs | On::Units | On::Workspaces)
                && !scope.is_whole()
                && members
                    .iter()
                    .any(|member| !scope.contains(member) && !self.in_reach(&reach, member));
            if widened && action.narrow_skip {
                skip(
                    id,
                    SkipReason::CannotNarrow,
                    format!("the request is narrower than {group}"),
                );
                continue;
            }
            let mut parts: BTreeMap<Vec<(String, String)>, Vec<String>> = BTreeMap::new();
            if action.vars.is_empty() || members.is_empty() {
                let vars = self.read_vars(action, &group, None);
                parts.insert(vars.into_iter().collect(), members);
            } else {
                for member in members {
                    let vars = self.read_vars(action, &group, Some(&member));
                    parts
                        .entry(vars.into_iter().collect())
                        .or_default()
                        .push(member);
                }
            }
            let cwd = match &action.cwd {
                WorkDir::Group => group.clone(),
                WorkDir::Repo => ".".to_string(),
                WorkDir::Unit => index::unit_of(self.index, &group, None)
                    .map_or(group.clone(), |unit| unit.root.clone()),
                WorkDir::Path(path) => path.clone(),
            };
            // A commit is no place: its tasks run at the root unless a
            // directory is named.
            let (group_id, cwd) = match (&action.cwd, action.on) {
                (WorkDir::Path(_), On::Commits) => (".".to_string(), cwd),
                (_, On::Commits) => (".".to_string(), ".".to_string()),
                _ => (group.clone(), cwd),
            };
            for (vars, members) in parts {
                let outputs =
                    anchor_outputs(expand_outputs(&action.outputs, &vars, &group), &group);
                let writer = form == FormName::Fix
                    || mode == Mode::Install
                    || (action.kind == ActionKind::Generate
                        && form == FormName::Run
                        && mode == Mode::Normal);
                out.push(Task {
                    id: String::new(),
                    action: action.name.clone(),
                    tool: action.tool.clone(),
                    kind: action.kind,
                    on: action.on,
                    form,
                    mode,
                    role,
                    group: group_id.clone(),
                    part: None,
                    cwd: cwd.clone(),
                    members,
                    extent: extents.get(&group).cloned().unwrap_or_default(),
                    cover: selection.cover.clone(),
                    widened,
                    restore_outside_request: form == FormName::Fix && widened && !self.req.widen,
                    config: config.clone(),
                    vars: vars.into_iter().collect(),
                    outputs,
                    argv: Vec::new(),
                    probe_argv: None,
                    env: Vec::new(),
                    timeout_secs: action.timeout_secs,
                    slots: action.slots.unwrap_or(1),
                    exclusive: Vec::new(),
                    writer,
                    needs: Vec::new(),
                    gated_by: Vec::new(),
                    gate_keys: gate_keys(self.decls, action),
                    speculative: false,
                    phase: 0,
                    scratch: false,
                    errors: Vec::new(),
                    notes: notes.clone(),
                    work: None,
                });
            }
        }
        if listed {
            hits.extend(selection.hits);
        }
        out
    }
}

/// The (library, kind) pairs an action gates as.
fn gate_keys(decls: &Decls, action: &Action) -> Vec<(String, ActionKind)> {
    let mut keys = vec![(action.library().to_string(), action.kind)];
    for name in &action.subsumes {
        if let Some(subsumed) = decls.action(name) {
            keys.push((subsumed.library().to_string(), subsumed.kind));
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

/// Whether a gate applies to a task: the gate's library declares the
/// task's action, or the task is a repository-level action attached to
/// units (which any library's gate may block).
pub fn gate_applies(gate: &Gate, task: &Task) -> bool {
    gate.blocks.contains(&task.kind)
        && (namespace(&task.action) == gate.library
            || (task.on == On::Repo && !task.cover.is_empty()))
}

/// The form and mode a verb runs an action in; `None` when the verb has
/// nothing to run for it.
fn pick_form(verb: Verb, action: &Action) -> Option<(FormName, Mode)> {
    let read_form = || {
        if action.check.is_some() {
            Some((FormName::Check, Mode::Normal))
        } else {
            action
                .run
                .is_some()
                .then_some((FormName::Run, Mode::Normal))
        }
    };
    let run_form = || {
        if action.run.is_some() {
            Some((FormName::Run, Mode::Normal))
        } else {
            action
                .check
                .is_some()
                .then_some((FormName::Check, Mode::Normal))
        }
    };
    match (verb, action.kind) {
        (Verb::Check, ActionKind::Generate) => {
            if action.check.is_some() {
                Some((FormName::Check, Mode::Normal))
            } else {
                action.run.is_some().then_some((FormName::Run, Mode::Drift))
            }
        }
        (Verb::Check, _) => read_form(),
        (Verb::Fix, ActionKind::Generate) => action
            .run
            .is_some()
            .then_some((FormName::Run, Mode::Normal)),
        (Verb::Fix, _) => action
            .fix
            .is_some()
            .then_some((FormName::Fix, Mode::Normal)),
        (Verb::Install, _) => action
            .run
            .is_some()
            .then_some((FormName::Run, Mode::Install)),
        (Verb::Test | Verb::Run, _) => run_form(),
    }
}

/// Plans a verb over a scope.
pub fn plan(decls: &Decls, index: &dyn Index, req: &PlanRequest) -> Plan {
    let outputs: Vec<String> = generated_outputs(decls, index)
        .into_iter()
        .map(|(_, pattern)| pattern)
        .collect();
    let cx = Cx {
        decls,
        index,
        req,
        generated: GlobSet::new(&outputs),
    };
    let mut plan = Plan::default();
    let mut hits: BTreeSet<String> = BTreeSet::new();

    // ---- which actions the verb runs ---------------------------------
    let mut want: Vec<ActionKind> = req.verb.kinds().to_vec();
    if req.verb == Verb::Run {
        if req.only.len() != 1 {
            plan.errors.push(PlanError::RunNeedsOneAction);
            return plan;
        }
    } else if !req.kinds.is_empty() {
        for kind in &req.kinds {
            if !want.contains(kind) {
                plan.errors.push(PlanError::KindNotRun {
                    verb: req.verb.as_str(),
                    kind: kind.as_str(),
                    action: None,
                });
            }
        }
        want.retain(|kind| req.kinds.contains(kind));
    }
    for name in &req.only {
        match decls.action(name) {
            None => {
                let runs: Vec<String> = decls
                    .actions
                    .values()
                    .filter(|resolved| {
                        resolved.action.kind == ActionKind::Run
                            && resolved.action.tool.as_deref() == Some(name.as_str())
                    })
                    .map(|resolved| resolved.action.name.clone())
                    .collect();
                plan.errors.push(if runs.len() > 1 {
                    PlanError::AmbiguousTool {
                        tool: name.clone(),
                        actions: runs,
                    }
                } else {
                    PlanError::UnknownAction(name.clone())
                });
            }
            Some(action)
                if !want.contains(&action.kind) && req.verb.kinds().contains(&action.kind) =>
            {
                plan.errors.push(PlanError::KindLeftOut {
                    action: name.clone(),
                    kind: action.kind.as_str(),
                    kinds: req.kinds.iter().map(|kind| kind.as_str()).collect(),
                });
            }
            Some(action) if !want.contains(&action.kind) => {
                plan.errors.push(PlanError::KindNotRun {
                    verb: req.verb.as_str(),
                    kind: action.kind.as_str(),
                    action: Some(name.clone()),
                });
            }
            Some(_) => {}
        }
    }
    if plan.errors.iter().any(PlanError::is_usage) {
        return plan;
    }

    // ---- requested tasks ---------------------------------------------
    let mut drafts: Vec<Task> = Vec::new();
    let mut always: Vec<(&Action, FormName, Mode)> = Vec::new();
    let work_drafts = req
        .work
        .as_ref()
        .map(|work| crate::work::drafts(&cx, work, &want, &mut plan));
    let by_scope = work_drafts.is_none();
    if let Some(work) = work_drafts {
        drafts = work;
    }
    for (name, resolved) in decls.actions.iter().filter(|_| by_scope) {
        let action = &resolved.action;
        let named = req.only.contains(name);
        if (!req.only.is_empty() && !named) || !want.contains(&action.kind) {
            continue;
        }
        let mut skip = |reason: SkipReason, evidence: String| {
            plan.skips.push(Skip {
                id: name.clone(),
                action: name.clone(),
                reason,
                evidence,
            });
        };
        if !resolved.enabled {
            if resolved.disabled {
                skip(
                    SkipReason::Disabled,
                    "disabled by the repository".to_string(),
                );
            } else if named {
                skip(
                    SkipReason::Disabled,
                    "declared default=off and not enabled".to_string(),
                );
            }
            continue;
        }
        let Some((form, mode)) = pick_form(req.verb, action) else {
            // Under fix an action without a fix form is only checked
            // again afterwards, unless it was named: then the request
            // asks for a form it does not have.
            if req.verb != Verb::Fix || named {
                plan.errors.push(PlanError::NoForm {
                    action: name.clone(),
                    verb: req.verb.as_str(),
                });
            }
            continue;
        };
        if !action.labels.is_empty()
            && !named
            && !action.labels.iter().any(|label| req.with.contains(label))
        {
            skip(
                SkipReason::OptIn,
                format!("runs with --with {}", action.labels.join(" or --with ")),
            );
            continue;
        }
        if action.always() && !req.scope.is_whole() && !named {
            always.push((action, form, mode));
            continue;
        }
        let before = plan.skips.len();
        let made = cx.drafts(
            action,
            (form, mode, Role::Requested),
            &req.scope,
            &mut plan.skips,
            &mut hits,
        );
        if made.is_empty() && plan.skips.len() == before {
            plan.skips.push(Skip {
                id: name.clone(),
                action: name.clone(),
                reason: SkipReason::NoTargets,
                evidence: no_targets_evidence(action, &req.scope),
            });
        }
        drafts.extend(made);
    }
    // An action with nothing that brings it into scope runs whenever its
    // verb runs anything.
    for (action, form, mode) in always {
        if drafts.is_empty() {
            plan.skips.push(Skip {
                id: action.name.clone(),
                action: action.name.clone(),
                reason: SkipReason::NoTargets,
                evidence: "runs whenever its verb runs anything; nothing else is in the request"
                    .to_string(),
            });
        } else {
            drafts.extend(cx.drafts(
                action,
                (form, mode, Role::Requested),
                &req.scope,
                &mut plan.skips,
                &mut hits,
            ));
        }
    }
    if req.work.is_none() {
        plan.unselected = req
            .scope
            .paths
            .iter()
            .filter(|path| !hits.contains(*path))
            .cloned()
            .collect();
    }

    // ---- gates and prerequisites, to a fixed point ---------------------
    let mut unmet: Vec<(String, String)> = Vec::new();
    loop {
        let mut added: Vec<Task> = Vec::new();
        let planned: BTreeSet<&str> = drafts.iter().map(|task| task.action.as_str()).collect();
        // A write form reports nothing a gate could read: only read forms stand in.
        let stands_in = |name: &str| {
            drafts.iter().any(|task| {
                task.form != FormName::Fix
                    && cx.action(&task.action).subsumes.iter().any(|s| s == name)
            })
        };

        // A gate is a prerequisite: its gating actions are planned
        // whenever a task it blocks is, unless a planned action subsumes
        // them.
        let mut gating: BTreeMap<&str, (bool, Vec<String>)> = BTreeMap::new();
        for task in &drafts {
            for gate in decls.gates.iter().filter(|gate| gate_applies(gate, task)) {
                for (name, resolved) in &decls.actions {
                    let candidate = &resolved.action;
                    if !resolved.enabled
                        || candidate.library() != gate.library
                        || candidate.kind != gate.kind
                        || planned.contains(name.as_str())
                        || stands_in(name)
                    {
                        continue;
                    }
                    // The gate runs over what it may block. For the
                    // library's own tasks that is the request and whatever
                    // the task takes beyond it; for a repository-level
                    // task, the units it speaks for, and none when it is
                    // attached to none.
                    if task.on == On::Repo && task.cover.is_empty() {
                        continue;
                    }
                    let (whole, paths) = gating.entry(name.as_str()).or_default();
                    if namespace(&task.action) == gate.library && task.on != On::Repo {
                        *whole |= req.scope.is_whole();
                        paths.extend(req.scope.paths.iter().cloned());
                        paths.extend(
                            task.members
                                .iter()
                                .filter(|member| !req.scope.contains(member))
                                .cloned(),
                        );
                    }
                    paths.extend(task.cover.iter().cloned());
                }
            }
        }
        for (name, (whole, mut paths)) in gating {
            paths.sort();
            paths.dedup();
            let scope = if whole {
                Scope::whole()
            } else {
                Scope { paths }
            };
            let action = cx.action(name);
            if let Some((form, mode)) = pick_form(Verb::Check, action) {
                let mut unused = BTreeSet::new();
                let mut skips = Vec::new();
                added.extend(cx.drafts(
                    action,
                    (form, mode, Role::Gate),
                    &scope,
                    &mut skips,
                    &mut unused,
                ));
                keep_prominent(&mut plan.skips, skips);
            }
        }

        // Prerequisites: an action another one needs is planned with it,
        // over its own targets. An install prerequisite is only probed.
        let mut needed: BTreeSet<&str> = BTreeSet::new();
        for task in drafts.iter().chain(&added) {
            for need in &cx.action(&task.action).needs {
                if planned.contains(need.as_str())
                    || added.iter().any(|other| &other.action == need)
                {
                    continue;
                }
                match decls.actions.get(need) {
                    Some(resolved) if resolved.enabled => {
                        needed.insert(need.as_str());
                    }
                    Some(_) => unmet.push((
                        task.action.clone(),
                        format!("needs {need}, which is not in effect"),
                    )),
                    None => unmet.push((
                        task.action.clone(),
                        format!("needs {need}, which is not declared"),
                    )),
                }
            }
        }
        for name in needed {
            let action = cx.action(name);
            let choice = match (action.kind, req.verb) {
                (ActionKind::Install, Verb::Install) => {
                    action.run.as_ref().map(|_| (FormName::Run, Mode::Install))
                }
                (ActionKind::Install, _) => action
                    .check
                    .as_ref()
                    .map(|_| (FormName::Check, Mode::Probe)),
                _ => pick_form(Verb::Run, action),
            };
            // An install action without a probe is assumed satisfied.
            let Some((form, mode)) = choice else { continue };
            let mut unused = BTreeSet::new();
            let mut skips = Vec::new();
            added.extend(cx.drafts(
                action,
                (form, mode, Role::Prerequisite),
                &Scope::whole(),
                &mut skips,
                &mut unused,
            ));
            keep_prominent(&mut plan.skips, skips);
        }
        let grew = !added.is_empty();
        drafts.extend(added);
        if !grew {
            break;
        }
    }
    // A task whose prerequisite cannot exist does not run.
    unmet.sort();
    unmet.dedup();
    for (action, evidence) in &unmet {
        let before = drafts.len();
        drafts.retain(|task| &task.action != action);
        if drafts.len() != before {
            plan.skips.push(Skip {
                id: action.clone(),
                action: action.clone(),
                reason: SkipReason::PrerequisiteFailed,
                evidence: evidence.clone(),
            });
        }
    }
    // A prerequisite nothing on its ancestry line needs is not planned.
    loop {
        let before = drafts.len();
        let keep: Vec<bool> = drafts
            .iter()
            .map(|task| {
                task.role != Role::Prerequisite
                    || drafts.iter().any(|other| {
                        cx.action(&other.action).needs.contains(&task.action)
                            && serves(other, &task.group)
                    })
            })
            .collect();
        let mut keep = keep.into_iter();
        drafts.retain(|_| keep.next().unwrap_or(true));
        if drafts.len() == before {
            break;
        }
    }

    // ---- subsumption: an action replaces another where both would run --
    let mut subsumed: Vec<(String, String, String)> = Vec::new();
    let covering: Vec<(Ref, String, Vec<String>, FormName)> = drafts
        .iter()
        .filter(|task| !cx.action(&task.action).subsumes.is_empty() && task.mode != Mode::Probe)
        .map(|task| {
            (
                task.action.clone(),
                task.group.clone(),
                task.members.clone(),
                task.form,
            )
        })
        .collect();
    for (by, group, members, form) in &covering {
        for target in &cx.action(by).subsumes {
            // A write form replaces a write form; it reports nothing, so
            // it cannot replace a read form.
            let replaces = |task: &Task| {
                &task.action == target && (*form != FormName::Fix || task.form == FormName::Fix)
            };
            for task in drafts.iter_mut().filter(|task| replaces(task)) {
                if task.members.is_empty() || members.is_empty() {
                    if &task.group == group {
                        task.members.clear();
                        subsumed.push((task.action.clone(), task.group.clone(), by.clone()));
                        task.group.clear();
                    }
                    continue;
                }
                task.members.retain(|member| !members.contains(member));
                if task.members.is_empty() {
                    subsumed.push((task.action.clone(), task.group.clone(), by.clone()));
                    task.group.clear();
                }
            }
        }
    }
    drafts.retain(|task| !task.group.is_empty());
    subsumed.sort();
    subsumed.dedup();
    for (action, group, by) in subsumed {
        plan.skips.push(Skip {
            id: format!("{action}@{group}"),
            action,
            reason: SkipReason::Subsumed,
            evidence: format!("{by} reports everything it does"),
        });
    }

    formatter_ownership(&cx, &mut drafts, &mut plan);

    // ---- batches and ids -----------------------------------------------
    let mut tasks: Vec<Task> = Vec::new();
    let mut by_identity: BTreeMap<(String, String), Vec<Task>> = BTreeMap::new();
    for draft in drafts {
        by_identity
            .entry((draft.action.clone(), draft.group.clone()))
            .or_default()
            .push(draft);
    }
    for ((action, group), parts) in by_identity {
        let mut chunks: Vec<Task> = Vec::new();
        for part in parts {
            chunks.extend(batches(&cx, part));
        }
        let split = chunks.len() > 1;
        for (at, mut chunk) in chunks.into_iter().enumerate() {
            chunk.part = split.then_some(at as u32 + 1);
            chunk.id = match chunk.part {
                Some(part) => format!("{action}@{group}#{part}"),
                None => format!("{action}@{group}"),
            };
            tasks.push(chunk);
        }
    }

    relate(&cx, &mut tasks, &mut plan.errors);
    for task in &mut tasks {
        expand_task(decls, index, req, task);
    }
    plan.tasks = tasks;
    plan.skips
        .sort_by(|left, right| left.id.cmp(&right.id).then(left.reason.cmp(&right.reason)));
    plan.skips.dedup();
    plan
}

fn no_targets_evidence(action: &Action, scope: &Scope) -> String {
    let what = match action.on {
        On::Files => "no file it selects",
        On::Dirs => "no directory holding files it selects",
        On::Units => "no unit of its kinds",
        On::Workspaces => "no workspace of its kinds",
        On::Repo => "nothing it is attached to or reads",
        On::Commits => "no commit of its range",
    };
    if scope.is_whole() {
        format!("{what} is in the index")
    } else {
        format!("{what} is in the request")
    }
}

/// Two formatters selecting one file: the one that resolves a
/// configuration file owns it; otherwise it is an error the caller
/// reports.
fn formatter_ownership(cx: &Cx<'_>, drafts: &mut Vec<Task>, plan: &mut Plan) {
    let mut owners: BTreeMap<String, BTreeSet<Ref>> = BTreeMap::new();
    for task in drafts
        .iter()
        .filter(|task| task.kind == ActionKind::Format && task.on == On::Files)
    {
        for member in &task.members {
            owners
                .entry(member.clone())
                .or_default()
                .insert(task.action.clone());
        }
    }
    let mut remove: BTreeMap<Ref, BTreeMap<String, Ref>> = BTreeMap::new();
    let mut conflicts: BTreeMap<(Ref, Ref), (usize, String)> = BTreeMap::new();
    for (file, actions) in owners.iter().filter(|(_, actions)| actions.len() > 1) {
        let resolving: Vec<&Ref> = actions
            .iter()
            .filter(|name| {
                let action = cx.action(name);
                !action.config.is_empty()
                    && cx
                        .index
                        .nearest_config(parent(file), &action.config)
                        .is_some()
            })
            .collect();
        if let [owner] = resolving.as_slice() {
            for other in actions.iter().filter(|name| name != owner) {
                remove
                    .entry(other.clone())
                    .or_default()
                    .insert(file.clone(), (*owner).clone());
            }
        } else {
            let mut names = actions.iter();
            let pair = (
                names.next().cloned().unwrap_or_default(),
                names.next().cloned().unwrap_or_default(),
            );
            let entry = conflicts.entry(pair).or_insert((0, file.clone()));
            entry.0 += 1;
        }
    }
    for ((first, second), (files, example)) in conflicts {
        plan.errors.push(PlanError::FormatterConflict {
            first,
            second,
            files,
            example,
        });
    }
    for task in drafts.iter_mut() {
        let Some(files) = remove.get(&task.action) else {
            continue;
        };
        let before = task.members.len();
        task.members.retain(|member| !files.contains_key(member));
        let gone = before - task.members.len();
        if gone == 0 {
            continue;
        }
        let owner = files.values().next().cloned().unwrap_or_default();
        if task.members.is_empty() {
            plan.skips.push(Skip {
                id: format!("{}@{}", task.action, task.group),
                action: task.action.clone(),
                reason: SkipReason::Subsumed,
                evidence: format!(
                    "{owner} resolves a configuration file for its {gone} file(s) and owns them"
                ),
            });
            task.group.clear();
        } else {
            task.notes.push(format!(
                "{gone} file(s) left to {owner}, which resolves a configuration file for them"
            ));
        }
    }
    drafts.retain(|task| !task.group.is_empty());
}

/// Splits a group's members over invocations: by argument bytes always,
/// by count when declared. A batch never crosses a group.
fn batches(cx: &Cx<'_>, task: Task) -> Vec<Task> {
    let action = cx.action(&task.action);
    let takes_members = action.form(task.form).is_some_and(|form| {
        let direct = |argv: &[String]| {
            argv.iter()
                .any(|arg| arg == "{files}" || arg == "{members}")
        };
        direct(&form.argv)
            || action.args.iter().any(|group| {
                form.argv.contains(&format!("{{{}}}", group.name)) && direct(&group.argv)
            })
    });
    if task.on == On::Repo || !takes_members || task.members.is_empty() {
        return vec![task];
    }
    let most = cx
        .req
        .batch
        .or(action.batch)
        .map(|count| count.max(1) as usize);
    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut size = 0usize;
    for member in &task.members {
        let bytes: usize = match member_args(cx.decls, cx.index, cx.req, &task, action, member) {
            Ok(args) => args.iter().map(|arg| arg.to_string().len() + 1).sum(),
            Err(_) => member.len() + 1,
        };
        let full =
            size + bytes > cx.req.byte_limit || most.is_some_and(|most| current.len() >= most);
        if !current.is_empty() && full {
            chunks.push(std::mem::take(&mut current));
            size = 0;
        }
        current.push(member.clone());
        size += bytes;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.len() <= 1 {
        return vec![task];
    }
    chunks
        .into_iter()
        .map(|members| Task {
            members,
            ..task.clone()
        })
        .collect()
}

/// What expansion reads beside the task.
#[derive(Clone, Copy)]
struct World<'a> {
    decls: &'a Decls,
    index: &'a dyn Index,
    req: &'a PlanRequest,
}

/// Whether a prerequisite task of the group `group` serves `needer`:
/// their groups lie on one ancestry line, or, for an action on the
/// repository attached to units, one of those units lies on one line
/// with it, so a harness attached to one crate needs the build of its
/// workspace and no other.
fn serves(needer: &Task, group: &str) -> bool {
    let on_line = |left: &str, right: &str| under(left, right) || under(right, left);
    if needer.on == On::Repo && !needer.members.is_empty() {
        return needer.members.iter().any(|unit| on_line(unit, group));
    }
    on_line(&needer.group, group)
}

/// Whether a gating task `other` can withhold anything of `task`: for
/// an action on the repository that speaks for units, one of the
/// gating task's members (or its group, where it has none) lies on one
/// line with what the action covers; for any other, always, as their
/// members are compared when the gate is applied.
fn covers(task: &Task, other: &Task) -> bool {
    if task.on != On::Repo || task.cover.is_empty() {
        return true;
    }
    let on_line = |left: &str, right: &str| under(left, right) || under(right, left);
    let theirs: Vec<&String> = if other.members.is_empty() {
        vec![&other.group]
    } else {
        other.members.iter().collect()
    };
    task.cover
        .iter()
        .any(|covered| theirs.iter().any(|member| on_line(covered, member)))
}

/// Fills in `needs`, `gated_by`, `speculative` and `phase`, and puts the
/// tasks in their deterministic order.
fn relate(cx: &Cx<'_>, tasks: &mut [Task], errors: &mut Vec<PlanError>) {
    let count = tasks.len();
    let mut needs: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut gated: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut speculative = vec![false; count];
    for at in 0..count {
        let task = &tasks[at];
        let action = cx.action(&task.action);
        for (other_at, other) in tasks.iter().enumerate() {
            if other_at == at {
                continue;
            }
            if action.needs.contains(&other.action) && serves(task, &other.group) {
                needs[at].push(other_at);
            }
        }
        let mut firm = false;
        for (other_at, other) in tasks.iter().enumerate() {
            if other.action == task.action
                || other.mode == Mode::Probe
                || other.form == FormName::Fix
                || !covers(task, other)
            {
                continue;
            }
            let gates: Vec<&Gate> = other
                .gate_keys
                .iter()
                .filter_map(|(library, kind)| cx.decls.gate(library, *kind))
                .filter(|gate| gate_applies(gate, task))
                .collect();
            if gates.is_empty() {
                continue;
            }
            gated[at].push(other_at);
            firm |= gates.iter().any(|gate| !gate.speculative);
        }
        speculative[at] = !gated[at].is_empty() && !firm;
    }
    // Longest-path layering over needs and firm gates; writers follow the
    // declared fix order.
    let rank = |task: &Task| cx.decls.fix_rank(namespace(&task.action), task.kind);
    let mut phase = vec![0u32; count];
    let mut rounds = 0;
    loop {
        let mut moved = false;
        for at in 0..count {
            let mut least = 0;
            for dep in needs[at].iter().chain(if speculative[at] {
                [].iter()
            } else {
                gated[at].iter()
            }) {
                least = least.max(phase[*dep] + 1);
            }
            let generators = |other: &Task| other.writer && other.kind == ActionKind::Generate;
            if tasks[at].writer && tasks[at].mode != Mode::Install {
                // Writers follow the declared fix order, and a fixer starts
                // only when everything that reads the tree (gates,
                // prerequisites) is done.
                let fixer = tasks[at].kind != ActionKind::Generate;
                for other in 0..count {
                    let earlier = tasks[other].writer && rank(&tasks[other]) < rank(&tasks[at]);
                    if earlier || (fixer && !tasks[other].writer) {
                        least = least.max(phase[other] + 1);
                    }
                }
            } else if tasks[at].kind > ActionKind::Build {
                // Generators write before anything reads what they generate.
                for other in 0..count {
                    if generators(&tasks[other]) {
                        least = least.max(phase[other] + 1);
                    }
                }
            }
            if least > phase[at] {
                phase[at] = least;
                moved = true;
            }
        }
        rounds += 1;
        if !moved {
            break;
        }
        if rounds > count + 2 {
            let stuck = (0..count)
                .max_by_key(|at| phase[*at])
                .map(|at| tasks[at].id.clone())
                .unwrap_or_default();
            errors.push(PlanError::Cycle(stuck));
            break;
        }
    }
    let ids: Vec<String> = tasks.iter().map(|task| task.id.clone()).collect();
    for (at, task) in tasks.iter_mut().enumerate() {
        task.needs = needs[at].iter().map(|dep| ids[*dep].clone()).collect();
        task.gated_by = gated[at].iter().map(|dep| ids[*dep].clone()).collect();
        task.needs.sort();
        task.gated_by.sort();
        task.speculative = speculative[at];
        task.phase = phase[at];
    }
    let order = |task: &Task| {
        let within = if task.writer {
            rank(task)
        } else {
            task.kind as usize
        };
        (
            task.phase,
            within,
            task.action.clone(),
            task.group.clone(),
            task.part,
        )
    };
    tasks.sort_by_key(order);
}

fn absolute(root: &str, path: &str) -> String {
    if root.is_empty() {
        path.to_string()
    } else if path == "." {
        root.to_string()
    } else {
        format!("{}/{path}", root.trim_end_matches('/'))
    }
}

fn resolve_local<'a, T>(table: &'a BTreeMap<Ref, T>, from: &str, name: &str) -> Option<&'a Ref> {
    let own = format!("{}.{name}", namespace(from));
    table
        .get_key_value(&own)
        .or_else(|| table.get_key_value(name))
        .map(|(key, _)| key)
        .or_else(|| table.keys().find(|key| local_name(key) == name))
}

fn task_lookup(
    decls: &Decls,
    index: &dyn Index,
    req: &PlanRequest,
    task: &Task,
    name: &str,
) -> Lookup {
    let value = |text: String| Lookup::Value(text);
    match name {
        "repo" => return value(absolute(&req.repo_root, ".")),
        "group.root" => return value(absolute(&req.repo_root, &task.group)),
        "group.id" => {
            let kinds = decls.action(&task.action).map(id_kinds).unwrap_or_default();
            return value(
                index::unit_at(index, &task.group)
                    .map_or(task.group.clone(), |unit| unit.id_for(&kinds).to_string()),
            );
        }
        "config" => {
            return match &task.config {
                Some(config) => value(relative(config, &task.cwd)),
                None => Lookup::Unknown,
            };
        }
        "scratch" => return Lookup::Late(Late::Scratch),
        "work.test-filter" | "work.test-names" | "work.files" | "work.overlay" | "work.dir"
            if task.work.is_some() =>
        {
            let work = task.work.as_deref().expect("checked");
            return match name {
                "work.test-filter" => value(work.test_filter()),
                "work.test-names" => value(work.test_names().join(" ")),
                "work.files" => value(
                    work.tests()
                        .map(|item| {
                            crate::work::absolute(&absolute(&req.repo_root, "."), &item.placed)
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                "work.overlay" => Lookup::Late(Late::InScratch("work/overlay.json".to_string())),
                _ => Lookup::Late(Late::InScratch("work".to_string())),
            };
        }
        "base" => {
            return match &req.base {
                Some(base) => value(base.clone()),
                None => Lookup::Unknown,
            };
        }
        _ => {}
    }
    if task.on == On::Commits
        && let [member] = task.members.as_slice()
    {
        match name {
            "commit.sha" => {
                return value(if member == UNBORN_COMMIT {
                    String::new()
                } else {
                    member.clone()
                });
            }
            "commit.message-file" => {
                let file = if member == UNBORN_COMMIT {
                    req.message.clone()
                } else {
                    req.commit_files.get(member).cloned()
                };
                return file.map_or(Lookup::Unknown, value);
            }
            _ => {}
        }
    }
    if let Some(var) = name.strip_prefix("var.") {
        // A variable of several values, where one value is wanted, is
        // them all, spaced.
        return task
            .vars
            .get(var)
            .map_or(Lookup::Unknown, |found| value(found.replace(MANY, " ")));
    }
    if let Some(wanted) = name.strip_prefix("tool.") {
        // The task's tool and the tools it needs, each by its name in
        // its namespace or by an executable its recipes name.
        let mut tools: Vec<&crate::model::Tool> = Vec::new();
        if let Some(own) = task.tool.as_ref().and_then(|tool| decls.tools.get(tool)) {
            tools.push(own);
            tools.extend(own.needs.iter().filter_map(|need| decls.tools.get(need)));
        }
        for tool in tools {
            if local_name(&tool.name) == wanted {
                return match req.tools.get(&tool.name) {
                    Some(path) => value(path.clone()),
                    None => Lookup::Late(Late::Tool(tool.name.clone())),
                };
            }
            if tool.bins.iter().any(|bin| bin == wanted) {
                return match req.bins.get(&(tool.name.clone(), wanted.to_string())) {
                    Some(path) => value(path.clone()),
                    None => Lookup::Late(Late::Bin {
                        tool: tool.name.clone(),
                        name: wanted.to_string(),
                    }),
                };
            }
        }
        return Lookup::Unknown;
    }
    // Units and workspaces run one invocation each unless grouped, so
    // the member's own values stand wherever a value expands.
    if matches!(task.on, On::Units | On::Workspaces)
        && let [member] = task.members.as_slice()
    {
        match (name, task.on) {
            ("unit.id", On::Units) => {
                let kinds = decls
                    .action(&task.action)
                    .map(|action| action.select.kinds.clone())
                    .unwrap_or_default();
                return value(
                    index::unit_at(index, member)
                        .map_or(member.clone(), |unit| unit.id_for(&kinds).to_string()),
                );
            }
            ("unit.root", On::Units) | ("workspace.root", On::Workspaces) => {
                return value(relative(member, &task.cwd));
            }
            ("unit.path", On::Units) | ("workspace.path", On::Workspaces) => {
                return value(member.clone());
            }
            _ => {}
        }
    }
    if let Some(fact) = name.strip_prefix("fact.") {
        let known = task
            .tool
            .as_ref()
            .and_then(|tool| req.facts.get(tool))
            .and_then(|facts| facts.get(fact));
        return match known {
            Some(found) => value(found.clone()),
            None => Lookup::Late(Late::Fact {
                tool: task.tool.clone(),
                name: fact.to_string(),
            }),
        };
    }
    if let Some(rest) = name.strip_prefix("capture.") {
        // `capture.A.K` or `capture.NS.A.K`: the longest action name wins.
        let mut parts = rest.splitn(3, '.');
        let (first, second, third) = (parts.next(), parts.next(), parts.next());
        if let (Some(ns), Some(local), Some(key)) = (first, second, third) {
            let full = format!("{ns}.{local}");
            if decls.actions.contains_key(&full) {
                return Lookup::Late(Late::Capture {
                    action: full,
                    key: key.to_string(),
                });
            }
        }
        if let Some((local, key)) = rest.split_once('.')
            && let Some(full) = resolve_local(&decls.actions, &task.action, local)
        {
            return Lookup::Late(Late::Capture {
                action: full.clone(),
                key: key.to_string(),
            });
        }
        return Lookup::Unknown;
    }
    Lookup::Unknown
}

/// The skips of an action planned only as a gate or a prerequisite
/// that a run must show: one it was not asked for that has nothing to
/// do somewhere (a package another package manager locks, a unit with
/// no configuration) is not needed there, and is not listed.
fn keep_prominent(skips: &mut Vec<Skip>, drafted: Vec<Skip>) {
    skips.extend(drafted.into_iter().filter(|skip| skip.reason.prominent()));
}

/// The kinds whose identity names a task's group: the kind the action
/// groups by, then the kinds it selects.
pub fn id_kinds(action: &Action) -> Vec<String> {
    let mut kinds = Vec::new();
    if let Some(Group::Kind(kind)) = &action.group {
        kinds.push(kind.clone());
    }
    kinds.extend(action.select.kinds.iter().cloned());
    kinds
}

/// The arguments one member becomes.
fn member_args(
    decls: &Decls,
    index: &dyn Index,
    req: &PlanRequest,
    task: &Task,
    action: &Action,
    member: &str,
) -> Result<Vec<Arg>, ExpandError> {
    // A name that starts with `-` would read as an option: it is
    // handed over as `./NAME`, which every tool reads as the same file.
    let path = dash_safe(relative(member, &task.cwd));
    let unit = index::unit_at(index, member);
    let lookup = |name: &str| -> Lookup {
        match name {
            "path" => Lookup::Value(path.clone()),
            "dir" => Lookup::Value(if task.on == On::Files {
                parent(&path).to_string()
            } else {
                path.clone()
            }),
            "unit.id" => Lookup::Value(unit.map_or(member.to_string(), |unit| {
                unit.id_for(&action.select.kinds).to_string()
            })),
            "unit.root" | "workspace.root" => Lookup::Value(path.clone()),
            "unit.path" | "workspace.path" => Lookup::Value(member.to_string()),
            "commit.sha" | "commit.message-file" if task.on == On::Commits => {
                let one = Task {
                    members: vec![member.to_string()],
                    ..task.clone()
                };
                task_lookup(decls, index, req, &one, name)
            }
            _ => task_lookup(decls, index, req, task, name),
        }
    };
    action
        .member
        .iter()
        .map(|template| expand::expand(template, &lookup))
        .collect()
}

/// A relative path as an argument: `./` before one that starts with `-`.
fn dash_safe(path: String) -> String {
    if path.starts_with('-') {
        format!("./{path}")
    } else {
        path
    }
}

fn holds(
    index: &dyn Index,
    req: &PlanRequest,
    task: &Task,
    cond: &Cond,
) -> Result<bool, ExpandError> {
    Ok(match cond {
        Cond::Config => task.config.is_some(),
        Cond::Fix => task.form == FormName::Fix,
        // A file task is narrowed when its group selects a file the
        // request leaves out; any other task when it was widened.
        Cond::Narrowed => {
            task.widened
                || (task.on == On::Files
                    && task.extent.iter().any(|path| !req.scope.contains(path)))
        }
        Cond::File(path) => index.exists(&join(&task.cwd, path)),
        Cond::Var(name) => task.vars.contains_key(name),
        Cond::Work => task.work.is_some(),
        Cond::Version(spec) => {
            let version = task
                .tool
                .as_ref()
                .and_then(|tool| req.facts.get(tool))
                .and_then(|facts| facts.get("version"));
            match version {
                Some(version) => expand::version_satisfies(version, spec),
                None => {
                    return Err(ExpandError {
                        placeholder: "fact.version".to_string(),
                        argument: format!("version {spec}"),
                    });
                }
            }
        }
    })
}

fn expand_argv(
    world: World<'_>,
    task: &Task,
    action: &Action,
    argv: &[String],
    nested: bool,
    errors: &mut Vec<ExpandError>,
) -> Vec<Arg> {
    let mut out = Vec::new();
    let World { decls, index, req } = world;
    let lookup = |name: &str| task_lookup(decls, index, req, task, name);
    for template in argv {
        let sole = expand::sole_placeholder(template);
        // A work task's names and files: one argument each.
        if let (Some(name), Some(work)) = (sole.as_deref(), task.work.as_deref()) {
            let values: Option<Vec<String>> = match name {
                "work.test-names" => Some(work.test_names()),
                "work.files" => Some(
                    work.tests()
                        .map(|item| {
                            crate::work::absolute(&absolute(&req.repo_root, "."), &item.placed)
                        })
                        .collect(),
                ),
                _ => None,
            };
            if let Some(values) = values {
                out.extend(values.iter().map(|value| Arg::lit(value)));
                continue;
            }
        }
        let list = matches!(
            (sole.as_deref(), task.on),
            (Some("members"), _) | (Some("files"), On::Files) | (Some("dirs"), On::Dirs)
        );
        if list {
            if task.on == On::Repo {
                continue;
            }
            for member in &task.members {
                match member_args(decls, index, req, task, action, member) {
                    Ok(args) => out.extend(args),
                    Err(error) => errors.push(error),
                }
            }
            continue;
        }
        // A group of the work block expands for a work task alone.
        let work_group = || {
            action.work.as_ref().and_then(|work| {
                work.args
                    .iter()
                    .find(|group| Some(&group.name) == sole.as_ref())
            })
        };
        if !nested
            && sole.is_some()
            && task.work.is_none()
            && action
                .args
                .iter()
                .all(|group| Some(&group.name) != sole.as_ref())
            && work_group().is_some()
        {
            continue;
        }
        if !nested
            && let Some(name) = &sole
            && let Some(group) = action
                .args
                .iter()
                .find(|group| &group.name == name)
                .or_else(work_group)
        {
            let when = group
                .when
                .as_ref()
                .map_or(Ok(true), |cond| holds(index, req, task, cond));
            let unless = group
                .unless
                .as_ref()
                .map_or(Ok(false), |cond| holds(index, req, task, cond));
            match (when, unless) {
                (Ok(true), Ok(false)) => {
                    out.extend(expand_argv(
                        World { decls, index, req },
                        task,
                        action,
                        &group.argv,
                        true,
                        errors,
                    ));
                }
                (Err(error), _) | (_, Err(error)) => errors.push(error),
                _ => {}
            }
            continue;
        }
        // A variable of several values makes one argument per value.
        let many = task.vars.iter().find(|(name, found)| {
            found.contains(MANY) && template.contains(&format!("{{var.{name}}}"))
        });
        if let Some((name, found)) = many {
            let wanted = format!("var.{name}");
            for one in found.split(MANY) {
                let each = |placeholder: &str| {
                    if placeholder == wanted {
                        Lookup::Value(one.to_string())
                    } else {
                        lookup(placeholder)
                    }
                };
                match expand::expand(template, &each) {
                    Ok(arg) => out.push(arg),
                    Err(error) => errors.push(error),
                }
            }
            continue;
        }
        match expand::expand(template, &lookup) {
            Ok(arg) => out.push(arg),
            Err(error) => errors.push(error),
        }
    }
    out
}

/// The output patterns of every generator in effect, by its action's
/// name: a pattern relative to the repository as written, one placed by
/// the task's group (`./PATTERN`, `{unit.path}`) under each group the
/// generator selects.
pub fn generated_outputs(decls: &Decls, index: &dyn Index) -> Vec<(String, String)> {
    let generators: Vec<&Action> = decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled && resolved.action.kind == ActionKind::Generate)
        .map(|resolved| &resolved.action)
        .collect();
    let mut out: Vec<(String, String)> = generators
        .iter()
        .flat_map(|action| {
            action
                .outputs
                .iter()
                .filter(|pattern| !group_placed(pattern))
                .map(|pattern| (action.name.clone(), pattern.clone()))
        })
        .collect();
    if generators
        .iter()
        .any(|action| action.outputs.iter().any(|pattern| group_placed(pattern)))
    {
        let plain: Vec<String> = out.iter().map(|(_, pattern)| pattern.clone()).collect();
        let req = PlanRequest::new(Verb::Check, Scope::whole());
        let cx = Cx {
            decls,
            index,
            req: &req,
            generated: GlobSet::new(&plain),
        };
        for action in generators {
            for pattern in cx.owned_outputs(action) {
                out.push((action.name.clone(), pattern));
            }
        }
    }
    out
}

/// Whether an output pattern is placed by the task's group: read from
/// its directory (`./PATTERN`), or under its unit (`{unit.path}`).
fn group_placed(pattern: &str) -> bool {
    pattern.starts_with("./") || pattern.contains("{unit.path}")
}

/// Output patterns with the ones relative to the task's group
/// (`./PATTERN`) made relative to the repository.
fn anchor_outputs(outputs: Vec<String>, group: &str) -> Vec<String> {
    outputs
        .into_iter()
        .map(|pattern| match pattern.strip_prefix("./") {
            Some(rest) => join(group, rest),
            None => pattern,
        })
        .collect()
}

/// An action's output patterns with the task's variables expanded; a
/// variable of several values makes one pattern per value. `{unit.path}`
/// is the path from the root of the unit or workspace the task runs for
/// (its group), so a unit's generator owns what it writes beside it.
fn expand_outputs(outputs: &[String], vars: &[(String, String)], group: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for pattern in outputs {
        let place = if group == "." || group.is_empty() {
            pattern
                .replace("{unit.path}/", "")
                .replace("{unit.path}", ".")
        } else {
            pattern.replace("{unit.path}", group)
        };
        let mut expanded = vec![place];
        for (name, value) in vars {
            let placeholder = format!("{{var.{name}}}");
            expanded = expanded
                .into_iter()
                .flat_map(|pattern| {
                    if pattern.contains(&placeholder) {
                        value
                            .split(MANY)
                            .map(|one| {
                                let one = one.trim_matches('/').strip_prefix("./").unwrap_or(one);
                                pattern.replace(&placeholder, one)
                            })
                            .collect()
                    } else {
                        vec![pattern]
                    }
                })
                .collect();
        }
        for pattern in expanded {
            if !out.contains(&pattern) {
                out.push(pattern);
            }
        }
    }
    out
}

/// Expands a task's argv, environment and exclusive keys from its
/// action's declaration. Called by the planner, and again by
/// [`with_members`] when a gate withholds members.
fn expand_task(decls: &Decls, index: &dyn Index, req: &PlanRequest, task: &mut Task) {
    let Some(action) = decls.action(&task.action) else {
        return;
    };
    let view = task.clone();
    let mut errors = Vec::new();
    let mut argv = match action.form(view.form) {
        Some(form) => expand_argv(
            World { decls, index, req },
            &view,
            action,
            &form.argv,
            false,
            &mut errors,
        ),
        None => Vec::new(),
    };
    if req.verb == Verb::Run && view.role == Role::Requested {
        argv.extend(req.extra_args.iter().map(|arg| Arg::lit(arg)));
    }
    let probe_argv = match (view.mode, &action.check) {
        (Mode::Install, Some(check)) => Some(expand_argv(
            World { decls, index, req },
            &view,
            action,
            &check.argv,
            false,
            &mut errors,
        )),
        _ => None,
    };
    let lookup = |name: &str| task_lookup(decls, index, req, &view, name);
    let mut env: Vec<(String, Arg)> = Vec::new();
    let work_env: &[(String, String)] = match (&view.work, &action.work) {
        (Some(_), Some(spec)) => &spec.env,
        _ => &[],
    };
    for (name, value) in decls.env.iter().chain(&action.env).chain(work_env) {
        match expand::expand(value, &lookup) {
            Ok(arg) => {
                env.retain(|(existing, _)| existing != name);
                env.push((name.clone(), arg));
            }
            Err(error) => errors.push(error),
        }
    }
    let mut exclusive = Vec::new();
    for key in &action.exclusive {
        match expand::expand(key, &lookup) {
            Ok(arg) => exclusive.push(arg.to_string()),
            Err(error) => errors.push(error),
        }
    }
    task.scratch = argv
        .iter()
        .chain(probe_argv.iter().flatten())
        .chain(env.iter().map(|(_, value)| value))
        .any(|arg| {
            arg.lates()
                .any(|late| matches!(late, Late::Scratch | Late::InScratch(_)))
        });
    task.argv = argv;
    task.probe_argv = probe_argv;
    task.env = env;
    task.exclusive = exclusive;
    task.errors = errors;
}

/// The same task over fewer members: what remains after a gate withheld
/// some. Argv is expanded again.
pub fn with_members(
    decls: &Decls,
    index: &dyn Index,
    req: &PlanRequest,
    task: &Task,
    members: Vec<String>,
) -> Task {
    let mut narrowed = Task {
        members,
        ..task.clone()
    };
    expand_task(decls, index, req, &mut narrowed);
    narrowed
}

/// Why a task cannot use its tool, judged from the facts the tool's
/// version probe yielded and the task's variables: the first `require`
/// of the tool, then of the action, that does not hold. `None` when
/// every requirement holds.
pub fn tool_unusable(
    decls: &Decls,
    task: &Task,
    facts: &BTreeMap<String, String>,
) -> Option<String> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in facts {
        values.insert(format!("fact.{name}"), value.clone());
    }
    for (name, value) in &task.vars {
        values.insert(format!("var.{name}"), value.clone());
    }
    let of_tool = task
        .tool
        .as_ref()
        .and_then(|tool| decls.tools.get(tool))
        .map_or(&[][..], |tool| tool.requires.as_slice());
    let of_action = decls
        .action(&task.action)
        .map_or(&[][..], |action| action.requires.as_slice());
    of_tool
        .iter()
        .chain(of_action)
        .find_map(|require| unmet(require, &values))
}

/// Why one requirement does not hold over the given values.
pub fn unmet(require: &Require, values: &BTreeMap<String, String>) -> Option<String> {
    let have = expand::substitute(&require.value, values);
    let cannot = |bound: &str, text: &str| {
        Some(format!(
            "cannot evaluate the requirement {} {bound} {text}",
            require.value
        ))
    };
    let why = |fallback: String| {
        let why = expand::substitute(&require.why, values);
        Some(if why.is_empty() { fallback } else { why })
    };
    if have.contains('{') {
        return cannot("as", &have);
    }
    if let Some(equals) = &require.equals {
        let wanted = expand::substitute(equals, values);
        if wanted.contains('{') {
            return cannot("equals", &wanted);
        }
        if have != wanted {
            return why(format!("{have} is not {wanted}"));
        }
    }
    let bounds = [
        (
            &require.at_least,
            "at-least",
            std::cmp::Ordering::Less,
            "older",
        ),
        (
            &require.at_most,
            "at-most",
            std::cmp::Ordering::Greater,
            "newer",
        ),
    ];
    for (bound, name, refused, word) in bounds {
        let Some(bound) = bound else { continue };
        let limit = expand::substitute(bound, values);
        let (have_key, limit_key) = (expand::version_key(&have), expand::version_key(&limit));
        if limit.contains('{') || have_key.is_empty() || limit_key.is_empty() {
            return cannot(name, &limit);
        }
        if expand::version_cmp(&have, &limit) == refused {
            return why(format!("{have} is {word} than {limit}"));
        }
    }
    None
}

/// The files in scope that no action in effect selects: by class, tag or
/// glob for file and directory actions, by lying under a selected unit
/// or workspace for the others. Nothing is silently unchecked if this is
/// reported.
pub fn unselected_files(decls: &Decls, index: &dyn Index, scope: &Scope) -> Vec<String> {
    let outputs: Vec<String> = generated_outputs(decls, index)
        .into_iter()
        .map(|(_, pattern)| pattern)
        .collect();
    let req = PlanRequest::new(Verb::Check, Scope::whole());
    let cx = Cx {
        decls,
        index,
        req: &req,
        generated: GlobSet::new(&outputs),
    };
    let actions: Vec<&Action> = decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled)
        .map(|resolved| &resolved.action)
        .collect();
    let mut roots: Vec<String> = Vec::new();
    let mut by_file: Vec<(&Action, GlobSet, GlobSet)> = Vec::new();
    for action in actions {
        match action.on {
            On::Files | On::Dirs => {
                by_file.push((
                    action,
                    GlobSet::new(&action.select.globs),
                    GlobSet::new(&action.except),
                ));
            }
            On::Units | On::Workspaces => {
                roots.extend(
                    cx.select(action, &Scope::whole())
                        .groups
                        .into_values()
                        .flatten(),
                );
            }
            On::Repo | On::Commits => {}
        }
    }
    index
        .files()
        .iter()
        .filter(|file| scope.contains(&file.path))
        .filter(|file| !roots.iter().any(|root| under(&file.path, root)))
        .filter(|file| {
            !by_file
                .iter()
                .any(|(action, globs, except)| cx.selects_file(action, globs, except, &file.path))
        })
        .map(|file| file.path.clone())
        .collect()
}
