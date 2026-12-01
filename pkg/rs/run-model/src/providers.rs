//! What a task needs beside its tool: the providers its cases require
//! with their read-only probes, its memory claim and its locks, and what
//! the run found. Pure: nothing reads a declaration or runs a command.

use crate::model::Ref;

/// A read-only command and the exits that mean it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub argv: Vec<String>,
    pub ok: Vec<i32>,
}

/// One provider a batch depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    /// `NS.NAME`.
    pub name: Ref,
    /// `capability` or `environment`.
    pub kind: &'static str,
    /// The platforms it exists on; empty means every platform.
    pub platforms: Vec<String>,
    /// Run once per run, before the first batch that depends on it.
    pub probe: Option<Check>,
    /// Run before and after every batch that depends on it.
    pub precondition: Option<Check>,
    /// Run after every batch that depends on it, whatever its end.
    pub clean: Option<Check>,
}

/// A size in the largest binary unit that divides it.
pub fn shown_size(bytes: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GiB", 1 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
    for (unit, size) in UNITS {
        if bytes >= size && bytes.is_multiple_of(size) {
            return format!("{}{unit}", bytes / size);
        }
    }
    format!("{bytes}B")
}

/// A size written `<N>KiB`, `<N>MiB` or `<N>GiB`, in bytes.
pub fn parse_size(text: &str) -> Option<u64> {
    let (digits, unit) = text.split_at(text.len().checked_sub(3)?);
    let scale: u64 = match unit {
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        _ => return None,
    };
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(scale)
}

/// Memory one task needs, by the declaration that says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    pub bytes: u64,
    /// Recorded and not checked where the host cannot say what is
    /// available.
    pub advisory: bool,
    /// Who claims it: `suite NS.NAME`, `provider NS.NAME` or `action
    /// NS.NAME`.
    pub by: String,
}

impl Memory {
    /// The claim an action writes as `memory "SIZE" [advisory]`: no
    /// claim where nothing is written, and what is wrong with one that
    /// does not read.
    pub fn written(args: &[String], by: &str) -> Result<Option<Memory>, String> {
        let (size, mode) = match args {
            [] => return Ok(None),
            [size] => (size, None),
            [size, mode] => (size, Some(mode.as_str())),
            _ => return Err("memory takes a size, then optionally advisory".to_owned()),
        };
        let advisory = match mode {
            None => false,
            Some("advisory") => true,
            Some(other) => {
                return Err(format!(
                    "memory \"{size}\" {other}: the only word after the size is advisory"
                ));
            }
        };
        let Some(bytes) = parse_size(size) else {
            return Err(format!(
                "memory \"{size}\" is no size; write it as 512MiB or 2GiB"
            ));
        };
        Ok(Some(Memory {
            bytes,
            advisory,
            by: by.to_owned(),
        }))
    }
}

/// Which other relmap processes a lock keeps out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockScope {
    /// Other tasks of this invocation.
    Run,
    /// Other invocations in this checkout.
    Checkout,
    /// Other invocations of this user on this host.
    Host,
}

impl LockScope {
    pub fn as_str(self) -> &'static str {
        match self {
            LockScope::Run => "run",
            LockScope::Checkout => "checkout",
            LockScope::Host => "host",
        }
    }
}

/// A lock a task holds while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    pub key: String,
    pub scope: LockScope,
    pub by: String,
    /// A run lock written `count=N`: at most N tasks of the run hold it
    /// at once. `None` is one holder.
    pub count: Option<u32>,
}

/// Everything one batch needs of the host before it may start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// The providers its cases require with those they need, a needed
    /// provider before the one that needs it.
    pub providers: Vec<Provider>,
    pub memory: Vec<Memory>,
    pub locks: Vec<Lock>,
    /// Who claims the batch exclusive of the rest of its run (`suite
    /// NS.NAME`, `provider NS.NAME`): it starts once no other task of
    /// the run runs, and none starts beside it until it has ended.
    pub exclusive_by: Vec<String>,
    /// Why the suite's cases cannot be handed to its engine as they
    /// would have to be: the batch is never started.
    pub impossible: Option<String>,
}

impl Needs {
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
            && self.memory.is_empty()
            && self.locks.is_empty()
            && self.exclusive_by.is_empty()
            && self.impossible.is_none()
    }

    /// The keys of which one holder runs at a time inside one
    /// invocation: every lock, whatever its scope, since two tasks of
    /// one run must queue for a lock rather than find each other
    /// holding it.
    pub fn exclusive(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.locks.iter().map(|lock| lock.key.clone()).collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// How many tasks of one invocation may hold `key` at once: the
    /// smallest count of the locks of that key, and 1 where one of them
    /// is written without a count.
    pub fn holders(&self, key: &str) -> u32 {
        self.locks
            .iter()
            .filter(|lock| lock.key == key)
            .map(|lock| lock.count.unwrap_or(1))
            .min()
            .unwrap_or(1)
    }
}

/// One run of a provider's command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRun {
    /// `before` or `after` the batch, for a precondition.
    pub when: Option<&'static str>,
    pub argv: Vec<String>,
    /// `None` where the command did not exit: not found, timed out,
    /// ended by a signal.
    pub exit: Option<i32>,
    pub held: bool,
    /// The end of what it printed.
    pub output: String,
    /// Where everything it wrote to standard error is kept, for a run
    /// with an evidence tree.
    pub log: Option<String>,
}

impl CheckRun {
    fn to_json(&self) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        if let Some(when) = self.when {
            out.insert("when".into(), when.into());
        }
        out.insert("argv".into(), self.argv.clone().into());
        out.insert("exit".into(), self.exit.into());
        out.insert("held".into(), self.held.into());
        out.insert("output".into(), self.output.clone().into());
        if let Some(log) = &self.log {
            out.insert("log".into(), log.clone().into());
        }
        serde_json::Value::Object(out)
    }
}

/// What a batch found of one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderReport {
    pub name: Ref,
    pub kind: &'static str,
    /// Whether the batch could start as far as this provider goes.
    pub ready: bool,
    /// Why it was not ready.
    pub why: Option<String>,
    /// The run's one probe of it, as every dependent batch repeats it.
    pub probe: Option<CheckRun>,
    /// The precondition, before the batch and after it.
    pub precondition: Vec<CheckRun>,
    pub clean: Option<CheckRun>,
}

impl ProviderReport {
    fn to_json(&self) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        out.insert("name".into(), self.name.clone().into());
        out.insert("kind".into(), self.kind.into());
        out.insert("ready".into(), self.ready.into());
        if let Some(why) = &self.why {
            out.insert("why".into(), why.clone().into());
        }
        out.insert(
            "probe_exit".into(),
            self.probe.as_ref().and_then(|probe| probe.exit).into(),
        );
        if let Some(probe) = &self.probe {
            out.insert("probe".into(), probe.to_json());
        }
        if !self.precondition.is_empty() {
            out.insert(
                "precondition".into(),
                self.precondition
                    .iter()
                    .map(CheckRun::to_json)
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        if let Some(clean) = &self.clean {
            out.insert("clean".into(), clean.to_json());
        }
        serde_json::Value::Object(out)
    }
}

/// What became of one claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimReport {
    /// `memory`, `lock` or `exclusive`.
    pub kind: &'static str,
    /// The bytes claimed, or the lock's key; empty for an exclusive
    /// claim, which has none and writes none.
    pub value: String,
    /// A lock's scope.
    pub scope: Option<&'static str>,
    /// A counted run lock's count.
    pub count: Option<u32>,
    pub by: String,
    /// Whether the claim was held against the host: a memory claim
    /// compared with what is available, a lock taken.
    pub checked: bool,
    /// The memory available when the claim was read, in bytes.
    pub available: Option<u64>,
    /// Who holds a lock that could not be taken, as its file says.
    pub holder: Option<String>,
}

impl ClaimReport {
    fn to_json(&self) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        out.insert("kind".into(), self.kind.into());
        match (self.kind, self.value.parse::<u64>()) {
            ("memory", Ok(bytes)) => {
                out.insert("value".into(), bytes.into());
            }
            ("exclusive", _) => {}
            _ => {
                out.insert("value".into(), self.value.clone().into());
            }
        }
        if let Some(scope) = self.scope {
            out.insert("scope".into(), scope.into());
        }
        if let Some(count) = self.count {
            out.insert("count".into(), count.into());
        }
        out.insert("by".into(), self.by.clone().into());
        out.insert("checked".into(), self.checked.into());
        if self.kind == "memory" {
            out.insert("available".into(), self.available.into());
        }
        if let Some(holder) = &self.holder {
            out.insert("holder".into(), holder.clone().into());
        }
        serde_json::Value::Object(out)
    }
}

/// What the host said of itself before a task that claims memory or
/// depends on a precondition; a member the host cannot give is absent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// Bytes: the lesser of `meminfo_available` and `cgroup_available`
    /// where both are known, else `meminfo_available`.
    pub mem_available: Option<u64>,
    /// Bytes: `MemAvailable` of the host's memory table.
    pub meminfo_available: Option<u64>,
    /// Bytes: what the cgroups the process runs in leave it, the least
    /// of each limit less its usage; `None` where none limits memory.
    pub cgroup_available: Option<u64>,
    /// Bytes.
    pub swap_free: Option<u64>,
    /// The one-minute load average, as the host writes it.
    pub load1: Option<String>,
    pub cpus: Option<u64>,
}

impl Host {
    fn to_json(&self) -> serde_json::Value {
        let load = self
            .load1
            .as_deref()
            .and_then(|load| load.parse::<f64>().ok());
        serde_json::json!({
            "mem_available": self.mem_available,
            "meminfo_available": self.meminfo_available,
            "cgroup_available": self.cgroup_available,
            "swap_free": self.swap_free,
            "load1": load,
            "cpus": self.cpus,
        })
    }
}

/// What a task's record says of the host and the providers: written
/// only for a task that asked something of either.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchEnv {
    pub providers: Vec<ProviderReport>,
    pub claims: Vec<ClaimReport>,
    pub host: Option<Host>,
}

impl BatchEnv {
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty() && self.claims.is_empty() && self.host.is_none()
    }

    /// The members the task's record gains, each a key and its JSON, in
    /// the order written.
    pub fn members(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        if !self.providers.is_empty() {
            let providers: Vec<serde_json::Value> =
                self.providers.iter().map(ProviderReport::to_json).collect();
            out.push(("providers", serde_json::Value::Array(providers).to_string()));
        }
        if !self.claims.is_empty() {
            let claims: Vec<serde_json::Value> =
                self.claims.iter().map(ClaimReport::to_json).collect();
            out.push(("claims", serde_json::Value::Array(claims).to_string()));
        }
        if let Some(host) = &self.host {
            out.push(("host", host.to_json().to_string()));
        }
        out
    }
}
