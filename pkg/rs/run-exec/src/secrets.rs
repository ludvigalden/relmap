//! The run's secrets: each resolved once, just before its first task,
//! held in memory, redacted from all output, released when the run
//! ends; `as file` secrets are private files removed after their task.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use run_model::expand;
use run_model::model::{Action, Decls, Ref};
use run_model::op_item::{self, Lookup};
use run_model::secret::{
    self, Batch, BatchKind, From, Redactor, ReleaseInput, SOURCE_TIMEOUT_SECS, SecretSource,
    Withholding, Yield,
};
use tool_store::{Store, TaskEnv};

use crate::env::{self, Exposure};
use crate::options::Options;
use crate::proc::{self, Cancel, Limits, Spec};
use crate::scratch::{Scratch, remove_tree};

/// How a name came out.
#[derive(Clone, Debug)]
pub(crate) enum Resolution {
    /// A source yielded it.
    Value { value: String },
    /// No source did; each tried, with why it yielded nothing.
    Missing { tried: Vec<String> },
}

/// One run of a source's command, with the arguments a binding gave,
/// and the name it was run for where its output is that name's alone
/// (`{name}` may be on its command line): only a dotenv source's output
/// serves every name it holds.
type RunKey = (Ref, Vec<(String, String)>, Option<String>);

/// What one run of a source's command came to.
#[derive(Clone, Debug)]
enum Ran {
    Yielded(BTreeMap<String, Yield>),
    Failed(String),
}

/// One group of a batch: the source, its args but the one grouped by,
/// and the group (op-item: the vault and item, folded to lower case).
type GroupKey = (Ref, Vec<(String, String)>, String, String);

/// What a batch's command came to for one group.
#[derive(Clone, Debug)]
enum Group {
    /// The document it printed, kept for the process's other names.
    Read(serde_json::Value),
    /// Every reference of the group fails with this.
    Failed(String),
}

/// A group as the first reference that read it spells it, and what it
/// came to.
type Grouped = (String, Group);

/// What the process's sources ran, shared by its runs (each form of a
/// deploy is one) in memory: a release-free source runs once per
/// command line, a batch once per group; the ledger counts commands.
struct Shared {
    runs: BTreeMap<RunKey, Ran>,
    groups: BTreeMap<GroupKey, Grouped>,
    ledger: BTreeMap<(String, String), Spent>,
    /// The map's `secret-budget`, as the last run read it.
    budget: Option<u64>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    runs: BTreeMap::new(),
    groups: BTreeMap::new(),
    ledger: BTreeMap::new(),
    budget: None,
});

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The commands one read of a source ran, and the names they served.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// `NS.NAME`, or `helper`.
    pub source: String,
    /// What it read: a batch's group (`op://VAULT/ITEM`), the binding's
    /// args, or the helper's program. Never a value.
    pub read: String,
    pub commands: u64,
    pub names: BTreeSet<String>,
}

fn spend(source: &str, read: &str, name: &str, commands: u64) {
    let mut shared = shared();
    let spent = shared
        .ledger
        .entry((source.to_owned(), read.to_owned()))
        .or_insert_with(|| Spent {
            source: source.to_owned(),
            read: read.to_owned(),
            ..Spent::default()
        });
    spent.commands += commands;
    spent.names.insert(name.to_owned());
}

/// Every command the process's secret sources ran so far, the costliest
/// first.
pub fn spent() -> Vec<Spent> {
    let mut spent: Vec<Spent> = shared().ledger.values().cloned().collect();
    spent.sort_by(|a, b| {
        b.commands
            .cmp(&a.commands)
            .then(b.names.len().cmp(&a.names.len()))
            .then(a.read.cmp(&b.read))
    });
    spent
}

/// What a run says of the commands its secret sources ran.
#[derive(Clone, Debug, Default)]
pub struct Spending {
    /// A note for the report, when any ran.
    pub note: Option<String>,
    /// The warning, when they ran more than the map's budget.
    pub warning: Option<String>,
    /// `{"commands":N,"budget":B,"reads":[…]}`, when any ran.
    pub json: Option<String>,
}

/// The process's spending so far, held to the map's `secret-budget`.
pub fn spending() -> Spending {
    let spent = spent();
    let total: u64 = spent.iter().map(|spent| spent.commands).sum();
    if total == 0 {
        return Spending::default();
    }
    let budget = shared().budget;
    let costliest = |count: usize| -> String {
        let shown: Vec<String> = spent
            .iter()
            .take(count)
            .map(|spent| {
                format!(
                    "{} {} ({} command(s), {} name(s))",
                    spent.source,
                    spent.read,
                    spent.commands,
                    spent.names.len()
                )
            })
            .collect();
        let more = if spent.len() > count {
            format!(", and {} more", spent.len() - count)
        } else {
            String::new()
        };
        format!("{}{more}", shown.join(", "))
    };
    let note = format!(
        "secret sources ran {total} command(s) for {} read(s){}: {}",
        spent.len(),
        budget.map_or(String::new(), |budget| format!(", budget {budget}")),
        costliest(3)
    );
    let warning = budget.filter(|budget| total > *budget).map(|budget| {
        diagnostics::render(
            diagnostics::Level::Warning,
            &diagnostics::SECRET_BUDGET_EXCEEDED,
            &format!(
                "secret sources ran {total} command(s), over the map's secret-budget of {budget}; the costliest: {}",
                costliest(5)
            ),
            "secret-budget",
            None,
        )
    });
    let reads: Vec<String> = spent
        .iter()
        .map(|spent| {
            let names: Vec<String> = spent
                .names
                .iter()
                .map(|name| serde_json::Value::String(name.clone()).to_string())
                .collect();
            format!(
                "{{\"source\":{},\"read\":{},\"commands\":{},\"names\":[{}]}}",
                serde_json::Value::String(spent.source.clone()),
                serde_json::Value::String(spent.read.clone()),
                spent.commands,
                names.join(",")
            )
        })
        .collect();
    let json = format!(
        "{{\"commands\":{total},\"budget\":{},\"over\":{},\"reads\":[{}]}}",
        budget.map_or("null".to_owned(), |budget| budget.to_string()),
        budget.is_some_and(|budget| total > budget),
        reads.join(",")
    );
    Spending {
        note: Some(note),
        warning,
        json: Some(json),
    }
}

/// A release owed at the end of the run.
struct Owed {
    source: SecretSource,
    values: BTreeMap<String, String>,
    input: Option<Vec<u8>>,
    /// The names it yielded, for the report.
    names: Vec<String>,
}

/// The private directory the run's `as file` secrets are written under.
struct FilesRoot {
    path: PathBuf,
}

impl Drop for FilesRoot {
    fn drop(&mut self) {
        remove_tree(&self.path);
    }
}

/// The files of one task's `as file` secrets: removed with it.
pub(crate) struct TaskFiles {
    dir: PathBuf,
}

impl Drop for TaskFiles {
    fn drop(&mut self) {
        remove_tree(&self.dir);
    }
}

/// Why a task is not given its secrets.
pub(crate) enum Refused {
    /// A required secret is missing: the skip's evidence.
    Missing(String),
    /// A file could not be written.
    Failed(String),
}

/// What a task is given of its secrets.
pub(crate) struct Given {
    /// Each secret it receives: the value, or the path of its file.
    pub env: Vec<(String, String)>,
    /// The names the task's action declares.
    pub declared: BTreeSet<String>,
    /// Kept for as long as the task runs.
    pub files: Option<TaskFiles>,
}

pub(crate) struct Vault<'a> {
    decls: &'a Decls,
    options: &'a Options,
    store: &'a Store,
    repo: &'a Path,
    scratch: &'a Scratch,
    limits: Limits,
    pub withholding: Withholding,
    resolved: Mutex<BTreeMap<String, Resolution>>,
    runs: Mutex<BTreeMap<RunKey, Ran>>,
    owed: Mutex<Vec<Owed>>,
    values: Mutex<Vec<String>>,
    redactor: RwLock<Redactor>,
    withheld: Mutex<BTreeSet<String>>,
    files: Mutex<Option<FilesRoot>>,
    counter: Mutex<u64>,
    /// Remarks for the report: a source that failed although another
    /// yielded.
    pub notes: Mutex<Vec<String>>,
}

impl<'a> Vault<'a> {
    pub(crate) fn new(
        decls: &'a Decls,
        options: &'a Options,
        store: &'a Store,
        repo: &'a Path,
        scratch: &'a Scratch,
        limits: Limits,
    ) -> Vault<'a> {
        let withholding = Withholding::of(decls);
        shared().budget = decls.secrets.budget;
        // What the caller's environment holds under a credential's name
        // is known from the start, and redacted from the start.
        let values: Vec<String> = known_values(&withholding, &options.env);
        let redactor = Redactor::new(values.iter().map(String::as_str));
        Vault {
            decls,
            options,
            store,
            repo,
            scratch,
            limits,
            withholding,
            resolved: Mutex::new(BTreeMap::new()),
            runs: Mutex::new(BTreeMap::new()),
            owed: Mutex::new(Vec::new()),
            values: Mutex::new(values),
            redactor: RwLock::new(redactor),
            withheld: Mutex::new(BTreeSet::new()),
            files: Mutex::new(None),
            counter: Mutex::new(0),
            notes: Mutex::new(Vec::new()),
        }
    }

    /// Every value known to the run so far, in every encoding.
    pub(crate) fn redactor(&self) -> Redactor {
        self.redactor
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn learn(&self, value: &str) {
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        if values.iter().any(|known| known == value) {
            return;
        }
        values.push(value.to_owned());
        let redactor = Redactor::new(values.iter().map(String::as_str));
        *self
            .redactor
            .write()
            .unwrap_or_else(PoisonError::into_inner) = redactor;
    }

    /// Records the caller's variables a task was not given.
    pub(crate) fn withheld(&self, names: Vec<String>) {
        self.withheld
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(names);
    }

    /// The note of what was withheld, if anything was.
    pub(crate) fn withheld_note(&self) -> Option<String> {
        let withheld = self.withheld.lock().unwrap_or_else(PoisonError::into_inner);
        if withheld.is_empty() {
            return None;
        }
        let names: Vec<&str> = withheld.iter().map(String::as_str).collect();
        Some(format!(
            "withheld {} credential variable(s) of the caller's environment from the tasks that do not declare them: {}; --env-allow NAME passes one",
            names.len(),
            names.join(", ")
        ))
    }

    /// The value of `name`, resolved now if no task asked for it yet.
    pub(crate) fn resolve(&self, name: &str) -> Resolution {
        let mut resolved = self.resolved.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = resolved.get(name) {
            return known.clone();
        }
        let mut tried = Vec::new();
        let mut found = None;
        for from in self.decls.secrets.sources_of(name) {
            match self.try_from(&from, name) {
                Ok(value) => {
                    found = Some(value);
                    break;
                }
                Err(why) => tried.push(format!("{} ({why})", from.describe())),
            }
        }
        let resolution = match found {
            Some(value) => {
                self.learn(&value);
                for failed in tried.iter().filter(|line| !line.ends_with("(not set)")) {
                    self.notes
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(format!(
                            "secret {name}: {failed}; a later source yielded it"
                        ));
                }
                Resolution::Value { value }
            }
            None => Resolution::Missing { tried },
        };
        resolved.insert(name.to_owned(), resolution.clone());
        resolution
    }

    fn try_from(&self, from: &From, name: &str) -> Result<String, String> {
        match from {
            From::Env => match self.options.env.get(name) {
                Some(value) if !value.is_empty() => Ok(value.clone()),
                Some(_) => Err("set but empty".to_owned()),
                None => Err("not set".to_owned()),
            },
            From::Dotenv(path) => {
                let file = secret::login_path(
                    path,
                    self.options.env.get("HOME").map(String::as_str),
                    self.repo,
                );
                let text = fs::read_to_string(&file).map_err(|error| match error.kind() {
                    io::ErrorKind::NotFound => "no such file".to_owned(),
                    _ => format!("cannot read it: {error}"),
                })?;
                let entries = secret::dotenv(&text)?;
                for (_, value) in &entries {
                    // Everything a dotenv file holds is a credential to
                    // keep out of sight.
                    if !value.is_empty() {
                        self.learn(value);
                    }
                }
                match entries.into_iter().find(|(key, _)| key == name) {
                    Some((_, value)) if !value.is_empty() => Ok(value),
                    Some(_) => Err(format!("{name} is empty there")),
                    None => Err(format!("holds no {name}")),
                }
            }
            From::Helper(argv) => self.helper(argv, name),
            From::Source { source, args } => {
                let Some(declared) = self.decls.secrets.sources.get(source) else {
                    return Err("no such source".to_owned());
                };
                if declared.network && self.options.offline {
                    return Err("skipped: it needs the network and the run is offline".to_owned());
                }
                if let Some(batch) = &declared.batch
                    && let Some(settled) = self.batched(declared, batch, args, name)
                {
                    return settled;
                }
                let for_name =
                    (declared.format != secret::SourceFormat::Dotenv).then(|| name.to_owned());
                let key: RunKey = (source.clone(), args.clone(), for_name);
                let read = args
                    .iter()
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let ran = self.cached(key, declared.release.is_none(), || {
                    spend(&declared.name, &read, name, 1);
                    self.run_source(declared, args, name, false)
                });
                let yields = match ran {
                    Ran::Yielded(yields) => yields,
                    Ran::Failed(why) => return Err(why),
                };
                // A dotenv source yields every name it prints; the others
                // yield one value, run for this name.
                let found = if declared.format == secret::SourceFormat::Dotenv {
                    yields.get(name)
                } else {
                    yields.values().next()
                };
                let Some(found) = found else {
                    return Err(format!("its output holds no {name}"));
                };
                if let (Some(at), Some(expiry)) = (found.expires_at, &declared.expires) {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |since| since.as_secs() as i64);
                    let left = at - now;
                    if left < expiry.min_left_secs as i64 {
                        return Err(if left <= 0 {
                            "the value it holds has expired".to_owned()
                        } else {
                            format!(
                                "the value it holds expires in {left}s, less than the {}s required",
                                expiry.min_left_secs
                            )
                        });
                    }
                }
                Ok(found.value.clone())
            }
        }
    }

    /// `from helper PROGRAM ARG…`: the program's standard output,
    /// trimmed, is the value; a failure or no output leaves the name
    /// to the next source. The helper runs as a source with no tool
    /// does, once per command line.
    fn helper(&self, argv: &[String], name: &str) -> Result<String, String> {
        let source = SecretSource {
            name: "helper".to_owned(),
            tool: None,
            about: String::new(),
            argv: argv.to_vec(),
            format: secret::SourceFormat::Value,
            value: None,
            handle: None,
            expires: None,
            release: None,
            batch: None,
            vars: Vec::new(),
            env: Vec::new(),
            network: false,
            timeout_secs: None,
        };
        let args: Vec<(String, String)> = argv
            .iter()
            .enumerate()
            .map(|(at, arg)| (at.to_string(), arg.clone()))
            .collect();
        // Its output depends on the name only where it is written.
        let for_name = argv
            .iter()
            .any(|arg| arg.contains("{name}"))
            .then(|| name.to_owned());
        let key: RunKey = ("helper".to_owned(), args, for_name);
        let program = argv.first().cloned().unwrap_or_default();
        let ran = self.cached(key, true, || {
            spend("helper", &program, name, 1);
            self.run_source(&source, &[], name, true)
        });
        let yields = match ran {
            Ran::Yielded(yields) => yields,
            Ran::Failed(why) => return Err(why),
        };
        // run_source trimmed it, learnt it, and refused it empty.
        yields
            .values()
            .next()
            .map(|found| found.value.clone())
            .ok_or_else(|| "it printed nothing".to_owned())
    }

    /// A source's run for `key`: this run's, else the process's where
    /// the source releases nothing, else `run` now.
    fn cached(&self, key: RunKey, share: bool, run: impl FnOnce() -> Ran) -> Ran {
        if let Some(ran) = self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return ran.clone();
        }
        let earlier = share.then(|| shared().runs.get(&key).cloned()).flatten();
        let ran = match earlier {
            Some(ran) => {
                // An earlier run of the process read it: this run's
                // output is kept from it all the same.
                if let Ran::Yielded(yields) = &ran {
                    for found in yields.values() {
                        self.learn(&found.value);
                    }
                }
                ran
            }
            None => {
                let ran = run();
                if share {
                    shared().runs.insert(key.clone(), ran.clone());
                }
                ran
            }
        };
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, ran.clone());
        ran
    }

    /// `name`'s value as its source's batch reads it: `None` where the
    /// batch cannot group the binding, or the group's output does not
    /// settle it, and the source's own command reads it.
    fn batched(
        &self,
        source: &SecretSource,
        batch: &Batch,
        args: &[(String, String)],
        name: &str,
    ) -> Option<Result<String, String>> {
        let written = args
            .iter()
            .find(|(arg, _)| *arg == batch.arg)
            .map(|(_, value)| value.as_str())?;
        match batch.kind {
            BatchKind::OpItem => {
                let reference = op_item::parse(written)?;
                let rest: Vec<(String, String)> = args
                    .iter()
                    .filter(|(arg, _)| *arg != batch.arg)
                    .cloned()
                    .collect();
                let (vault, item) = reference.group();
                let key: GroupKey = (source.name.clone(), rest.clone(), vault, item);
                let earlier = shared().groups.get(&key).cloned();
                let (label, group) = match earlier {
                    Some(grouped) => grouped,
                    None => {
                        let label = reference.group_label();
                        let mut values = self.values(source, &rest, name);
                        values.insert("batch.vault".to_owned(), reference.vault.clone());
                        values.insert("batch.item".to_owned(), reference.item.clone());
                        spend(&source.name, &label, name, 1);
                        let group = match self.command(source, &batch.argv, &values) {
                            Ok(output) => match serde_json::from_slice(&output) {
                                Ok(document) => Group::Read(document),
                                Err(error) => Group::Failed(format!(
                                    "{label}: its batch printed no JSON document: {error}"
                                )),
                            },
                            Err(why) if op_item::absent_item(&why) => {
                                Group::Failed(format!("{label} is no item: {why}"))
                            }
                            Err(why) => Group::Failed(format!("{label}: {why}")),
                        };
                        shared().groups.insert(key, (label.clone(), group.clone()));
                        (label, group)
                    }
                };
                // The ledger names every name a group served.
                spend(&source.name, &label, name, 0);
                match group {
                    Group::Failed(why) => Some(Err(why)),
                    Group::Read(document) => match op_item::lookup(&document, &reference) {
                        Lookup::Found(value) if value.is_empty() => {
                            Some(Err("it printed nothing".to_owned()))
                        }
                        Lookup::Found(value) => {
                            self.learn(&value);
                            Some(Ok(value))
                        }
                        Lookup::Absent(why) => Some(Err(why)),
                        Lookup::Undecided => None,
                    },
                }
            }
        }
    }

    /// Runs one command of a source, `templates` expanded with
    /// `values`, with the source's tool and environment: its standard
    /// output, or why it failed.
    fn command(
        &self,
        source: &SecretSource,
        templates: &[String],
        values: &BTreeMap<String, String>,
    ) -> Result<Vec<u8>, String> {
        let tools = match &source.tool {
            Some(tool) => self
                .store
                .task_env(&[tool.as_str()], None)
                .map_err(|unresolved| {
                    format!(
                        "{}: {}",
                        unresolved.kind.code(),
                        first_line(&unresolved.cause)
                    )
                })?,
            None => TaskEnv::default(),
        };
        let dirs = self
            .scratch
            .task_dirs(&format!("source-{}", source.name))
            .map_err(|error| format!("no scratch directory: {error}"))?;
        let env = self.source_env(source, &tools, &dirs.tmp, values);
        let argv: Vec<String> = templates
            .iter()
            .map(|arg| expand::substitute(arg, values))
            .collect();
        let result = self.spawn(source, &argv, &env, None, &dirs.out, "source", true);
        forget(&dirs);
        result
    }

    /// The values a source's command line expands.
    fn values(
        &self,
        source: &SecretSource,
        args: &[(String, String)],
        name: &str,
    ) -> BTreeMap<String, String> {
        let mut values = BTreeMap::new();
        values.insert("name".to_owned(), name.to_owned());
        values.insert("repo".to_owned(), self.repo.to_string_lossy().into_owned());
        for (var, default) in &source.vars {
            values.insert(format!("var.{var}"), default.clone());
        }
        for (arg, value) in args {
            values.insert(format!("arg.{arg}"), value.clone());
            if source.vars.iter().any(|(var, _)| var == arg) {
                values.insert(format!("var.{arg}"), value.clone());
            }
        }
        values
    }

    /// A source's environment: a task's, with its tool's credential
    /// variables passed except the one being resolved, so a login that
    /// mints a token is never handed one.
    fn source_env(
        &self,
        source: &SecretSource,
        tools: &TaskEnv,
        tmp: &Path,
        values: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        let resolving = values.get("name").map(String::as_str).unwrap_or_default();
        let own: BTreeSet<String> = source
            .tool
            .iter()
            .filter_map(|tool| self.decls.tools.get(tool))
            .flat_map(|tool| tool.secret_names.iter().cloned())
            .filter(|name| name != resolving)
            .collect();
        let declared: Vec<(String, String)> = source
            .env
            .iter()
            .map(|(key, value)| (key.clone(), expand::substitute(value, values)))
            .collect();
        let exposure = Exposure {
            withholding: &self.withholding,
            declared: &BTreeSet::new(),
            secrets: &[],
        };
        let mut options = self.options.clone();
        options.env_allow.extend(own);
        let (env, _) = env::build(&options, tools, tmp, &declared, &exposure);
        env
    }

    /// Runs a source's command and reads what it yields. A `trimmed`
    /// source's values are trimmed of white space, and one left empty is
    /// no value: neither yielded nor learnt for redaction.
    fn run_source(
        &self,
        source: &SecretSource,
        args: &[(String, String)],
        name: &str,
        trimmed: bool,
    ) -> Ran {
        let values = self.values(source, args, name);
        let output = match self.command(source, &source.argv, &values) {
            Ok(output) => output,
            Err(why) => return Ran::Failed(why),
        };
        let mut yields = match secret::read_output(source, name, &output) {
            Ok(yields) => yields,
            Err(why) => return Ran::Failed(why),
        };
        if trimmed {
            for found in yields.values_mut() {
                found.value = found.value.trim().to_owned();
            }
            yields.retain(|_, found| !found.value.is_empty());
            if yields.is_empty() {
                return Ran::Failed("it printed nothing".to_owned());
            }
        }
        for found in yields.values() {
            self.learn(&found.value);
        }
        if let Some(release) = &source.release {
            let input = match release.stdin {
                Some(ReleaseInput::Handle) => yields
                    .values()
                    .next()
                    .and_then(|found| found.handle.clone())
                    .map(|handle| format!("{handle}\n").into_bytes()),
                Some(ReleaseInput::Value) => yields
                    .values()
                    .next()
                    .map(|found| format!("{}\n", found.value).into_bytes()),
                None => None,
            };
            self.owed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Owed {
                    source: source.clone(),
                    values,
                    input,
                    names: yields.keys().cloned().collect(),
                });
        }
        Ran::Yielded(yields)
    }

    /// Runs a source's command or release; its standard output, or why
    /// it failed.
    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &self,
        source: &SecretSource,
        argv: &[String],
        env: &BTreeMap<String, String>,
        stdin: Option<Vec<u8>>,
        spill: &Path,
        stem: &str,
        interruptible: bool,
    ) -> Result<Vec<u8>, String> {
        let Some(program) = argv.first() else {
            return Err("its command names no program".to_owned());
        };
        let path = env.get("PATH").map_or("", String::as_str);
        let Some(exe) = env::which(program, self.repo, path) else {
            return Err(format!("{program} is not on its PATH"));
        };
        let limit = Duration::from_secs(source.timeout_secs.unwrap_or(SOURCE_TIMEOUT_SECS));
        let redactor = self.redactor();
        let spec = Spec {
            exe: &exe,
            argv,
            cwd: self.repo,
            env,
            stdin,
            timeout: Some(limit),
            spill_dir: spill,
            spill_stem: stem,
            echo: None,
            // Its standard output is the value: read as it is. What it
            // says on standard error is redacted like any output.
            redact: None,
            interruptible,
            terminal: true,
        };
        let output = proc::run(spec, self.limits, &Cancel::default())
            .map_err(|error| format!("{program}: {error}"))?;
        let said = || {
            let text = String::from_utf8_lossy(&output.stderr);
            let text = redactor.text(&text);
            let last = text
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .map(|line| first_line(line.trim()))
                .unwrap_or_default();
            if last.is_empty() {
                String::new()
            } else {
                format!(": {last}")
            }
        };
        match (output.ended, output.exit) {
            (Some(proc::Ended::Timeout), _) => {
                Err(format!("ran past its {}s limit", limit.as_secs()))
            }
            (Some(proc::Ended::Interrupt), _) => {
                Err("ended when the run was interrupted".to_owned())
            }
            (Some(proc::Ended::Cancel), _) => Err("cancelled".to_owned()),
            (None, Some(0)) => Ok(output.stdout),
            (None, Some(code)) => Err(format!("exit {code}{}", said())),
            (None, None) => Err(format!("ended by a signal{}", said())),
        }
    }

    /// Runs every release the run owes, newest first: at the end of the
    /// run, interrupted or not. Each failure is a warning to report.
    pub(crate) fn release(&self) -> Vec<String> {
        let owed = std::mem::take(&mut *self.owed.lock().unwrap_or_else(PoisonError::into_inner));
        let mut warnings = Vec::new();
        for owed in owed.into_iter().rev() {
            let Some(release) = &owed.source.release else {
                continue;
            };
            let tools = match &owed.source.tool {
                Some(tool) => self
                    .store
                    .task_env(&[tool.as_str()], None)
                    .unwrap_or_default(),
                None => TaskEnv::default(),
            };
            let dirs = match self
                .scratch
                .task_dirs(&format!("release-{}", owed.source.name))
            {
                Ok(dirs) => dirs,
                Err(error) => {
                    warnings.push(
                        self.release_warning(&owed, &format!("no scratch directory: {error}")),
                    );
                    continue;
                }
            };
            let env = self.source_env(&owed.source, &tools, &dirs.tmp, &owed.values);
            let argv: Vec<String> = release
                .argv
                .iter()
                .map(|arg| expand::substitute(arg, &owed.values))
                .collect();
            if release.stdin.is_some() && owed.input.is_none() {
                warnings.push(
                    self.release_warning(
                        &owed,
                        "the source's output held no handle to release it by",
                    ),
                );
                forget(&dirs);
                continue;
            }
            let result = self.spawn(
                &owed.source,
                &argv,
                &env,
                owed.input.clone(),
                &dirs.out,
                "release",
                false,
            );
            forget(&dirs);
            if let Err(why) = result {
                warnings.push(self.release_warning(&owed, &why));
            }
        }
        warnings
    }

    fn release_warning(&self, owed: &Owed, why: &str) -> String {
        diagnostics::render(
            diagnostics::Level::Warning,
            &diagnostics::SECRET_RELEASE_FAILED,
            &format!(
                "{}: the release of what it yielded for {} failed: {}",
                owed.source.name,
                owed.names.join(", "),
                self.redactor().text(why)
            ),
            &owed.source.name,
            None,
        )
    }

    /// The secrets a task of `action` receives: each resolved now if no
    /// task asked for it yet. A required one that no source yields and
    /// no login of the tool stands in for is the skip's evidence.
    pub(crate) fn give(&self, action: &Action, form: Option<&[String]>) -> Result<Given, Refused> {
        let mut declared = secret::declared_names(action);
        let mut env = Vec::new();
        let mut missing = Vec::new();
        let mut files: Option<TaskFiles> = None;
        // A pattern stands for every variable of the caller it matches,
        // each optional: a registry's token named after the registry.
        let mut uses: Vec<secret::SecretUse> = Vec::new();
        // A form that names the secrets it receives is given those
        // alone, and the others are not resolved for it.
        for use_ in action
            .secrets
            .iter()
            .filter(|use_| secret::form_receives(form, &use_.name))
        {
            if !secret::is_pattern(&use_.name) {
                uses.push(use_.clone());
                continue;
            }
            for name in self.options.env.keys() {
                if secret::name_matches(&use_.name, name) {
                    declared.insert(name.clone());
                    uses.push(secret::SecretUse {
                        name: name.clone(),
                        optional: true,
                        file: use_.file,
                    });
                }
            }
        }
        for use_ in &uses {
            match self.resolve(&use_.name) {
                Resolution::Value { value } => {
                    if use_.file {
                        if files.is_none() {
                            files = Some(self.task_files().map_err(|error| {
                                Refused::Failed(format!(
                                    "no private directory for {}: {error}",
                                    use_.name
                                ))
                            })?);
                        }
                        let dir = &files
                            .as_ref()
                            .map(|files| files.dir.clone())
                            .unwrap_or_default();
                        let path = write_private(dir, &use_.name, &value).map_err(|error| {
                            Refused::Failed(format!(
                                "{} could not be written to a private file: {error}",
                                use_.name
                            ))
                        })?;
                        env.push((use_.name.clone(), path.to_string_lossy().into_owned()));
                    } else {
                        env.push((use_.name.clone(), value));
                    }
                }
                Resolution::Missing { tried } if !use_.optional => {
                    missing.push((use_.name.clone(), tried));
                }
                Resolution::Missing { .. } => {}
            }
        }
        if !missing.is_empty() {
            let logins: Vec<&secret::Login> = action
                .tool
                .iter()
                .filter_map(|tool| self.decls.tools.get(tool))
                .flat_map(|tool| tool.logins.iter())
                .collect();
            let home = self.options.env.get("HOME").map(String::as_str);
            let logged_in = logins
                .iter()
                .any(|login| secret::login_path(&login.path, home, self.repo).exists());
            if !logged_in {
                let hint: Vec<&str> = logins
                    .iter()
                    .filter_map(|login| login.hint.as_deref())
                    .collect();
                let hint = match hint.first() {
                    Some(hint) => format!("log in with `{hint}`, or bind a source"),
                    None => "set it in the environment, or bind a source in map.local (secret NAME { from … })".to_owned(),
                };
                let said: Vec<String> = missing
                    .iter()
                    .map(|(name, tried)| format!("{name}: tried {}", tried.join(", ")))
                    .collect();
                return Err(Refused::Missing(format!("{}; {hint}", said.join("; "))));
            }
        }
        Ok(Given {
            env,
            declared,
            files,
        })
    }

    /// A private directory for one task's files: on `/dev/shm` where it
    /// can be made, else in the scratch root; never kept.
    fn task_files(&self) -> io::Result<TaskFiles> {
        let mut root = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if root.is_none() {
            *root = Some(FilesRoot {
                path: files_root(self.scratch)?,
            });
        }
        let base = root
            .as_ref()
            .map(|root| root.path.clone())
            .unwrap_or_default();
        let number = {
            let mut counter = self.counter.lock().unwrap_or_else(PoisonError::into_inner);
            *counter += 1;
            *counter
        };
        let dir = base.join(format!("t{number}"));
        private_dir(&dir)?;
        Ok(TaskFiles { dir })
    }
}

/// A redactor of what the caller's environment holds under the names
/// withheld: what a run knows before any source ran.
pub(crate) fn known(decls: &Decls, env: &BTreeMap<String, String>) -> Redactor {
    let values = known_values(&Withholding::of(decls), env);
    Redactor::new(values.iter().map(String::as_str))
}

/// Removes the directories a source's command or release ran with,
/// whether or not the scratch root is kept: what a source wrote there
/// may be a value.
fn forget(dirs: &crate::scratch::TaskDirs) {
    remove_tree(&dirs.tmp);
    remove_tree(&dirs.root);
}

/// The values the caller's environment holds under the names withheld.
fn known_values(withholding: &Withholding, env: &BTreeMap<String, String>) -> Vec<String> {
    env.iter()
        .filter(|(name, value)| withholding.withholds(name) && !value.is_empty())
        .map(|(_, value)| value.clone())
        .collect()
}

fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(200).collect();
    if line.chars().count() > 200 {
        out.push('…');
    }
    out
}

fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new().mode(0o700).create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn write_private(dir: &Path, name: &str, value: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = dir.join(name);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(value.as_bytes())?;
    file.sync_all()?;
    Ok(path)
}

/// Where the run's secret files go: a directory of its own under
/// `/dev/shm/relmap-secrets-UID/` (memory, never disk) where that can be
/// made, else under the scratch root. A directory there whose run is no
/// longer alive is removed first.
fn files_root(scratch: &Scratch) -> io::Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let pid = std::process::id();
    let shm = Path::new("/dev/shm");
    if shm.is_dir() {
        let parent = shm.join(format!("relmap-secrets-{uid}"));
        let made = match fs::DirBuilder::new().create(&parent) {
            Ok(()) => true,
            Err(error) => error.kind() == io::ErrorKind::AlreadyExists,
        };
        if made && owned_private(&parent, uid) {
            sweep(&parent);
            let root = parent.join(format!("run-{pid}-{nanos}"));
            if private_dir(&root).is_ok() {
                return Ok(root);
            }
        }
    }
    let root = scratch.root().join(format!("secrets-{nanos}"));
    private_dir(&root)?;
    Ok(root)
}

/// Whether `path` is a real directory the user owns, its mode made
/// private.
fn owned_private(path: &Path, uid: u32) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_dir() || meta.uid() != uid {
        return false;
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).is_ok()
}

/// Removes the directories of runs that are no longer alive.
fn sweep(parent: &Path) {
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name
            .strip_prefix("run-")
            .and_then(|rest| rest.split('-').next())
            .and_then(|pid| pid.parse::<i32>().ok())
        else {
            continue;
        };
        let alive = rustix::process::Pid::from_raw(pid)
            .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok());
        if !alive && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_tree(&entry.path());
        }
    }
}
