//! Command-line arguments. The harness takes no third-party parser: the
//! surface is a handful of flags and case names.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const HELP: &str = "\
relmap-fixtures: run the relmap fixture cases

Usage: relmap-fixtures [OPTIONS] [CASE...]

Runs every case of the manifest, or the named ones, each in its own
scratch directory, and prints one line per case and a summary. The
committed tree is only read. Cases of kind relmap and kdlith run the
named binary; cases of kind program run a program found on the case's
PATH; cases of kind history materialise the fixture's commit history
as a scratch git repository and check it.

Options:
  --repo DIR       the relmap checkout (default: the current directory)
  --manifest FILE  the case manifest (default: <repo>/tests/fixtures/cases.txt)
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
  --list           print the selected case names and exit
  --format FORMAT  with --list: `relmap-cases` prints the selection as
                   relmap's case-discovery records (protocol 1): each
                   case with the line that defines it and the fixture,
                   layer and config home it reads
  --records FILE   also write the run as relmap's case records
                   (protocol 1) to FILE, one JSON object per line, as
                   each case ends: `passed`, `failed`, or `errored`
                   with the reason `setup` when the case could not be
                   composed or one of its steps failed
  -h, --help       print this help

Exit status: 0 every case passed; 1 a case failed; 2 the run could not
start (usage, a missing binary or git, an unreadable manifest or
fixture, or an empty selection).
";

pub(crate) enum Parsed {
    Run(Box<Options>),
    Help,
}

#[derive(Debug, Default)]
pub(crate) struct Options {
    pub(crate) repo: PathBuf,
    pub(crate) manifest: Option<PathBuf>,
    pub(crate) relmap: Option<PathBuf>,
    pub(crate) kdlith: Option<PathBuf>,
    pub(crate) stub: Option<PathBuf>,
    pub(crate) git: PathBuf,
    pub(crate) scratch: Option<PathBuf>,
    pub(crate) keep: bool,
    pub(crate) bless: bool,
    pub(crate) list: bool,
    /// `--format relmap-cases`: the listing as discovery records.
    pub(crate) structured: bool,
    /// `--records FILE`: where the run's case records are written.
    pub(crate) records: Option<PathBuf>,
    pub(crate) cases: Vec<String>,
}

impl Options {
    pub(crate) fn fixtures(&self) -> PathBuf {
        self.repo.join("tests").join("fixtures")
    }

    pub(crate) fn library(&self) -> PathBuf {
        self.repo.join("pkg").join("kdl")
    }

    pub(crate) fn manifest(&self) -> PathBuf {
        self.manifest
            .clone()
            .unwrap_or_else(|| self.fixtures().join("cases.txt"))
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
            "--manifest" => options.manifest = Some(absolute(value("--manifest")?)?),
            "--relmap" => options.relmap = Some(absolute(value("--relmap")?)?),
            "--kdlith" => options.kdlith = Some(absolute(value("--kdlith")?)?),
            "--stub" => options.stub = Some(absolute(value("--stub")?)?),
            "--git" => options.git = value("--git")?,
            "--scratch" => options.scratch = Some(absolute(value("--scratch")?)?),
            "--keep" => options.keep = true,
            "--bless" => options.bless = true,
            "--list" => options.list = true,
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
            _ => options.cases.push(text),
        }
    }
    if options.structured && !options.list {
        return Err("--format goes with --list".to_owned());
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
