//! One sub-process: spawned in its own process group with a constructed
//! environment, its two output streams drained concurrently into bounded
//! buffers that spill to files, ended at a time limit or on request.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use run_model::secret::{Redactor, Streaming};
use rustix::process::{
    Pid, Signal, kill_process_group, test_kill_process, test_kill_process_group,
};

use crate::signals;

/// A request to end one task early (a speculative task whose gate
/// failed).
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What to run.
pub struct Spec<'a> {
    /// The executable file.
    pub exe: &'a Path,
    /// The whole argv; `argv[0]` is what the process sees as its name.
    pub argv: &'a [String],
    pub cwd: &'a Path,
    /// The complete environment.
    pub env: &'a BTreeMap<String, String>,
    /// Bytes for standard input; absent: `/dev/null`.
    pub stdin: Option<Vec<u8>>,
    pub timeout: Option<Duration>,
    /// Where a stream that outgrows memory goes, and its file-name stem.
    pub spill_dir: &'a Path,
    pub spill_stem: &'a str,
    /// Where the output is also shown as it comes, and standard input
    /// is the caller's: a tool the user runs by hand.
    pub echo: Option<Echo>,
    /// The values replaced by `***` in both streams, before anything of
    /// them is shown or kept; a value split across two reads is found.
    pub redact: Option<&'a Redactor>,
    /// Whether the run's interrupt ends the process. A release that
    /// undoes what a source minted runs to its end, within its limit.
    pub interruptible: bool,
    /// Whether it keeps the caller's terminal, which a process in a
    /// group of its own may write to and is stopped for reading.
    pub terminal: bool,
}

/// Where a shown process's standard output goes; its standard error
/// goes to the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Echo {
    Stdout,
    Stderr,
}

/// The engine's tunables for a process.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub spill: usize,
    /// The most bytes of one stream read back for interpretation; what
    /// lies beyond is not read, and the output says so.
    pub read: usize,
    pub grace: Duration,
    pub linger: Duration,
}

/// Why a process was ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It ran past its time limit.
    Timeout,
    /// The run was interrupted.
    Interrupt,
    /// Its task was cancelled.
    Cancel,
}

/// What became of a process.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// `None`: ended by a signal.
    pub exit: Option<i32>,
    pub ended: Option<Ended>,
    /// The group had to be killed after the grace period.
    pub killed: bool,
    /// A stream outgrew memory and went through a file.
    pub spilled: bool,
    /// Something outside the group kept a pipe open; reading stopped.
    pub abandoned: bool,
    /// Output that is not all there: a stream over the read limit, or
    /// one whose spill file could not be written. Each entry says which
    /// and how much.
    pub truncated: Vec<String>,
    pub seconds: f64,
}

/// A stream's bytes: in memory up to a limit, then in a file.
struct Sink {
    /// Shown as it comes: a copy of the caller's stdout or stderr,
    /// written without the lock the caller's own printing holds.
    echo: Option<File>,
    /// What every byte passes through first.
    redact: Option<Streaming>,
    memory: Vec<u8>,
    file: Option<File>,
    path: PathBuf,
    limit: usize,
    /// The most bytes read back from the spill file.
    read: usize,
    /// Why bytes were dropped: no spill file could be written.
    failed: Option<String>,
    /// Bytes dropped for that reason.
    dropped: u64,
    /// Bytes in the spill file; it holds at most `read`, as no more is
    /// ever read back.
    written: u64,
    /// Bytes of the stream after the spill file held `read` of it.
    beyond: u64,
    name: &'static str,
}

impl Sink {
    fn push(&mut self, bytes: &[u8]) {
        match self.redact.as_mut().map(|redact| redact.feed(bytes)) {
            Some(redacted) => self.keep(&redacted),
            None => self.keep(bytes),
        }
    }

    /// Passes on what the redaction held back at the end of the stream.
    fn finish(&mut self) {
        if let Some(rest) = self.redact.as_mut().map(Streaming::finish) {
            self.keep(&rest);
        }
    }

    fn keep(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(echo) = &mut self.echo {
            let _ = echo.write_all(bytes);
        }
        if self.failed.is_some() {
            self.dropped += bytes.len() as u64;
            return;
        }
        if self.file.is_none() && self.memory.len() + bytes.len() > self.limit {
            match File::create(&self.path) {
                Ok(mut file) => {
                    let held = std::mem::take(&mut self.memory);
                    let kept = held.len().min(self.read);
                    if let Err(error) = file.write_all(&held[..kept]) {
                        // What was held and what came are both lost.
                        self.failed = Some(format!("its spill file could not be written: {error}"));
                        self.dropped += (held.len() + bytes.len()) as u64;
                        return;
                    }
                    self.written = kept as u64;
                    self.beyond = (held.len() - kept) as u64;
                    self.file = Some(file);
                }
                Err(error) => {
                    // Nowhere to spill: keep what fits and drop the rest
                    // rather than stop reading, and say so.
                    self.failed = Some(format!("no spill file could be made: {error}"));
                    self.dropped += bytes.len() as u64;
                    return;
                }
            }
        }
        match &mut self.file {
            Some(file) => {
                // No more than is read back is written: a stream that runs
                // on is counted, not stored.
                let room = (self.read as u64).saturating_sub(self.written);
                let kept = (bytes.len() as u64).min(room) as usize;
                if kept > 0 {
                    if let Err(error) = file.write_all(&bytes[..kept]) {
                        self.failed = Some(format!("its spill file could not be written: {error}"));
                        self.dropped += bytes.len() as u64;
                        return;
                    }
                    self.written += kept as u64;
                }
                self.beyond += (bytes.len() - kept) as u64;
            }
            None => self.memory.extend_from_slice(bytes),
        }
    }

    /// The stream, at most the read limit of it; whether it went through
    /// a file; and what is missing, if anything.
    fn take(&mut self) -> (Vec<u8>, bool, Option<String>) {
        self.finish();
        let mut missing = self
            .failed
            .take()
            .map(|why| format!("{}: {} byte(s) dropped, {why}", self.name, self.dropped));
        match self.file.take() {
            Some(mut file) => {
                let _ = file.flush();
                drop(file);
                let mut bytes = Vec::new();
                let size = self.written + self.beyond;
                match File::open(&self.path) {
                    Ok(file) => {
                        let _ = file.take(self.read as u64).read_to_end(&mut bytes);
                    }
                    Err(error) => {
                        missing.get_or_insert(format!(
                            "{}: its spill file could not be read back: {error}",
                            self.name
                        ));
                    }
                }
                if size > bytes.len() as u64 && missing.is_none() {
                    missing = Some(format!(
                        "{}: {} of {size} byte(s) read, the limit",
                        self.name,
                        bytes.len()
                    ));
                }
                (bytes, true, missing)
            }
            None => (std::mem::take(&mut self.memory), false, missing),
        }
    }
}

fn drain(mut pipe: impl Read + Send + 'static, sink: Arc<Mutex<Sink>>) -> Receiver<()> {
    let (done, finished) = mpsc::channel();
    // Not a scoped thread: a pipe some stray process keeps open must not
    // hold the run.
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => sink
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done.send(());
    });
    finished
}

/// Whether a process of the group still runs. A member that has ended
/// and only waits to be reaped by whoever inherited it does not count:
/// where that takes a while, the group would otherwise look alive for
/// the whole grace period.
fn group_exists(group: Pid) -> bool {
    if test_kill_process_group(group).is_err() {
        return false;
    }
    live_members(group).unwrap_or(true)
}

/// Reads the process table for a running member of the group; `None`
/// where there is no such table to read.
fn live_members(group: Pid) -> Option<bool> {
    let wanted = group.as_raw_nonzero().get().to_string();
    let mut any = false;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        if !name
            .to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            continue;
        }
        any = true;
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // `PID (NAME) STATE PPID PGRP …`; the name may hold anything.
        let Some((_, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        let mut fields = rest.split(' ');
        let (state, _parent, pgrp) = (fields.next(), fields.next(), fields.next());
        if pgrp == Some(wanted.as_str()) && !matches!(state, Some("Z" | "X")) {
            return Some(true);
        }
    }
    any.then_some(false)
}

/// Whether the group may still be signalled as the child's: always
/// before its leader is reaped, after only while no process owns the
/// group's id, since a process with it leads a new group.
fn ours(group: Pid, reaped: bool) -> bool {
    !reaped || test_kill_process(group).is_err()
}

/// Ends a process group: a request, a grace period, then a kill if the
/// group is still there. Answers the leader's status and whether the
/// kill was needed.
fn end_group(child: &mut Child, group: Pid, grace: Duration) -> (Option<ExitStatus>, bool) {
    let _ = kill_process_group(group, Signal::TERM);
    let deadline = Instant::now() + grace;
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if status.is_some() && !group_exists(group) {
            return (status, false);
        }
        if Instant::now() >= deadline || signals::urgent() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let killed = group_exists(group) && ours(group, status.is_some());
    if killed {
        let _ = kill_process_group(group, Signal::KILL);
    }
    if status.is_none() {
        status = child.wait().ok();
    }
    (status, killed)
}

/// Runs one process to its end on the terminal: it inherits relmap's
/// standard streams, nothing is captured, and its process group is the
/// terminal's foreground group while it runs, so the terminal's own
/// signals (^C, ^Z) reach it alone. SIGINT, SIGTERM and SIGHUP relmap
/// receives are passed on to its group. The terminal's foreground group
/// is put back when it ends. The time limit holds as for any task: at it
/// the group is asked to end, given `grace`, and killed; the run waits
/// for what the leader left in its group as well, within the limit.
pub fn run_interactive(spec: Spec<'_>, grace: Duration, cancel: &Cancel) -> io::Result<Output> {
    let started = Instant::now();
    let mut command = Command::new(spec.exe);
    if let Some(name) = spec.argv.first() {
        command.arg0(name);
    }
    command
        .args(spec.argv.iter().skip(1))
        .current_dir(spec.cwd)
        .env_clear()
        .envs(spec.env)
        // The directory it runs in, not the caller's: a tool that
        // trusts PWD where it names the same directory (Go does) would
        // otherwise see the paths relmap gives it under another name.
        .env("PWD", spec.cwd)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .process_group(0);
    signals::clear_in_child(&mut command);
    signals::hold_terminal_stops();
    let terminal = io::stdin();
    let own = rustix::termios::tcgetpgrp(&terminal).ok();
    let mut child = command.spawn()?;
    let group = Pid::from_child(&child);
    if own.is_some() {
        let _ = rustix::termios::tcsetpgrp(&terminal, group);
        // A read before the hand-over stopped it; it may go on now.
        let _ = kill_process_group(group, Signal::CONT);
    }
    let deadline = spec.timeout.map(|limit| started + limit);
    let mut passed = 0;
    let mut ended = None;
    let mut status: Option<ExitStatus> = None;
    let mut killed = false;
    // Until the leader ends, and then until the rest of its group has:
    // what the session started in the background is part of it, and is
    // ended with it at the limit.
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(done)) => status = Some(done),
                Ok(None) => {}
                Err(_) => break,
            }
        }
        if status.is_some() && !(group_exists(group) && ours(group, true)) {
            break;
        }
        let received = signals::received();
        if received > passed {
            passed = received;
            ended = Some(Ended::Interrupt);
            let signal = match signals::last() {
                libc::SIGINT => Signal::INT,
                libc::SIGHUP => Signal::HUP,
                _ => Signal::TERM,
            };
            if ours(group, status.is_some()) {
                let _ = kill_process_group(group, signal);
            }
        } else if cancel.is_set() && ended.is_none() {
            ended = Some(Ended::Cancel);
            if ours(group, status.is_some()) {
                let _ = kill_process_group(group, Signal::TERM);
            }
        } else if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            ended = Some(Ended::Timeout);
            let (done, kill) = if status.is_some() {
                // Only the leader's background is left: it gets the
                // request, the grace, then the kill.
                if ours(group, true) {
                    let _ = kill_process_group(group, Signal::TERM);
                }
                let until = Instant::now() + grace;
                while Instant::now() < until && group_exists(group) && ours(group, true) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let left = group_exists(group) && ours(group, true);
                if left {
                    let _ = kill_process_group(group, Signal::KILL);
                }
                (status, left)
            } else {
                end_group(&mut child, group, grace)
            };
            status = done;
            killed = kill;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(own) = own {
        let _ = rustix::termios::tcsetpgrp(&terminal, own);
    }
    Ok(Output {
        exit: status.and_then(|status| status.code()),
        ended,
        killed,
        seconds: started.elapsed().as_secs_f64(),
        ..Output::default()
    })
}

/// Runs one process to its end.
pub fn run(spec: Spec<'_>, limits: Limits, cancel: &Cancel) -> io::Result<Output> {
    let started = Instant::now();
    let mut command = Command::new(spec.exe);
    if let Some(name) = spec.argv.first() {
        command.arg0(name);
    }
    command
        .args(spec.argv.iter().skip(1))
        .current_dir(spec.cwd)
        .env_clear()
        .envs(spec.env)
        // The directory it runs in, not the caller's: a tool that
        // trusts PWD where it names the same directory (Go does) would
        // otherwise see the paths relmap gives it under another name.
        .env("PWD", spec.cwd)
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else if spec.echo.is_some() && !io::stdin().is_terminal() {
            // Piped input is the tool's; a terminal is not, since the
            // process runs in its own background group and would stop
            // on its first read. Interactive actions own the terminal
            // (`run_interactive`).
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    signals::clear_in_child(&mut command);
    if !spec.terminal {
        signals::leave_terminal_in_child(&mut command);
    }
    let mut child = command.spawn()?;
    let group = Pid::from_child(&child);

    let sink = |name: &'static str, echo: Option<Echo>| {
        let echo = echo.and_then(|echo| {
            match echo {
                Echo::Stdout => io::stdout().as_fd().try_clone_to_owned(),
                Echo::Stderr => io::stderr().as_fd().try_clone_to_owned(),
            }
            .ok()
            .map(File::from)
        });
        Arc::new(Mutex::new(Sink {
            echo,
            redact: spec.redact.map(Redactor::stream),
            memory: Vec::new(),
            file: None,
            path: spec.spill_dir.join(format!("{}.{name}", spec.spill_stem)),
            limit: limits.spill,
            read: limits.read,
            failed: None,
            dropped: 0,
            written: 0,
            beyond: 0,
            name,
        }))
    };
    let (out_sink, err_sink) = (
        sink("stdout", spec.echo),
        sink("stderr", spec.echo.map(|_| Echo::Stderr)),
    );
    let mut readers = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        readers.push(drain(pipe, Arc::clone(&out_sink)));
    }
    if let Some(pipe) = child.stderr.take() {
        readers.push(drain(pipe, Arc::clone(&err_sink)));
    }
    if let (Some(bytes), Some(mut pipe)) = (spec.stdin, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }

    let deadline = spec.timeout.map(|limit| started + limit);
    let mut pause = Duration::from_millis(1);
    let mut ended = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        ended = if spec.interruptible && signals::interrupted() {
            Some(Ended::Interrupt)
        } else if cancel.is_set() {
            Some(Ended::Cancel)
        } else if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            Some(Ended::Timeout)
        } else {
            None
        };
        if ended.is_some() {
            break None;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    let mut output = Output {
        ended,
        ..Output::default()
    };
    let status = if ended.is_some() {
        let (status, killed) = end_group(&mut child, group, limits.grace);
        output.killed = killed;
        status
    } else {
        status
    };
    output.exit = status.and_then(|status| status.code());

    // The leader is gone. Its output ends when every writer is; what
    // still holds a pipe after the linger is not waited for.
    let patience = Instant::now() + limits.linger;
    for reader in &readers {
        let left = patience.saturating_duration_since(Instant::now());
        if reader.recv_timeout(left).is_err() {
            output.abandoned = true;
        }
    }
    if output.abandoned && ended.is_some() && group_exists(group) && ours(group, true) {
        let _ = kill_process_group(group, Signal::KILL);
    }
    let (stdout, spilled_out, missing_out) = out_sink
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let (stderr, spilled_err, missing_err) = err_sink
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    output.stdout = stdout;
    output.stderr = stderr;
    output.truncated = missing_out.into_iter().chain(missing_err).collect();
    output.spilled = spilled_out || spilled_err;
    output.seconds = started.elapsed().as_secs_f64();
    Ok(output)
}

/// Asks the process group `child` leads to end, or with `kill` ends it
/// without appeal. For a child started with `process_group(0)` and not
/// yet reaped: once it is, the group's id may be another's.
pub fn signal_group(child: &Child, kill: bool) {
    let signal = if kill { Signal::KILL } else { Signal::TERM };
    let _ = kill_process_group(Pid::from_child(child), signal);
}
