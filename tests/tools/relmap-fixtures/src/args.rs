//! Command-line arguments. The harness takes no third-party parser: the
//! surface is a handful of flags and group names.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const HELP: &str = "\
relmap-fixtures: run the relmap fixture cases

Usage: relmap-fixtures [OPTIONS] [GROUP[/CASE[/CHECK]]...]

Runs every case of the case files, or of the named groups, each case in
its own scratch directory, and prints a line per case, one per group
and a summary. A group is a case file's stem; GROUP/CASE names one case
of it (a table row's case is GROUP/TABLE/ROW) and GROUP/CASE/CHECK one
check of a scenario. The committed tree is only read. Cases of kind
relmap and kdlith run the named binary; cases of kind program run a
program found on the case's PATH; cases of kind history materialise the
fixture's commit history as a scratch git repository and check it.

Options:
  --repo DIR       the relmap checkout (default: the current directory)
  --cases DIR      the case files, one per group (default:
                   <repo>/tests/fixtures/cases), read under the schema
                   <repo>/pkg/kdl/schemas/cases/root.kdl
  --only GLOB      run only the cases of the selected groups whose name,
                   or CASE/CHECK for a scenario's check, GLOB matches
                   (`*` stands for any run of characters)
  --relmap FILE    the relmap binary, required by relmap cases
  --kdlith FILE    the kdlith binary, required by kdlith cases
  --stub FILE      the stub tool binary: every relmap case finds it on
                   its PATH as `stub`, with relmap itself as `relmap`
  --git FILE       the git binary (default: git on PATH)
  --scratch DIR    where the per-run scratch root is created
                   (default: the system temporary directory)
  --keep           keep the scratch root and print its path
  --bless          write what a run printed to the file a `records`
                   expectation names, instead of comparing; a case
                   that fails another of its expectations fails, and
                   its file is left as it was
  --list           print the selected groups and exit
  --names          with --list: print every selected case, and every
                   check of a scenario, as GROUP/CASE[/CHECK]
  --format FORMAT  with --list: `relmap-cases` prints the selection as
                   relmap's case-discovery records (protocol 1): each
                   group with the file that defines it and the
                   fixtures, layers and config homes its cases read
  --records FILE   also write the run as relmap's case records
                   (protocol 1) to FILE, one JSON object per line, as
                   each group ends: `passed`, `failed`, or `errored`
                   with the reason `setup` when no case of it could be
                   composed, each case and check as a part of it

Exit status: 0 every case passed; 1 a case failed; 2 the run could not
start (usage, a missing binary or git, an unreadable case file or
fixture, or an empty selection).
";

pub(crate) enum Parsed {
    Run(Box<Options>),
    Help,
}

#[derive(Debug, Default)]
pub(crate) struct Options {
    pub(crate) repo: PathBuf,
    pub(crate) cases: Option<PathBuf>,
    /// `--only GLOB`: the cases of the selected groups that run.
    pub(crate) only: Option<String>,
    pub(crate) relmap: Option<PathBuf>,
    pub(crate) kdlith: Option<PathBuf>,
    pub(crate) stub: Option<PathBuf>,
    pub(crate) git: PathBuf,
    pub(crate) scratch: Option<PathBuf>,
    pub(crate) keep: bool,
    pub(crate) bless: bool,
    pub(crate) list: bool,
    /// `--names`: list cases, not groups.
    pub(crate) names: bool,
    /// `--format relmap-cases`: the listing as discovery records.
    pub(crate) structured: bool,
    /// `--records FILE`: where the run's case records are written.
    pub(crate) records: Option<PathBuf>,
    /// The groups, cases and checks named on the command line.
    pub(crate) selected: Vec<String>,
}

impl Options {
    pub(crate) fn fixtures(&self) -> PathBuf {
        self.repo.join("tests").join("fixtures")
    }

    pub(crate) fn library(&self) -> PathBuf {
        self.repo.join("pkg").join("kdl")
    }

    pub(crate) fn cases(&self) -> PathBuf {
        self.cases
            .clone()
            .unwrap_or_else(|| self.fixtures().join("cases"))
    }

    /// The schema the case files are read under: the checkout's own.
    pub(crate) fn schema(&self) -> PathBuf {
        self.library()
            .join("schemas")
            .join("cases")
            .join("root.kdl")
    }
}

pub(crate) fn parse(argv: Vec<OsString>) -> Result<Parsed, String> {
    let mut options = Options {
        repo: PathBuf::from("."),
        git: PathBuf::from("git"),
        ..Options::default()
    };
    let mut argv = argv.into_iter();
    while let Some(arg) = argv.next() {
        let text = arg
            .to_str()
            .ok_or_else(|| format!("argument {arg:?} is not UTF-8"))?
            .to_owned();
        let mut value = |flag: &str| {
            argv.next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match text.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--repo" => options.repo = value("--repo")?,
            "--cases" => options.cases = Some(absolute(value("--cases")?)?),
            "--only" => {
                let glob = value("--only")?.to_string_lossy().into_owned();
                if glob.is_empty() {
                    return Err("--only needs a pattern".to_owned());
                }
                options.only = Some(glob);
            }
            "--relmap" => options.relmap = Some(absolute(value("--relmap")?)?),
            "--kdlith" => options.kdlith = Some(absolute(value("--kdlith")?)?),
            "--stub" => options.stub = Some(absolute(value("--stub")?)?),
            "--git" => options.git = value("--git")?,
            "--scratch" => options.scratch = Some(absolute(value("--scratch")?)?),
            "--keep" => options.keep = true,
            "--bless" => options.bless = true,
            "--list" => options.list = true,
            "--names" => options.names = true,
            "--format" => match argv.next().as_ref().and_then(|value| value.to_str()) {
                Some("relmap-cases") => options.structured = true,
                Some(other) => {
                    return Err(format!(
                        "--format {other} is not a format: relmap-cases is the one there is"
                    ));
                }
                None => return Err("--format needs a value".to_owned()),
            },
            "--records" => options.records = Some(absolute(value("--records")?)?),
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => options.selected.push(text),
        }
    }
    if options.structured && !options.list {
        return Err("--format goes with --list".to_owned());
    }
    if options.names && (!options.list || options.structured) {
        return Err("--names goes with --list, and not with --format".to_owned());
    }
    options.repo = absolute(options.repo)?;
    Ok(Parsed::Run(Box::new(options)))
}

/// Children run in scratch directories, so every path handed to them is
/// made absolute against the harness's own working directory first.
fn absolute(path: PathBuf) -> Result<PathBuf, String> {
    std::path::absolute(&path)
        .map_err(|error| format!("cannot resolve {}: {error}", path.display()))
}
