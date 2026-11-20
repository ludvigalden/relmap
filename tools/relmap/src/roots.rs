//! Several roots in one invocation: `--root` repeated and `--roots
//! PATTERN`. One root, however it was named, runs in this process as
//! it always did. From two roots up each root is a child process, the
//! same executable with the same arguments and a single `--root`, whose
//! output is captured whole and written root by root, in root order.
//!
//! The decision is made on the raw arguments, before clap reads them:
//! a single-root command line reaches clap unchanged.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use clap::parser::ValueSource;
use clap::{Arg, ArgAction, CommandFactory, FromArgMatches};
use run_exec::signals;
use serde_json::{Map, Value};

use crate::{Cli, Exit};

/// The directory that makes a directory a root for a verb: what a
/// `--roots` pattern looks for in each directory it matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Marker {
    /// `map/`: the verb reads the map.
    Map,
    /// `changelog/`: the verb reads only the changelog.
    Changelog,
}

impl Marker {
    /// The directory's name.
    fn dir(self) -> &'static str {
        match self {
            Marker::Map => "map",
            Marker::Changelog => "changelog",
        }
    }
}

/// What the parent reads of a root's result beyond its exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// `install`: a run verb, and a root whose map declares no install
    /// action counts as clean.
    Install,
    /// A run verb: its summary record carries a state and a cause.
    Run,
    /// Any other verb: the exit status is all there is.
    Other,
}

/// What a verb's positional arguments are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Positional {
    /// Paths, read from the current directory: they belong to one
    /// repository and are refused with several roots.
    Paths,
    /// Names every root resolves for itself; passed to each.
    Names,
}

/// A verb that takes several roots.
struct Spec {
    /// The verb as the command line spells it.
    words: &'static [&'static str],
    /// What a pattern looks for.
    marker: Marker,
    class: Class,
    /// Whether roots run at once by default, up to the available
    /// parallelism; otherwise one at a time.
    wide: bool,
    positional: Positional,
}

/// The verbs that take several roots. A verb is added by adding its
/// line: the dispatch, the help of its `--root`, and its `--roots` and
/// `--max-roots` all follow from this table. A line whose verb this
/// binary does not have is inert.
const MANY: &[Spec] = &[
    Spec::new(&["install"], Marker::Map, Class::Install, false),
    Spec::new(&["check"], Marker::Map, Class::Run, false),
    Spec::new(&["test"], Marker::Map, Class::Run, false),
    Spec::new(&["coverage"], Marker::Map, Class::Other, false),
    Spec::new(&["tools", "install"], Marker::Map, Class::Other, true).names(),
    Spec::new(&["tools", "doctor"], Marker::Map, Class::Other, true),
    Spec::new(&["tools", "list"], Marker::Map, Class::Other, true),
    Spec::new(&["vet", "map"], Marker::Map, Class::Other, true),
    Spec::new(&["vet", "changelog"], Marker::Changelog, Class::Other, true),
    Spec::new(&["refs", "check"], Marker::Changelog, Class::Other, true),
    Spec::new(&["list", "repositories"], Marker::Map, Class::Other, true),
];

/// The verbs that are refused several roots by name, each with why;
/// any other verb leaves the refusal to clap, which knows no `--roots`
/// there and takes one `--root`.
const ONE: &[(&str, &str)] = &[
    (
        "fix",
        "fix takes one root: it writes on request, one repository at a time",
    ),
    (
        "run",
        "run takes one root: it runs one action on request, in one repository",
    ),
    (
        "hook",
        "hook takes one root: git runs a hook in one repository",
    ),
    (
        "store",
        "store takes no roots: the store is one, whatever the repositories",
    ),
];

impl Spec {
    const fn new(words: &'static [&'static str], marker: Marker, class: Class, wide: bool) -> Spec {
        Spec {
            words,
            marker,
            class,
            wide,
            positional: Positional::Paths,
        }
    }

    /// The same verb, its positional arguments names.
    const fn names(mut self) -> Spec {
        self.positional = Positional::Names;
        self
    }

    /// The verb as typed.
    fn name(&self) -> String {
        self.words.join(" ")
    }
}

/// relmap's command line, with `--roots` and `--max-roots` declared on
/// every verb that takes several roots and that verb's `--root` said
/// to be repeatable. The parent takes all three off the arguments
/// before clap reads them; they are declared for `--help` and for
/// clap's own errors (a flag with no value).
pub(crate) fn command() -> clap::Command {
    MANY.iter().fold(Cli::command(), |command, spec| {
        augment(command, spec.words, spec)
    })
}

fn augment(command: clap::Command, words: &[&str], spec: &Spec) -> clap::Command {
    let Some((word, rest)) = words.split_first() else {
        return declare(command, spec);
    };
    // In place: the verbs keep their order in the help.
    command.mut_subcommands(|sub| {
        if sub.get_name() == *word {
            augment(sub, rest, spec)
        } else {
            sub
        }
    })
}

fn declare(command: clap::Command, spec: &Spec) -> clap::Command {
    let marker = spec.marker.dir();
    let default = if spec.wide {
        "the available parallelism"
    } else {
        "1; each root's run has its own --max-tools"
    };
    command
        .mut_args(|arg| {
            if arg.get_id() == "root" {
                let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
                arg.help(format!(
                    "{help}; repeatable: with several roots the verb runs once in each"
                ))
            } else {
                arg
            }
        })
        .arg(
            Arg::new("roots")
                .long("roots")
                .value_name("PATTERN")
                .action(ArgAction::Append)
                .help(format!(
                    "Every directory holding {marker}/ that this pattern matches, each a root: an absolute path with one *, which stands for any run of characters within one path segment; repeatable"
                )),
        )
        .arg(
            Arg::new("max_roots")
                .long("max-roots")
                .value_name("N")
                .value_parser(clap::value_parser!(u32).range(1..))
                .help(format!(
                    "With several roots, the most that run at once (default: {default})"
                )),
        )
}

/// Run a command line: in this process when it names at most one root,
/// else once per root.
pub(crate) fn dispatch(args: Vec<OsString>) -> Exit {
    match plan(args) {
        Err(exit) => exit,
        Ok(Plan::One(args)) => {
            let matches = command().get_matches_from(args);
            match Cli::from_arg_matches(&matches) {
                Ok(cli) => crate::run(cli),
                Err(error) => error.exit(),
            }
        }
        Ok(Plan::Many(many)) => many.run(),
    }
}

/// What a command line asks for.
enum Plan {
    /// At most one root: the arguments clap reads.
    One(Vec<OsString>),
    Many(Many),
}

/// The root-naming flags of a command line, and what is left without
/// them.
#[derive(Default)]
struct Named {
    roots: Vec<PathBuf>,
    patterns: Vec<OsString>,
    max: Option<OsString>,
    rest: Vec<OsString>,
}

impl Named {
    /// Takes `--root`, `--roots` and `--max-roots` off `args`, in both
    /// spellings of a value, up to a `--`. A flag with no value stays,
    /// for clap to refuse.
    fn scan(args: &[OsString]) -> Named {
        let mut named = Named::default();
        let mut index = 0;
        while let Some(arg) = args.get(index) {
            index += 1;
            if arg == "--" {
                named.rest.push(arg.clone());
                named.rest.extend(args[index..].iter().cloned());
                break;
            }
            let (flag, inline) = match arg.as_bytes().iter().position(|byte| *byte == b'=') {
                Some(at) => (
                    OsStr::from_bytes(&arg.as_bytes()[..at]),
                    Some(OsStr::from_bytes(&arg.as_bytes()[at + 1..]).to_os_string()),
                ),
                None => (arg.as_os_str(), None),
            };
            if flag != "--root" && flag != "--roots" && flag != "--max-roots" {
                named.rest.push(arg.clone());
                continue;
            }
            let value = match inline {
                Some(value) => value,
                None => match args.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => {
                        named.rest.push(arg.clone());
                        continue;
                    }
                },
            };
            if flag == "--root" {
                named.roots.push(PathBuf::from(value));
            } else if flag == "--roots" {
                named.patterns.push(value);
            } else {
                named.max = Some(value);
            }
        }
        named
    }

    /// Whether more than one root may be meant.
    fn several(&self) -> bool {
        !self.patterns.is_empty() || self.max.is_some() || self.roots.len() > 1
    }
}

/// Where the verb starts in `args`: after the program's name and the
/// options written before a verb. `None` where no verb follows them.
fn verb_at(args: &[OsString]) -> Option<usize> {
    let mut index = 1;
    loop {
        let arg = args.get(index)?.to_str()?;
        match arg {
            "--trace" => index += 1,
            "--jobs" => index += 2,
            _ if arg.starts_with("--jobs=") => index += 1,
            _ if arg.starts_with('-') => return None,
            _ => return Some(index),
        }
    }
}

fn plan(args: Vec<OsString>) -> Result<Plan, Exit> {
    let Some(at) = verb_at(&args) else {
        return Ok(Plan::One(args));
    };
    let spec = MANY.iter().find(|spec| {
        spec.words
            .iter()
            .enumerate()
            .all(|(offset, word)| args.get(at + offset).is_some_and(|arg| arg == word))
    });
    let Some(spec) = spec else {
        if let Some((_, why)) = ONE.iter().find(|(verb, _)| args[at] == **verb)
            && Named::scan(&args[at + 1..]).several()
        {
            eprintln!("relmap: {why}");
            return Err(Exit::Usage);
        }
        return Ok(Plan::One(args));
    };
    let named = Named::scan(&args[at + spec.words.len()..]);
    if !named.several() {
        return Ok(Plan::One(args));
    }
    let max = match &named.max {
        None => None,
        Some(text) => match text.to_str().and_then(|text| text.parse::<usize>().ok()) {
            Some(max) if max > 0 => Some(max),
            _ => {
                eprintln!(
                    "relmap: --max-roots takes a whole number of 1 or more, not {}",
                    text.to_string_lossy()
                );
                return Err(Exit::Usage);
            }
        },
    };
    let mut patterns = Vec::new();
    for pattern in &named.patterns {
        match pattern.to_str() {
            Some(pattern) => patterns.push(pattern.to_owned()),
            None => {
                eprintln!(
                    "relmap: --roots {}: a pattern is text",
                    pattern.to_string_lossy()
                );
                return Err(Exit::Usage);
            }
        }
    }
    let mut roots = expand(&named.roots, &patterns, spec.marker)?;
    let head = args[..at + spec.words.len()].to_vec();
    if roots.len() < 2 {
        // One root, however it was named, is the single-root command
        // line; none (a lone --max-roots) is the verb's own default.
        let mut one = head;
        if let Some(root) = roots.pop() {
            one.push("--root".into());
            one.push(root.into());
        }
        one.extend(named.rest);
        return Ok(Plan::One(one));
    }
    Ok(Plan::Many(Many {
        spec,
        head,
        rest: named.rest,
        roots,
        max,
    }))
}

/// A `--roots` pattern: an absolute path with one `*` that stands for
/// any run of characters within one path segment.
struct Pattern {
    /// The directory whose entries the `*` segment is matched against.
    parent: PathBuf,
    /// What an entry's name starts and ends with.
    prefix: String,
    suffix: String,
    /// The segments after the `*` segment, if any.
    tail: PathBuf,
}

impl Pattern {
    /// Reads a pattern; one that is no pattern is said on stderr and is
    /// a usage error.
    fn parse(text: &str) -> Result<Pattern, Exit> {
        let refuse = |why: &str| {
            eprintln!("relmap: --roots {text}: {why}");
            Exit::Usage
        };
        if !text.starts_with('/') {
            return Err(refuse(
                "a pattern is an absolute path with one *, such as /home/user/*",
            ));
        }
        if text.contains(['?', '[', ']']) {
            return Err(refuse(
                "* is the only wildcard: ? and […] match nothing here",
            ));
        }
        match text.matches('*').count() {
            1 => {}
            0 => {
                return Err(refuse(
                    "a pattern holds one *; a single directory is named with --root",
                ));
            }
            _ => {
                return Err(refuse(
                    "a pattern holds exactly one *, which never crosses a /; write one pattern per level or owner",
                ));
            }
        }
        let mut pattern = Pattern {
            parent: PathBuf::from("/"),
            prefix: String::new(),
            suffix: String::new(),
            tail: PathBuf::new(),
        };
        let mut seen = false;
        for segment in text.split('/').filter(|segment| !segment.is_empty()) {
            match segment.split_once('*') {
                Some((prefix, suffix)) => {
                    pattern.prefix = prefix.to_owned();
                    pattern.suffix = suffix.to_owned();
                    seen = true;
                }
                None if seen => pattern.tail.push(segment),
                None => pattern.parent.push(segment),
            }
        }
        Ok(pattern)
    }

    /// The directories the pattern matches that hold `marker`, links
    /// followed. A parent that cannot be read matches nothing.
    fn matches(&self, marker: Marker) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(&self.parent) else {
            return Vec::new();
        };
        let (prefix, suffix) = (self.prefix.as_bytes(), self.suffix.as_bytes());
        entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.as_bytes();
                name.len() >= prefix.len() + suffix.len()
                    && name.starts_with(prefix)
                    && name.ends_with(suffix)
            })
            .map(|entry| entry.path().join(&self.tail))
            .filter(|dir| dir.join(marker.dir()).is_dir())
            .collect()
    }
}

/// The roots `roots` and `patterns` name together: each canonical, each
/// once, ordered by canonical path.
///
/// A pattern that is none, or that matches no directory holding
/// `marker`, is said on stderr and is a usage error. A root named
/// outright that cannot be opened is kept, absolute and as written
/// otherwise: opening it is a failure of that root, for whoever opens
/// it to report.
pub(crate) fn expand(
    roots: &[PathBuf],
    patterns: &[String],
    marker: Marker,
) -> Result<Vec<PathBuf>, Exit> {
    let mut found = BTreeSet::new();
    for root in roots {
        found.insert(
            root.canonicalize()
                .or_else(|_| std::path::absolute(root))
                .unwrap_or_else(|_| root.clone()),
        );
    }
    for text in patterns {
        let pattern = Pattern::parse(text)?;
        let matched: Vec<PathBuf> = pattern
            .matches(marker)
            .iter()
            .filter_map(|dir| dir.canonicalize().ok())
            .collect();
        if matched.is_empty() {
            eprintln!(
                "relmap: --roots {text} matches no directory holding {}/",
                marker.dir()
            );
            return Err(Exit::Usage);
        }
        found.extend(matched);
    }
    Ok(found.into_iter().collect())
}

/// A command line over two or more roots.
struct Many {
    spec: &'static Spec,
    /// The program's name, the options before the verb, and the verb.
    head: Vec<OsString>,
    /// The verb's arguments without the flags that name roots.
    rest: Vec<OsString>,
    /// Canonical, sorted, distinct.
    roots: Vec<PathBuf>,
    max: Option<usize>,
}

/// How long a child is given to end after the last signal passed on to
/// it, before it is killed: longer than a run gives its own tools.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long a child's output is waited for once the child is gone:
/// something it started may still hold a pipe.
const LINGER: Duration = Duration::from_secs(2);

/// What became of one root.
#[derive(Default)]
struct Done {
    /// The child's exit status; `None` where it was ended by a signal
    /// or never ran.
    exit: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// Why there is no child's result, for stderr.
    failure: Option<String>,
}

impl Many {
    fn run(self) -> Exit {
        // The command line is judged once, here: what clap refuses, or
        // answers itself (--help), ends the invocation before any root
        // runs.
        let command = command();
        let mut argv = self.head.clone();
        argv.extend(self.rest.iter().cloned());
        let matches = match command.clone().try_get_matches_from(&argv) {
            Ok(matches) => matches,
            Err(error) => error.exit(),
        };
        match Cli::from_arg_matches(&matches) {
            Ok(cli) if crate::misplaced_steering(&cli) => return crate::run(cli),
            Ok(_) => {}
            Err(error) => error.exit(),
        }
        let mut verb = &command;
        let mut given = &matches;
        for word in self.spec.words {
            match (verb.find_subcommand(word), given.subcommand_matches(word)) {
                (Some(sub), Some(matches)) => {
                    verb = sub;
                    given = matches;
                }
                _ => return Exit::Usage,
            }
        }
        if self.spec.positional == Positional::Paths
            && verb.get_positionals().any(|arg| {
                given.value_source(arg.get_id().as_str()) == Some(ValueSource::CommandLine)
            })
        {
            eprintln!(
                "relmap: {} takes no path with several roots: a path is read from the current directory and belongs to one repository",
                self.spec.name()
            );
            return Exit::Usage;
        }
        let json = given
            .try_get_one::<bool>("json")
            .ok()
            .flatten()
            .copied()
            .unwrap_or(false);
        let program = match std::env::current_exe() {
            Ok(program) => program,
            Err(error) => {
                eprintln!("relmap: cannot find its own executable to run each root: {error}");
                return Exit::Withheld;
            }
        };
        let run_verb = self.spec.class != Class::Other;
        let arguments = |root: &Path| {
            let mut arguments: Vec<OsString> = self.head[1..].to_vec();
            arguments.push("--root".into());
            arguments.push(root.into());
            // A run verb's summary record is read in either mode; its
            // human view is on stderr with or without --json.
            if run_verb && !json {
                arguments.push("--json".into());
            }
            arguments.extend(self.rest.iter().cloned());
            arguments
        };
        let limit = self
            .max
            .unwrap_or_else(|| {
                if self.spec.wide {
                    std::thread::available_parallelism().map_or(1, usize::from)
                } else {
                    1
                }
            })
            .min(self.roots.len());

        // From here a signal is passed on to the children instead of
        // ending this process, which ends once they have.
        let _active = signals::Active::enter();
        let next = AtomicUsize::new(0);
        let mut tally = Tally::default();
        std::thread::scope(|scope| {
            let (send, receive) = mpsc::channel();
            for _ in 0..limit {
                let send = send.clone();
                let (next, program, arguments, roots) = (&next, &program, &arguments, &self.roots);
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::SeqCst);
                        let Some(root) = roots.get(index) else {
                            break;
                        };
                        let done = if signals::interrupted() {
                            Done {
                                failure: Some("not run: the invocation was interrupted".to_owned()),
                                ..Done::default()
                            }
                        } else {
                            child(program, &arguments(root))
                        };
                        if send.send((index, done)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            // Written as soon as every root before it is: root order,
            // whatever order they end in.
            let mut waiting: BTreeMap<usize, Done> = BTreeMap::new();
            let mut written = 0;
            for (index, done) in receive {
                waiting.insert(index, done);
                while let Some(done) = waiting.remove(&written) {
                    tally.write(self.spec, &self.roots[written], &done, json);
                    written += 1;
                }
            }
        });
        tally.close(json)
    }
}

/// Runs one root's child to its end and collects what it wrote. An
/// interrupt of this process is passed on, twice at most, and a child
/// that outlasts it is killed.
fn child(program: &Path, arguments: &[OsString]) -> Done {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A group of its own: a terminal's interrupt reaches this
        // process alone, which passes it on once.
        .process_group(0);
    signals::clear_in_child(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return Done {
                failure: Some(format!("cannot run {}: {error}", program.display())),
                ..Done::default()
            };
        }
    };
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let exit = wait(&mut child);
    let patience = Instant::now() + LINGER;
    let collect = |stream: Option<Stream>| {
        stream.map_or_else(Vec::new, |(bytes, finished)| {
            let left = patience.saturating_duration_since(Instant::now());
            let _ = finished.recv_timeout(left);
            std::mem::take(&mut *bytes.lock().unwrap_or_else(PoisonError::into_inner))
        })
    };
    Done {
        exit,
        stdout: collect(stdout),
        stderr: collect(stderr),
        failure: exit
            .is_none()
            .then(|| "the root's process was ended by a signal".to_owned()),
    }
}

/// Waits for `child`, passing on each interrupt this process receives.
fn wait(child: &mut Child) -> Option<i32> {
    let mut passed = 0;
    let mut deadline = None;
    let mut pause = Duration::from_millis(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) => {}
            Err(_) => return None,
        }
        // The second signal tells a run to end its tools without grace;
        // a third changes nothing.
        let received = signals::received().min(2);
        if received > passed {
            run_exec::proc::signal_group(child, false);
            passed = received;
            deadline = Some(Instant::now() + PATIENCE);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            run_exec::proc::signal_group(child, true);
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
}

/// A stream being read, and the word that it ended.
type Stream = (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>);

/// Reads `pipe` to its end on a thread of its own.
fn drain(mut pipe: impl Read + Send + 'static) -> Stream {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (done, finished) = mpsc::channel();
    let sink = Arc::clone(&bytes);
    // Not a scoped thread: a pipe some stray process keeps open must
    // not hold the invocation.
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => sink
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done.send(());
    });
    (bytes, finished)
}

/// The roots written so far: their entries of the `roots` record, and
/// what each counted as.
#[derive(Default)]
struct Tally {
    entries: Vec<Value>,
    clean: usize,
    findings: usize,
    withheld: usize,
    unopened: usize,
}

impl Tally {
    /// Writes one root: its name and its stderr to stderr, then its
    /// stdout (with `--json`, every record with its root), and counts
    /// it.
    fn write(&mut self, spec: &Spec, root: &Path, done: &Done, json: bool) {
        let name = root.to_string_lossy().into_owned();
        {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "root {name}");
            let _ = stderr.write_all(&done.stderr);
            if let Some(failure) = &done.failure {
                let _ = writeln!(stderr, "relmap: {failure}");
            }
            let _ = stderr.flush();
        }
        let mut stdout = std::io::stdout().lock();
        let summary = if json || spec.class != Class::Other {
            let (lines, summary) = rooted(&done.stdout, &name);
            // Without --json a run verb's records were asked for by the
            // parent alone, for the summary.
            if json {
                let _ = stdout.write_all(&lines);
            }
            summary
        } else {
            let _ = stdout.write_all(&done.stdout);
            None
        };
        let _ = stdout.flush();

        let state = |key: &str| {
            summary
                .as_ref()
                .and_then(|summary| summary.get(key))
                .and_then(Value::as_str)
        };
        // A usage error of the child is of that root, not of the
        // invocation: it could not be opened, or its map does not read.
        // An install where the map declares no install action is no
        // failure of the environment.
        let counted = match done.exit {
            Some(0) => 0,
            Some(1) => 1,
            Some(3)
                if spec.class == Class::Install
                    && state("state") == Some("vacuous")
                    && state("cause") == Some("no-tasks") =>
            {
                0
            }
            _ => 3,
        };
        match (counted, done.exit) {
            (0, _) => self.clean += 1,
            (1, _) => self.findings += 1,
            (_, Some(2)) => self.unopened += 1,
            _ => self.withheld += 1,
        }
        let mut entry = Map::new();
        entry.insert("root".to_owned(), Value::from(name));
        entry.insert("exit".to_owned(), Value::from(done.exit));
        for key in ["state", "cause"] {
            if let Some(value) = state(key) {
                entry.insert(key.to_owned(), Value::from(value));
            }
        }
        if done.exit != Some(counted) {
            entry.insert("counted".to_owned(), Value::from(counted));
        }
        self.entries.push(Value::Object(entry));
    }

    /// Writes the closing line, and with `--json` the `roots` record;
    /// answers the invocation's exit: withheld if any root counted so,
    /// else findings if any did, else clean.
    fn close(self, json: bool) -> Exit {
        let exit = if self.withheld + self.unopened > 0 {
            Exit::Withheld
        } else if self.findings > 0 {
            Exit::Findings
        } else {
            Exit::Clean
        };
        if json {
            let mut record = Map::new();
            record.insert("type".to_owned(), Value::from("roots"));
            record.insert("exit".to_owned(), Value::from(exit.code()));
            record.insert("roots".to_owned(), Value::Array(self.entries));
            println!("{}", Value::Object(record));
        }
        eprintln!(
            "roots total={} clean={} findings={} withheld={} unopened={}",
            self.clean + self.findings + self.withheld + self.unopened,
            self.clean,
            self.findings,
            self.withheld,
            self.unopened
        );
        exit
    }
}

/// What a child wrote to stdout under `--json`, every JSON object with
/// `"root"` added and each value on one line, and the last summary
/// record among them. What does not read as JSON is passed on as it is.
fn rooted(stdout: &[u8], root: &str) -> (Vec<u8>, Option<Value>) {
    let mut lines = Vec::new();
    let mut summary = None;
    let mut values = serde_json::Deserializer::from_slice(stdout).into_iter::<Value>();
    loop {
        let read = values.byte_offset();
        match values.next() {
            None => break,
            Some(Ok(mut value)) => {
                if let Value::Object(record) = &mut value {
                    record.insert("root".to_owned(), Value::from(root));
                    if record.get("type").and_then(Value::as_str) == Some("summary") {
                        summary = Some(value.clone());
                    }
                }
                lines.extend_from_slice(value.to_string().as_bytes());
                lines.push(b'\n');
            }
            Some(Err(_)) => {
                lines.extend_from_slice(stdout[read..].trim_ascii_start());
                break;
            }
        }
    }
    (lines, summary)
}
