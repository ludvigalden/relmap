//! relmap: release and rebuild decisions from declared maps and
//! changelogs. relmap reads declared files only: it never invokes git,
//! never builds, and never publishes.

mod paths;
mod vet;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use vet::Family;

/// The process exit strata: `0` clean, `1` findings or a load failure,
/// `2` a usage error (clap's own, or an argument naming no usable path).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Clean,
    Findings,
    Usage,
}

impl From<Exit> for std::process::ExitCode {
    fn from(exit: Exit) -> Self {
        match exit {
            Exit::Clean => Self::SUCCESS,
            Exit::Findings => Self::from(1),
            Exit::Usage => Self::from(2),
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "relmap",
    version,
    about = "Release and rebuild decisions from declared maps and changelogs"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a declaration family against its schema
    #[command(subcommand)]
    Vet(VetCommand),
}

#[derive(Debug, Subcommand)]
enum VetCommand {
    /// Validate every document under map/
    Map(VetArgs),
    /// Validate every document under changelog/; named files are checked
    /// as part of the whole set, so link and duplicate checks always run
    Changelog(VetArgs),
}

#[derive(Debug, clap::Args)]
struct VetArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Documents of the family to name; the whole family is still read
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,
}

/// Run a parsed command line.
pub fn run(cli: Cli) -> Exit {
    match cli.command {
        Command::Vet(VetCommand::Map(args)) => vet::run(Family::Map, args.root, &args.files),
        Command::Vet(VetCommand::Changelog(args)) => {
            vet::run(Family::Changelog, args.root, &args.files)
        }
    }
}
