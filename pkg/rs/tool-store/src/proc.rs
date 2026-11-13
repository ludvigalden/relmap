//! Running a sub-process to completion with its output captured.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

/// What a finished (or killed) sub-process left.
pub(crate) struct Captured {
    /// The exit code; `None` when a signal ended it or it timed out.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) timed_out: bool,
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

    pub(crate) fn status(&self) -> String {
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

/// Runs `command`, capturing stdout and stderr. The caller sets stdin.
/// After `timeout` the process is killed.
pub(crate) fn run(mut command: Command, timeout: Option<Duration>) -> io::Result<Captured> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    prepared(&mut command);
    let mut child = command.spawn()?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let out_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = out.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let err_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = err.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let mut timed_out = false;
    let status = match timeout {
        None => child.wait()?,
        Some(limit) => {
            let started = Instant::now();
            let mut pause = Duration::from_micros(500);
            loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if started.elapsed() >= limit {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait()?;
                }
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(20));
            }
        }
    };
    Ok(Captured {
        code: if timed_out { None } else { status.code() },
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
        timed_out,
    })
}
