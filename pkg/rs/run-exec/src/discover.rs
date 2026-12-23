//! Runs a suite's discovery command as a task: own process group, the
//! action's tools on PATH, a private temp dir, no caller credentials and
//! a time limit. Its output is returned unread for the test layer.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use run_model::expand::{self, Token};
use run_model::model::{ActionKind, Decls};
use run_model::secret::Withholding;
use tool_store::Store;

use crate::env::{self, Exposure};
use crate::options::Options;
use crate::proc::{self, Cancel, Limits, Spec};
use crate::scratch::{Scratch, TaskDirs};
use crate::{secrets, signals};

/// One discovery to run.
#[derive(Clone, Debug)]
pub struct Command<'a> {
    pub suite: &'a str,
    /// The suite's action: its tool is the discovery's.
    pub action: &'a str,
    /// The command, placeholders unexpanded.
    pub argv: &'a [String],
    pub timeout_secs: Option<u64>,
    /// The variables set for the command beside its task environment.
    pub env: &'a [(&'a str, String)],
    /// What the actions run before it captured, each by the
    /// placeholder that names it.
    pub captures: &'a [(String, String)],
}

/// A discovery command made ready: the program found and its arguments
/// filled.
pub struct Ready {
    /// The executable the program name means.
    pub exe: PathBuf,
    pub argv: Vec<String>,
    env: BTreeMap<String, String>,
    dirs: TaskDirs,
    timeout: Duration,
}

/// What a discovery command came to.
pub struct Listed {
    pub argv: Vec<String>,
    pub output: proc::Output,
    /// The limit it ran under, in seconds.
    pub limit_secs: u64,
}

/// What discovery commands of one run share: the scratch they run in
/// and the store their tools come from.
pub struct Lister<'a> {
    decls: &'a Decls,
    store: &'a Store,
    options: &'a Options,
    repo: PathBuf,
    scratch: Scratch,
    withholding: Withholding,
    limits: Limits,
    _active: signals::Active,
}

impl<'a> Lister<'a> {
    pub fn open(
        decls: &'a Decls,
        store: &'a Store,
        options: &'a Options,
        repo_root: &Path,
    ) -> io::Result<Lister<'a>> {
        signals::install();
        let active = signals::Active::enter();
        let repo = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        let scratch = Scratch::create(
            options.scratch_base.as_deref(),
            &repo,
            &options.env,
            options.keep_scratch,
        )?;
        Ok(Lister {
            decls,
            store,
            options,
            repo,
            scratch,
            withholding: Withholding::of(decls),
            limits: Limits {
                spill: options.spill_limit,
                read: options.output_limit,
                grace: options.grace,
                linger: options.linger,
            },
            _active: active,
        })
    }

    /// Finds the program of a discovery and fills its arguments; the
    /// reason it cannot run otherwise.
    pub fn ready(&self, command: &Command<'_>) -> Result<Ready, String> {
        let dirs = self
            .scratch
            .task_dirs(&format!("discover-{}", command.suite))
            .map_err(|error| format!("no scratch directory: {error}"))?;
        let mut values: BTreeMap<String, String> = BTreeMap::new();
        values.insert("repo".to_owned(), self.repo.to_string_lossy().into_owned());
        values.insert(
            "scratch".to_owned(),
            dirs.scratch.to_string_lossy().into_owned(),
        );
        if let Ok(exe) = std::env::current_exe() {
            values.insert("relmap".to_owned(), exe.to_string_lossy().into_owned());
        }
        for (placeholder, value) in command.captures {
            values.insert(placeholder.clone(), value.clone());
        }
        let mut argv = Vec::with_capacity(command.argv.len());
        for arg in command.argv {
            for token in expand::tokenize(arg) {
                if let Token::Name(name) = token
                    && !values.contains_key(&name)
                {
                    return Err(format!("{{{name}}} is not available to a discovery"));
                }
            }
            argv.push(expand::substitute(arg, &values));
        }
        let Some(program) = argv.first().cloned() else {
            return Err("the discovery names no program".to_owned());
        };
        let action = self.decls.action(command.action);
        let names: Vec<String> = action
            .and_then(|action| action.tool.clone())
            .into_iter()
            .collect();
        // The tool as the action's tasks have it: for the options it
        // fixes, over the request's.
        let own: BTreeMap<String, String> = action
            .map(|action| action.given_options(&self.options.options))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(name, given)| Some((name, given?)))
            .collect();
        let options = self.store.options_with(&own);
        for name in &names {
            self.store
                .resolve_with(name, &options)
                .map_err(|unresolved| {
                    let (_, evidence) = crate::exec::tool_skip(&unresolved);
                    evidence
                })?;
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let tools = self
            .store
            .task_env_with(&names, Some(&dirs.root), None, &options)
            .map_err(|unresolved| crate::exec::tool_skip(&unresolved).1)?;
        // A listing needs no credential: none of the caller's is
        // passed, and none is declared for it.
        let (mut env, _) = env::build(
            self.options,
            &tools,
            &dirs.tmp,
            &[],
            &Exposure {
                withholding: &self.withholding,
                declared: &BTreeSet::new(),
                secrets: &[],
            },
        );
        for (name, value) in command.env {
            env.insert((*name).to_owned(), value.clone());
        }
        let path = env.get("PATH").map_or("", String::as_str);
        let Some(exe) = env::which(&program, &self.repo, path) else {
            return Err(if program.contains('/') {
                format!("{program} is not an executable file")
            } else {
                format!("{program} is not on the discovery's PATH")
            });
        };
        let limit = command
            .timeout_secs
            .unwrap_or_else(|| self.options.timeouts.for_kind(ActionKind::Test));
        Ok(Ready {
            exe,
            argv,
            env,
            dirs,
            timeout: Duration::from_secs(limit),
        })
    }

    /// Runs a discovery that was made ready, from the repository's
    /// root.
    pub fn run(&self, ready: Ready) -> Result<Listed, String> {
        let redactor = secrets::known(self.decls, &self.options.env);
        let spec = Spec {
            exe: &ready.exe,
            argv: &ready.argv,
            cwd: &self.repo,
            env: &ready.env,
            stdin: None,
            timeout: Some(ready.timeout),
            spill_dir: &ready.dirs.out,
            spill_stem: "discover",
            echo: None,
            redact: (!redactor.is_empty()).then_some(&redactor),
            interruptible: true,
            terminal: true,
        };
        let output = proc::run(spec, self.limits, &Cancel::default())
            .map_err(|error| format!("{}: {error}", ready.argv[0]));
        self.scratch.release(&ready.dirs);
        Ok(Listed {
            argv: ready.argv,
            output: output?,
            limit_secs: ready.timeout.as_secs(),
        })
    }

    /// Gives back the directories of a discovery that is not run.
    pub fn release(&self, ready: Ready) {
        self.scratch.release(&ready.dirs);
    }
}
