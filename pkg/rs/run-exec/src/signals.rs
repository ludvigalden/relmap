//! SIGINT, SIGTERM and SIGHUP, received on an ordinary thread.
//!
//! [`install`] blocks the three signals in the calling thread and starts
//! a thread that waits for them. Threads started afterwards inherit the
//! blocked mask, so the waiting thread is the only place a signal is
//! ever taken: no handler runs, and nothing here is constrained to
//! async-signal-safe code. Call it first thing in `main`, before any
//! other thread exists; a thread that already runs keeps its old mask
//! and may still be ended by a signal.
//!
//! Child processes do not inherit the mask: the standard library resets
//! it when it spawns.
//!
//! While a run is active ([`Active`]) a signal only raises a flag the
//! engine polls: it stops starting tasks, ends its children, cleans up
//! and reports. A second signal makes the engine kill at once. With no
//! run active a signal ends the process, as it would have unhandled.
//!
//! This module holds the crate's only `unsafe`: the three calls that
//! build a signal set, block it and wait for it have no safe spelling in
//! the standard library or in `rustix`.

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

    pub(super) fn wait() -> i32 {
        loop {
            std::thread::park();
        }
    }
}

/// Starts receiving the signals. Idempotent.
pub fn install() {
    INSTALL.call_once(|| {
        sys::block();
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
