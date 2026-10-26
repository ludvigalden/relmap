use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    relmap::run(relmap::Cli::parse()).into()
}
