//! `relmap release preflight` and `release prepare`: relmap's own verbs
//! run as children, each step reported; all run, and the worst exit is
//! the answer.

use std::path::PathBuf;
use std::process::Command;

use crate::Exit;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) root: Option<PathBuf>,
    pub(crate) branch: String,
    pub(crate) remote: String,
    pub(crate) as_if_merged: Option<String>,
    pub(crate) green: Vec<String>,
}

/// Run the preflight: the release pipeline's traps (`doctor`), the map
/// and changelog vetted, the derived files current (`map --check`), the
/// workflows' own checks where the repository has any, then the
/// decision with its plan, of HEAD or of a merge.
pub(crate) fn run(args: Args) -> Exit {
    let root = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let mut decide = vec![
        "decide".to_owned(),
        "--branch".to_owned(),
        args.branch.clone(),
        "--remote".to_owned(),
        args.remote.clone(),
    ];
    match &args.as_if_merged {
        Some(merged) => decide.extend(["--as-if-merged".to_owned(), merged.clone()]),
        None => decide.push("--explain".to_owned()),
    }
    for commit in &args.green {
        decide.extend(["--green".to_owned(), commit.clone()]);
    }
    let mut steps: Vec<(&str, Vec<String>)> = vec![
        ("doctor", vec!["doctor".to_owned()]),
        ("vet-map", vec!["vet".to_owned(), "map".to_owned()]),
        (
            "vet-changelog",
            vec!["vet".to_owned(), "changelog".to_owned()],
        ),
        ("map", vec!["map".to_owned(), "--check".to_owned()]),
    ];
    if root.join(".github").is_dir() {
        steps.push(("workflows", vec!["check".to_owned(), ".github".to_owned()]));
    }
    steps.push(("decide", decide));
    run_steps(
        "preflight",
        &format!("branch={}", args.branch),
        &root,
        &steps,
    )
}

/// What `release prepare` is asked, as the command line gives it.
pub(crate) struct PrepareArgs {
    pub(crate) root: Option<PathBuf>,
    pub(crate) base: Option<String>,
    pub(crate) lines: Vec<String>,
    pub(crate) channel: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) paragraph: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) write: bool,
}

/// Run `release prepare`: draft the records of the commits after
/// `--base` no record covers, write each line's next release record,
/// derive the version files, then vet the changelog and check the
/// version files. Without `--write` every step only shows what it would
/// write.
pub(crate) fn prepare(args: PrepareArgs) -> Exit {
    let root = args.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let write = |mut argv: Vec<String>| {
        if args.write {
            argv.push("--write".to_owned());
        }
        argv
    };
    let mut steps: Vec<(&str, Vec<String>)> = Vec::new();
    if let Some(base) = &args.base {
        steps.push((
            "draft",
            write(vec![
                "changes".to_owned(),
                "draft".to_owned(),
                "--base".to_owned(),
                base.clone(),
            ]),
        ));
    }
    let mut release = vec!["changes".to_owned(), "release".to_owned()];
    for line in &args.lines {
        release.extend(["--line".to_owned(), line.clone()]);
    }
    for (flag, value) in [
        ("--channel", &args.channel),
        ("--summary", &args.summary),
        ("--paragraph", &args.paragraph),
        ("--date", &args.date),
    ] {
        // As FLAG=VALUE, so a text that starts with - stays a value.
        if let Some(value) = value {
            release.push(format!("{flag}={value}"));
        }
    }
    steps.push(("release", write(release)));
    if args.write {
        steps.push(("map", vec!["map".to_owned()]));
    }
    steps.push((
        "vet-changelog",
        vec!["vet".to_owned(), "changelog".to_owned()],
    ));
    steps.push(("versions", vec!["versions".to_owned()]));
    let what = if args.write { "written" } else { "dry-run" };
    run_steps("prepare", what, &root, &steps)
}

/// Run each step as relmap's own verb in `root`, one `KIND step NAME
/// WORD` line after each and a closing line; the worst exit.
fn run_steps(kind: &str, about: &str, root: &PathBuf, steps: &[(&str, Vec<String>)]) -> Exit {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("relmap: cannot find relmap's own executable");
        return Exit::Withheld;
    };
    let mut worst = Exit::Clean;
    let mut failed = Vec::new();
    for (name, argv) in steps {
        let status = Command::new(&exe).args(argv).current_dir(root).status();
        let exit = match status.map(|status| status.code()) {
            Ok(Some(0)) => Exit::Clean,
            Ok(Some(1)) => Exit::Findings,
            Ok(Some(2)) => Exit::Usage,
            _ => Exit::Withheld,
        };
        let word = match exit {
            Exit::Clean => "ok",
            Exit::Findings => "findings",
            Exit::Usage => "usage",
            _ => "withheld",
        };
        outln!("{kind} step {name} {word} (relmap {})", argv.join(" "));
        if exit != Exit::Clean {
            failed.push(*name);
        }
        worst = worse(worst, exit);
    }
    let named = if failed.is_empty() {
        String::new()
    } else {
        format!(" [{}]", failed.join(" "))
    };
    outln!(
        "{kind} {about} steps={} failed={}{named}",
        steps.len(),
        failed.len()
    );
    worst
}

/// The graver of two exits: withheld over usage over findings over
/// clean.
fn worse(one: Exit, other: Exit) -> Exit {
    let rank = |exit: Exit| match exit {
        Exit::Clean => 0,
        Exit::Findings => 1,
        Exit::Usage => 2,
        _ => 3,
    };
    if rank(other) > rank(one) { other } else { one }
}
