//! The `markdown` target: `CHANGELOG.md` for readers, from the default
//! selection, each line's releases in proximity tiers, the same bytes
//! for the same records. A component filter keeps what reaches the
//! named components, with their notes.

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::types::{Item, Release as Record};
use serde_json::{Value, json};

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

/// The tier of each kept record, newest first. The current release is
/// in full; a stable one's tier counts its place among stable releases,
/// so a current prerelease takes no stable slot.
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

/// The longest line written: markdownlint's default line length.
const WIDTH: usize = 80;

/// The file's title, its one top-level heading.
const TITLE: &str = "# Changelog";

/// The file's contents: the title, then each line's releases, under a
/// heading per line when there are several.
pub(crate) fn render(model: &Model<'_>, trace: bool) -> String {
    let documents = ndjson::documents(model.index);
    let lines = shown(model);
    let headed = lines.len() > 1;
    let level = if headed { 3 } else { 2 };
    let mut blocks: Vec<String> = Vec::new();
    if !lines.is_empty() {
        blocks.push(TITLE.to_owned());
    }
    for (name, kept_list) in lines {
        if headed {
            blocks.push(format!("## {name}"));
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
                let text = format!(
                    "{} ({}): {}",
                    kept.release.version(),
                    ndjson::day(kept.release.date()),
                    one_line(summary)
                );
                older.push(wrap(&text, "- ", "  "));
            } else {
                release(model, &documents, kept, tier, level, &mut blocks);
            }
        }
        if !older.is_empty() {
            blocks.push(format!("{} Older releases", hashes(level)));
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
            release(model, &documents, kept, Tier::Full, 2, &mut blocks);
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
    level: usize,
    blocks: &mut Vec<String>,
) {
    let record = documents
        .records
        .get(&(kept.release.line(), kept.release.version()))
        .copied();
    let summary = record.map_or("", |record| record.summary.as_str());
    blocks.push(heading(kept, level));
    if !kept.stable {
        let marker = format!("_Prerelease on the {} channel._", kept.release.channel());
        blocks.push(wrap(&marker, "", ""));
    }
    if !summary.is_empty() {
        blocks.push(wrap(summary, "", ""));
    }
    let view = View::of(model, documents, kept, record);
    let entries = entries(model, documents, kept, &view);
    if tier == Tier::Full {
        full(model, documents, kept, &view, &entries, level + 1, blocks);
    } else if !entries.is_empty() {
        blocks.push(bullets(entries.iter().map(|entry| entry.text)));
    }
}

fn hashes(level: usize) -> String {
    "#".repeat(level)
}

fn heading(kept: &Kept<'_>, level: usize) -> String {
    format!(
        "{} {} ({})",
        hashes(level),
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
    level: usize,
    blocks: &mut Vec<String>,
) {
    for paragraph in &view.paragraphs {
        if !paragraph.trim().is_empty() {
            blocks.push(wrap(paragraph, "", ""));
        }
    }
    for (category, texts) in grouped(model, entries) {
        blocks.push(format!(
            "{} {}",
            hashes(level),
            one_line(label(model, category))
        ));
        blocks.push(bullets(texts.into_iter()));
    }
    let migrations = migrations(model, documents, kept, view);
    if !migrations.is_empty() {
        blocks.push(format!("{} Migration", hashes(level)));
        blocks.push(bullets(migrations.into_iter()));
    }
}

/// The entries' texts by category: the configuration's categories in
/// its order, then any other by name.
fn grouped<'e>(model: &Model<'_>, entries: &'e [Entry<'_>]) -> Vec<(&'e str, Vec<&'e str>)> {
    let mut by_category: BTreeMap<usize, (&str, Vec<&str>)> = BTreeMap::new();
    let order = model.config.category_names();
    let mut others: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in entries {
        match order.iter().position(|known| *known == entry.category) {
            Some(at) => by_category
                .entry(at)
                .or_insert_with(|| (entry.category.as_str(), Vec::new()))
                .1
                .push(entry.text),
            None => others
                .entry(entry.category.as_str())
                .or_default()
                .push(entry.text),
        }
    }
    by_category.into_values().chain(others).collect()
}

/// A category's label, as the configuration declares it.
fn label<'m>(model: &'m Model<'_>, category: &'m str) -> &'m str {
    model
        .config
        .category(category)
        .map_or(category, |declared| declared.label.as_str())
}

/// The migration notes of the changes the release shows.
fn migrations<'d>(
    model: &Model<'_>,
    documents: &'d Documents<'_>,
    kept: &Kept<'_>,
    view: &View<'_>,
) -> Vec<&'d str> {
    sorted(model, &kept.changes)
        .into_iter()
        .filter(|slug| view.shows(slug))
        .filter_map(|slug| documents.changes.get(slug.as_str()))
        .filter_map(|change| change.migration.as_ref().map(|text| text.as_str()))
        .collect()
}

/// A release's notes as a deploy form is handed them: the summary,
/// the paragraphs, the entries by category and the migration notes, as
/// data; the same rendered as markdown (as the release renders in full,
/// without its heading, its sections under `##`) and as plain text
/// (nothing wrapped, each entry on one line).
pub(super) fn notes(model: &Model<'_>, documents: &Documents<'_>, kept: &Kept<'_>) -> Value {
    let record = documents
        .records
        .get(&(kept.release.line(), kept.release.version()))
        .copied();
    let summary = record.map_or("", |record| record.summary.as_str());
    let view = View::of(model, documents, kept, record);
    let entries = entries(model, documents, kept, &view);
    let sections = grouped(model, &entries);
    let migrations = migrations(model, documents, kept, &view);
    let paragraphs: Vec<String> = view
        .paragraphs
        .iter()
        .map(|paragraph| verbatim(paragraph))
        .filter(|paragraph| !paragraph.is_empty())
        .collect();
    let mut blocks: Vec<String> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    if !summary.trim().is_empty() {
        blocks.push(wrap(summary, "", ""));
        plain.push(one_line(summary));
    }
    for paragraph in &paragraphs {
        blocks.push(wrap(paragraph, "", ""));
        plain.push(paragraph.clone());
    }
    let mut listed = |title: &str, texts: &[&str]| {
        blocks.push(format!("## {}", one_line(title)));
        blocks.push(bullets(texts.iter().copied()));
        let items: Vec<String> = texts
            .iter()
            .map(|text| format!("- {}", one_line(text)))
            .collect();
        plain.push(format!("{}:\n{}", one_line(title), items.join("\n")));
    };
    for (category, texts) in &sections {
        listed(label(model, category), texts);
    }
    if !migrations.is_empty() {
        listed("Migration", &migrations);
    }
    json!({
        "summary": verbatim(summary),
        "paragraphs": paragraphs,
        "sections": sections
            .iter()
            .map(|(category, texts)| json!({
                "category": category,
                "label": one_line(label(model, category)),
                "items": texts.iter().map(|text| verbatim(text)).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
        "migrations": migrations.iter().map(|text| verbatim(text)).collect::<Vec<_>>(),
        "markdown": finish(&blocks),
        "text": finish(&plain),
    })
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
        .filter(|release| {
            model
                .branch
                .state(model.releases, model.config)
                .counts(release)
        })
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
        .map(|text| wrap(text, "- ", "  "))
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

/// Authored text filled to `WIDTH` at spaces, the first line after
/// `first` and the rest after `rest` to keep list items whole. Code,
/// headings and table rows are kept as written.
fn wrap(text: &str, first: &str, rest: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<&str> = None;
    for (at, line) in verbatim(text).split('\n').enumerate() {
        let prefix = if at == 0 { first } else { rest };
        if line.is_empty() {
            out.push(prefix.trim_end().to_owned());
            continue;
        }
        let body = line.trim_start();
        let indent = &line[..line.len() - body.len()];
        if let Some(marker) = fence {
            if body.starts_with(marker) {
                fence = None;
            }
            out.push(format!("{prefix}{line}"));
            continue;
        }
        if let Some(marker) = ["```", "~~~"].into_iter().find(|m| body.starts_with(m)) {
            fence = Some(marker);
            out.push(format!("{prefix}{line}"));
            continue;
        }
        if indent.len() >= 4 || body.starts_with('#') || body.starts_with('|') {
            out.push(format!("{prefix}{line}"));
            continue;
        }
        let lead = format!("{prefix}{indent}");
        let hang = format!("{rest}{indent}{}", " ".repeat(marker_width(body)));
        fill(&units(body), &lead, &hang, &mut out);
    }
    out.join("\n")
}

/// The width of the list marker `line` opens with, 0 when none.
fn marker_width(line: &str) -> usize {
    if ["- ", "* ", "+ "].iter().any(|m| line.starts_with(m)) {
        return 2;
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let after = &line[digits..];
    if (1..=9).contains(&digits) && (after.starts_with(". ") || after.starts_with(") ")) {
        digits + 2
    } else {
        0
    }
}

/// Packs `units` greedily into lines of `WIDTH`. A unit without spaces
/// is never broken: overrunning with no space after is what markdownlint
/// allows. A code span too long for any line breaks at its spaces, which
/// it renders the same.
fn fill(units: &[String], lead: &str, hang: &str, out: &mut Vec<String>) {
    let room = WIDTH.saturating_sub(hang.chars().count());
    let units: Vec<(String, bool)> = units
        .iter()
        .flat_map(|unit| {
            if unit.chars().count() > room && unit.contains(' ') {
                glue(pieces(unit))
            } else {
                vec![(unit.clone(), false)]
            }
        })
        .collect();
    let mut line = lead.to_owned();
    let mut width = lead.chars().count();
    let mut empty = true;
    for (unit, inside) in &units {
        let size = unit.chars().count();
        if empty {
            empty = false;
        } else if width + 1 + size <= WIDTH {
            line.push(' ');
            width += 1;
        } else {
            // A line starting inside a code span is a lazy continuation,
            // which markdown formatters print at column 0.
            let start = if *inside { "" } else { hang };
            out.push(std::mem::replace(&mut line, start.to_owned()));
            width = start.chars().count();
        }
        line.push_str(unit);
        width += size;
    }
    out.push(line);
}

/// The words of one line, split at spaces outside code spans, with a
/// word that would open a block at a line start, or follows a trailing
/// backslash, kept on its neighbour's line.
fn units(line: &str) -> Vec<String> {
    let words = words(line).into_iter().map(|word| (word, false)).collect();
    glue(words).into_iter().map(|(unit, _)| unit).collect()
}

/// `words` with each that would open a block, or follow a trailing
/// backslash, joined to the word before it. Each keeps whether it
/// starts inside a code span.
fn glue(words: Vec<(&str, bool)>) -> Vec<(String, bool)> {
    let mut units: Vec<(String, bool)> = Vec::new();
    let mut after_backslash = false;
    for (word, inside) in words {
        let joined = after_backslash || opens_block(word);
        match units.last_mut() {
            Some((last, _)) if joined => {
                last.push(' ');
                last.push_str(word);
            }
            _ => units.push((word.to_owned(), inside)),
        }
        after_backslash = word.ends_with('\\');
    }
    units
}

/// The parts of `unit` between its single spaces, each with whether it
/// starts inside a code span; a run of spaces is kept inside a part,
/// since a break there would change a code span.
fn pieces(unit: &str) -> Vec<(&str, bool)> {
    let spans = spans(unit);
    let inside = |at: usize| spans.iter().any(|&(open, close)| open < at && at < close);
    let bytes = unit.as_bytes();
    let mut parts = Vec::new();
    let mut from = 0;
    for at in 1..bytes.len().saturating_sub(1) {
        if bytes[at] == b' ' && bytes[at - 1] != b' ' && bytes[at + 1] != b' ' {
            parts.push((&unit[from..at], inside(from)));
            from = at + 1;
        }
    }
    parts.push((&unit[from..], inside(from)));
    parts
}

/// The byte ranges of the code spans in `text`, backticks included.
fn spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'`' {
            let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
            match closing(bytes, at + run, run) {
                Some(close) => {
                    found.push((at, close + run));
                    at = close + run;
                }
                None => at += run,
            }
        } else {
            at += 1;
        }
    }
    found
}

/// The space-separated words of `line`, a code span always whole.
fn words(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b' ' => {
                if let Some(from) = start.take() {
                    words.push(&line[from..at]);
                }
                at += 1;
            }
            b'`' => {
                start.get_or_insert(at);
                let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at += run;
                if let Some(close) = closing(bytes, at, run) {
                    at = close + run;
                }
            }
            _ => {
                start.get_or_insert(at);
                at += 1;
            }
        }
    }
    if let Some(from) = start {
        words.push(&line[from..]);
    }
    words
}

/// Where the backtick run of exactly `run` closing a code span opened
/// before `from` starts, if any.
fn closing(bytes: &[u8], from: usize, run: usize) -> Option<usize> {
    let mut at = from;
    while at < bytes.len() {
        if bytes[at] == b'`' {
            let length = bytes[at..].iter().take_while(|b| **b == b'`').count();
            if length == run {
                return Some(at);
            }
            at += length;
        } else {
            at += 1;
        }
    }
    None
}

/// Whether `word` at the start of a line would begin a block and so
/// end the paragraph or list item it continues.
fn opens_block(word: &str) -> bool {
    let rule = word
        .chars()
        .all(|c| matches!(c, '-' | '=' | '*' | '+' | '_'));
    let digits = word.bytes().take_while(u8::is_ascii_digit).count();
    let ordered = digits > 0 && matches!(&word[digits..], "." | ")");
    rule || ordered
        || word.starts_with('#')
        || word.starts_with('>')
        || word.starts_with('|')
        || word.starts_with("```")
        || word.starts_with("~~~")
        || (word.starts_with('<') && !word.contains("://"))
}
