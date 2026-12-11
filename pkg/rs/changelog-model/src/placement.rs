//! Where a dated record is filed, against where it belongs: the UTC day
//! of the newest committer time among its commits, or of a missing
//! commit's rewrite `committed` time. A rewrite never re-dates a record.

use std::path::{Component, Path, PathBuf};

use changelog_kdl::ItemKind;

use crate::index::{Family, Index};
use crate::problem::Problem;
use crate::resolve::Resolution;
use crate::rewrites::Rewrites;

/// Every record `index` holds outside a date directory, and every date
/// directory that names no calendar day. A change or rewrite document
/// belongs at `<family>/YYYY/MM/DD/<slug>.kdl`; a release record lies
/// at or below the directory of a day that exists. No git is read.
pub fn placement(index: &Index) -> Vec<Problem> {
    let mut problems = Vec::new();
    for entry in index.entries() {
        let family = entry.family();
        if !matches!(
            family,
            Family::Changes | Family::Releases | Family::Rewrites
        ) {
            continue;
        }
        let parts = parts(index.dir(), entry.path());
        let shown = format!("changelog/{}", parts.join("/"));
        let flat = matches!(family, Family::Changes | Family::Rewrites);
        match entry.date() {
            Some(date) if !calendar_day(date) => problems.push(Problem::new(
                entry.path().to_path_buf(),
                &diagnostics::NO_SUCH_DATE,
                format!("{shown} is filed under {date}, which is no calendar day"),
            )),
            Some(_) if flat && parts.len() != 5 => {
                problems.push(not_dated(entry.path(), family, &shown))
            }
            // A release with no day above it is read by nothing that
            // dates releases: it is reported, never passed over.
            None => problems.push(not_dated(entry.path(), family, &shown)),
            _ => {}
        }
    }
    problems.sort();
    problems
}

fn not_dated(path: &Path, family: Family, shown: &str) -> Problem {
    let what = match family {
        Family::Changes => "change",
        Family::Releases => "release",
        _ => "rewrite",
    };
    Problem::new(
        path.to_path_buf(),
        &diagnostics::RECORD_NOT_DATED,
        format!(
            "{what} record {shown} is not at changelog/{}/YYYY/MM/DD/<slug>.kdl",
            family.as_str()
        ),
    )
}

/// The normal components of `path` below `dir`.
fn parts(dir: &Path, path: &Path) -> Vec<String> {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// Whether `date`, a `YYYY/MM/DD` directory, names a day of the
/// proleptic Gregorian calendar.
pub fn calendar_day(date: &str) -> bool {
    let mut fields = date.split('/').map(str::parse::<u32>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day)), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// One change record whose directory is not its date.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Misfiled {
    path: PathBuf,
    slug: String,
    belongs: String,
    newest: String,
    committed: String,
}

impl Misfiled {
    /// The record's document.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The change's slug.
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// The `YYYY/MM/DD` date directory the record belongs in.
    pub fn belongs(&self) -> &str {
        &self.belongs
    }

    /// The newest commit the record names, as written.
    pub fn newest(&self) -> &str {
        &self.newest
    }

    /// That commit's committer timestamp in UTC.
    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// Where the record belongs: the path of its file under the date
    /// directory of `changes`, the changelog's change family.
    pub fn target(&self, changes: &Path) -> PathBuf {
        let mut target = changes.to_path_buf();
        target.extend(self.belongs.split('/'));
        match self.path.file_name() {
            Some(name) => target.join(name),
            None => target,
        }
    }
}

/// The committer timestamp of `raw`, a commit as a record writes it:
/// the repository's when it holds the commit, else the one a rewrite
/// record stores for it.
pub fn dated<'a>(raw: &str, rewrites: &'a Rewrites, resolution: &'a Resolution) -> Option<&'a str> {
    resolution.committed(raw).or_else(|| {
        rewrites
            .replaced()
            .iter()
            .find(|replaced| replaced.hash() == raw)
            .map(|replaced| replaced.committed())
    })
}

/// Every change record of `index` filed under another directory than
/// its date, in path order. A record naming a commit that cannot be
/// dated is not judged: its unresolved ref is the one finding.
pub fn misfiled(index: &Index, rewrites: &Rewrites, resolution: &Resolution) -> Vec<Misfiled> {
    let mut found = Vec::new();
    for entry in index.family(Family::Changes) {
        // A record that names no commit is filed where its author put
        // it: its commits are derived, and a merge or rebase would move
        // the day they give.
        if index.derived(entry.path()) {
            continue;
        }
        for value in entry.values() {
            let ItemKind::Change(change) = value else {
                continue;
            };
            let mut newest: Option<(&str, &str)> = None;
            let mut undated = change.commits.is_empty();
            for commit in &change.commits {
                match dated(commit.as_str(), rewrites, resolution) {
                    Some(committed) => {
                        if newest.is_none_or(|(_, held)| committed > held) {
                            newest = Some((commit.as_str(), committed));
                        }
                    }
                    None => undated = true,
                }
            }
            let (Some((commit, committed)), false) = (newest, undated) else {
                continue;
            };
            let Some(day) = committed.get(..10) else {
                continue;
            };
            let belongs = day.replace('-', "/");
            let at_depth = parts(index.dir(), entry.path()).len() == 5;
            if entry.date() == Some(belongs.as_str()) && at_depth {
                continue;
            }
            found.push(Misfiled {
                path: entry.path().to_path_buf(),
                slug: change.slug.as_str().to_owned(),
                belongs,
                newest: commit.to_owned(),
                committed: committed.to_owned(),
            });
        }
    }
    found.sort();
    found
}
