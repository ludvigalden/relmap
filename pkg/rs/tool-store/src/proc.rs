//! Runs a sub-process to completion with bounded captured output, in its
//! own process group under a time limit; at the limit the whole group is
//! ended, so no background child outlives it.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process};

/// The time limits of the store's sub-processes, by what they do.
pub(crate) mod limit {
    use std::time::Duration;

    /// A version probe, a fact probe, a host query.
    pub(crate) const PROBE: Duration = Duration::from_secs(60);
    /// Listing a tool's versions.
    pub(crate) const LIST: Duration = Duration::from_secs(120);
    /// Asking what is newest where something else can stand for it: a
    /// network that says nothing must not hold up a tool that is there.
    pub(crate) const LOOKUP: Duration = Duration::from_secs(15);
    /// One download.
    pub(crate) const FETCH: Duration = Duration::from_secs(30 * 60);
    /// Checking a signature.
    pub(crate) const VERIFY: Duration = Duration::from_secs(5 * 60);
    /// Unpacking one archive.
    pub(crate) const UNPACK: Duration = Duration::from_secs(20 * 60);
    /// One `run` step of a recipe: a build may take long.
    pub(crate) const STEP: Duration = Duration::from_secs(2 * 60 * 60);
}

/// The bytes of one stream kept from its start; what follows is
/// dropped but for its last [`TAIL`] bytes.
const HEAD: usize = 32 << 20;
const TAIL: usize = 64 << 10;

/// How long the group gets between the request to end and the kill.
const GRACE: Duration = Duration::from_secs(2);

/// How long output is still read once the group was killed.
const LINGER: Duration = Duration::from_secs(2);

/// What a finished (or killed) sub-process left.
pub(crate) struct Captured {
    /// The exit code; `None` when a signal ended it or it timed out.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) timed_out: bool,
    /// The embedding program was told to stop, and the group was ended.
    pub(crate) interrupted: bool,
}

impl Captured {
    pub(crate) fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// The end of what the process said, stderr preferred.
    pub(crate) fn tail(&self, limit: usize) -> String {
        let text = if self.stderr.iter().any(|b| !b.is_ascii_whitespace()) {
            &self.stderr
        } else {
            &self.stdout
        };
        let text = String::from_utf8_lossy(text);
        let text = text.trim();
        let mut start = text.len().saturating_sub(limit);
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text[start..].to_owned()
    }

    /// What the process said, on one line, for a cause: the lines of its
    /// error stream (else its output) up to a backtrace, the last of
    /// them that fit in `limit` bytes, joined with `; `.
    pub(crate) fn gist(&self, limit: usize) -> String {
        let text = if self.stderr.iter().any(|b| !b.is_ascii_whitespace()) {
            &self.stderr
        } else {
            &self.stdout
        };
        let text = String::from_utf8_lossy(text);
        let mut lines: Vec<&str> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with("stack backtrace:")
                || line.starts_with("note: run with `RUST_BACKTRACE")
                || line.starts_with("note: Some details are omitted")
            {
                break;
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        let mut kept: Vec<&str> = Vec::new();
        let mut used = 0;
        for line in lines.iter().rev() {
            let cost = line.len() + if kept.is_empty() { 0 } else { 2 };
            if used + cost > limit {
                break;
            }
            used += cost;
            kept.push(line);
        }
        if kept.is_empty()
            && let Some(last) = lines.last()
        {
            let mut end = limit.min(last.len());
            while !last.is_char_boundary(end) {
                end -= 1;
            }
            return format!("{} …", &last[..end]);
        }
        kept.reverse();
        kept.join("; ")
    }

    pub(crate) fn status(&self) -> String {
        if self.interrupted {
            return "interrupted".to_owned();
        }
        match (self.timed_out, self.code) {
            (true, _) => "timed out".to_owned(),
            (_, Some(code)) => format!("exit {code}"),
            _ => "killed by a signal".to_owned(),
        }
    }
}

/// What the embedding program does to every command before it is
/// spawned.
static PREPARE: OnceLock<fn(&mut Command)> = OnceLock::new();

/// Has `prepare` see every command the store spawns, before it starts:
/// a program that changes its own signal mask or the like undoes that
/// for the probes, fetchers and installers here. The first call stands.
pub fn prepare_children(prepare: fn(&mut Command)) {
    let _ = PREPARE.set(prepare);
}

/// Applies what [`prepare_children`] was given.
pub(crate) fn prepared(command: &mut Command) {
    if let Some(prepare) = PREPARE.get() {
        prepare(command);
    }
}

/// Whether the embedding program was told to stop.
static STOPPING: OnceLock<fn() -> bool> = OnceLock::new();

/// Has the store ask `stopping` while it waits for a sub-process or for
/// another installer: once it holds, the sub-process's group is ended
/// and the wait is given up. The first call stands.
pub fn stop_when(stopping: fn() -> bool) {
    let _ = STOPPING.set(stopping);
}

/// What [`stop_when`] was given says now; never, without one.
pub(crate) fn stopping() -> bool {
    STOPPING.get().is_some_and(|stopping| stopping())
}

/// Reads a stream to its end, keeping its head and its tail.
fn drain(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (done, read) = mpsc::channel();
    // Not scoped: a pipe a stray process keeps open must not hold the
    // caller past the linger.
    thread::spawn(move || {
        let mut head = Vec::new();
        let mut tail: Vec<u8> = Vec::new();
        let mut dropped = false;
        if let Some(mut pipe) = pipe {
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let bytes = &buffer[..count];
                        let room = HEAD.saturating_sub(head.len());
                        head.extend_from_slice(&bytes[..room.min(count)]);
                        if count > room {
                            dropped = true;
                            tail.extend_from_slice(&bytes[room.min(count)..]);
                            if tail.len() > TAIL {
                                tail.drain(..tail.len() - TAIL);
                            }
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        if dropped {
            head.extend_from_slice(b"\n[... output dropped ...]\n");
            head.extend_from_slice(&tail);
        }
        let _ = done.send(head);
    });
    read
}

/// Whether the group may still be signalled: until its leader is
/// reaped, always; after, only while no process holds its number, as
/// the kernel gives a live group's id to no one else.
fn ours(group: Pid, reaped: bool) -> bool {
    !reaped || test_kill_process(group).is_err()
}

/// Asks the group to end, gives it the grace period, then kills what is
/// left. Answers the leader's status.
fn end_group(child: &mut Child, group: Pid) -> Option<ExitStatus> {
    let _ = kill_process_group(group, Signal::TERM);
    let deadline = Instant::now() + GRACE;
    let mut status = None;
    while Instant::now() < deadline {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if status.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    if ours(group, status.is_some()) {
        let _ = kill_process_group(group, Signal::KILL);
    }
    status.or_else(|| child.wait().ok())
}

/// Runs `command`, capturing stdout and stderr. The caller sets stdin.
/// At `timeout`, or once the program is told to stop, the process's
/// group is ended.
pub(crate) fn run(command: Command, timeout: Duration) -> io::Result<Captured> {
    run_into(command, timeout, None)
}

/// [`run`], with stdout written to `stdout` instead of captured.
pub(crate) fn run_into(
    mut command: Command,
    timeout: Duration,
    stdout: Option<File>,
) -> io::Result<Captured> {
    match stdout {
        Some(file) => command.stdout(Stdio::from(file)),
        None => command.stdout(Stdio::piped()),
    };
    command.stderr(Stdio::piped()).process_group(0);
    prepared(&mut command);
    let started = Instant::now();
    let mut child = command.spawn()?;
    let group = Pid::from_child(&child);
    let readers = [drain(child.stdout.take()), drain(child.stderr.take())];
    let mut deadline = started + timeout;
    let mut timed_out = false;
    let mut interrupted = false;
    let mut pause = Duration::from_micros(500);
    let mut status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        interrupted = stopping();
        if interrupted {
            deadline = Instant::now() + GRACE;
        }
        if interrupted || Instant::now() >= deadline {
            timed_out = !interrupted;
            break end_group(&mut child, group);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    // The leader is gone; its output ends when the rest of its group
    // lets go of the pipes, which it may do until the deadline.
    let mut outputs = Vec::new();
    for reader in &readers {
        outputs.push(loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let slice = left.clamp(Duration::from_millis(1), Duration::from_millis(50));
            match reader.recv_timeout(slice) {
                Ok(bytes) => break Some(bytes),
                Err(_) if stopping() => {
                    interrupted = true;
                    break None;
                }
                Err(RecvTimeoutError::Timeout) if left > slice => {}
                Err(_) => break None,
            }
        });
    }
    if outputs.iter().any(Option::is_none) {
        // Something of the group outlived the leader past the deadline,
        // or past the request to stop.
        timed_out = !interrupted;
        if ours(group, true) {
            let _ = kill_process_group(group, Signal::KILL);
        }
        for (at, reader) in readers.iter().enumerate() {
            if outputs[at].is_none() {
                outputs[at] = reader.recv_timeout(LINGER).ok();
            }
        }
    }
    if status.is_none() {
        status = child.wait().ok();
    }
    let mut outputs = outputs.into_iter().map(Option::unwrap_or_default);
    Ok(Captured {
        code: if timed_out || interrupted {
            None
        } else {
            status.and_then(|status| status.code())
        },
        stdout: outputs.next().unwrap_or_default(),
        stderr: outputs.next().unwrap_or_default(),
        timed_out,
        interrupted,
    })
}
