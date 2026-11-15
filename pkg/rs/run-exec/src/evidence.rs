//! The evidence tree of a run over suites: a directory outside the
//! repository that keeps what the run was asked, what it selected, each
//! record as it was produced, and everything each batch printed. The
//! journal is flushed record by record, so a run that is killed leaves
//! what had happened; `run.json` gains its summary last, and one
//! without is an unfinished run.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// One run's evidence tree.
#[derive(Debug)]
pub struct Evidence {
    root: PathBuf,
    id: String,
    journal: Mutex<File>,
    /// The members of `run.json` known when the run starts.
    head: Mutex<serde_json::Map<String, serde_json::Value>>,
}

/// The directory runs are kept under unless the caller names one:
/// `$XDG_STATE_HOME/relmap/runs`, else `$HOME/.local/state/relmap/runs`.
pub fn default_parent(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let state = env
        .get("XDG_STATE_HOME")
        .filter(|dir| dir.starts_with('/'))
        .map(PathBuf::from)
        .or_else(|| {
            env.get("HOME")
                .filter(|dir| dir.starts_with('/'))
                .map(|home| Path::new(home).join(".local").join("state"))
        })?;
    Some(state.join("relmap").join("runs"))
}

/// The civil date and time of a count of seconds since the epoch, UTC.
fn utc(seconds: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (seconds / 86_400) as i64;
    let rest = (seconds % 86_400) as u32;
    // Days to a civil date, in the proleptic Gregorian calendar.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `<UTC yyyymmddThhmmssZ>-<pid>-<8 hex>`: sortable by time, and not
/// repeated by two runs of one second.
fn run_id() -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default();
    let (year, month, day, hour, minute, second) = utc(now);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(now);
    hasher.write_u32(std::process::id());
    format!(
        "{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z-{}-{:08x}",
        std::process::id(),
        hasher.finish() as u32
    )
}

fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    fs::DirBuilder::new().mode(0o700).create(path)
}

/// A name that is one path segment: a task id or a suite name with what
/// a file system would read as structure replaced.
fn segment(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "._-@#".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

impl Evidence {
    /// Makes the tree of a new run under `parent`. A directory of the
    /// run's name that already exists is an error: evidence is never
    /// reused or written over.
    pub fn create(parent: &Path) -> io::Result<Evidence> {
        fs::create_dir_all(parent)?;
        let id = run_id();
        let root = parent.join(&id);
        private_dir(&root)?;
        let journal = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(root.join("journal.ndjson"))?;
        Ok(Evidence {
            root,
            id,
            journal: Mutex::new(journal),
            head: Mutex::new(serde_json::Map::new()),
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes one file of the tree, parents made. What cannot be
    /// written is told to the caller, who says so in the run's notes:
    /// evidence that is missing must not look complete.
    pub fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, bytes)
    }

    /// The path of a task's directory in the tree.
    pub fn task_dir(task: &str) -> String {
        format!("tasks/{}", segment(task))
    }

    /// The path of a suite's discovery directory in the tree.
    pub fn discover_dir(suite: &str) -> String {
        format!("discover/{}", segment(suite))
    }

    /// The path of a provider's directory in the tree.
    pub fn provider_dir(provider: &str) -> String {
        format!("providers/{}", segment(provider))
    }

    /// Appends one record to the journal and flushes it.
    pub fn journal(&self, record: &str) {
        let mut journal = self.journal.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writeln!(journal, "{record}");
        let _ = journal.flush();
    }

    /// Sets a member of `run.json`.
    pub fn set(&self, key: &str, value: serde_json::Value) {
        self.head
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), value);
    }

    fn write_run(&self, summary: Option<&str>) -> io::Result<()> {
        let mut document = self
            .head
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        document.insert("run_id".into(), self.id.clone().into());
        if let Some(summary) = summary {
            document.insert(
                "summary".into(),
                serde_json::from_str(summary).unwrap_or(serde_json::Value::Null),
            );
        }
        let text =
            serde_json::to_string_pretty(&serde_json::Value::Object(document)).unwrap_or_default();
        // Written beside and renamed: a reader sees the old document or
        // the new one, never half of either.
        let partial = self.root.join(".run.json.partial");
        fs::write(&partial, text + "\n")?;
        fs::rename(partial, self.root.join("run.json"))
    }

    /// Writes `run.json` as the run starts: without a summary.
    pub fn begin(&self) -> io::Result<()> {
        self.write_run(None)
    }

    /// Writes `run.json` with the run's summary record: the run is
    /// finished.
    pub fn finish(&self, summary: &str) -> io::Result<()> {
        self.write_run(Some(summary))
    }
}

/// The runs under `parent` that never finished: each directory whose
/// `run.json` has no summary, by its name. A run that is still going is
/// one of them; the caller says "unfinished", not "dead".
pub fn unfinished(parent: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter(|entry| {
            fs::read_to_string(entry.path().join("run.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .is_none_or(|document| document.get("summary").is_none())
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    out.sort();
    out
}
