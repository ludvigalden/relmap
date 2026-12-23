//! What a task needs from the host before it starts and after it ends:
//! required providers, claimed memory and held locks. Nothing waits: a
//! provider not ready, missing memory or a held lock ends the task early.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use run_model::model::Ref;
use run_model::outcome::TaskResult;
use run_model::plan::Task;
use run_model::providers::{
    BatchEnv, Check, CheckRun, ClaimReport, Host, Lock, LockScope, Memory, Needs, Provider,
    ProviderReport, shown_size,
};
use run_model::record::TaskRecord;
use run_model::status::{Cause, SkipReason, TaskStatus};

use crate::env::{self, Exposure};
use crate::evidence::Evidence;
use crate::exec::{Cx, Ran};
use crate::proc::{self, Cancel, Limits, Spec};
use crate::scratch::TaskDirs;

/// The longest a provider's command may take: it answers a question,
/// it does no work.
const CHECK_SECS: u64 = 30;

/// How much of a command's output its record keeps.
const TAIL_CHARS: usize = 400;

/// The file read for the memory the host has available, in place of
/// `/proc/meminfo`: how a fixture states the host's memory.
const MEMINFO: &str = "RELMAP_MEMINFO";

/// The directory of the cgroup memory is read from, in place of the one
/// `/proc/self/cgroup` names; empty: none. How a fixture states it.
const CGROUP: &str = "RELMAP_CGROUP";

/// A cgroup v1 limit at or above this is no limit: the kernel writes
/// the largest page-aligned signed 64-bit number for "unlimited".
const CGROUP_V1_UNLIMITED: u64 = 1 << 62;

/// What a lock does not do, said wherever one is reported.
const LOCK_LIMIT: &str = "a relmap lock keeps out other relmap runs of this user, nothing else";

/// What a run remembers of its providers from one task to the next.
#[derive(Default)]
pub(crate) struct State {
    /// The one probe of each provider probed so far. Held while a probe
    /// runs, so that two batches starting together ask once.
    probes: Mutex<BTreeMap<Ref, CheckRun>>,
    /// A task that claimed memory was killed by something other than
    /// this run: nothing further that claims memory is started.
    memory_killed: AtomicBool,
}

/// What one task holds of the host while it runs, and what it found.
#[derive(Default)]
pub(crate) struct Held {
    /// Why the task may not start, if it may not.
    pub(crate) refusal: Option<TaskResult>,
    report: BatchEnv,
    /// The lock files held; each lets go when dropped.
    locks: Vec<File>,
    /// What the checks after the task found.
    errors: Vec<(Cause, String)>,
    claims_memory: bool,
}

/// The memory a task claims: its action's own, and for a batch the
/// claims of its suite and of the providers its cases require.
pub(crate) fn memory(cx: &Cx<'_>, task: &Task) -> Vec<Memory> {
    let mut out: Vec<Memory> = cx
        .decls
        .action(&task.action)
        .and_then(|action| action.memory.clone())
        .into_iter()
        .collect();
    if let Some(batch) = &task.batch {
        out.extend(batch.needs.memory.iter().cloned());
    }
    out
}

/// The memory one task claims in all, in bytes; `None` when it claims
/// none.
pub(crate) fn claimed(cx: &Cx<'_>, task: &Task) -> Option<u64> {
    let claims = memory(cx, task);
    (!claims.is_empty()).then(|| {
        claims
            .iter()
            .map(|claim| claim.bytes)
            .fold(0u64, u64::saturating_add)
    })
}

/// What the host has available now; `None` where it does not say.
pub(crate) fn available(cx: &Cx<'_>) -> Option<u64> {
    host(cx).0.mem_available
}

/// The limits one task's processes run under: the run's, with the
/// grace its action declares.
pub(crate) fn limits(cx: &Cx<'_>, task: &Task) -> Limits {
    let grace = cx
        .decls
        .action(&task.action)
        .and_then(|action| action.grace_secs)
        .map_or(cx.limits.grace, Duration::from_secs);
    Limits { grace, ..cx.limits }
}

/// The end of what a command printed: its errors where it wrote any,
/// else its output.
fn tail(stdout: &[u8], stderr: &[u8]) -> String {
    let text = if stderr.iter().all(u8::is_ascii_whitespace) {
        String::from_utf8_lossy(stdout)
    } else {
        String::from_utf8_lossy(stderr)
    };
    let text = text.trim();
    let count = text.chars().count();
    if count <= TAIL_CHARS {
        text.to_owned()
    } else {
        text.chars().skip(count - TAIL_CHARS).collect()
    }
}

/// A count of bytes a person reads at a glance; the exact one is in
/// the record.
fn rounded(bytes: u64) -> String {
    const GIB: u64 = 1 << 30;
    if bytes >= GIB {
        format!("{:.1}GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{}MiB", bytes >> 20)
    }
}

fn spelled(argv: &[String]) -> String {
    argv.join(" ")
}

/// How a command that did not hold is said to have ended.
fn ended(run: &CheckRun) -> String {
    // Its own last words say why, where it has any.
    let said = run.output.lines().last().unwrap_or_default().trim();
    match run.exit {
        Some(code) if said.is_empty() => format!("`{}` exited {code}", spelled(&run.argv)),
        Some(code) => format!("`{}` exited {code}: {said}", spelled(&run.argv)),
        None if said.is_empty() => format!("`{}` did not exit", spelled(&run.argv)),
        None => format!("`{}`: {said}", spelled(&run.argv)),
    }
}

/// Runs one provider command as written, from the repository root, with
/// the caller's environment as a task without tools sees it. `place` is
/// where its record and its whole output go in the evidence tree.
fn run_check(
    cx: &Cx<'_>,
    check: &Check,
    when: Option<&'static str>,
    dirs: &TaskDirs,
    place: &str,
    interruptible: bool,
) -> CheckRun {
    let mut run = CheckRun {
        when,
        argv: check.argv.clone(),
        exit: None,
        held: false,
        output: String::new(),
        log: None,
    };
    let tools = match cx.store.task_env_keyed(&[], Some(&dirs.root), None) {
        Ok(tools) => tools,
        Err(unresolved) => {
            run.output = unresolved.cause;
            return run;
        }
    };
    let (env, _) = env::build(
        cx.options,
        &tools,
        &dirs.tmp,
        &[],
        &Exposure {
            withholding: &cx.vault.withholding,
            declared: &BTreeSet::new(),
            secrets: &[],
        },
    );
    let program = check.argv.first().map_or("", String::as_str);
    let path = env.get("PATH").map_or("", String::as_str);
    let Some(exe) = env::which(program, &cx.repo, path) else {
        run.output = if program.contains('/') {
            format!("{program} is not an executable file")
        } else {
            format!("{program} is not on PATH")
        };
        return run;
    };
    let redactor = cx.vault.redactor();
    let stem = place.replace('/', "_");
    let spec = Spec {
        exe: &exe,
        argv: &check.argv,
        cwd: &cx.repo,
        env: &env,
        stdin: None,
        timeout: Some(Duration::from_secs(CHECK_SECS)),
        spill_dir: &dirs.out,
        spill_stem: &stem,
        echo: None,
        redact: (!redactor.is_empty()).then_some(&redactor),
        interruptible,
        terminal: true,
    };
    match proc::run(spec, cx.limits, &Cancel::default()) {
        Ok(output) => {
            run.exit = output.exit.filter(|_| output.ended.is_none());
            run.held = run.exit.is_some_and(|code| check.ok.contains(&code));
            run.output = match output.ended {
                Some(proc::Ended::Timeout) => {
                    format!("it did not end within {CHECK_SECS} seconds and was ended")
                }
                Some(_) => "it was ended with the run".to_owned(),
                None => tail(&output.stdout, &output.stderr),
            };
            if let Some(evidence) = cx.evidence {
                let record = serde_json::json!({
                    "argv": run.argv,
                    "exit": run.exit,
                    "ok": check.ok,
                    "held": run.held,
                    "seconds": output.seconds,
                });
                let failed = [
                    evidence.write(&format!("{place}.json"), record.to_string().as_bytes()),
                    evidence.write(&format!("{place}.stdout"), &output.stdout),
                    evidence.write(&format!("{place}.stderr"), &output.stderr),
                ]
                .iter()
                .any(Result::is_err);
                if failed {
                    cx.note(format!(
                        "the evidence of {place} could not be written under {}",
                        evidence.root().display()
                    ));
                } else {
                    run.log = Some(
                        evidence
                            .root()
                            .join(format!("{place}.stderr"))
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        Err(error) => run.output = format!("{program}: {error}"),
    }
    run
}

/// The platform providers are matched against.
fn platform(cx: &Cx<'_>) -> String {
    crate::options::host_platform(&cx.options.env)
}

/// A `Name: N kB` line of the host's memory table, in bytes.
fn meminfo_field(text: &str, name: &str) -> Option<u64> {
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
    let mut words = rest.split_whitespace();
    let count: u64 = words.next()?.parse().ok()?;
    match words.next() {
        Some("kB") => count.checked_mul(1024),
        None => Some(count),
        Some(_) => None,
    }
}

/// What one cgroup directory leaves of its memory limit, in bytes:
/// v2's `memory.max` less `memory.current`, else v1's
/// `memory.limit_in_bytes` less `memory.usage_in_bytes`. `None` where
/// it sets no limit or does not say.
fn cgroup_free(dir: &Path) -> Option<u64> {
    let read = |name: &str| fs::read_to_string(dir.join(name)).ok();
    let number = |text: String| text.trim().parse::<u64>().ok();
    if let Some(max) = read("memory.max") {
        let max = max.trim();
        if max == "max" {
            return None;
        }
        let limit = max.parse::<u64>().ok()?;
        let usage = number(read("memory.current")?)?;
        return Some(limit.saturating_sub(usage));
    }
    let limit = number(read("memory.limit_in_bytes")?)?;
    if limit >= CGROUP_V1_UNLIMITED {
        return None;
    }
    let usage = number(read("memory.usage_in_bytes")?)?;
    Some(limit.saturating_sub(usage))
}

/// The directory of the memory cgroup this process runs in, and the
/// mount it lies under, from `/proc/self/cgroup` and
/// `/proc/self/mountinfo`: v1's `memory` hierarchy where there is one,
/// else the v2 hierarchy.
fn own_cgroup() -> Option<(PathBuf, PathBuf)> {
    let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
    let mounts = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let mut v1 = None;
    let mut v2 = None;
    for line in membership.lines() {
        let mut parts = line.splitn(3, ':');
        let (Some(_), Some(controllers), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if controllers.split(',').any(|name| name == "memory") {
            v1 = Some(path.to_owned());
        } else if controllers.is_empty() {
            v2 = Some(path.to_owned());
        }
    }
    let mount = |v1: bool| {
        mounts.lines().find_map(|line| {
            let (fields, rest) = line.split_once(" - ")?;
            let fields: Vec<&str> = fields.split(' ').collect();
            let rest: Vec<&str> = rest.split(' ').collect();
            let fitting = if v1 {
                rest.first() == Some(&"cgroup")
                    && rest
                        .get(2)
                        .is_some_and(|options| options.split(',').any(|option| option == "memory"))
            } else {
                rest.first() == Some(&"cgroup2")
            };
            if !fitting {
                return None;
            }
            Some((fields.get(3)?.to_string(), PathBuf::from(fields.get(4)?)))
        })
    };
    let (path, (root, mountpoint)) = match (v1, v2) {
        (Some(path), _) => (path, mount(true)?),
        (None, Some(path)) => (path, mount(false)?),
        (None, None) => return None,
    };
    // A mount of part of the hierarchy shows its own root; the path is
    // read below it.
    let below = path
        .strip_prefix(root.as_str())
        .filter(|_| root != "/")
        .unwrap_or(&path)
        .trim_start_matches('/');
    let dir = mountpoint.join(below);
    dir.is_dir().then_some((dir, mountpoint))
}

/// What the cgroups this process runs in leave it of their memory
/// limits: the least over its own cgroup and each above it, since any
/// of them may hold it back; `None` where none sets a limit.
fn cgroup_available(cx: &Cx<'_>) -> Option<u64> {
    if let Some(named) = cx.options.env.get(CGROUP) {
        return (!named.is_empty())
            .then(|| cgroup_free(Path::new(named)))
            .flatten();
    }
    let (mut dir, mountpoint) = own_cgroup()?;
    let mut least: Option<u64> = None;
    loop {
        if let Some(free) = cgroup_free(&dir) {
            least = Some(least.map_or(free, |least| least.min(free)));
        }
        if dir == mountpoint || !dir.pop() || !dir.starts_with(&mountpoint) {
            break;
        }
    }
    least
}

/// What the host says of itself now, and where it cannot say how much
/// memory is available, why.
fn host(cx: &Cx<'_>) -> (Host, Option<String>) {
    let source = cx
        .options
        .env
        .get(MEMINFO)
        .cloned()
        .unwrap_or_else(|| "/proc/meminfo".to_owned());
    let mut host = Host {
        load1: fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|text| text.split_whitespace().next().map(str::to_owned)),
        cpus: std::thread::available_parallelism()
            .ok()
            .map(|count| count.get() as u64),
        ..Host::default()
    };
    let unreadable = match fs::read_to_string(&source) {
        Ok(text) => {
            host.meminfo_available = meminfo_field(&text, "MemAvailable");
            host.swap_free = meminfo_field(&text, "SwapFree");
            host.meminfo_available
                .is_none()
                .then(|| format!("{source} has no MemAvailable line"))
        }
        Err(error) => Some(format!("{source} does not read: {error}")),
    };
    // The host's figure, lowered to what its cgroups leave: a process
    // past its cgroup's limit is reclaimed or killed whatever the host
    // still has.
    if host.meminfo_available.is_some() {
        host.cgroup_available = cgroup_available(cx);
        host.mem_available = match (host.meminfo_available, host.cgroup_available) {
            (Some(meminfo), Some(cgroup)) => Some(meminfo.min(cgroup)),
            (meminfo, _) => meminfo,
        };
    }
    (host, unreadable)
}

/// The file a lock is: beside the run's scratch root, named from the
/// key, and for a checkout lock from the repository's path as well.
fn lock_path(cx: &Cx<'_>, lock: &Lock) -> Option<PathBuf> {
    let dir = cx.scratch.root().parent()?.join("locks");
    let key: String = lock
        .key
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let name = match lock.scope {
        LockScope::Run => return None,
        LockScope::Checkout => {
            let digest = blake3::hash(cx.repo.to_string_lossy().as_bytes()).to_hex();
            format!("checkout-{}-{key}.lock", &digest.as_str()[..16])
        }
        LockScope::Host => format!("host-{key}.lock"),
    };
    Some(dir.join(name))
}

/// Takes a lock without waiting: the file held, or who holds it as the
/// file says.
fn take(cx: &Cx<'_>, task: &Task, lock: &Lock) -> Result<Option<File>, String> {
    use rustix::fs::{FlockOperation, flock};
    use std::os::unix::fs::DirBuilderExt as _;
    let Some(path) = lock_path(cx, lock) else {
        return Ok(None);
    };
    let unusable = |error: std::io::Error| format!("{} cannot be used: {error}", path.display());
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(unusable)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(unusable)?;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => break,
            Err(rustix::io::Errno::INTR) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => {
                // The holder writes who it is right after it locks.
                let mut holder = String::new();
                for _ in 0..5 {
                    holder.clear();
                    let _ = file.rewind();
                    let _ = file.read_to_string(&mut holder);
                    if !holder.trim().is_empty() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let holder = holder.trim();
                return Err(if holder.is_empty() {
                    "held by a run that has not said who it is".to_owned()
                } else {
                    format!("held by {holder}")
                });
            }
            Err(error) => return Err(unusable(error.into())),
        }
    }
    let _ = file.set_len(0);
    let _ = file.rewind();
    let _ = write!(
        file,
        "pid {} running {} in {}",
        std::process::id(),
        task.id,
        cx.repo.display()
    );
    let _ = file.flush();
    Ok(Some(file))
}

impl Drop for Held {
    fn drop(&mut self) {
        self.release();
    }
}

impl Held {
    /// Lets the locks go. Each file is emptied first: one that names
    /// nobody is not read as held by whoever finds it locked a moment
    /// longer.
    fn release(&mut self) {
        for lock in self.locks.drain(..) {
            let _ = lock.set_len(0);
        }
    }

    fn refuse(&mut self, reason: SkipReason, evidence: &str) {
        self.refusal = Some(TaskResult::skipped(reason, evidence));
    }

    fn provider(&mut self, name: &str) -> Option<&mut ProviderReport> {
        self.report
            .providers
            .iter_mut()
            .find(|report| report.name == name)
    }

    /// Asks each provider, in the order its needs give: its platform,
    /// then the run's one probe of it. Answers whether all are there.
    fn providers(&mut self, cx: &Cx<'_>, needs: &Needs, dirs: &TaskDirs) -> bool {
        let platform = platform(cx);
        self.report.providers = needs
            .providers
            .iter()
            .map(|provider| ProviderReport {
                name: provider.name.clone(),
                kind: provider.kind,
                ready: false,
                why: Some("not asked: an earlier provider was not ready".to_owned()),
                probe: None,
                precondition: Vec::new(),
                clean: None,
            })
            .collect();
        for (at, provider) in needs.providers.iter().enumerate() {
            if !provider.platforms.is_empty() && !provider.platforms.contains(&platform) {
                let why = format!(
                    "{} exists on {} only, and this host is {platform}",
                    provider.name,
                    provider.platforms.join(" and ")
                );
                self.report.providers[at].why = Some(why.clone());
                self.refuse(SkipReason::PreconditionUnsupported, &why);
                return false;
            }
            if let Some(check) = &provider.probe {
                let run = probe(cx, provider, check, dirs);
                let held = run.held;
                let why = format!("{}: its probe {}", provider.name, ended(&run));
                self.report.providers[at].probe = Some(run);
                if !held {
                    self.report.providers[at].why = Some(why.clone());
                    self.refuse(SkipReason::ProviderUnavailable, &why);
                    return false;
                }
            }
            self.report.providers[at].ready = true;
            self.report.providers[at].why = None;
        }
        true
    }

    /// Takes every lock that reaches beyond this run. Answers whether
    /// all are held.
    fn locks(&mut self, cx: &Cx<'_>, task: &Task, needs: &Needs) -> bool {
        for lock in &needs.locks {
            let mut claim = ClaimReport {
                kind: "lock",
                value: lock.key.clone(),
                scope: Some(lock.scope.as_str()),
                count: lock.count,
                by: lock.by.clone(),
                checked: true,
                available: None,
                holder: None,
            };
            match take(cx, task, lock) {
                Ok(file) => {
                    self.locks.extend(file);
                    self.report.claims.push(claim);
                }
                Err(holder) => {
                    claim.checked = false;
                    claim.holder = Some(holder.clone());
                    self.report.claims.push(claim);
                    self.refuse(
                        SkipReason::ResourceBusy,
                        &format!(
                            "lock {} ({}, claimed by {}) is {holder}; {LOCK_LIMIT}",
                            lock.key,
                            lock.scope.as_str(),
                            lock.by
                        ),
                    );
                    return false;
                }
            }
        }
        true
    }

    /// Runs the precondition of every provider that declares one.
    /// Answers the first provider whose precondition does not hold,
    /// with how its command ended.
    fn preconditions(
        &mut self,
        cx: &Cx<'_>,
        task: &Task,
        needs: &Needs,
        dirs: &TaskDirs,
        when: &'static str,
    ) -> Option<(String, String)> {
        let mut lost = None;
        for provider in &needs.providers {
            let Some(check) = &provider.precondition else {
                continue;
            };
            let place = format!(
                "{}/{}/precondition-{when}",
                Evidence::task_dir(&task.id),
                Evidence::provider_dir(&provider.name)
            );
            // The check after a batch is made whatever ended the batch.
            let run = run_check(cx, check, Some(when), dirs, &place, when == "before");
            if !run.held && lost.is_none() {
                lost = Some((provider.name.clone(), ended(&run)));
            }
            if let Some(report) = self.provider(&provider.name) {
                if !run.held && when == "before" {
                    report.ready = false;
                    report.why = Some("its precondition did not hold".to_owned());
                }
                report.precondition.push(run);
            }
        }
        lost
    }

    /// Holds the memory the task claims against what the host has
    /// available now. Answers whether the task may start.
    fn memory(&mut self, cx: &Cx<'_>, claims: &[Memory], unreadable: Option<&str>) -> bool {
        let available = self
            .report
            .host
            .as_ref()
            .and_then(|host| host.mem_available);
        let total: u64 = claims.iter().map(|claim| claim.bytes).sum();
        let said: Vec<String> = claims
            .iter()
            .map(|claim| format!("{} {}", claim.by, shown_size(claim.bytes)))
            .collect();
        for claim in claims {
            self.report.claims.push(ClaimReport {
                kind: "memory",
                value: claim.bytes.to_string(),
                scope: None,
                count: None,
                by: claim.by.clone(),
                checked: available.is_some(),
                available,
                holder: None,
            });
        }
        if cx.providers.memory_killed.load(Ordering::SeqCst) {
            self.refuse(
                SkipReason::ResourceUnavailable,
                "an earlier task that claimed memory was killed; nothing further that claims memory is started",
            );
            return false;
        }
        match available {
            Some(available) if total > available => {
                let figures = match self
                    .report
                    .host
                    .as_ref()
                    .and_then(|host| Some((host.meminfo_available?, host.cgroup_available?)))
                {
                    Some((meminfo, cgroup)) => format!(
                        " (the lesser of MemAvailable {} and its cgroup's free {})",
                        rounded(meminfo),
                        rounded(cgroup)
                    ),
                    None => String::new(),
                };
                self.refuse(
                    SkipReason::ResourceUnavailable,
                    &format!(
                        "claims {} of memory ({}) and the host has {} available{figures}; nothing waits for memory",
                        shown_size(total),
                        said.join(", "),
                        rounded(available)
                    ),
                );
                false
            }
            Some(_) => true,
            None if claims.iter().all(|claim| claim.advisory) => true,
            None => {
                self.refuse(
                    SkipReason::PreconditionUnsupported,
                    &format!(
                        "claims memory ({}) and this host does not say what is available: {}; a claim written advisory is recorded unchecked",
                        said.join(", "),
                        unreadable.unwrap_or("no source")
                    ),
                );
                false
            }
        }
    }

    /// What the task's record says of all this.
    pub(crate) fn report(&mut self, record: &mut TaskRecord) {
        if !self.report.is_empty() {
            record.env = Some(Box::new(std::mem::take(&mut self.report)));
        }
        record.case_errors.append(&mut self.errors);
    }

    /// After the task: the preconditions again and the clean checks,
    /// whatever ended it; then the locks are let go. A check that fails
    /// makes a task that had a verdict a tool error: its cases keep
    /// what the engine said of them, and the run cannot vouch.
    pub(crate) fn settle(&mut self, cx: &Cx<'_>, task: &Task, dirs: &TaskDirs, ran: &mut Ran) {
        if ran.started
            && let Some(batch) = &task.batch
        {
            let needs = &batch.needs;
            if let Some((provider, how)) = self.preconditions(cx, task, needs, dirs, "after") {
                self.errors.push((
                    Cause::PreconditionLost,
                    format!(
                        "the precondition of {provider} held before the batch and not after it: {how}"
                    ),
                ));
            }
            for provider in &needs.providers {
                let Some(check) = &provider.clean else {
                    continue;
                };
                let place = format!(
                    "{}/{}/clean",
                    Evidence::task_dir(&task.id),
                    Evidence::provider_dir(&provider.name)
                );
                let run = run_check(cx, check, None, dirs, &place, false);
                if !run.held {
                    self.errors.push((
                        Cause::TeardownFailed,
                        format!(
                            "{} left something behind: its clean check {}",
                            provider.name,
                            ended(&run)
                        ),
                    ));
                }
                if let Some(report) = self.provider(&provider.name) {
                    report.clean = Some(run);
                }
            }
        }
        if self.claims_memory && ran.result.cause == Some(Cause::Killed) {
            cx.providers.memory_killed.store(true, Ordering::SeqCst);
        }
        self.release();
        if let Some((cause, detail)) = self.errors.first()
            && ran.result.status != TaskStatus::Error
        {
            let mut result = TaskResult::new(std::mem::take(&mut ran.result.excerpt))
                .fail(cause.clone(), detail.clone());
            result.findings = std::mem::take(&mut ran.result.findings);
            result.all_findings = std::mem::take(&mut ran.result.all_findings);
            result.tests = std::mem::take(&mut ran.result.tests);
            result.captures = std::mem::take(&mut ran.result.captures);
            result.partial = ran.result.partial;
            result.failure = ran.result.failure;
            ran.result = result;
        }
    }
}

/// The run's one probe of a provider: run by the first task that asks,
/// answered from memory for every later one.
fn probe(cx: &Cx<'_>, provider: &Provider, check: &Check, dirs: &TaskDirs) -> CheckRun {
    let mut probes = cx
        .providers
        .probes
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(run) = probes.get(&provider.name) {
        return run.clone();
    }
    let place = format!("{}/probe", Evidence::provider_dir(&provider.name));
    let run = run_check(cx, check, None, dirs, &place, true);
    probes.insert(provider.name.clone(), run.clone());
    run
}

/// Asks the host for everything the task needs before it starts. What
/// comes back holds the task's locks until it is settled, and says why
/// the task may not start if it may not.
pub(crate) fn admit(cx: &Cx<'_>, task: &Task, dirs: &TaskDirs) -> Held {
    let mut held = ask(cx, task, dirs);
    // A check the run's interrupt ended says nothing of the host: the
    // task was not started, and that is all.
    if held.refusal.is_some() && crate::signals::interrupted() {
        held.refusal = Some(TaskResult::new(String::new()).fail(
            Cause::Interrupted,
            "not started: the run was interrupted".to_owned(),
        ));
    }
    held
}

fn ask(cx: &Cx<'_>, task: &Task, dirs: &TaskDirs) -> Held {
    let mut held = Held::default();
    let claims = memory(cx, task);
    let empty = Needs::default();
    let needs = task.batch.as_ref().map_or(&empty, |batch| &batch.needs);
    if needs.is_empty() && claims.is_empty() {
        return held;
    }
    held.claims_memory = !claims.is_empty();
    if let Some(why) = &needs.impossible {
        held.refusal =
            Some(TaskResult::new(String::new()).fail(Cause::PartitionImpossible, why.clone()));
        return held;
    }
    // The scheduler held the rest of the run back for it before it
    // was started: an exclusive claim is held already.
    for by in &needs.exclusive_by {
        held.report.claims.push(ClaimReport {
            kind: "exclusive",
            value: String::new(),
            scope: None,
            count: None,
            by: by.clone(),
            checked: true,
            available: None,
            holder: None,
        });
    }
    if !held.providers(cx, needs, dirs) || !held.locks(cx, task, needs) {
        return held;
    }
    if let Some((provider, how)) = held.preconditions(cx, task, needs, dirs, "before") {
        held.refuse(
            SkipReason::ProviderUnavailable,
            &format!("{provider}: its precondition does not hold: {how}"),
        );
        return held;
    }
    // The host is read last: what is available is what it has when the
    // task is about to start.
    let watched = needs
        .providers
        .iter()
        .any(|provider| provider.precondition.is_some());
    if watched || !claims.is_empty() {
        let (host, unreadable) = host(cx);
        held.report.host = Some(host);
        if !claims.is_empty() {
            held.memory(cx, &claims, unreadable.as_deref());
        }
    }
    held
}
