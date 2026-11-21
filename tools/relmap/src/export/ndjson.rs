//! The `ndjson` target: one header line, then pending changes, then
//! each kept release followed by the changes attached to it, one JSON
//! object per line. A component filter keeps only what reaches the
//! named components.

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::ItemKind;
use changelog_kdl::types::{Change, Notes, Release as Record};
use changelog_model::{Family, Identity, Index, Release, Settled};
use diagnostics::json::{self as encode, EncodeError};
use serde_json::{Map, Value, json};

use super::Model;
use super::select::{self, Reached, Resolved, Selection};

/// The schema identity the header record names.
const SCHEMA: &str = "relmap.changelog/1.0";

/// Which components the records are reduced to.
pub(crate) struct Filter {
    pub(crate) components: BTreeSet<String>,
    pub(crate) direct_only: bool,
}

impl Filter {
    fn active(&self) -> bool {
        !self.components.is_empty()
    }

    /// The reach entries the filter keeps: those to a named component,
    /// direct ones only when asked; every entry when nothing is named.
    fn reach<'r>(&self, reached: &'r [Reached]) -> Vec<&'r Reached> {
        reached
            .iter()
            .filter(|one| !self.active() || self.components.contains(&one.component))
            .filter(|one| !self.direct_only || direct(one))
            .collect()
    }
}

/// Whether a change reaches the component by touching it, not through
/// an edge: the explanation path is the component alone.
fn direct(reached: &Reached) -> bool {
    reached.via.len() == 1
}

/// The declared documents the records are written from.
pub(super) struct Documents<'i> {
    pub(super) changes: BTreeMap<&'i str, &'i Change>,
    pub(super) records: BTreeMap<(&'i str, &'i str), &'i Record>,
    notes: BTreeMap<(&'i str, &'i str), BTreeMap<&'i str, &'i Notes>>,
}

pub(super) fn documents(index: &Index) -> Documents<'_> {
    let mut found = Documents {
        changes: BTreeMap::new(),
        records: BTreeMap::new(),
        notes: BTreeMap::new(),
    };
    for entry in index.entries() {
        for value in entry.values() {
            match (entry.family(), value) {
                (Family::Changes, ItemKind::Change(change)) => {
                    found.changes.insert(change.slug.as_str(), change);
                }
                (Family::Releases, ItemKind::Release(record)) => {
                    found
                        .records
                        .insert((record.line.as_str(), record.version.as_str()), record);
                }
                (Family::Releases, ItemKind::Notes(notes)) => {
                    if let Some(Identity::Notes { line, version, .. }) = entry.identity() {
                        found
                            .notes
                            .entry((line.as_str(), version.as_str()))
                            .or_default()
                            .insert(notes.unit.as_str(), notes);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// `YYYY/MM/DD` as `YYYY-MM-DD`.
pub(crate) fn day(date: &str) -> String {
    date.replace('/', "-")
}

fn release_id(line: &str, version: &str) -> String {
    format!("{line}@{version}")
}

/// The file's lines, header first.
pub(crate) fn render(model: &Model<'_>, state: &Value) -> Result<String, EncodeError> {
    let documents = documents(model.index);
    let mut out = String::new();
    out.push_str(&encode::line(&header(model, state))?);
    let mut pending: Vec<&String> = model.pending.iter().collect();
    sort_changes(&mut pending, &model.dates);
    for slug in pending {
        let reached = model.walked.get(slug).map_or(&[][..], Vec::as_slice);
        if let Some(record) = change(model, &documents, slug, None, reached) {
            out.push_str(&encode::line(&record)?);
        }
    }
    for (kept, line) in releases(&model.selection) {
        let key = (line.to_owned(), kept.release.version().to_owned());
        if !member(model, kept) {
            continue;
        }
        out.push_str(&encode::line(&release(model, &documents, kept))?);
        let mut slugs: Vec<&String> = kept.changes.iter().collect();
        sort_changes(&mut slugs, &model.dates);
        let reach = model.pinned.reach.get(&key);
        let id = release_id(line, kept.release.version());
        for slug in slugs {
            let reached = reach
                .and_then(|changes| changes.get(slug))
                .map_or(&[][..], Vec::as_slice);
            if let Some(record) = change(model, &documents, slug, Some(&id), reached) {
                out.push_str(&encode::line(&record)?);
            }
        }
    }
    Ok(out)
}

/// Whether the filter keeps `kept`: a version file of the release names
/// a filtered component, or nothing is filtered.
pub(super) fn member(model: &Model<'_>, kept: &select::Kept<'_>) -> bool {
    let filter = &model.filter;
    let key = (
        kept.release.line().to_owned(),
        kept.release.version().to_owned(),
    );
    !filter.active()
        || model
            .pinned
            .members
            .get(&key)
            .is_some_and(|members| !members.is_disjoint(&filter.components))
}

/// The curated notes of the release `line` `version` for the filtered
/// components, in component order; none when nothing is filtered.
pub(super) fn curated<'i>(
    model: &Model<'_>,
    documents: &Documents<'i>,
    line: &str,
    version: &str,
) -> Vec<&'i Notes> {
    let Some(notes) = documents.notes.get(&(line, version)) else {
        return Vec::new();
    };
    model
        .filter
        .components
        .iter()
        .filter_map(|component| notes.get(component.as_str()).copied())
        .collect()
}

fn header(model: &Model<'_>, state: &Value) -> Value {
    json!({
        "kind": "header",
        "schema": SCHEMA,
        "scope": {
            "components": model.filter.components,
            "direct_only": model.filter.direct_only,
            "include_pending": model.include_pending,
        },
        "categories": model.config.category_names(),
        "state": state,
    })
}

/// Every kept release with its line, by (date descending, line, version
/// descending).
fn releases<'s, 'r>(selection: &'s Selection<'r>) -> Vec<(&'s select::Kept<'r>, &'s str)> {
    let mut all: Vec<(&select::Kept<'r>, &str)> = selection
        .lines
        .iter()
        .flat_map(|(line, chosen)| chosen.kept.iter().map(move |kept| (kept, line.as_str())))
        .collect();
    all.sort_by(|(a, a_line), (b, b_line)| {
        b.release
            .date()
            .cmp(a.release.date())
            .then_with(|| a_line.cmp(b_line))
            .then_with(|| b.release.parsed().cmp(&a.release.parsed()))
            .then_with(|| b.release.version().cmp(a.release.version()))
    });
    all
}

/// By (date descending, id).
fn sort_changes(slugs: &mut [&String], dates: &BTreeMap<String, String>) {
    slugs.sort_by(|a, b| {
        let date = |slug: &String| dates.get(slug).cloned().unwrap_or_default();
        date(b).cmp(&date(a)).then_with(|| a.cmp(b))
    });
}

fn release(model: &Model<'_>, documents: &Documents<'_>, kept: &select::Kept<'_>) -> Value {
    let release: &Release = kept.release;
    let (line, version) = (release.line(), release.version());
    let mut fields = Map::new();
    fields.insert("kind".into(), json!("release"));
    fields.insert("id".into(), json!(release_id(line, version)));
    fields.insert("line".into(), json!(line));
    fields.insert("version".into(), json!(version));
    fields.insert("channel".into(), json!(release.channel()));
    fields.insert("date".into(), json!(day(release.date())));
    fields.insert(
        "source".into(),
        json!(crate::paths::shown(model.root, release.path())),
    );
    fields.insert("stable".into(), json!(kept.stable));
    fields.insert("current".into(), json!(kept.current));
    for (field, earlier) in [("base", release.base()), ("promotes", release.promotes())] {
        if let Some(earlier) = earlier {
            fields.insert(field.into(), json!(release_id(line, earlier)));
        }
    }
    if let Some(at) = release.sealed() {
        fields.insert("sealed_at".into(), json!(at));
    }
    let shown = shown_changes(model, kept);
    if let Some(record) = documents.records.get(&(line, version)) {
        fields.insert("summary".into(), json!(record.summary.as_str()));
        fields.insert("paragraph".into(), json!(record.paragraph.as_str()));
        fields.insert(
            "sections".into(),
            sections(record, model.config, shown.as_ref()),
        );
        fields.insert(
            "compat".into(),
            Value::Array(
                record
                    .compat
                    .iter()
                    .map(|compat| json!({ "line": compat.line.as_str(), "range": compat.range.as_str() }))
                    .collect(),
            ),
        );
        fields.insert(
            "deferrals".into(),
            Value::Array(
                record
                    .deferrals
                    .iter()
                    .map(|deferral| {
                        json!({
                            "changes": deferral.changes.iter().map(|change| change.written()).collect::<Vec<_>>(),
                            "reason": deferral.reason.as_str(),
                        })
                    })
                    .collect(),
            ),
        );
    }
    let key = (line.to_owned(), version.to_owned());
    let notes = documents.notes.get(&(line, version));
    let components: Vec<Value> = model
        .pinned
        .members
        .get(&key)
        .into_iter()
        .flatten()
        .filter(|member| !model.filter.active() || model.filter.components.contains(*member))
        .map(|member| {
            let mut view = Map::new();
            view.insert("component".into(), json!(member));
            if let Some(curated) = notes.and_then(|notes| notes.get(member.as_str())) {
                let mut curated_view = Map::new();
                if let Some(paragraph) = &curated.paragraph {
                    curated_view.insert("paragraph".into(), json!(paragraph.as_str()));
                }
                curated_view.insert(
                    "items".into(),
                    Value::Array(items(&curated.items, shown.as_ref())),
                );
                view.insert("notes".into(), Value::Object(curated_view));
            }
            Value::Object(view)
        })
        .collect();
    fields.insert("components".into(), Value::Array(components));
    if let Some((latest, count)) = select::connected(&kept.carries, &model.commits, &model.dates) {
        fields.insert(
            "commits".into(),
            json!({ "latest": latest, "count": count }),
        );
    }
    Value::Object(fields)
}

/// Under a filter, the changes of `kept` that reach a named component
/// in it; `None` when nothing is filtered.
pub(super) fn shown_changes(
    model: &Model<'_>,
    kept: &select::Kept<'_>,
) -> Option<BTreeSet<String>> {
    if !model.filter.active() {
        return None;
    }
    let key = (
        kept.release.line().to_owned(),
        kept.release.version().to_owned(),
    );
    let reach = model.pinned.reach.get(&key);
    Some(
        kept.carries
            .iter()
            .filter(|slug| {
                let reached = reach
                    .and_then(|changes| changes.get(*slug))
                    .map_or(&[][..], Vec::as_slice);
                !model.filter.reach(reached).is_empty()
            })
            .cloned()
            .collect(),
    )
}

/// The record's sections in the configuration's category order, any
/// other section after them by name. Under a filter, an item covering
/// a change outside `shown` is dropped, and so is a section left empty;
/// an item covering no change is release prose and always kept.
fn sections(record: &Record, config: &Settled, shown: Option<&BTreeSet<String>>) -> Value {
    let order = config.category_names();
    let rank = |name: &str| {
        order
            .iter()
            .position(|known| *known == name)
            .unwrap_or(order.len())
    };
    let mut names: Vec<&String> = record.sections.keys().collect();
    names.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    Value::Array(
        names
            .into_iter()
            .filter_map(|name| {
                let kept = items(&record.sections[name].items, shown);
                (!kept.is_empty()).then(|| json!({ "category": name, "items": kept }))
            })
            .collect(),
    )
}

fn items(items: &[changelog_kdl::types::Item], shown: Option<&BTreeSet<String>>) -> Vec<Value> {
    items
        .iter()
        .filter(|item| {
            item.covers
                .as_ref()
                .is_none_or(|covers| shown.is_none_or(|shown| shown.contains(covers.written())))
        })
        .map(|item| {
            let mut fields = Map::new();
            fields.insert("text".into(), json!(item.text.as_str()));
            if let Some(covers) = &item.covers {
                fields.insert("covers".into(), json!(covers.written()));
            }
            Value::Object(fields)
        })
        .collect()
}

/// The change record of `slug`, attached to `release` (`None` when
/// pending), or `None` when the filter leaves it out.
fn change(
    model: &Model<'_>,
    documents: &Documents<'_>,
    slug: &str,
    release: Option<&str>,
    reached: &[Reached],
) -> Option<Value> {
    let kept = model.filter.reach(reached);
    if model.filter.active() && kept.is_empty() {
        return None;
    }
    let declared = documents.changes.get(slug)?;
    let mut fields = Map::new();
    fields.insert("kind".into(), json!("change"));
    fields.insert("id".into(), json!(slug));
    if let Some(date) = model.dates.get(slug) {
        fields.insert("date".into(), json!(day(date)));
    }
    fields.insert("release".into(), json!(release));
    fields.insert("summary".into(), json!(declared.summary.as_str()));
    let defaults = model.config.defaults();
    let category = declared
        .category
        .as_ref()
        .map(|category| category.as_str().to_owned())
        .or_else(|| {
            defaults
                .and_then(|d| d.category.as_ref())
                .map(|category| category.as_str().to_owned())
        });
    if let Some(category) = category {
        fields.insert("category".into(), json!(category));
    }
    let impact = declared
        .impact
        .or_else(|| defaults.and_then(|d| d.impact))
        .map_or("public", |impact| impact.member());
    fields.insert("impact".into(), json!(impact));
    if let Some(detail) = &declared.detail {
        fields.insert("detail".into(), json!(detail.as_str()));
    }
    if let Some(migration) = &declared.migration {
        fields.insert("migration".into(), json!(migration.as_str()));
    }
    let notes: Vec<Value> = declared
        .notes
        .iter()
        .filter(|note| !model.filter.active() || model.filter.components.contains(&note.unit))
        .map(|note| json!({ "unit": note.unit, "text": note.text.as_str() }))
        .collect();
    fields.insert("notes".into(), Value::Array(notes));
    fields.insert(
        "affected".into(),
        Value::Array(
            kept.iter()
                .map(|one| json!({ "component": one.component, "via": one.via, "direct": direct(one) }))
                .collect(),
        ),
    );
    let commits: &[Resolved] = model.commits.get(slug).map_or(&[], Vec::as_slice);
    fields.insert("commits".into(), json!(select::distinct(commits)));
    Some(Value::Object(fields))
}
