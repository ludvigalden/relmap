//! `relmap release preflight`: what the release workflow's plan job
//! would find, before a merge. Each step is relmap's own verb run as a
//! child; all run, and the worst exit is the answer.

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
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("relmap: cannot find relmap's own executable");
        return Exit::Withheld;
    };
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
    let mut worst = Exit::Clean;
    let mut failed = Vec::new();
    for (name, argv) in &steps {
        let status = Command::new(&exe).args(argv).current_dir(&root).status();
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
        outln!("preflight step {name} {word} (relmap {})", argv.join(" "));
        if exit != Exit::Clean {
            failed.push(*name);
        }
        worst = worse(worst, exit);
    }
    outln!(
        "preflight branch={} steps={} failed={}{}",
        args.branch,
        steps.len(),
        failed.len(),
        if failed.is_empty() {
            String::new()
        } else {
            format!(" [{}]", failed.join(" "))
        }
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
