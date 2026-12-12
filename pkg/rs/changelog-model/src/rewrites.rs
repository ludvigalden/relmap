//! The rewrite index: every rewrite record's replace pairs as one map
//! from an old commit to its replacement, the scoped fallbacks, the
//! committer dates the records store for the commits they replace, and
//! the conflicts between records.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_kdl::ItemKind;

use crate::facts::ChangeFacts;
use crate::index::{Family, Index};
use crate::problem::Problem;
use crate::resolve::Via;

/// How many replacements one ref may pass through before the chain is
/// rejected: a commit rebased more often than this is not plausible.
pub const MAX_CHAIN: usize = 16;

/// One replace pair, with the record that states it.
#[derive(Clone, Debug)]
pub struct Replacement {
    from: String,
    to: String,
    committed: String,
    record: String,
    path: PathBuf,
}

impl Replacement {
    pub fn from(&self) -> &str {
        &self.from
    }

    pub fn to(&self) -> &str {
        &self.to
    }

    /// The committer date the record stores for the replaced commit.
    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// The slug of the record stating the pair.
    pub fn record(&self) -> &str {
        &self.record
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// One fallback: every ref of a change its scope covers that still
/// does not resolve is re-pointed to `to`.
#[derive(Clone, Debug)]
pub struct Fallback {
    to: String,
    scope: Vec<String>,
    replaced: Vec<String>,
    record: String,
    path: PathBuf,
}

impl Fallback {
    pub fn to(&self) -> &str {
        &self.to
    }

    /// The change slugs and slug patterns the fallback covers.
    pub fn scope(&self) -> &[String] {
        &self.scope
    }

    /// The commits the record lists as replaced by `to`.
    pub fn replaced(&self) -> &[String] {
        &self.replaced
    }

    /// The slug of the record holding the fallback.
    pub fn record(&self) -> &str {
        &self.record
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the scope covers the change `slug`.
    pub fn covers(&self, slug: &str) -> bool {
        self.scope.iter().any(|pattern| matches(pattern, slug))
    }
}

/// A commit a record names as replaced, with the committer date it
/// stores, since the commit may no longer exist.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Replaced {
    hash: String,
    committed: String,
    record: String,
}

impl Replaced {
    pub fn hash(&self) -> &str {
        &self.hash
    }

    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// The slug of the record naming the commit.
    pub fn record(&self) -> &str {
        &self.record
    }
}

/// Every rewrite record of a changelog, indexed.
#[derive(Clone, Debug, Default)]
pub struct Rewrites {
    replacements: BTreeMap<String, Replacement>,
    fallbacks: Vec<Fallback>,
    replaced: Vec<Replaced>,
}

impl Rewrites {
    /// The replace pairs, keyed by the old commit.
    pub fn replacements(&self) -> impl Iterator<Item = &Replacement> {
        self.replacements.values()
    }

    /// The fallbacks, in path order of their records.
    pub fn fallbacks(&self) -> &[Fallback] {
        &self.fallbacks
    }

    /// Every replaced commit with its stored committer date, by hash.
    pub fn replaced(&self) -> &[Replaced] {
        &self.replaced
    }

    /// `hash` followed through the replace pairs, with the records each
    /// step came from; `hash` itself and no record when no pair names
    /// it. Conflict-free rewrites never loop, and chains are capped at
    /// [`MAX_CHAIN`].
    pub fn follow<'a>(&'a self, hash: &'a str) -> (&'a str, Vec<&'a str>) {
        let mut at = hash;
        let mut records = Vec::new();
        while let Some(pair) = self.replacements.get(at) {
            if records.len() == MAX_CHAIN {
                break;
            }
            records.push(pair.record.as_str());
            at = &pair.to;
        }
        (at, records)
    }

    /// The commit `raw` stands for by the rewrite records alone, without
    /// asking a repository: followed through the replace pairs; or, when
    /// no pair names it, re-pointed by a fallback covering `change` that
    /// lists it as replaced. Any other ref stands for itself as written.
    /// A release ref, `change` of `None`, never takes a fallback.
    pub fn declared(&self, change: Option<&str>, raw: &str) -> (String, Via) {
        let (followed, records) = self.follow(raw);
        let replaced: Vec<String> = records.iter().map(|&slug| slug.to_owned()).collect();
        if !replaced.is_empty() {
            return (followed.to_owned(), Via::Replace(replaced));
        }
        let listed = change.and_then(|slug| {
            self.fallbacks_for(slug)
                .find(|fallback| fallback.replaced.iter().any(|hash| hash == raw))
        });
        match listed {
            Some(fallback) => (
                self.follow(&fallback.to).0.to_owned(),
                Via::Fallback {
                    replaced,
                    record: fallback.record.clone(),
                },
            ),
            None => (raw.to_owned(), Via::Direct),
        }
    }

    /// The fallbacks covering the change `slug`, in path order.
    pub fn fallbacks_for<'a>(&'a self, slug: &'a str) -> impl Iterator<Item = &'a Fallback> {
        self.fallbacks
            .iter()
            .filter(move |fallback| fallback.covers(slug))
    }

    /// The squash commits: every commit a record names as a
    /// replacement, with the records naming it.
    pub fn squashes(&self) -> BTreeMap<&str, BTreeSet<&str>> {
        let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for pair in self.replacements.values() {
            found.entry(&pair.to).or_default().insert(&pair.record);
        }
        for fallback in &self.fallbacks {
            found
                .entry(&fallback.to)
                .or_default()
                .insert(&fallback.record);
        }
        found
    }
}

/// The rewrite index of `index`, and every conflict between its
/// records: one old commit mapped to two replacements, two fallbacks
/// with different targets whose scopes cover one declared change, and a
/// replace chain that loops or exceeds [`MAX_CHAIN`].
pub fn rewrites(index: &Index) -> (Rewrites, Vec<Problem>) {
    rewrites_with(index, &ChangeFacts::of(index))
}

/// [`rewrites`], the change records' slugs and refs taken from
/// `changes`, so the change documents need not be in `index`.
pub fn rewrites_with(index: &Index, changes: &ChangeFacts) -> (Rewrites, Vec<Problem>) {
    let mut problems = Vec::new();
    let mut rewrites = Rewrites::default();
    for entry in index.family(Family::Rewrites) {
        for value in entry.values() {
            let ItemKind::Rewrite(record) = value else {
                continue;
            };
            let slug = record.slug.as_str();
            for pair in &record.replacements {
                let replacement = Replacement {
                    from: pair.from.as_str().to_owned(),
                    to: pair.to.as_str().to_owned(),
                    committed: pair.committed.as_str().to_owned(),
                    record: slug.to_owned(),
                    path: entry.path().to_path_buf(),
                };
                rewrites.replaced.push(Replaced {
                    hash: replacement.from.clone(),
                    committed: replacement.committed.clone(),
                    record: slug.to_owned(),
                });
                match rewrites.replacements.get(&replacement.from) {
                    Some(earlier) if earlier.to != replacement.to => {
                        problems.push(Problem::new(
                            replacement.path.clone(),
                            &diagnostics::CONFLICTING_REPLACEMENT,
                            format!(
                                "rewrite {slug} maps {} to {}, but rewrite {} maps it to {}",
                                replacement.from, replacement.to, earlier.record, earlier.to
                            ),
                        ));
                    }
                    Some(_) => {}
                    None => {
                        rewrites
                            .replacements
                            .insert(replacement.from.clone(), replacement);
                    }
                }
            }
            if let Some(fallback) = &record.fallback {
                for commit in &fallback.replaced {
                    rewrites.replaced.push(Replaced {
                        hash: commit.hash.as_str().to_owned(),
                        committed: commit.committed.as_str().to_owned(),
                        record: slug.to_owned(),
                    });
                }
                rewrites.fallbacks.push(Fallback {
                    to: fallback.to.as_str().to_owned(),
                    scope: fallback.changes.clone(),
                    replaced: fallback
                        .replaced
                        .iter()
                        .map(|commit| commit.hash.as_str().to_owned())
                        .collect(),
                    record: slug.to_owned(),
                    path: entry.path().to_path_buf(),
                });
            }
        }
    }
    rewrites.replaced.sort();
    rewrites.replaced.dedup();
    problems.extend(overlapping(changes, &rewrites));
    problems.extend(chains(&rewrites));
    problems.extend(
        unused_with(index, changes, &rewrites)
            .into_iter()
            .map(|pair| {
                Problem::new(
                    pair.path.to_path_buf(),
                    &diagnostics::UNUSED_REPLACEMENT,
                    format!(
                        "rewrite {} replaces {}, which no change or release ref names",
                        pair.record, pair.from
                    ),
                )
            }),
    );
    problems.sort();
    (rewrites, problems)
}

/// Every replace pair whose old commit no change or release ref names,
/// directly or through a chain another named ref passes. The pair
/// stays: another branch may still hold items that reference it.
pub fn unused<'a>(index: &Index, rewrites: &'a Rewrites) -> Vec<&'a Replacement> {
    unused_with(index, &ChangeFacts::of(index), rewrites)
}

fn unused_with<'a>(
    index: &Index,
    changes: &ChangeFacts,
    rewrites: &'a Rewrites,
) -> Vec<&'a Replacement> {
    let mut named: BTreeSet<&str> = changes.refs().iter().map(String::as_str).collect();
    named.extend(
        index
            .family(Family::Releases)
            .flat_map(|entry| entry.values())
            .filter_map(|value| match value {
                ItemKind::Release(release) => release
                    .sealed
                    .as_ref()
                    .and_then(|seal| seal.at.as_ref())
                    .map(|at| at.as_str()),
                _ => None,
            }),
    );
    let mut reported: BTreeSet<&str> = BTreeSet::new();
    for raw in &named {
        let mut at = *raw;
        while let Some(pair) = rewrites.replacements.get(at) {
            if !reported.insert(pair.from.as_str()) {
                break;
            }
            at = pair.to.as_str();
        }
    }
    rewrites
        .replacements
        .values()
        .filter(|pair| !reported.contains(pair.from.as_str()))
        .collect()
}

/// Two fallbacks with different targets that cover one declared change.
fn overlapping(changes: &ChangeFacts, rewrites: &Rewrites) -> Vec<Problem> {
    let slugs = changes.slugs();
    let mut problems = Vec::new();
    for (at, first) in rewrites.fallbacks.iter().enumerate() {
        for second in &rewrites.fallbacks[at + 1..] {
            if first.to == second.to {
                continue;
            }
            if let Some(slug) = slugs
                .iter()
                .find(|slug| first.covers(slug) && second.covers(slug))
            {
                problems.push(Problem::new(
                    second.path.clone(),
                    &diagnostics::OVERLAPPING_FALLBACKS,
                    format!(
                        "fallbacks of rewrites {} and {} both cover change {slug}, but re-point it to {} and {}",
                        first.record, second.record, first.to, second.to
                    ),
                ));
            }
        }
    }
    problems
}

/// Every replace chain that returns to a commit it passed, or runs
/// longer than [`MAX_CHAIN`], reported once at the record of its first
/// pair in path order.
fn chains(rewrites: &Rewrites) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut reported: BTreeSet<&str> = BTreeSet::new();
    for start in rewrites.replacements.values() {
        if reported.contains(start.from.as_str()) {
            continue;
        }
        let mut seen: Vec<&str> = vec![&start.from];
        let mut at = start.to.as_str();
        let verdict = loop {
            if seen.contains(&at) {
                break Some(format!(
                    "the replace chain {} -> {at} loops",
                    seen.join(" -> ")
                ));
            }
            if seen.len() > MAX_CHAIN {
                break Some(format!(
                    "the replace chain from {} passes more than {MAX_CHAIN} replacements",
                    start.from
                ));
            }
            let Some(next) = rewrites.replacements.get(at) else {
                break None;
            };
            seen.push(at);
            at = &next.to;
        };
        if let Some(message) = verdict {
            reported.extend(seen.iter().copied());
            problems.push(Problem::new(
                start.path.clone(),
                &diagnostics::REPLACE_CYCLE,
                message,
            ));
        }
    }
    problems
}

/// Whether one of `patterns`, change slugs or slug patterns as a
/// fallback's scope writes them, covers the change `slug`.
pub fn covers(patterns: &[String], slug: &str) -> bool {
    patterns.iter().any(|pattern| matches(pattern, slug))
}

/// Whether `slug` matches `pattern`, where `*` stands for any run of
/// characters and every other character for itself.
fn matches(pattern: &str, slug: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else {
        return pattern == slug;
    };
    let Some(mut tail) = slug.strip_prefix(head) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or_default();
    for part in parts {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.len() >= last.len() && tail.ends_with(last)
}
