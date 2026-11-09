//! The `markdown` target: `CHANGELOG.md` for readers, from the default
//! selection, each line's releases in proximity tiers, the same bytes
//! for the same records. A component filter keeps what reaches the
//! named components, with their notes.

use std::collections::{BTreeMap, BTreeSet};

use changelog_proc::types::{Item, Release as Record};

use super::Model;
use super::ndjson::{self, Documents};
use super::select::Kept;

/// Stable releases besides the current one rendered in full.
const FULL: usize = 2;
/// The last stable release, counted from the newest, given a condensed
/// summary; older ones get a single line.
const CONDENSED: usize = 10;

/// How much of a release is rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    Full,
    Condensed,
    Line,
}

impl Tier {
    fn word(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Condensed => "condensed",
            Self::Line => "line",
        }
    }
}

/// The tier of each of a line's kept records, in their newest-first
/// order. The current release is always in full; every stable release
/// counts its position among the line's stable releases, the current
/// one included when it is stable, so a current prerelease takes no
/// stable slot.
fn tiers(kept: &[&Kept<'_>]) -> Vec<Tier> {
    let mut stable = 0;
    let mut others = 0;
    kept.iter()
        .map(|entry| {
            if entry.stable {
                stable += 1;
            }
            if entry.current {
                return Tier::Full;
            }
            if !entry.stable {
                return Tier::Line;
            }
            others += 1;
            if others <= FULL {
                Tier::Full
            } else if stable <= CONDENSED {
                Tier::Condensed
            } else {
                Tier::Line
            }
        })
        .collect()
}

/// One entry a release lists: its text and the category it is under.
struct Entry<'d> {
    category: String,
    text: &'d str,
}

/// Each line's kept records the export shows, lines with none left out.
fn shown<'m, 'r>(model: &'m Model<'r>) -> Vec<(&'m String, Vec<&'m Kept<'r>>)> {
    model
        .selection
        .lines
        .iter()
        .map(|(name, line)| {
            let shown: Vec<&Kept<'_>> = line
                .kept
                .iter()
                .filter(|kept| ndjson::member(model, kept))
                .collect();
            (name, shown)
        })
        .filter(|(_, kept)| !kept.is_empty())
        .collect()
}

/// The file's contents.
pub(crate) fn render(model: &Model<'_>, trace: bool) -> String {
    let documents = ndjson::documents(model.index);
    let lines = shown(model);
    let headed = lines.len() > 1;
    let mut blocks: Vec<String> = Vec::new();
    for (name, kept_list) in lines {
        if headed {
            blocks.push(format!("# {name}"));
        }
        let mut older: Vec<String> = Vec::new();
        for (kept, tier) in kept_list.iter().copied().zip(tiers(&kept_list)) {
            if trace {
                eprintln!(
                    "trace: export markdown {name} {} tier={}",
                    kept.release.version(),
                    tier.word()
                );
            }
            if tier == Tier::Line {
                let summary = documents
                    .records
                    .get(&(kept.release.line(), kept.release.version()))
                    .map_or("", |record| record.summary.as_str());
                older.push(format!(
                    "- {} ({}): {}",
                    kept.release.version(),
                    ndjson::day(kept.release.date()),
                    one_line(summary)
                ));
            } else {
                release(model, &documents, kept, tier, &mut blocks);
            }
        }
        if !older.is_empty() {
            blocks.push("## Older releases".to_owned());
            blocks.push(older.join("\n"));
        }
    }
    finish(&blocks)
}

/// One file per kept record, each in full under its line's heading,
/// keyed by its path under the output directory:
/// `changelog/<line>/<version>.md`. The set is the records the single
/// file keeps.
pub(crate) fn tree(model: &Model<'_>) -> BTreeMap<String, String> {
    let documents = ndjson::documents(model.index);
    let mut files = BTreeMap::new();
    for (name, kept_list) in shown(model) {
        for kept in kept_list {
            let mut blocks = vec![format!("# {name}")];
            release(model, &documents, kept, Tier::Full, &mut blocks);
            files.insert(
                format!("changelog/{name}/{}.md", kept.release.version()),
                finish(&blocks),
            );
        }
    }
    files
}

/// The blocks joined by blank lines, ending in one newline unless empty.
fn finish(blocks: &[String]) -> String {
    let mut out = blocks.join("\n\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// A release in full or condensed: its heading, the prerelease marker,
/// the summary, then the full sections or a flat list of its entries.
fn release(
    model: &Model<'_>,
    documents: &Documents<'_>,
    kept: &Kept<'_>,
    tier: Tier,
    blocks: &mut Vec<String>,
) {
    let record = documents
        .records
        .get(&(kept.release.line(), kept.release.version()))
        .copied();
    let summary = record.map_or("", |record| record.summary.as_str());
    blocks.push(heading(kept));
    if !kept.stable {
        blocks.push(format!(
            "_Prerelease on the {} channel._",
            kept.release.channel()
        ));
    }
    if !summary.is_empty() {
        blocks.push(verbatim(summary));
    }
    let view = View::of(model, documents, kept, record);
    let entries = entries(model, documents, kept, &view);
    if tier == Tier::Full {
        full(model, documents, kept, &view, &entries, blocks);
    } else if !entries.is_empty() {
        blocks.push(bullets(entries.iter().map(|entry| entry.text)));
    }
}

fn heading(kept: &Kept<'_>) -> String {
    format!(
        "## {} ({})",
        kept.release.version(),
        ndjson::day(kept.release.date())
    )
}

/// The paragraph, the entries under their categories in configuration
/// order, then the migration notes of the changes attached.
fn full(
    model: &Model<'_>,
    documents: &Documents<'_>,
    kept: &Kept<'_>,
    view: &View<'_>,
    entries: &[Entry<'_>],
    blocks: &mut Vec<String>,
) {
    for paragraph in &view.paragraphs {
        if !paragraph.trim().is_empty() {
            blocks.push(verbatim(paragraph));
        }
    }
    let mut by_category: BTreeMap<usize, (&str, Vec<&str>)> = BTreeMap::new();
    let order = model.config.category_names();
    let mut others: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in entries {
        match order.iter().position(|known| *known == entry.category) {
            Some(at) => by_category
                .entry(at)
                .or_insert_with(|| (order[at], Vec::new()))
                .1
                .push(entry.text),
            None => others
                .entry(entry.category.as_str())
                .or_default()
                .push(entry.text),
        }
    }
    let sections = by_category.into_values().chain(others);
    for (category, texts) in sections {
        let label = model
            .config
            .category(category)
            .map_or(category, |declared| declared.label.as_str());
        blocks.push(format!("### {}", one_line(label)));
        blocks.push(bullets(texts.into_iter()));
    }
    let migrations: Vec<&str> = sorted(model, &kept.changes)
        .into_iter()
        .filter(|slug| view.shows(slug))
        .filter_map(|slug| documents.changes.get(slug.as_str()))
        .filter_map(|change| change.migration.as_ref().map(|text| text.as_str()))
        .collect();
    if !migrations.is_empty() {
        blocks.push("### Migration".to_owned());
        blocks.push(bullets(migrations.into_iter()));
    }
}

/// What one release shows of its record: the paragraphs and the
/// curated items in their categories, the named components' notes in
/// place of the record's own when it has them, and under a component
/// filter which changes are shown at all.
struct View<'d> {
    paragraphs: Vec<&'d str>,
    items: Vec<(String, &'d Item)>,
    /// `None` when nothing is filtered.
    shown: Option<BTreeSet<String>>,
}

impl<'d> View<'d> {
    fn of(
        model: &Model<'_>,
        documents: &'d Documents<'_>,
        kept: &Kept<'_>,
        record: Option<&'d Record>,
    ) -> Self {
        let shown = ndjson::shown_changes(model, kept);
        let line = kept.release.line();
        let version = kept.release.version();
        let notes = ndjson::curated(model, documents, line, version);
        let (paragraphs, items) = if notes.is_empty() {
            let paragraphs = record
                .map(|record| record.paragraph.as_str())
                .into_iter()
                .collect();
            let items = record
                .map(|record| {
                    sections(model, record)
                        .into_iter()
                        .flat_map(|(category, items)| {
                            items.iter().map(move |item| (category.to_owned(), item))
                        })
                        .collect()
                })
                .unwrap_or_default();
            (paragraphs, items)
        } else {
            let paragraphs = notes
                .iter()
                .filter_map(|notes| notes.paragraph.as_ref().map(|text| text.as_str()))
                .collect();
            let items = notes
                .iter()
                .flat_map(|notes| &notes.items)
                .map(|item| {
                    let category = item.covers.as_ref().map_or_else(
                        || default_category(model).to_owned(),
                        |covers| category_of(model, documents, record, covers.written()),
                    );
                    (category, item)
                })
                .collect();
            (paragraphs, items)
        };
        View {
            paragraphs,
            items,
            shown,
        }
    }

    fn shows(&self, slug: &str) -> bool {
        self.shown.as_ref().is_none_or(|shown| shown.contains(slug))
    }
}

/// The category an item covering `slug` is listed under: the record's
/// section that covers the change, else the change's own category.
fn category_of(
    model: &Model<'_>,
    documents: &Documents<'_>,
    record: Option<&Record>,
    slug: &str,
) -> String {
    let declared = record.and_then(|record| {
        sections(model, record)
            .into_iter()
            .find_map(|(category, items)| {
                items
                    .iter()
                    .any(|item| covers(item, slug))
                    .then(|| category.to_owned())
            })
    });
    declared.unwrap_or_else(|| change_category(model, documents, slug).to_owned())
}

/// A change's category, through the configuration defaults.
fn change_category<'d>(model: &'d Model<'_>, documents: &'d Documents<'_>, slug: &str) -> &'d str {
    documents
        .changes
        .get(slug)
        .and_then(|change| change.category.as_ref())
        .map_or_else(|| default_category(model), |category| category.as_str())
}

/// The configuration's default category: where a notes item that
/// covers no change is listed.
fn default_category<'d>(model: &'d Model<'_>) -> &'d str {
    model
        .config
        .defaults()
        .and_then(|d| d.category.as_ref())
        .map_or("changed", |category| category.as_str())
}

/// Whether `item` covers the change `slug`; an item covering none is
/// release prose and covers nothing.
fn covers(item: &Item, slug: &str) -> bool {
    item.covers
        .as_ref()
        .is_some_and(|covers| covers.written() == slug)
}

/// What a release lists: its view's curated items, then the item of
/// the record that included each other attached change, then, for a
/// change no item covers, its summary unless internal.
fn entries<'d>(
    model: &Model<'_>,
    documents: &'d Documents<'_>,
    kept: &Kept<'_>,
    view: &View<'d>,
) -> Vec<Entry<'d>> {
    let mut found = Vec::new();
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    for (category, item) in &view.items {
        if let Some(slug) = item.covers.as_ref().map(|covers| covers.written()) {
            if !view.shows(slug) {
                continue;
            }
            covered.insert(slug);
        }
        found.push(Entry {
            category: category.clone(),
            text: item.text.as_str(),
        });
    }
    let line = kept.release.line();
    let attached: Vec<&String> = sorted(model, &kept.changes)
        .into_iter()
        .filter(|slug| view.shows(slug))
        .collect();
    for slug in &attached {
        if covered.contains(slug.as_str()) {
            continue;
        }
        if let Some((category, text)) = borrowed(model, documents, line, slug) {
            covered.insert(slug.as_str());
            found.push(Entry { category, text });
        }
    }
    let defaults = model.config.defaults();
    for slug in &attached {
        if covered.contains(slug.as_str()) {
            continue;
        }
        let Some(change) = documents.changes.get(slug.as_str()) else {
            continue;
        };
        let impact = change
            .impact
            .or_else(|| defaults.and_then(|d| d.impact))
            .map_or("public", |impact| impact.member());
        if impact == "internal" {
            continue;
        }
        found.push(Entry {
            category: change_category(model, documents, slug).to_owned(),
            text: change.summary.as_str(),
        });
    }
    found
}

/// The record's sections in the configuration's category order, any
/// other section after them by name.
fn sections<'d>(model: &Model<'_>, record: &'d Record) -> Vec<(&'d str, &'d [Item])> {
    let order = model.config.category_names();
    let rank = |name: &str| {
        order
            .iter()
            .position(|known| *known == name)
            .unwrap_or(order.len())
    };
    let mut names: Vec<&String> = record.sections.keys().collect();
    names.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    names
        .into_iter()
        .map(|name| (name.as_str(), record.sections[name].items.as_slice()))
        .collect()
}

/// The curated item for `slug` in the newest record of `line` that
/// includes it and counts as released on the export's branch: from
/// that record's notes for a named component when one covers it, else
/// from its sections.
fn borrowed<'d>(
    model: &Model<'_>,
    documents: &'d Documents<'_>,
    line: &str,
    slug: &str,
) -> Option<(String, &'d str)> {
    model
        .releases
        .line(line)
        .iter()
        .filter(|release| model.branch.releases(release, model.config))
        .filter(|release| release.includes().iter().any(|included| included == slug))
        .find_map(|release| {
            let record = documents.records.get(&(line, release.version())).copied();
            let noted = ndjson::curated(model, documents, line, release.version())
                .into_iter()
                .flat_map(|notes| &notes.items)
                .find(|item| covers(item, slug))
                .map(|item| {
                    (
                        category_of(model, documents, record, slug),
                        item.text.as_str(),
                    )
                });
            noted.or_else(|| {
                sections(model, record?)
                    .into_iter()
                    .find_map(|(category, items)| {
                        items
                            .iter()
                            .find(|item| covers(item, slug))
                            .map(|item| (category.to_owned(), item.text.as_str()))
                    })
            })
        })
}

/// The slugs by (date descending, slug), as the NDJSON orders changes.
fn sorted<'s>(model: &Model<'_>, slugs: &'s BTreeSet<String>) -> Vec<&'s String> {
    let mut all: Vec<&String> = slugs.iter().collect();
    all.sort_by(|a, b| {
        let date = |slug: &String| model.dates.get(slug).map_or("", String::as_str);
        date(b).cmp(date(a)).then_with(|| a.cmp(b))
    });
    all
}

fn bullets<'t>(texts: impl Iterator<Item = &'t str>) -> String {
    texts
        .map(|text| format!("- {}", verbatim(text)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Authored text as written, with line endings made LF, trailing
/// spaces trimmed from every line and trailing blank lines dropped.
fn verbatim(text: &str) -> String {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normal.lines().map(str::trim_end).collect();
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |at| at + 1);
    lines[..end].join("\n")
}

/// Text for a heading or a single-line entry: verbatim, its lines
/// joined by spaces.
fn one_line(text: &str) -> String {
    verbatim(text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
