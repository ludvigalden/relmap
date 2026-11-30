//! The committed version files read back as pins: a sealed release's
//! propagation results are carried from its file, never re-derived
//! from a map that may have changed since it was published.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

/// Where version files live, from the repository root.
pub const PINS_DIR: &str = "changelog/versions";

/// Where version files lived before they moved beside the changelog;
/// still read, and moved by `relmap map`.
pub const LEGACY_PINS_DIR: &str = ".config/generated/releases";

/// The version file of the component keyed `component` at `version`,
/// from the repository root: `<dir>/<component>/<version>.json`, and
/// `<dir>/<version>.json` for the component at the root, whose key is
/// `.`.
pub fn file_of(dir: &str, component: &str, version: &str) -> String {
    if component == "." {
        format!("{dir}/{version}.json")
    } else {
        format!("{dir}/{component}/{version}.json")
    }
}

/// One version file found under a directory of version files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionFile {
    /// The key of its component: its directory's name, `.` for a file
    /// directly under the directory.
    pub component: String,
    /// The version its name carries.
    pub version: String,
    /// Its path from the repository root, as [`file_of`] derives it.
    pub shown: String,
}

/// Every version file under `at` (a path from `root`), in path order: a
/// `.json` file in a component's directory, and one directly under
/// `at`, the root component's. No directory reads as none.
pub fn files(root: &Path, at: &str) -> Result<Vec<VersionFile>, String> {
    let dir = root.join(at);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {at}: {error}")),
    };
    let mut found = Vec::new();
    let mut take = |component: &str, name: &str| {
        if let Some(version) = name.strip_suffix(".json") {
            found.push(VersionFile {
                component: component.to_owned(),
                version: version.to_owned(),
                shown: file_of(at, component, version),
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read {at}: {error}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_file() {
            take(".", &name);
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        let files = std::fs::read_dir(&path)
            .map_err(|error| format!("cannot read {at}/{name}: {error}"))?;
        for file in files {
            let file = file.map_err(|error| format!("cannot read {at}/{name}: {error}"))?;
            if file.path().is_file() {
                take(&name, &file.file_name().to_string_lossy());
            }
        }
    }
    found.sort_by(|a, b| a.shown.cmp(&b.shown));
    Ok(found)
}

/// What a version file pins: the member's map path and line, each
/// change with its explanation path, the artifacts, the bump and the
/// reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub path: String,
    pub line: String,
    pub changes: Vec<(String, Vec<String>)>,
    pub artifacts: Vec<String>,
    pub bump: String,
    pub reason: String,
}

/// Every version file under a root, by component key and version.
#[derive(Clone, Debug, Default)]
pub struct Pins {
    pins: BTreeMap<(String, String), Pin>,
}

impl Pins {
    /// The version files under `root`. No directory reads as no pins;
    /// a file that is not a version record is an error naming it.
    pub fn read(root: &Path) -> Result<Self, String> {
        let mut pins = Self::read_dir(root, PINS_DIR)?.pins;
        // A file still at the old place counts where the new place
        // holds none of its component and version.
        for (key, pin) in Self::read_dir(root, LEGACY_PINS_DIR)?.pins {
            pins.entry(key).or_insert(pin);
        }
        Ok(Self { pins })
    }

    fn read_dir(root: &Path, at: &str) -> Result<Self, String> {
        let mut pins = BTreeMap::new();
        for file in files(root, at)? {
            let text = std::fs::read_to_string(root.join(&file.shown))
                .map_err(|error| format!("cannot read {}: {error}", file.shown))?;
            let pin = parse(&text).map_err(|why| format!("{}: {why}", file.shown))?;
            pins.insert((file.component, file.version), pin);
        }
        Ok(Self { pins })
    }

    /// The pin of `component` at `version`.
    pub fn get(&self, component: &str, version: &str) -> Option<&Pin> {
        self.pins.get(&(component.to_owned(), version.to_owned()))
    }

    /// Every pin with its component key and version, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, &Pin)> {
        self.pins
            .iter()
            .map(|((key, version), pin)| (key.as_str(), version.as_str(), pin))
    }
}

fn parse(text: &str) -> Result<Pin, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| format!("not JSON ({error})"))?;
    let strings = |value: &Value, field: &str| -> Result<Vec<String>, String> {
        value
            .as_array()
            .ok_or_else(|| format!("{field} is not an array"))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{field} holds a non-string"))
            })
            .collect()
    };
    let text_of = |field: &str| -> Result<String, String> {
        value[field]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{field} is not a string"))
    };
    let changes = value["changes"]
        .as_array()
        .ok_or("changes is not an array")?
        .iter()
        .map(|change| {
            let id = change["id"]
                .as_str()
                .ok_or("a change without an id")?
                .to_owned();
            Ok((id, strings(&change["via"], "via")?))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Pin {
        path: text_of("path")?,
        line: text_of("line")?,
        changes,
        artifacts: strings(&value["artifacts"], "artifacts")?,
        bump: text_of("bump")?,
        reason: text_of("reason")?,
    })
}
