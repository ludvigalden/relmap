//! One form of a deploy action, run as one task with the action's tool,
//! secrets and environment and the deployment's variables, caller
//! credentials withheld. Its output comes back whole for `relmap deploy`.

use std::collections::BTreeMap;
use std::sync::Mutex;

use run_model::expand::Arg;
use run_model::plan::Task;
use run_model::secret::Redactor;
use run_model::status::TaskStatus;

use crate::exec::{self, Cx};
use crate::proc::{Cancel, Limits};
use crate::{Session, engine, providers, scratch, secrets, signals};

/// What running one deploy form came to.
#[derive(Clone, Debug, Default)]
pub struct FormRun {
    /// The process's exit code; `None` when it did not start or was
    /// ended by a signal.
    pub exit: Option<i32>,
    /// What it printed on stdout, as it printed it.
    pub stdout: Vec<u8>,
    /// What it printed on stderr, every known secret value masked.
    pub stderr: Vec<u8>,
    pub seconds: f64,
    /// The task timed out.
    pub timed_out: bool,
    /// Why the task did not start: its tool, a secret or the program
    /// could not be had.
    pub refused: Option<String>,
    /// The process ran, to its end or until it was stopped.
    pub printed: bool,
    /// What of its output was not read: past the limit, or left open.
    pub missing: Vec<String>,
    /// The secret values the run knows, to mask what is shown of it.
    pub redactor: Redactor,
}

/// Run `task`, one planned form of a deploy action, with `env` set
/// after the action's own environment. The task's tool is provisioned
/// for it alone, and its secrets are released when it ends.
pub fn run(session: &Session<'_>, task: &Task, env: &[(String, String)]) -> FormRun {
    run_after(session, &[], task, env)
}

/// [`run`] after the tasks the form's action needs, which run first as
/// any task does, in one run so their captures reach the form: one that
/// does not pass refuses the form, naming it.
pub fn run_after(
    session: &Session<'_>,
    needs: &[Task],
    task: &Task,
    env: &[(String, String)],
) -> FormRun {
    // A signal while the form runs ends its process group and is
    // answered here, after its secrets are released: never by leaving
    // the tool running and what it was handed unreleased.
    let _active = signals::Active::enter();
    let Session {
        decls,
        index,
        store,
        options,
        ..
    } = *session;
    let repo = std::fs::canonicalize(session.repo_root)
        .unwrap_or_else(|_| session.repo_root.to_path_buf());
    let scratch = match scratch::Scratch::create(
        options.scratch_base.as_deref(),
        &repo,
        &options.env,
        options.keep_scratch,
    ) {
        Ok(scratch) => scratch,
        Err(error) => {
            return FormRun {
                refused: Some(format!("no scratch directory: {error}")),
                ..FormRun::default()
            };
        }
    };
    let mut provided: Vec<&Task> = needs.iter().collect();
    provided.push(task);
    let tools = engine::provision(decls, store, &provided, options.max_tools);
    let limits = Limits {
        spill: options.spill_limit,
        read: options.output_limit,
        grace: options.grace,
        linger: options.linger,
    };
    let vault = secrets::Vault::new(decls, options, store, &repo, &scratch, limits);
    let mut request = session.request.clone();
    // The request's facts are those of the tools as the request
    // resolves them.
    let given = store.options_with(&Default::default());
    for ((name, options), state) in &tools {
        if *options != given {
            continue;
        }
        if let Ok(resolved) = state {
            request.facts.insert(name.clone(), resolved.facts.clone());
            if let Some(exe) = resolved.exe() {
                request
                    .tools
                    .insert(name.clone(), exe.to_string_lossy().into_owned());
            }
        }
    }
    let cx = Cx {
        decls,
        index,
        store,
        options,
        request,
        repo: repo.clone(),
        roots: vec![repo.to_string_lossy().into_owned()],
        scratch: &scratch,
        tools,
        captures: Mutex::new(BTreeMap::new()),
        notes: Mutex::new(Vec::new()),
        limits,
        vault: &vault,
        evidence: None,
        outputs: None,
        providers: providers::State::default(),
        reindex: None,
        after_writes: std::collections::BTreeSet::new(),
    };
    for needed in needs {
        let finished = exec::execute(&cx, needed, &[], &Cancel::default());
        let status = finished.result.status;
        if !matches!(status, TaskStatus::Clean | TaskStatus::Changed) || finished.discarded {
            let _ = vault.release();
            let redactor = vault.redactor();
            let why = finished
                .result
                .detail
                .map(|detail| format!(": {}", redactor.text(&detail)))
                .unwrap_or_default();
            return FormRun {
                refused: Some(format!(
                    "{}, which the {} form needs, ended {}{why}",
                    needed.id,
                    task.form.as_str(),
                    status.as_str()
                )),
                redactor,
                ..FormRun::default()
            };
        }
    }
    let mut task = task.clone();
    for (name, value) in env {
        task.env.retain(|(held, _)| held != name);
        task.env.push((name.clone(), Arg::lit(value)));
    }
    let ran = exec::run_deploy(&cx, &task, &Cancel::default());
    let _ = vault.release();
    let redactor = vault.redactor();
    if signals::interrupted() {
        // What it did before it was stopped is told by what it printed.
        let (stdout, stderr, missing, printed) = match ran {
            Ok(output) => {
                let stderr = redactor.bytes(&output.stderr);
                (output.stdout, stderr, output.missing, true)
            }
            Err(_) => Default::default(),
        };
        return FormRun {
            stdout,
            stderr,
            printed,
            missing,
            refused: Some(format!(
                "interrupted: the {} form's processes were ended and its secrets released",
                task.form.as_str()
            )),
            redactor,
            ..FormRun::default()
        };
    }
    match ran {
        Ok(output) => FormRun {
            exit: output.exit,
            stderr: redactor.bytes(&output.stderr),
            stdout: output.stdout,
            seconds: output.seconds,
            timed_out: output.timed_out,
            refused: None,
            printed: true,
            missing: output.missing,
            redactor,
        },
        Err(why) => FormRun {
            refused: Some(redactor.text(&why)),
            redactor,
            ..FormRun::default()
        },
    }
}
