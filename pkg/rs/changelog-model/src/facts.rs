//! What the release and rewrite checks read of the change records: each
//! change's date directory and its commit refs as written. They come
//! from the indexed change documents, or from a caller that read only
//! that much of them.

use std::collections::{BTreeMap, BTreeSet};

use changelog_proc::ItemKind;

use crate::index::{Family, Identity, Index};

/// The change records as the release and rewrite checks see them.
#[derive(Clone, Debug, Default)]
pub struct ChangeFacts {
    /// Each change's date directory, by slug; `None` for a slug filed
    /// under two dates, which has no single date.
    dates: BTreeMap<String, Option<String>>,
    slugs: BTreeSet<String>,
    refs: BTreeSet<String>,
}

impl ChangeFacts {
    /// The facts of the change documents `index` read.
    pub fn of(index: &Index) -> Self {
        let mut facts = Self::default();
        for entry in index.family(Family::Changes) {
            if let (Some(Identity::Slug(slug)), Some(date)) = (entry.identity(), entry.date()) {
                facts.file(slug, date);
            }
            for value in entry.values() {
                if let ItemKind::Change(change) = value {
                    facts.slugs.insert(change.slug.as_str().to_owned());
                    facts
                        .refs
                        .extend(change.commits.iter().map(|hash| hash.as_str().to_owned()));
                }
            }
        }
        facts
    }

    /// Record one change: its slug, the date directory it is filed
    /// under, and its commit refs as written.
    pub fn insert(&mut self, slug: &str, date: &str, refs: &[String]) {
        self.file(slug, date);
        self.slugs.insert(slug.to_owned());
        self.refs.extend(refs.iter().cloned());
    }

    fn file(&mut self, slug: &str, date: &str) {
        self.dates
            .entry(slug.to_owned())
            .and_modify(|dated| *dated = None)
            .or_insert_with(|| Some(date.to_owned()));
    }

    /// The single date directory `slug` is filed under.
    pub(crate) fn date(&self, slug: &str) -> Option<&str> {
        self.dates.get(slug).and_then(Option::as_deref)
    }

    /// Every declared change slug.
    pub(crate) fn slugs(&self) -> &BTreeSet<String> {
        &self.slugs
    }

    /// Every commit ref a change names, as written.
    pub(crate) fn refs(&self) -> &BTreeSet<String> {
        &self.refs
    }
}
