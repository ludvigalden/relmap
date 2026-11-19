//! `relmap lock --check` and `relmap lock regenerate`: committed rkyv
//! period locks, one per path (a year lock replaces its months). Neither
//! reads git.

use std::path::{Path, PathBuf};

use diagnostics::Level;
use lock_model::{self, Compat, Outcome, Period};
use serde_json::{Value, json};

use crate::Exit;
use crate::paths;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What `regenerate` was asked to write.
pub(crate) struct RegenerateArgs {
    pub(crate) root: Option<PathBuf>,
    pub(crate) all: bool,
    pub(crate) targets: Vec<String>,
}

/// The compatibility identity of this build.
pub(crate) fn identity() -> Compat {
    lock_model::compat(env!("CARGO_PKG_VERSION"))
}

/// Run `relmap lock regenerate`: write each named period's lock, or
/// every standing lock with `all`. Every target is checked before
/// anything is written: a malformed one is a usage error, and a month
/// under a year lock is refused naming it.
pub(crate) fn regenerate(args: RegenerateArgs) -> Exit {
    let root = match paths::open_root(args.root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let changelog = root.join("changelog");
    let mut periods = Vec::new();
    if args.all {
        periods = match standing(&changelog) {
            Ok(periods) => periods,
            Err(exit) => return exit,
        };
        if periods.is_empty() {
            println!("nothing to regenerate: no lock stands under changelog/");
            return Exit::Clean;
        }
    } else {
        for target in &args.targets {
            match Period::parse(target) {
                Ok(period) => {
                    if !periods.contains(&period) {
                        periods.push(period);
                    }
                }
                Err(message) => {
                    eprintln!("relmap: {message}");
                    return Exit::Usage;
                }
            }
        }
    }
    let mut refused = false;
    for period in &periods {
        if period.month_name().is_none() {
            continue;
        }
        let year = period.of_year();
        let year_lock = year.lock(&changelog);
        if year_lock.is_file() || periods.contains(&year) {
            refused = true;
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::LOCK_UNDER_YEAR,
                    &format!(
                        "lock {} is not written: year lock {} already covers {year}; regenerate {year} instead",
                        period.spelled(),
                        paths::shown(&root, &year_lock),
                    ),
                    &paths::shown(&root, &period.lock(&changelog)),
                    None,
                )
            );
        }
    }
    if refused {
        return Exit::Findings;
    }
    write(&root, &changelog, &periods, Quiet::No).0
}

/// Every standing lock to regenerate, re-created or deleted, never a
/// new one: a month lock beside its year's lock is left out, since the
/// year's regeneration removes it.
fn standing(changelog: &Path) -> Result<Vec<Period>, Exit> {
    let standing = lock_model::existing(changelog).map_err(|error| {
        eprintln!("relmap: cannot list the locks under changelog/: {error}");
        Exit::Findings
    })?;
    Ok(standing
        .iter()
        .filter(|period| period.month_name().is_none() || !standing.contains(&period.of_year()))
        .cloned()
        .collect())
}

/// Which outcomes a regeneration reports: every one, or only the locks
/// it wrote or deleted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quiet {
    No,
    Unchanged,
    /// Nothing is reported on stdout: the caller reports what changed.
    All,
}

/// Regenerate `periods`, then remove the month locks of each regenerated
/// year. Returns the exit and every lock written or deleted, from the
/// root; a lock that cannot be written or removed is named and fails
/// the run.
fn write(root: &Path, changelog: &Path, periods: &[Period], quiet: Quiet) -> (Exit, Vec<String>) {
    let identity = identity();
    let mut exit = Exit::Clean;
    let mut touched = Vec::new();
    for period in periods {
        let shown = paths::shown(root, &period.lock(changelog));
        match lock_model::regenerate(changelog, period, identity) {
            Ok(outcome) => {
                if matches!(outcome, Outcome::Written { .. } | Outcome::Deleted) {
                    touched.push(shown);
                }
                if quiet == Quiet::No
                    || quiet == Quiet::Unchanged
                        && matches!(outcome, Outcome::Written { .. } | Outcome::Deleted)
                {
                    report(root, changelog, period, &outcome);
                }
            }
            Err(error) => {
                eprintln!(
                    "relmap: cannot regenerate lock {shown} of {}: {error}",
                    period.spelled()
                );
                exit = Exit::Findings;
                continue;
            }
        }
        if period.month_name().is_none() {
            match remove_months(root, changelog, period, quiet) {
                Ok(removed) => touched.extend(removed),
                Err(()) => exit = Exit::Findings,
            }
        }
    }
    (exit, touched)
}

/// The hook's lock duty: re-create every standing lock whose sources
/// moved and delete one whose period emptied or that stands under its
/// year's lock; never create one. Which locks change is decided by
/// re-hashing their sources. Returns every lock written or deleted.
pub(crate) fn refresh(root: &Path) -> Result<Vec<String>, Exit> {
    refresh_quietly(root, false)
}

/// [`refresh`], reporting nothing on stdout when `silent`: for a caller
/// whose stdout is one document.
pub(crate) fn refresh_quietly(root: &Path, silent: bool) -> Result<Vec<String>, Exit> {
    let changelog = root.join("changelog");
    let periods = standing(&changelog)?;
    let quiet = if silent { Quiet::All } else { Quiet::Unchanged };
    match write(root, &changelog, &periods, quiet) {
        (Exit::Clean, touched) => Ok(touched),
        (exit, _) => Err(exit),
    }
}

/// Delete every month lock of `year`'s family and year: the year lock
/// now holds them. Returns the removed locks, from the root.
fn remove_months(
    root: &Path,
    changelog: &Path,
    year: &Period,
    quiet: Quiet,
) -> Result<Vec<String>, ()> {
    let standing = lock_model::existing(changelog).map_err(|error| {
        eprintln!("relmap: cannot list the locks under changelog/: {error}");
    })?;
    let year_lock = paths::shown(root, &year.lock(changelog));
    let mut failed = false;
    let mut removed = Vec::new();
    for month in standing
        .iter()
        .filter(|period| period.month_name().is_some() && period.of_year() == *year)
    {
        let lock = month.lock(changelog);
        let shown = paths::shown(root, &lock);
        match std::fs::remove_file(&lock) {
            Ok(()) => {
                if quiet != Quiet::All {
                    println!("removed {shown}: {year_lock} holds {year}");
                }
                removed.push(shown);
            }
            Err(error) => {
                eprintln!("relmap: cannot remove {shown}: {error}");
                failed = true;
            }
        }
    }
    if failed { Err(()) } else { Ok(removed) }
}

fn report(root: &Path, changelog: &Path, period: &Period, outcome: &Outcome) {
    let shown = paths::shown(root, &period.lock(changelog));
    match outcome {
        Outcome::Written {
            prior,
            fingerprint,
            files,
        } => println!(
            "wrote {shown} files={files} fingerprint={fingerprint} was={}",
            prior.spelled()
        ),
        Outcome::Unchanged { fingerprint, files } => {
            println!("unchanged {shown} files={files} fingerprint={fingerprint}");
        }
        Outcome::Deleted => println!("deleted {shown}: no documents under {}", period.spelled()),
        Outcome::Nothing => println!("nothing to lock: no documents under {}", period.spelled()),
    }
}

/// How one standing lock stands against its sources.
struct Checked {
    period: Period,
    lock: String,
    files: usize,
    fingerprint: Option<String>,
    /// Why the lock must be re-created; `None` for a valid lock.
    reason: Option<&'static str>,
}

impl Checked {
    /// What `lock regenerate` would do to it.
    fn action(&self) -> &'static str {
        match self.reason {
            None => "none",
            Some("empty-period" | "under-year-lock") => "remove",
            Some(_) => "regenerate",
        }
    }

    /// The target whose regeneration settles it.
    fn target(&self) -> String {
        match self.reason {
            Some("under-year-lock") => self.period.of_year().spelled(),
            _ => self.period.spelled(),
        }
    }
}

/// Run `relmap lock --check`: judge every standing lock against its
/// sources, writing nothing; fail when any must be re-created.
pub(crate) fn check(root: Option<PathBuf>, json: bool) -> Exit {
    let root = match paths::open_root(root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    let changelog = root.join("changelog");
    let standing = match lock_model::existing(&changelog) {
        Ok(standing) => standing,
        Err(error) => {
            eprintln!("relmap: cannot list the locks under changelog/: {error}");
            return Exit::Findings;
        }
    };
    let identity = identity();
    let mut checked = Vec::with_capacity(standing.len());
    for period in &standing {
        match judge(&changelog, period, &standing, identity) {
            Ok((files, fingerprint, reason)) => checked.push(Checked {
                period: period.clone(),
                lock: paths::shown(&root, &period.lock(&changelog)),
                files,
                fingerprint,
                reason,
            }),
            Err(error) => {
                eprintln!(
                    "relmap: cannot read the sources of {}: {error}",
                    period.spelled()
                );
                return Exit::Findings;
            }
        }
    }
    let recreate = checked.iter().filter(|c| c.reason.is_some()).count();
    for found in checked.iter().filter(|c| c.reason.is_some()) {
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Error,
                &diagnostics::LOCK_RECREATE,
                &format!(
                    "lock {} must be re-created ({}); run relmap lock regenerate {}",
                    found.lock,
                    found.reason.unwrap_or_default(),
                    found.target()
                ),
                &found.lock,
                None,
            )
        );
    }
    let verdict = if recreate == 0 { "pass" } else { "fail" };
    if json {
        let locks: Vec<Value> = checked
            .iter()
            .map(|c| {
                let mut row = json!({
                    "lock": c.lock,
                    "family": c.period.family(),
                    "period": c.period.period(),
                    "status": if c.reason.is_some() { "recreate" } else { "valid" },
                    "files": c.files,
                    "fingerprint": c.fingerprint,
                    "action": c.action(),
                });
                if let (Some(reason), Value::Object(map)) = (c.reason, &mut row) {
                    map.insert("reason".into(), json!(reason));
                }
                row
            })
            .collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "lock --check",
            "locks": locks,
            "verdict": verdict,
        });
        if let Err(exit) = vet::print_document(&document) {
            return exit;
        }
    } else {
        for c in &checked {
            match c.reason {
                None => println!(
                    "lock {} valid files={} fingerprint={}",
                    c.lock,
                    c.files,
                    c.fingerprint.as_deref().unwrap_or("-")
                ),
                Some(reason) => println!(
                    "lock {} recreate reason={reason} action={}",
                    c.lock,
                    c.action()
                ),
            }
        }
        let word = if recreate == 0 { "ok" } else { "failed" };
        println!(
            "{word}: lock --check locks={} recreate={recreate}",
            checked.len()
        );
    }
    if recreate == 0 {
        Exit::Clean
    } else {
        Exit::Findings
    }
}

/// One standing lock judged: the documents its period holds now, their
/// fingerprint, and why the lock must be re-created, if it must.
fn judge(
    changelog: &Path,
    period: &Period,
    standing: &[Period],
    identity: Compat,
) -> std::io::Result<(usize, Option<String>, Option<&'static str>)> {
    let sources = lock_model::sources(period, changelog)?;
    let files = sources.len();
    let fingerprint = (!sources.is_empty()).then(|| lock_model::fingerprint(&sources).spelled());
    if period.month_name().is_some() && standing.contains(&period.of_year()) {
        return Ok((files, fingerprint, Some("under-year-lock")));
    }
    let reason = match lock_model::load(&period.lock(changelog), period, identity) {
        Err(_) => Some("unreadable"),
        Ok(Err(invalid)) => Some(invalid.reason().as_str()),
        Ok(Ok(_)) if sources.is_empty() => Some("empty-period"),
        Ok(Ok(lock)) if !lock.matches(&sources) => Some("fingerprint"),
        Ok(Ok(_)) => None,
    };
    Ok((files, fingerprint, reason))
}
