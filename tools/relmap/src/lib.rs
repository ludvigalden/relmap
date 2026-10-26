//! relmap: release and rebuild decisions from declared maps and
//! changelogs. relmap reads declared files only: it never invokes git,
//! never builds, and never publishes.

mod affected;
mod classify;
mod fingerprint;
mod identity;
mod library;
mod list;
mod paths;
mod reach;
mod version;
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
    /// List what the map model holds
    #[command(subcommand)]
    List(ListCommand),
    /// Show where each named path sits in the map: its class, part,
    /// components, workspaces, and inputs; every file when none is named
    Classify(ClassifyArgs),
    /// Show the public identifiers of each component and part: the one
    /// in effect, where it comes from, and what each kind reads, by
    /// dimension; every component and part when none is named
    Identity(IdentityArgs),
    /// Show where a change to each named path goes: every unit the walk
    /// over the dependency graph reaches, with its effective impact, its
    /// line, and the path that brought it, and every edge it stopped at
    Reach(ReachArgs),
    /// Show what one change means for every unit (release or rebuild,
    /// impact, bump, and why), each line's verdict, the release set, and
    /// the stale artifacts; a declared change by id, or a hypothetical
    /// one by the paths it touches
    Affected(AffectedArgs),
    /// Show a component's buildprint: a hash over the declared changes
    /// that reach it, the edges its build reads through, and its
    /// identifiers, which an undeclared edit never moves
    Fingerprint(FingerprintArgs),
    /// Inspect the schemas and profile library built into this binary
    #[command(subcommand)]
    Library(LibraryCommand),
}

#[derive(Debug, Subcommand)]
enum ListCommand {
    /// Every part, with each component that contains it
    Parts(RootArgs),
    /// Every component, with the kinds placed at it
    Components(RootArgs),
    /// Every built-in profile, and why it is in effect
    Profiles(RootArgs),
    /// Every unit selector the map writes, with the components it picks
    Selectors(RootArgs),
    /// Every dependency edge, with its kind and each source stating it
    Edges(RootArgs),
}

#[derive(Debug, clap::Args)]
struct ReachArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// The impact the change has where it is made
    #[arg(long, value_name = "IMPACT", default_value = "public")]
    impact: String,
    /// Write one JSON document instead of one line per entry
    #[arg(long)]
    json: bool,
    /// Files, components, or inputs (`input:<name>`) the change touches
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct AffectedArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// A path the hypothetical change touches; repeat for several
    #[arg(long = "path", value_name = "PATH", conflicts_with = "change")]
    paths: Vec<String>,
    /// The change's impact (default: the declared change's, else the
    /// configuration's default)
    #[arg(long, value_name = "IMPACT")]
    impact: Option<String>,
    /// The change's category (default: the declared change's, else the
    /// configuration's default)
    #[arg(long, value_name = "CATEGORY")]
    category: Option<String>,
    /// A change declared under changelog/changes/, by id
    #[arg(value_name = "CHANGE", required_unless_present = "paths")]
    change: Option<String>,
}

#[derive(Debug, clap::Args)]
struct FingerprintArgs {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line
    #[arg(long)]
    json: bool,
    /// The component, by path
    #[arg(value_name = "COMPONENT")]
    component: String,
}

#[derive(Debug, clap::Args)]
struct ClassifyArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Paths relative to the root
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, clap::Args)]
struct IdentityArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Write one JSON document instead of one line per entry
    #[arg(long)]
    json: bool,
    /// Component or part paths, as `relmap list` prints them
    #[arg(value_name = "PATH")]
    paths: Vec<String>,
}

#[derive(Debug, Subcommand)]
enum LibraryCommand {
    /// Compare the built-in library with a directory holding its source
    /// (the profiles/ and schemas/ trees); any difference fails
    Check {
        /// The directory to compare with
        #[arg(value_name = "DIR")]
        dir: PathBuf,
    },
}

#[derive(Debug, clap::Args)]
struct RootArgs {
    /// The repository root holding map/ (default: the current directory)
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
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
        Command::List(ListCommand::Parts(args)) => list::parts(args.root),
        Command::List(ListCommand::Components(args)) => list::components(args.root),
        Command::List(ListCommand::Profiles(args)) => list::profiles(args.root),
        Command::List(ListCommand::Selectors(args)) => list::selectors(args.root),
        Command::List(ListCommand::Edges(args)) => list::edges(args.root),
        Command::Reach(args) => reach::run(args.root, &args.impact, args.json, &args.paths),
        Command::Affected(args) => affected::run(affected::Args {
            root: args.root,
            change: args.change,
            paths: args.paths,
            impact: args.impact,
            category: args.category,
        }),
        Command::Fingerprint(args) => fingerprint::run(args.root, &args.component, args.json),
        Command::Classify(args) => classify::run(args.root, &args.paths),
        Command::Identity(args) => identity::run(args.root, args.json, &args.paths),
        Command::Library(LibraryCommand::Check { dir }) => library::check(&dir),
    }
}
