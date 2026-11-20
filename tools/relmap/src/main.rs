use std::process::ExitCode;

fn main() -> ExitCode {
    // First, before any other thread exists: every thread started
    // afterwards leaves an interrupt to the run that is under way.
    relmap::install_signals();
    relmap::run_args(std::env::args_os()).into()
}
