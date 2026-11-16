//! The `state` an export carries: what the build embedding it contains,
//! from a `relmap version --json` document or computed for one
//! component. The undeclared-commit leg needs git, so it is never
//! evaluated here.

use std::path::{Path, PathBuf};

use release_model::Legs;
use serde_json::Value;

use crate::vet;
use crate::{Exit, Indexing, force, version};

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

pub(crate) fn state(source: &Source, root: &Path, indexing: &Indexing) -> Result<Value, Exit> {
    match source {
        Source::File(path) => from_file(path),
        Source::Component(component) => computed(root, component, indexing),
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
/// device's forced-build state, which is read and never written; the
/// undeclared-commit leg is reported not evaluated, so the build is
/// unknown, as `relmap version` presents a build git cannot look at.
fn computed(root: &Path, component: &str, indexing: &Indexing) -> Result<Value, Exit> {
    let mapped = vet::classified(Some(root.to_path_buf()))?;
    let line = version::line_of(&mapped, component)?;
    let declared = vet::declared(Some(root.to_path_buf()), indexing)?;
    let declaring = version::declaring(&mapped, &declared, component, line.name.as_str())?;
    let canonical = crate::paths::open_root(Some(root))?;
    let legs = Legs {
        unreleased: version::short_hash(&declared, &declaring.unreleased),
        undeclared: true,
        forced: force::held(&canonical, component, &declaring.requiring),
    };
    let marker = release_model::marker(&legs);
    Ok(version::state(&legs, &marker, false, &[]))
}
