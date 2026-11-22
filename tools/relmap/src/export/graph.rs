//! The `graph` target: what the map declares about structure, for
//! programs that need the wiring. Bindings, resources and routes are
//! not the map's, so they are not here.

use serde_json::{Map, Value, json};

use crate::vet::Mapped;

/// The document's schema identity.
pub(super) const SCHEMA: &str = "relmap.graph/1.1";

/// The graph document of `mapped`, with the `tree` block when there is
/// one.
pub(super) fn document(mapped: &Mapped, tree: Option<Value>) -> Value {
    let mut document = Map::new();
    document.insert("schema".into(), json!(SCHEMA));
    if let Some(tree) = tree {
        document.insert("tree".into(), tree);
    }
    document.insert("components".into(), components(mapped));
    document.insert("edges".into(), edges(mapped));
    document.insert("inputs".into(), inputs(mapped));
    document.insert("targets".into(), targets(mapped));
    document.insert("artifacts".into(), artifacts(mapped));
    document.insert("lines".into(), lines(mapped));
    Value::Object(document)
}

fn components(mapped: &Mapped) -> Value {
    let found: Vec<Value> = mapped
        .classified
        .components()
        .map(|(path, component)| {
            let mut value = Map::new();
            value.insert("path".into(), json!(path));
            value.insert("kinds".into(), json!(component.kinds().collect::<Vec<_>>()));
            if let Some(line) = mapped.graph.line(path) {
                value.insert("line".into(), json!(line));
            }
            if let Some(unit) = mapped.identities.unit(path) {
                if let Some((id, _)) = unit.id() {
                    value.insert("id".into(), json!(id));
                }
                let claims: Vec<Value> = unit
                    .claims
                    .iter()
                    .map(|claim| {
                        let mut held = Map::new();
                        held.insert("dimension".into(), json!(claim.dimension));
                        held.insert("kind".into(), json!(claim.kind));
                        if let Some(id) = &claim.id {
                            held.insert("id".into(), json!(id));
                        }
                        Value::Object(held)
                    })
                    .collect();
                value.insert("claims".into(), json!(claims));
            }
            Value::Object(value)
        })
        .collect();
    json!(found)
}

fn edges(mapped: &Mapped) -> Value {
    let found: Vec<Value> = mapped
        .graph
        .edges()
        .map(|edge| {
            let origins: Vec<Value> = edge
                .origins
                .iter()
                .map(|origin| {
                    let mut held = Map::new();
                    held.insert("kind".into(), json!(origin.kind()));
                    if let Some(name) = origin.name() {
                        held.insert("name".into(), json!(name));
                    }
                    Value::Object(held)
                })
                .collect();
            let mut value = Map::new();
            value.insert("consumer".into(), json!(edge.consumer));
            value.insert("dependency".into(), json!(edge.dependency));
            value.insert("kind".into(), json!(edge.kind.member()));
            value.insert("origins".into(), json!(origins));
            if let Some(ordering) = edge.ordering {
                value.insert("ordering".into(), json!(ordering.member()));
            }
            Value::Object(value)
        })
        .collect();
    json!(found)
}

fn inputs(mapped: &Mapped) -> Value {
    let found: Vec<Value> = mapped
        .model
        .inputs()
        .map(|input| {
            let name = input.name.as_str();
            let consumers: Vec<&str> = mapped
                .index
                .input(name)
                .map(|held| held.consumers.iter().map(String::as_str).collect())
                .unwrap_or_default();
            json!({
                "name": name,
                "kind": input.kind.member(),
                "consumers": consumers,
                "before_code": input.before.is_some(),
            })
        })
        .collect();
    json!(found)
}

fn targets(mapped: &Mapped) -> Value {
    let found: Vec<Value> = mapped
        .model
        .targets()
        .map(|target| {
            let environments: Vec<Value> = target
                .envs
                .iter()
                .map(|(name, env)| {
                    // A promotion, its approval and soak, and what a
                    // drift does: graph 1.1.
                    let promote = env.promote.as_ref();
                    json!({
                        "name": name,
                        "deployment": env.name.as_str(),
                        "channel": env.channel.as_str(),
                        "promote": promote.map(|promote| promote.from.as_str()),
                        "approval": promote.map_or("none", |promote| promote.approval.member()),
                        "soak": promote
                            .and_then(|promote| promote.soak.as_ref())
                            .map_or("0s", |soak| soak.as_str()),
                        "drift": env.drift.map_or("report", |drift| drift.member()),
                    })
                })
                .collect();
            json!({
                "name": target.name.as_str(),
                "kind": target.kind.member(),
                "environments": environments,
            })
        })
        .collect();
    json!(found)
}

fn artifacts(mapped: &Mapped) -> Value {
    let mut found: Vec<(&str, Value)> = mapped
        .model
        .artifacts()
        .map(|artifact| {
            let mut value = Map::new();
            value.insert("name".into(), json!(artifact.name.as_str()));
            value.insert("kind".into(), json!(artifact.kind.member()));
            if let Some(component) = &artifact.component {
                value.insert("component".into(), json!(component));
            }
            if let Some(part) = &artifact.part {
                value.insert("part".into(), json!(part));
            }
            if let Some(from) = &artifact.from {
                value.insert("from".into(), json!(from.written()));
            }
            let deliveries: Vec<Value> = artifact
                .deliveries
                .iter()
                .map(|delivery| {
                    let mut held = Map::new();
                    held.insert("target".into(), json!(delivery.target.written()));
                    if let Some(channel) = &delivery.channel {
                        held.insert("channel".into(), json!(channel.as_str()));
                    }
                    Value::Object(held)
                })
                .collect();
            value.insert("deliveries".into(), json!(deliveries));
            (artifact.name.as_str(), Value::Object(value))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    json!(
        found
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>()
    )
}

fn lines(mapped: &Mapped) -> Value {
    let found: Vec<Value> = mapped
        .model
        .lines()
        .map(|line| {
            let name = line.name.as_str();
            let channels: Vec<&str> = line
                .channels
                .iter()
                .map(|channel| channel.as_str())
                .collect();
            let members: Vec<&str> = mapped.graph.members(name).collect();
            json!({
                "name": name,
                "channels": channels,
                "members": members,
            })
        })
        .collect();
    json!(found)
}
