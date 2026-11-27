//! What a verb prints to stdout: [`outln!`] and [`out!`] drop the rest
//! once the reader has gone (`relmap list cases | head`), where
//! `println!` panics, and say any other failure to write on stderr.

use std::fmt;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether stdout has stopped taking output.
static CLOSED: AtomicBool = AtomicBool::new(false);

/// Prints to stdout, as `print!` does, without panicking.
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::out::write(::std::format_args!($($arg)*), false)
    };
}

/// Prints a line to stdout, as `println!` does, without panicking.
macro_rules! outln {
    () => {
        $crate::out::write(::std::format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::out::write(::std::format_args!($($arg)*), true)
    };
}

/// Writes `args`, and a line break after them where `line`, to stdout,
/// unless it has stopped taking output.
pub(crate) fn write(args: fmt::Arguments<'_>, line: bool) {
    if CLOSED.load(Ordering::Relaxed) {
        return;
    }
    let mut stdout = io::stdout().lock();
    let written = stdout.write_fmt(args).and_then(|()| {
        if line {
            stdout.write_all(b"\n")
        } else {
            Ok(())
        }
    });
    if let Err(error) = written {
        closed(&error);
    }
}

/// Stops the output after `error`; one that is not the reader going
/// away is said.
fn closed(error: &io::Error) {
    if !CLOSED.swap(true, Ordering::Relaxed) && error.kind() != io::ErrorKind::BrokenPipe {
        eprintln!("relmap: cannot write to stdout: {error}");
    }
}
