//! `relmap affected`: what one change means for every unit. The change
//! is a declared one, by id, or a hypothetical one given by the paths
//! it touches; either is judged from the map and the changelog's
//! declarations alone.

use std::collections::BTreeSet;

use changelog_kdl::types::Change;
use map_kdl::types::ArtifactKind;
use map_model::{
    Affected, Bump, Impact, LineVerdict, Outcome, Request, Seed, StopReason, UnitOutcome,
};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet::{self, Declared, Mapped};

/// The JSON document's shape version.
const SCHEMA: u32 = 1;

/// What to judge, as the command line gives it.
pub(crate) struct Args {
    pub(crate) change: Option<String>,
    pub(crate) paths: Vec<String>,
    pub(crate) impact: Option<String>,
    pub(crate) category: Option<String>,
}

/// One change, resolved to what the walk needs.
pub(crate) struct Judged {
    pub(crate) touches: Vec<String>,
    pub(crate) impact: Impact,
    pub(crate) category: String,
    /// Whether a sealed release carries the change: its record is never
    /// edited, so what it names is never resolved against HEAD again.
    pub(crate) sealed: bool,
}

pub(crate) fn run(session: &Session<'_>, args: Args) -> Exit {
    let mapped = match session.mapped() {
        Ok(mapped) => mapped,
        Err(failure) => return failure.into(),
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let change = match &args.change {
        Some(id) => match declared.changes.get(id) {
            Some(change) => Some(change),
            None => {
                eprintln!("relmap: no change {id} is declared under changelog/changes/");
                return Exit::Usage;
            }
        },
        None => None,
    };
    let judged = match judge(declared, change, &args) {
        Ok(judged) => judged,
        Err(message) => {
            let of = change.map_or(String::new(), |change| format!("change {}: ", change.slug));
            eprintln!("relmap: {of}{message}");
            return Exit::Usage;
        }
    };
    let request = match request(mapped, declared, &judged) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let affected = map_model::affected(&mapped.model, &mapped.graph, &request);
    let document = render(mapped, declared, &args, &judged, &request, &affected);
    if let Err(exit) = vet::print_json(document, Some(mapped)) {
        return exit;
    }
    Exit::Clean
}

/// The touches, impact, and category of the change: the declared
/// change's own, each overridable from the command line, or the
/// hypothetical change's; unset ones take the configuration's defaults.
pub(crate) fn judge(
    declared: &Declared,
    change: Option<&Change>,
    args: &Args,
) -> Result<Judged, String> {
    let defaults = declared.config.defaults();
    let impact = args
        .impact
        .clone()
        .or_else(|| change.and_then(|c| c.impact).map(|i| i.member().to_owned()))
        .or_else(|| {
            defaults
                .and_then(|d| d.impact)
                .map(|i| i.member().to_owned())
        })
        .unwrap_or_else(|| "public".to_owned());
    let impact = Impact::parse(&impact)
        .ok_or_else(|| format!("impact {impact} is not one of none, internal, public, breaking"))?;
    let category = args
        .category
        .clone()
        .or_else(|| {
            change
                .and_then(|c| c.category.as_ref())
                .map(|c| c.as_str().to_owned())
        })
        .or_else(|| {
            defaults
                .and_then(|d| d.category.as_ref())
                .map(|c| c.as_str().to_owned())
        })
        .ok_or("no category is given and the configuration sets no default")?;
    let sealed = change.is_some_and(|change| {
        declared
            .records
            .sealed_changes()
            .contains(change.slug.as_str())
    });
    if !sealed && declared.config.category(&category).is_none() {
        return Err(format!(
            "category {category} is not declared by the changelog configuration"
        ));
    }
    let touches = match change {
        Some(change) => change.touches.clone(),
        None => args.paths.clone(),
    };
    if touches.iter().all(String::is_empty) {
        return Err(match change {
            Some(_) => "its record's touches names no path, so nothing says what it reaches",
            None => "a hypothetical change needs at least one --path",
        }
        .to_owned());
    }
    Ok(Judged {
        touches,
        impact,
        category,
        sealed,
    })
}

/// The walk request for `judged`: every touched path seeded, the
/// category's bump, and the bump a breaking change takes in each line.
pub(crate) fn request(
    mapped: &Mapped,
    declared: &Declared,
    judged: &Judged,
) -> Result<Request, String> {
    let mut seeds = Vec::new();
    for path in &judged.touches {
        if !map_model::claims(&mapped.model, &mapped.classified, &mapped.graph, path) {
            // A sealed change's path the map no longer claims reaches
            // nothing now; its release already carried it.
            if judged.sealed {
                continue;
            }
            return Err(format!(
                "the change touches {path}, which belongs to no component or input of the map"
            ));
        }
        // The repository itself and a workspace's own files are touched
        // with no unit to seed, so they reach nothing.
        let units = map_model::seed(&mapped.model, &mapped.classified, &mapped.graph, path);
        seeds.push(Seed {
            path: path.clone(),
            units,
        });
    }
    let category_bump = declared
        .config
        .category(&judged.category)
        .and_then(|category| Bump::parse(category.bump.member()))
        .unwrap_or(Bump::Patch);
    let zero_major = declared
        .config
        .zero_major_breaking()
        .and_then(|breaking| Bump::parse(breaking.member()))
        .unwrap_or(Bump::Major);
    let breaking_bump = mapped
        .model
        .lines()
        .map(|line| {
            let name = line.name.as_str();
            let major = declared
                .records
                .latest_any(name, &declared.config)
                .and_then(|release| changelog_model::Version::parse(release.version()))
                .or_else(|| changelog_model::Version::parse(line.initial_version.as_str()))
                .map_or(1, |version| version.major());
            let bump = if major == 0 { zero_major } else { Bump::Major };
            (name.to_owned(), bump)
        })
        .collect();
    Ok(Request {
        seeds,
        impact: judged.impact,
        category_bump,
        breaking_bump,
        ephemeral_lines: ephemeral_lines(mapped, &declared.config),
    })
}

/// The lines whose every channel is ephemeral: their releases keep no
/// durable version, so public reach alone never makes them release.
pub(crate) fn ephemeral_lines(
    mapped: &Mapped,
    config: &changelog_model::Settled,
) -> BTreeSet<String> {
    mapped
        .model
        .lines()
        .filter(|line| {
            !line.channels.is_empty()
                && line
                    .channels
                    .iter()
                    .all(|channel| config.ephemeral(channel.as_str()))
        })
        .map(|line| line.name.as_str().to_owned())
        .collect()
}

/// The walk of the declared change `id`, as `relmap affected <id>`
/// reports it.
pub(crate) fn walk(
    mapped: &Mapped,
    declared: &Declared,
    id: &str,
    change: &Change,
) -> Result<Affected, String> {
    let args = Args {
        change: Some(id.to_owned()),
        paths: Vec::new(),
        impact: None,
        category: None,
    };
    let judged = judge(declared, Some(change), &args)
        .map_err(|message| format!("change {id}: {message}"))?;
    let request =
        request(mapped, declared, &judged).map_err(|message| format!("change {id}: {message}"))?;
    Ok(map_model::affected(&mapped.model, &mapped.graph, &request))
}

/// Every declared change whose walk names `component`, whatever its
/// outcome there, by id.
pub(crate) fn reaching(
    mapped: &Mapped,
    declared: &Declared,
    component: &str,
) -> Result<Vec<String>, String> {
    reaching_where(mapped, declared, component, |_| true)
}

/// Every declared change whose walk names `component` with an outcome
/// `keep` accepts, by id.
pub(crate) fn reaching_where(
    mapped: &Mapped,
    declared: &Declared,
    component: &str,
    keep: impl Fn(Outcome) -> bool,
) -> Result<Vec<String>, String> {
    Ok(outcomes(mapped, declared, component)?
        .into_iter()
        .filter(|(_, outcomes)| outcomes.iter().any(|outcome| keep(*outcome)))
        .map(|(id, _)| id)
        .collect())
}

/// Every declared change whose walk names `component`, by id, with the
/// outcomes it has there.
pub(crate) fn outcomes(
    mapped: &Mapped,
    declared: &Declared,
    component: &str,
) -> Result<Vec<(String, Vec<Outcome>)>, String> {
    let mut found = Vec::new();
    for (id, change) in &declared.changes {
        let walked = walk(mapped, declared, id, change)?;
        let here: Vec<Outcome> = walked
            .units
            .iter()
            .filter(|unit| unit.unit == component)
            .map(|unit| unit.outcome)
            .collect();
        if !here.is_empty() {
            found.push((id.clone(), here));
        }
    }
    Ok(found)
}

/// A change's declared content without its commit references: a
/// corrected history moves refs, never what was declared.
pub(crate) fn content(change: &Change) -> Value {
    let mut value = serde_json::to_value(change).unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut value {
        fields.remove("commits");
    }
    value
}

fn render(
    mapped: &Mapped,
    declared: &Declared,
    args: &Args,
    judged: &Judged,
    request: &Request,
    affected: &Affected,
) -> Value {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    document.insert("query".into(), json!("affected"));
    document.insert("change".into(), json!(args.change));
    if args.change.is_none() {
        let mut line = String::from("relmap affected");
        for path in &judged.touches {
            line.push_str(&format!(" --path {path}"));
        }
        line.push_str(&format!(
            " --impact {} --category {}",
            judged.impact.as_str(),
            judged.category
        ));
        document.insert("hypothetical".into(), json!(line));
    }
    document.insert("impact".into(), json!(judged.impact.as_str()));
    document.insert("category".into(), json!(judged.category));
    let first = &request.seeds[0];
    let placed = mapped.classified.file(&first.path);
    document.insert(
        "seed".into(),
        json!({
            "path": first.path,
            "class": placed.and_then(|p| p.class.as_deref()),
            "part": part_id(mapped, &first.path),
            "components": placed.map(|p| p.components.iter().collect::<Vec<_>>()).unwrap_or_default(),
        }),
    );
    let units: Vec<Value> = affected
        .units
        .iter()
        .map(|unit| unit_json(mapped, unit))
        .collect();
    document.insert("units".into(), json!(units));
    let stopped: Vec<Value> = affected
        .stopped
        .iter()
        .map(|stopped| {
            json!({
                "unit": stopped.unit,
                "edge": stopped.kind,
                "to": stopped.to,
                "reason": stop_reason(&stopped.kind, stopped.why),
            })
        })
        .collect();
    document.insert("stopped".into(), json!(stopped));
    document.insert("unaffected".into(), json!(affected.unaffected));
    let lines: Vec<Value> = affected
        .lines
        .iter()
        .map(|verdict| {
            let mut value = Map::new();
            value.insert("line".into(), json!(verdict.line));
            value.insert("outcome".into(), json!(verdict.outcome.as_str()));
            value.insert("bump".into(), json!(verdict.bump.map(Bump::as_str)));
            value.insert("next".into(), next(mapped, declared, verdict));
            Value::Object(value)
        })
        .collect();
    document.insert("lines".into(), json!(lines));
    document.insert(
        "release".into(),
        json!({
            "components": affected.release,
            "publish_order": affected.publish_order,
        }),
    );
    document.insert("rebuild_only".into(), json!(affected.rebuild_only));
    document.insert("artifacts_stale".into(), json!(affected.artifacts_stale));
    Value::Object(document)
}

/// The next version each non-ephemeral channel of a released line
/// takes, from the line's release records alone; `null` for a line the
/// walk releases no version of.
fn next(mapped: &Mapped, declared: &Declared, verdict: &LineVerdict) -> Value {
    let Some(bump) = verdict
        .bump
        .and_then(|bump| changelog_model::Bump::parse(bump.as_str()))
    else {
        return Value::Null;
    };
    let Some(line) = mapped
        .model
        .lines()
        .find(|line| line.name.as_str() == verdict.line)
    else {
        return Value::Null;
    };
    let mut channels = Map::new();
    for channel in &line.channels {
        let next = changelog_model::next_on(
            &declared.records,
            &declared.config,
            &verdict.line,
            channel.as_str(),
            bump,
            line.initial_version.as_str(),
        );
        if let Some(next) = next {
            channels.insert(channel.as_str().to_owned(), json!(next));
        }
    }
    if channels.is_empty() {
        Value::Null
    } else {
        Value::Object(channels)
    }
}

fn unit_json(mapped: &Mapped, unit: &UnitOutcome) -> Value {
    let mut value = Map::new();
    value.insert("unit".into(), json!(unit.unit));
    value.insert("outcome".into(), json!(unit.outcome.as_str()));
    value.insert(
        "effective_impact".into(),
        json!(unit.impact.map(Impact::as_str)),
    );
    value.insert("line".into(), json!(unit.line));
    value.insert("bump".into(), json!(unit.bump.map(Bump::as_str)));
    value.insert("version_file".into(), json!(version_file(mapped, unit)));
    if let Some(note) = note(mapped, unit) {
        value.insert("note".into(), json!(note));
    }
    value.insert("explain".into(), json!(explain(mapped, unit)));
    Value::Object(value)
}

/// Whether a release of the unit writes a version file: it delivers an
/// artifact that embeds its version. A source tag is the version
/// itself, and no artifact is built for it.
fn version_file(mapped: &Mapped, unit: &UnitOutcome) -> bool {
    mapped.model.artifacts().any(|artifact| {
        artifact.component.as_deref() == Some(unit.unit.as_str())
            && !artifact.deliveries.is_empty()
            && artifact.version_embedded
            && artifact.kind != ArtifactKind::SourceTag
    })
}

fn note(mapped: &Mapped, unit: &UnitOutcome) -> Option<String> {
    match unit.outcome {
        Outcome::Stale => {
            let shown = unit
                .unit
                .strip_prefix(map_model::INPUT_PREFIX)
                .and_then(|name| mapped.model.input(name))
                .map_or_else(|| unit.unit.clone(), input_shown);
            Some(format!("drift check fails until {shown} is regenerated"))
        }
        Outcome::RebuildOnly if !unit.built => {
            Some("verify build only; generates arrives as internal".to_owned())
        }
        Outcome::RebuildOnly if unit.seeded && unit.internal_tool && unit.line.is_none() => {
            Some("internal tool in no line: rebuilt, never released".to_owned())
        }
        _ => None,
    }
}

/// An input as a path names it: its one path, else its name.
fn input_shown(input: &map_kdl::types::Input) -> String {
    match input.paths.as_slice() {
        [only] => only.as_str().to_owned(),
        _ => format!("{}{}", map_model::INPUT_PREFIX, input.name.as_str()),
    }
}

/// The explanation path: the touched file, its part, and, where the
/// part has several components, which one the walk starts from; then
/// every unit and edge to this one. A stale input ends at its path.
fn explain(mapped: &Mapped, unit: &UnitOutcome) -> Vec<String> {
    let mut lines = vec![format!("touches {}", unit.touch)];
    if let Some(part) = part_id(mapped, &unit.touch) {
        lines.push(format!("part {part}"));
    }
    let shared = mapped
        .classified
        .file(&unit.touch)
        .is_some_and(|placed| placed.part.is_some() && placed.components.len() > 1);
    if shared && let Some(first) = unit.path.first() {
        lines.push(format!("included by {first}"));
    }
    lines.extend(unit.path.iter().cloned());
    if unit.outcome == Outcome::Stale
        && let Some(last) = lines.last_mut()
        && let Some(input) = last
            .strip_prefix(map_model::INPUT_PREFIX)
            .and_then(|name| mapped.model.input(name))
    {
        *last = input_shown(input);
    }
    lines
}

/// The identifier of the part the file at `path` belongs to.
fn part_id(mapped: &Mapped, path: &str) -> Option<String> {
    let part = mapped.classified.file(path)?.part.as_deref()?;
    mapped.identities.part(part)?.id.clone()
}

fn stop_reason(kind: &str, why: StopReason) -> String {
    match why {
        StopReason::RebuildNever => "the edge declares rebuild=never".to_owned(),
        StopReason::RebuildIfPublic => {
            "the edge rebuilds only when public impact arrives".to_owned()
        }
        _ => match kind {
            "runtime" => "runtime edges carry ordering only".to_owned(),
            "tooling" => "tooling edges carry nothing to a release".to_owned(),
            _ => format!("{kind} edges carry no impact"),
        },
    }
}
