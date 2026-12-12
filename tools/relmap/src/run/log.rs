//! `relmap store log`: the output the tasks of recent runs printed, as
//! the runs kept it in the store (`log/runs/<run-id>/`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use run_exec::outputs;
use serde_json::json;

use crate::Exit;

#[derive(Debug, clap::Args)]
pub(crate) struct StoreLogArgs {
    /// The run, by the id its summary names; `last` for the newest kept
    #[arg(value_name = "RUN-ID")]
    run: Option<String>,
    /// The task, by its id (`NS.ACTION@GROUP`): print what it printed
    #[arg(value_name = "TASK")]
    task: Option<String>,
    /// Print only this stream of the task
    #[arg(long, value_enum, requires = "task")]
    stream: Option<StreamArg>,
    /// Write JSON records instead of lines; with a task, its files, not
    /// what they hold
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum StreamArg {
    Stdout,
    Stderr,
}

impl StoreLogArgs {
    pub(crate) fn json(&self) -> bool {
        self.json
    }
}

impl StreamArg {
    fn as_str(self) -> &'static str {
        match self {
            StreamArg::Stdout => "stdout",
            StreamArg::Stderr => "stderr",
        }
    }
}

/// The directories under `parent` by name: the runs kept, oldest first,
/// as their ids sort by the time each began, or a run's tasks.
fn runs(parent: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    out.sort();
    out
}

/// One kept file: its form, its stream, its path and its size.
type Kept = (String, String, PathBuf, u64);

/// The kept files of a task's directory, by the time each was written.
fn files(dir: &Path, only: Option<StreamArg>) -> Vec<Kept> {
    let mut out: Vec<(SystemTime, String, String, PathBuf, u64)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (form, stream) = name.rsplit_once('.')?;
            if !matches!(stream, "stdout" | "stderr")
                || only.is_some_and(|only| only.as_str() != stream)
            {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                form.to_owned(),
                stream.to_owned(),
                entry.path(),
                meta.len(),
            ))
        })
        .collect();
    // stdout before stderr of the same form, which were written together
    // and may carry the same time.
    out.sort_by_key(|(time, form, stream, ..)| (*time, form.clone(), stream != "stdout"));
    out.into_iter()
        .map(|(_, form, stream, path, bytes)| (form, stream, path, bytes))
        .collect()
}

fn document(run: &Path) -> serde_json::Value {
    fs::read_to_string(run.join("run.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(serde_json::Value::Null)
}

pub(crate) fn log(store: &Path, args: &StoreLogArgs) -> Exit {
    let parent = outputs::parent(store);
    let kept = runs(&parent);
    let Some(asked) = &args.run else {
        for id in kept.iter().rev() {
            let dir = parent.join(id);
            let document = document(&dir);
            let summary = document.get("summary");
            let exit = summary.and_then(|summary| summary.get("exit")).cloned();
            let count = runs(&dir).len();
            let verb = document.get("verb").and_then(|verb| verb.as_str());
            let repository = document.get("repository").and_then(|root| root.as_str());
            if args.json {
                outln!(
                    "{}",
                    json!({
                        "type": "run",
                        "run_id": id,
                        "verb": verb,
                        "repository": repository,
                        "finished": summary.is_some(),
                        "exit": exit,
                        "tasks": count,
                        "dir": dir,
                    })
                );
            } else {
                outln!(
                    "{id} verb={} {} tasks={count} repository={}",
                    verb.unwrap_or("?"),
                    match exit {
                        Some(exit) => format!("exit={exit}"),
                        None => "unfinished".to_owned(),
                    },
                    repository.unwrap_or("?"),
                );
            }
        }
        if !args.json {
            outln!("store: runs={} dir={}", kept.len(), parent.display());
        }
        return Exit::Clean;
    };
    let id = if asked == "last" {
        kept.last().cloned()
    } else {
        kept.iter().find(|id| *id == asked).cloned()
    };
    let Some(id) = id else {
        eprintln!(
            "relmap: no run {asked} is kept in {}; `relmap store log` lists those that are",
            parent.display()
        );
        return Exit::Usage;
    };
    let run = parent.join(&id);
    let names: Vec<String> = match &args.task {
        Some(task) => {
            let name = outputs::task_dir(task);
            if !run.join(&name).is_dir() {
                eprintln!(
                    "relmap: the run {id} kept no output of {task}; `relmap store log {id}` lists what it kept"
                );
                return Exit::Usage;
            }
            vec![name]
        }
        None => runs(&run),
    };
    let listing = args.task.is_none() || args.json;
    let mut shown = 0usize;
    let all: Vec<(String, Vec<Kept>)> = names
        .into_iter()
        .map(|name| {
            let kept = files(&run.join(&name), args.stream);
            (name, kept)
        })
        .collect();
    let printed: usize = all.iter().map(|(_, kept)| kept.len()).sum();
    for (task, kept) in &all {
        for (form, stream, path, bytes) in kept {
            if args.json {
                outln!(
                    "{}",
                    json!({
                        "type": "output",
                        "run_id": id,
                        "task": task,
                        "form": form,
                        "stream": stream,
                        "bytes": bytes,
                        "path": path,
                    })
                );
            } else if listing {
                outln!("{task} {form}.{stream} bytes={bytes} {}", path.display());
            } else {
                let text = match fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        eprintln!("relmap: cannot read {}: {error}", path.display());
                        return Exit::Withheld;
                    }
                };
                if printed > 1 {
                    outln!("==> {form}.{stream} <==");
                }
                out!("{}", String::from_utf8_lossy(&text));
            }
            shown += 1;
        }
    }
    if listing && !args.json {
        // What withheld the verdict: a task the run skipped kept no
        // output that would say it.
        let document = document(&run);
        let withholding = document.get("withholding").and_then(|list| list.as_array());
        for task in withholding.into_iter().flatten() {
            let field = |name: &str| task.get(name).and_then(|value| value.as_str());
            outln!(
                "withheld {}: {}: {}",
                field("id").unwrap_or("?"),
                field("cause").unwrap_or("?"),
                field("detail").unwrap_or("-"),
            );
        }
        outln!("run: {id} files={shown} dir={}", run.display());
    }
    Exit::Clean
}
