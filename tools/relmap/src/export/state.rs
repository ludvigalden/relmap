//! The `state` an export carries: what the build embedding it contains,
//! from a `relmap version --json` document or computed for one
//! component. The undeclared-commit leg needs git, so it is never
//! evaluated here.

use std::path::{Path, PathBuf};

use release_model::Legs;
use serde_json::Value;

use crate::session::Session;
use crate::{Exit, force, version};

/// The `state` fields a `relmap version` document carries.
const FIELDS: [&str; 5] = [
    "unknown",
    "dirty",
    "undeclared_evaluated",
    "undeclared",
    "short_hash",
];

/// Where the state comes from.
pub(crate) enum Source {
    /// A `relmap version --json` document.
    File(PathBuf),
    /// One component's build, computed without git.
    Component(String),
    /// Nothing: no leg is evaluated.
    None,
}

impl Source {
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Self::File(_) => "file",
            Self::Component(_) => "component",
            Self::None => "none",
        }
    }
}

pub(crate) fn state(session: &Session<'_>, source: &Source) -> Result<Value, Exit> {
    match source {
        Source::File(path) => from_file(path),
        Source::Component(component) => computed(session, component),
        Source::None => {
            let legs = Legs {
                unreleased: None,
                undeclared: true,
                forced: false,
            };
            Ok(version::state(
                &legs,
                &release_model::marker(&legs),
                false,
                &[],
            ))
        }
    }
}

/// The `state` of a `relmap version --json` document, as it stands.
fn from_file(path: &Path) -> Result<Value, Exit> {
    let shown = path.display();
    let bytes = std::fs::read(path).map_err(|error| {
        eprintln!("relmap: cannot read the state {shown}: {error}");
        Exit::Usage
    })?;
    let document: Value = serde_json::from_slice(&bytes).map_err(|error| {
        eprintln!("relmap: the state {shown} is not JSON: {error}");
        Exit::Usage
    })?;
    if document["query"].as_str() != Some("version") || document["schema"].as_u64() != Some(1) {
        eprintln!("relmap: the state {shown} is not the output of relmap version --json");
        return Err(Exit::Usage);
    }
    let state = &document["state"];
    let well_formed = state.as_object().is_some_and(|fields| {
        fields.keys().all(|key| FIELDS.contains(&key.as_str()))
            && fields.get("unknown").is_some_and(Value::is_boolean)
            && fields.get("dirty").is_some_and(Value::is_boolean)
            && fields
                .get("undeclared_evaluated")
                .is_some_and(Value::is_boolean)
            && fields.get("undeclared").is_some_and(Value::is_array)
            && fields.get("short_hash").is_none_or(Value::is_string)
    });
    if !well_formed {
        eprintln!("relmap: the state {shown} holds no well-formed state");
        return Err(Exit::Usage);
    }
    Ok(state.clone())
}

/// The state of a build of `component`: the declared leg and this
/// device's forced-build state, read and never written. Undeclared
/// commits are not looked for, so the build is unknown, as `relmap
/// version` shows a build git cannot look at.
fn computed(session: &Session<'_>, component: &str) -> Result<Value, Exit> {
    let mapped = session.mapped()?;
    let line = version::line_of(mapped, component)?;
    let declared = session.declared()?;
    // The channel `relmap version` targets with no --channel; where it
    // would ask for one, released on any channel that is not ephemeral.
    let channels: Vec<&str> = line.channels.iter().map(|c| c.as_str()).collect();
    let channel = release_model::channel(&channels, None).ok();
    let declaring = version::declaring(
        mapped,
        declared,
        component,
        line.name.as_str(),
        channel.as_deref(),
    )?;
    let legs = Legs {
        unreleased: version::short_hash(declared, &declaring.unreleased),
        undeclared: true,
        forced: force::held(session.root()?, component, &declaring.requiring),
    };
    let marker = release_model::marker(&legs);
    Ok(version::state(&legs, &marker, false, &[]))
}
