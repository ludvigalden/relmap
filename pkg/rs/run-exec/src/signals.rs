//! SIGINT, SIGTERM and SIGHUP, taken on one waiting thread: in a run a
//! signal raises a polled flag, a second kills. Call [`install`] first in
//! `main`. Holds the crate's only `unsafe`.

use std::sync::Once;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

static INSTALL: Once = Once::new();
static RECEIVED: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicI32 = AtomicI32::new(0);
static ACTIVE: AtomicU32 = AtomicU32::new(0);

#[cfg(unix)]
mod sys {
    const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

    fn set() -> libc::sigset_t {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: `sigemptyset` initialises the set it is given, and
        // `sigaddset` is called on that initialised set with valid
        // signal numbers.
        unsafe {
            libc::sigemptyset(set.as_mut_ptr());
            for signal in SIGNALS {
                libc::sigaddset(set.as_mut_ptr(), signal);
            }
            set.assume_init()
        }
    }

    /// Blocks the signals in the calling thread.
    pub(super) fn block() {
        let set = set();
        // SAFETY: the set is initialised and outlives the call; the old
        // mask is not asked for.
        unsafe {
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
    }

    /// Empties the signal mask of the calling thread.
    pub(super) fn unblock() {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: `sigemptyset` initialises the set, which outlives the
        // call that installs it; the old mask is not asked for.
        unsafe {
            libc::sigemptyset(set.as_mut_ptr());
            libc::pthread_sigmask(libc::SIG_SETMASK, set.as_ptr(), std::ptr::null_mut());
        }
    }

    /// Has the child `command` starts begin with an empty signal mask.
    pub(super) fn clear_in_child(command: &mut std::process::Command) {
        use std::os::unix::process::CommandExt as _;
        // SAFETY: the closure runs in the child between fork and exec
        // and only calls `sigemptyset` and `pthread_sigmask`, both
        // async-signal-safe, on a value it owns.
        unsafe {
            command.pre_exec(|| {
                unblock();
                Ok(())
            });
        }
    }

    /// Has the child `command` starts give up its controlling terminal.
    pub(super) fn leave_terminal_in_child(command: &mut std::process::Command) {
        use std::os::unix::process::CommandExt as _;
        // SAFETY: the closure runs in the child between fork and exec
        // and only calls `open`, `ioctl` and `close`, system calls on a
        // static path and a descriptor it owns; a failure is no error,
        // since a process without a terminal has none to leave.
        unsafe {
            command.pre_exec(|| {
                let terminal = libc::open(c"/dev/tty".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
                if terminal >= 0 {
                    libc::ioctl(terminal, libc::TIOCNOTTY as _);
                    libc::close(terminal);
                }
                Ok(())
            });
        }
    }

    /// Blocks SIGTTOU in the calling thread.
    pub(super) fn block_ttou() {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: `sigemptyset` initialises the set and `sigaddset` adds
        // a valid signal number to it; the set outlives the call that
        // blocks it, and the old mask is not asked for.
        unsafe {
            libc::sigemptyset(set.as_mut_ptr());
            libc::sigaddset(set.as_mut_ptr(), libc::SIGTTOU);
            libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        }
    }

    /// Waits for one of the signals; they must be blocked.
    pub(super) fn wait() -> i32 {
        let set = set();
        let mut signal: libc::c_int = 0;
        // SAFETY: both pointers are to live, initialised values.
        let code = unsafe { libc::sigwait(&set, &mut signal) };
        if code == 0 { signal } else { 0 }
    }
}

#[cfg(not(unix))]
mod sys {
    pub(super) fn block() {}

    pub(super) fn block_ttou() {}

    pub(super) fn clear_in_child(_command: &mut std::process::Command) {}

    pub(super) fn leave_terminal_in_child(_command: &mut std::process::Command) {}

    pub(super) fn wait() -> i32 {
        loop {
            std::thread::park();
        }
    }
}

/// Has the child `command` starts take signals as if this process had
/// never blocked any.
pub fn clear_in_child(command: &mut std::process::Command) {
    sys::clear_in_child(command);
}

/// Has the child `command` starts give up its terminal: one that asks
/// it for a password fails, where it would be stopped unseen.
pub fn leave_terminal_in_child(command: &mut std::process::Command) {
    sys::leave_terminal_in_child(command);
}

/// What each command of the tool store starts with: signals as above,
/// and no terminal.
fn store_child(command: &mut std::process::Command) {
    sys::clear_in_child(command);
    sys::leave_terminal_in_child(command);
}

/// Lets the calling thread give its terminal to a child and take it
/// back without being stopped (SIGTTOU blocked in this thread only).
pub fn hold_terminal_stops() {
    sys::block_ttou();
}

/// Starts receiving the signals. Idempotent.
pub fn install() {
    INSTALL.call_once(|| {
        sys::block();
        tool_store::prepare_children(store_child);
        tool_store::stop_when(interrupted);
        let spawned = std::thread::Builder::new()
            .name("signals".to_string())
            .spawn(|| {
                loop {
                    let signal = sys::wait();
                    if signal == 0 {
                        continue;
                    }
                    LAST.store(signal, Ordering::SeqCst);
                    RECEIVED.fetch_add(1, Ordering::SeqCst);
                    if ACTIVE.load(Ordering::SeqCst) == 0 {
                        std::process::exit(128 + signal);
                    }
                }
            });
        // Without the thread the signals stay blocked and are never
        // taken; that is the caller's to know.
        if spawned.is_err() {
            eprintln!("signals: cannot start the signal thread");
        }
    });
}

/// How many signals arrived since the process started.
pub fn received() -> u32 {
    RECEIVED.load(Ordering::SeqCst)
}

/// Whether the run was asked to stop.
pub fn interrupted() -> bool {
    received() > 0
}

/// Whether it was asked twice: end children without grace.
pub fn urgent() -> bool {
    received() > 1
}

/// The last signal received, or 0.
pub fn last() -> i32 {
    LAST.load(Ordering::SeqCst)
}

/// Held while a run is active: signals raise the flag instead of ending
/// the process.
pub struct Active(());

impl Active {
    pub fn enter() -> Active {
        ACTIVE.fetch_add(1, Ordering::SeqCst);
        Active(())
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Does `work` outside a run. A signal that arrives meanwhile ends what
/// `work` waits for (an installer), and then the process, as one does
/// anywhere else outside a run.
pub fn ending<T>(work: impl FnOnce() -> T) -> T {
    let active = Active::enter();
    let done = work();
    drop(active);
    if interrupted() {
        std::process::exit(128 + last());
    }
    done
}
