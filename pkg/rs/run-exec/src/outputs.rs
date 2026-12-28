//! What each task of a run printed, kept in the store after the run
//! (`log/runs/<run-id>/<task>/<form>.stdout|stderr`), redacted as the
//! run redacts; made when the first process ends, the oldest runs
//! removed as a new one begins.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::evidence;

/// How many finished runs are kept besides the one that begins.
pub const KEPT_RUNS: usize = 20;

/// How long a run that never wrote its summary is taken for one still
/// going, and kept whatever its place.
const UNFINISHED_GRACE: Duration = Duration::from_secs(24 * 60 * 60);

/// The directory runs are kept under in a store whose root is `store`.
pub fn parent(store: &Path) -> PathBuf {
    store.join("log").join("runs")
}

/// One run's kept output.
#[derive(Debug)]
pub struct Outputs {
    parent: PathBuf,
    id: String,
    /// The members of `run.json` known when the run starts.
    head: serde_json::Map<String, serde_json::Value>,
    /// Whether the directory was made; `Err` once it could not be.
    made: Mutex<Option<Result<(), String>>>,
}

impl Outputs {
    /// A run's output, to be kept under `parent`; nothing is written
    /// until a process of the run ends.
    pub fn new(parent: PathBuf, head: serde_json::Map<String, serde_json::Value>) -> Outputs {
        Outputs {
            parent,
            id: evidence::run_id(),
            head,
            made: Mutex::new(None),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn root(&self) -> PathBuf {
        self.parent.join(&self.id)
    }

    /// Whether anything was kept.
    pub fn kept(&self) -> bool {
        matches!(
            *self.made.lock().unwrap_or_else(PoisonError::into_inner),
            Some(Ok(()))
        )
    }

    /// Makes the run's directory once, removing the runs past the kept
    /// number first. Why it could not be made, otherwise.
    fn make(&self) -> Result<(), String> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(made) = made.as_ref() {
            return made.clone();
        }
        let result = (|| -> io::Result<()> {
            fs::create_dir_all(&self.parent)?;
            prune(&self.parent, KEPT_RUNS);
            evidence::private_dir(&self.root())?;
            self.write_run(None)
        })()
        .map_err(|error| error.to_string());
        *made = Some(result.clone());
        result
    }

    /// Keeps what one process of a task printed, as `<form>.stdout` and
    /// `<form>.stderr` in the task's directory: both whole, or neither.
    pub fn keep(&self, task: &str, form: &str, stdout: &[u8], stderr: &[u8]) -> Result<(), String> {
        self.make()?;
        let dir = self.root().join(evidence::segment(task));
        let form = evidence::segment(form);
        let [out, err] = ["stdout", "stderr"].map(|stream| dir.join(format!("{form}.{stream}")));
        fs::create_dir_all(&dir)
            .and_then(|()| fs::write(&out, stdout))
            .and_then(|()| fs::write(&err, stderr))
            .map_err(|error| {
                // A part of it would read as all of it.
                let _ = fs::remove_file(&out);
                let _ = fs::remove_file(&err);
                error.to_string()
            })
    }

    fn write_run(&self, summary: Option<(&str, &[serde_json::Value])>) -> io::Result<()> {
        let mut document = self.head.clone();
        document.insert("run_id".into(), self.id.clone().into());
        if let Some((summary, withholding)) = summary {
            document.insert(
                "summary".into(),
                serde_json::from_str(summary).unwrap_or(serde_json::Value::Null),
            );
            if !withholding.is_empty() {
                document.insert("withholding".into(), withholding.to_vec().into());
            }
        }
        let text =
            serde_json::to_string_pretty(&serde_json::Value::Object(document)).unwrap_or_default();
        let root = self.root();
        let partial = root.join(".run.json.partial");
        fs::write(&partial, text + "\n")?;
        fs::rename(partial, root.join("run.json"))
    }

    /// Writes the run's summary into `run.json`, where anything was kept,
    /// with each task or skip that withheld the verdict (`id`, `cause`,
    /// `detail`): a task the run skipped kept no output that would say
    /// why.
    pub fn finish(&self, summary: &str, withholding: &[serde_json::Value]) {
        if self.kept() {
            let _ = self.write_run(Some((summary, withholding)));
        }
    }
}

/// Whether a run's `run.json` holds its summary.
pub fn finished(dir: &Path) -> bool {
    fs::read_to_string(dir.join("run.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|document| document.get("summary").is_some())
}

/// Removes the runs under `parent` past the newest `keep`, by their
/// names, which sort by the time they began. A run that has not
/// finished is left alone unless nothing was written to its directory
/// for a day: it may still be going.
pub fn prune(parent: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let mut runs: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    runs.sort();
    let past = runs.len().saturating_sub(keep);
    for run in runs.into_iter().take(past) {
        let idle = fs::metadata(&run)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|idle| idle > UNFINISHED_GRACE);
        if finished(&run) || idle {
            let _ = fs::remove_dir_all(&run);
        }
    }
}

/// The name a task's directory has in a run's directory.
pub fn task_dir(task: &str) -> String {
    evidence::segment(task)
}
