//! `relmap lock suggest`: the closed periods no lock covers yet, and
//! why each other period is not closed. It writes nothing and reads git
//! only to date the line boundaries and HEAD.

use std::collections::BTreeMap;

use changelog_kdl::types::LockGranularity;
use changelog_model::{Family, GitError, Identity};
use lock_model::Period;
use serde_json::json;

use diagnostics::Failure;

use crate::Exit;
use crate::session::Session;
use crate::vet;

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to ask, as the command line gives it.
pub(crate) struct Args {
    pub(crate) json: bool,
}

/// One period with documents, judged.
struct Judged {
    period: Period,
    locked: bool,
    reasons: Vec<String>,
}

/// A period is closed when it ends before every line's boundary, holds
/// no pending change and no unsealed release, and is not HEAD's period.
pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let loaded = (|| {
        let (root, index, rewrites) = vet::rewritten(session)?;
        Ok::<_, Failure>((
            root,
            index,
            rewrites,
            session.declared()?,
            session.mapped()?,
        ))
    })();
    let (root, index, rewrites, declared, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let mut lines: Vec<String> = mapped
        .model
        .lines()
        .map(|line| line.name.as_str().to_owned())
        .collect();
    lines.sort();
    let facts = match crate::coverage::release_facts(root) {
        Ok(facts) => facts,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let resolution = match changelog_model::resolve(root, index, rewrites) {
        Ok(resolution) => resolution,
        Err(error) => {
            git_error(&error);
            return Exit::Findings;
        }
    };
    let boundaries = changelog_model::boundaries(&facts, &resolution, &declared.config, &lines);
    let mut wanted: Vec<String> = vec![resolution.head().to_owned()];
    wanted.extend(boundaries.per_line().iter().map(|row| row.commit.clone()));
    wanted.sort();
    wanted.dedup();
    let dates = match changelog_model::committer_dates(root, &wanted) {
        Ok((dates, _)) => dates,
        Err(error) => {
            git_error(&error);
            return Exit::Findings;
        }
    };
    let Some(head_date) = dates
        .get(resolution.head())
        .map(|date| date[..10].to_owned())
    else {
        eprintln!("relmap: HEAD's committer date cannot be read; lock suggest needs git");
        return Exit::Findings;
    };
    // Each line's boundary date; a line with no sealed release bounds
    // nothing, so no period is before it.
    let mut bounds: Vec<(String, Option<String>)> = Vec::new();
    for line in &lines {
        let date = boundaries
            .per_line()
            .iter()
            .find(|row| &row.line == line)
            .and_then(|row| dates.get(&row.commit))
            .map(|date| date[..10].to_owned());
        bounds.push((line.clone(), date));
    }
    let year = matches!(
        declared
            .config
            .config()
            .locks
            .as_ref()
            .map(|locks| locks.granularity),
        Some(LockGranularity::Year)
    );
    let changelog = root.join("changelog");
    let months = match lock_model::months(&changelog) {
        Ok(months) => months,
        Err(error) => {
            eprintln!("relmap: cannot list the periods under changelog/: {error}");
            return Exit::Findings;
        }
    };
    let mut periods: Vec<Period> = Vec::new();
    for month in months {
        let period = if year { month.of_year() } else { month };
        if !periods.contains(&period) {
            periods.push(period);
        }
    }
    let held = match holdings(index, declared) {
        Ok(held) => held,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let judged: Vec<Judged> = periods
        .into_iter()
        .map(|period| {
            let reasons = reasons(&period, &head_date, &bounds, &held);
            let locked = period.lock(&changelog).is_file()
                || period.month_name().is_some() && period.of_year().lock(&changelog).is_file();
            Judged {
                period,
                locked,
                reasons,
            }
        })
        .collect();
    let granularity = if year { "year" } else { "month" };
    let suggest: Vec<String> = judged
        .iter()
        .filter(|j| j.reasons.is_empty() && !j.locked)
        .map(|j| j.period.spelled())
        .collect();
    let locked: Vec<String> = judged
        .iter()
        .filter(|j| j.reasons.is_empty() && j.locked)
        .map(|j| j.period.spelled())
        .collect();
    let not_closed: Vec<&Judged> = judged.iter().filter(|j| !j.reasons.is_empty()).collect();
    if args.json {
        let rows: Vec<serde_json::Value> = not_closed
            .iter()
            .map(|j| json!({ "period": j.period.spelled(), "reasons": j.reasons }))
            .collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "lock suggest",
            "granularity": granularity,
            "head_date": head_date,
            "suggest": suggest,
            "locked": locked,
            "not_closed": rows,
        });
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        for period in &suggest {
            println!("suggest {period}");
        }
        for period in &locked {
            println!("locked {period}");
        }
        for j in &not_closed {
            println!(
                "not-closed {}: {}",
                j.period.spelled(),
                j.reasons.join("; ")
            );
        }
        println!(
            "lock suggest granularity={granularity} suggest={} locked={} not-closed={}",
            suggest.len(),
            locked.len(),
            not_closed.len()
        );
    }
    // A commit a shallow checkout does not hold bounds nothing: the
    // periods were judged without it, which is said and vouches for
    // nothing.
    match crate::refs::cut(root, &resolution) {
        Some(shallow) => {
            shallow.say();
            Exit::Withheld
        }
        None => Exit::Clean,
    }
}

/// What each dated document holds that keeps its period open, by
/// family and `YYYY/MM/DD` date.
struct Held {
    /// Per (family, date): the reasons its documents give.
    open: BTreeMap<(&'static str, String), Vec<Open>>,
}

/// One thing a document holds that keeps its period open.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Open {
    /// A change no release record includes.
    Pending,
    /// A change only unsealed releases include, named.
    OfUnsealed(String),
    /// An unsealed release record, named.
    Unsealed(String),
}

fn holdings(index: &changelog_model::Index, declared: &vet::Declared) -> Result<Held, String> {
    let mut open: BTreeMap<(&'static str, String), Vec<Open>> = BTreeMap::new();
    // Each change's releasing records: those on a channel that is not
    // ephemeral carrying it, so a change no such record carries is
    // pending.
    let state = release_model::ReleaseState::new(&declared.records, &declared.config);
    let mut carriers: BTreeMap<String, Vec<&changelog_model::Release>> = BTreeMap::new();
    for (_, records) in declared.records.lines() {
        for release in records.iter().filter(|release| state.counts(release)) {
            for slug in state.carried(release)? {
                carriers.entry(slug).or_default().push(release);
            }
        }
    }
    for entry in index.family(Family::Changes) {
        let (Some(Identity::Slug(slug)), Some(date)) = (entry.identity(), entry.date()) else {
            continue;
        };
        let includers: Vec<_> = carriers.get(slug.as_str()).cloned().unwrap_or_default();
        let found = if includers.is_empty() {
            vec![Open::Pending]
        } else if includers.iter().any(|release| release.sealed().is_some()) {
            Vec::new()
        } else {
            includers
                .iter()
                .map(|release| {
                    Open::OfUnsealed(format!("{} {}", release.line(), release.version()))
                })
                .collect()
        };
        open.entry(("changes", date.to_owned()))
            .or_default()
            .extend(found);
    }
    for entry in index.family(Family::Releases) {
        let (Some(Identity::Release { line, version }), Some(date)) =
            (entry.identity(), entry.date())
        else {
            continue;
        };
        let unsealed = declared.releases.iter().any(|release| {
            release.line.as_str() == line
                && release.version.as_str() == version
                && release.sealed.is_none()
        });
        if unsealed {
            open.entry(("releases", date.to_owned()))
                .or_default()
                .push(Open::Unsealed(format!("{line} {version}")));
        }
    }
    Ok(Held { open })
}

/// Why `period` is not closed, in a fixed order; none when it is.
fn reasons(
    period: &Period,
    head_date: &str,
    bounds: &[(String, Option<String>)],
    held: &Held,
) -> Vec<String> {
    let name = period.period();
    let width = name.len();
    let mut reasons = Vec::new();
    if name.as_str() >= &head_date[..width] {
        let unit = if period.month_name().is_some() {
            "month"
        } else {
            "year"
        };
        reasons.push(format!("not before the {unit} of HEAD ({head_date})"));
    }
    let unbounded: Vec<&str> = bounds
        .iter()
        .filter(|(_, date)| date.is_none())
        .map(|(line, _)| line.as_str())
        .collect();
    if !unbounded.is_empty() {
        reasons.push(format!(
            "no sealed release bounds line {}",
            unbounded.join(" ")
        ));
    }
    let behind: Vec<&str> = bounds
        .iter()
        .filter(|(_, date)| {
            date.as_ref()
                .is_some_and(|date| name.as_str() >= &date[..width])
        })
        .map(|(line, _)| line.as_str())
        .collect();
    if !behind.is_empty() {
        reasons.push(format!(
            "does not end before the boundary of line {}",
            behind.join(" ")
        ));
    }
    let prefix = name.replace('-', "/");
    let mut found: Vec<Open> = held
        .open
        .iter()
        .filter(|((family, date), _)| *family == period.family() && date.starts_with(&prefix))
        .flat_map(|(_, open)| open.iter().cloned())
        .collect();
    found.sort();
    found.dedup();
    if found.contains(&Open::Pending) {
        reasons.push("holds pending changes".to_owned());
    }
    let of_unsealed: Vec<&str> = found
        .iter()
        .filter_map(|open| match open {
            Open::OfUnsealed(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    if !of_unsealed.is_empty() {
        reasons.push(format!(
            "holds changes of unsealed {}",
            of_unsealed.join(", ")
        ));
    }
    let unsealed: Vec<&str> = found
        .iter()
        .filter_map(|open| match open {
            Open::Unsealed(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    if !unsealed.is_empty() {
        reasons.push(format!("holds unsealed {}", unsealed.join(", ")));
    }
    reasons
}

fn git_error(error: &GitError) {
    match error {
        GitError::Spawn(error) => {
            eprintln!("relmap: git cannot be run ({error}); lock suggest needs git");
        }
        GitError::Failed { command, stderr } => {
            eprintln!("relmap: {command} failed: {stderr}; lock suggest needs git");
        }
        GitError::Output { command, detail } => {
            eprintln!("relmap: git {command} answered unreadably: {detail}");
        }
        _ => eprintln!("relmap: git could not be read; lock suggest needs git"),
    }
}
