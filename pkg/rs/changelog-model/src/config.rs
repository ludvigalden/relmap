//! The changelog configuration as its layers settle it: the typed value
//! the rest of the engine reads, the keyed entries in declaration order
//! across layers, and the layer each value was taken from.

use changelog_proc::types::{Bump, Category, Channel, Config, Coverage, Defaults, Exemption};
use changelog_proc::{FromValue, ItemKind, Reading, TypedItem, Value};

use crate::declared::ConfigProblem;

/// The field naming the layer a contribution belongs to; it says where a
/// value comes from, so it is not a value of its own.
const LAYER: &str = "layer";

/// The layer a contribution that names none belongs to.
const DEFAULT_LAYER: &str = "repo";

/// The settled changelog configuration.
#[derive(Clone, Debug)]
pub struct Settled {
    config: Config,
    value: Value,
    layers: Vec<String>,
    /// Each value's path, in declaration order, with its layer.
    origins: Vec<(Vec<String>, String)>,
}

/// One value of the settled configuration: where it sits, what it is,
/// and the layer it was taken from.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    path: &'a [String],
    value: &'a Value,
    layer: &'a str,
}

impl Setting<'_> {
    /// The field names and entry keys leading to the value.
    pub fn path(&self) -> &[String] {
        self.path
    }

    pub fn value(&self) -> &Value {
        self.value
    }

    /// The highest-precedence layer that sets the value.
    pub fn layer(&self) -> &str {
        self.layer
    }
}

impl Settled {
    /// The typed configuration. Its keyed maps are sorted by name; the
    /// declaration order is [`Settled::category_names`] and
    /// [`Settled::channel_names`].
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The settled value as the resolver produced it, keyed entries in
    /// declaration order.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// The layers that set at least one value, highest precedence first.
    pub fn layers(&self) -> &[String] {
        &self.layers
    }

    /// The category names in display order: declaration order across
    /// layers, the core layer's first.
    pub fn category_names(&self) -> Vec<&str> {
        self.names("categories")
    }

    /// The channel names in declaration order across layers.
    pub fn channel_names(&self) -> Vec<&str> {
        self.names("channels")
    }

    pub fn category(&self, name: &str) -> Option<&Category> {
        self.config.categories.get(name)
    }

    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.config.channels.get(name)
    }

    pub fn exemption(&self, name: &str) -> Option<&Exemption> {
        self.config.exemptions.get(name)
    }

    pub fn defaults(&self) -> Option<&Defaults> {
        self.config.defaults.as_ref()
    }

    /// The coverage settings, when the configuration declares any:
    /// the uncovered policy and the `since` floor.
    pub fn coverage(&self) -> Option<&Coverage> {
        self.config.coverage.as_ref()
    }

    /// The commit the coverage floor names, when one is set.
    pub fn coverage_since(&self) -> Option<&str> {
        self.coverage()
            .and_then(|coverage| coverage.since.as_ref())
            .map(|since| since.as_str())
    }

    /// The bump a breaking change takes in a line still at major 0.
    pub fn zero_major_breaking(&self) -> Option<Bump> {
        self.config.zero_major.as_ref().map(|zero| zero.breaking)
    }

    /// Whether `channel` is declared and ephemeral.
    pub fn ephemeral(&self, channel: &str) -> bool {
        self.channel(channel)
            .is_some_and(|declared| declared.ephemeral == Some(true))
    }

    /// Whether `channel` is declared and a maintenance channel.
    pub fn maintenance(&self, channel: &str) -> bool {
        self.channel(channel)
            .is_some_and(|declared| declared.maintenance == Some(true))
    }

    /// How many stable releases of each line the metadata export
    /// lists, when the configuration sets it.
    pub fn metadata_window(&self) -> Option<i64> {
        self.config
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.window)
    }

    /// The path, from the repository root, of the committed markdown
    /// changelog, when the configuration keeps one.
    pub fn markdown_path(&self) -> Option<&str> {
        self.config
            .markdown
            .as_ref()
            .map(|markdown| markdown.path.as_str())
    }

    /// Every value of the configuration, in declaration order, each
    /// with the layer it was taken from.
    pub fn settings(&self) -> impl Iterator<Item = Setting<'_>> {
        self.origins.iter().filter_map(|(path, layer)| {
            Some(Setting {
                path,
                value: at(&self.value, path)?,
                layer,
            })
        })
    }

    fn names(&self, field: &str) -> Vec<&str> {
        match entry(&self.value, field) {
            Some(Value::Map(entries)) => entries.iter().map(|e| e.key.as_str()).collect(),
            _ => Vec::new(),
        }
    }
}

/// The configuration a reading settles: the last resolution of the
/// stream, with the layer of each value taken from the contributions
/// the layers made.
pub fn settle(reading: &Reading<ItemKind>) -> Result<Settled, ConfigProblem> {
    let mut resolved = None;
    let mut contributions: Vec<(String, &Value)> = Vec::new();
    for item in reading.items() {
        match item {
            TypedItem::Resolution(resolution) => resolved = Some(resolution),
            TypedItem::Contribution(contribution) => {
                let layer = contribution
                    .layer
                    .clone()
                    .or_else(|| match entry(&contribution.value, LAYER) {
                        Some(Value::String(layer)) => Some(layer.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| DEFAULT_LAYER.to_owned());
                contributions.push((layer, &contribution.value));
            }
            _ => {}
        }
    }
    let resolved = resolved.ok_or(ConfigProblem::Missing)?;
    let config = Config::from_value(&resolved.value).map_err(ConfigProblem::Unsettled)?;
    let mut origins = Vec::new();
    leaves(&resolved.value, &mut Vec::new(), &mut |path, _| {
        let layer = resolved
            .layers
            .iter()
            .find(|layer| {
                contributions
                    .iter()
                    .any(|(of, value)| of == *layer && at(value, path).is_some())
            })
            .cloned()
            .unwrap_or_else(|| DEFAULT_LAYER.to_owned());
        origins.push((path.to_vec(), layer));
    });
    let layers = resolved
        .layers
        .iter()
        .filter(|layer| origins.iter().any(|(_, of)| of == *layer))
        .cloned()
        .collect();
    Ok(Settled {
        config,
        value: resolved.value.clone(),
        layers,
        origins,
    })
}

/// Call `visit` with every value of `value` that is not itself a map,
/// and the path of names leading to it; the layer field is skipped.
fn leaves<'v>(
    value: &'v Value,
    path: &mut Vec<String>,
    visit: &mut dyn FnMut(&[String], &'v Value),
) {
    match value {
        Value::Map(entries) => {
            for member in entries {
                if path.is_empty() && member.key == LAYER {
                    continue;
                }
                path.push(member.key.clone());
                leaves(&member.value, path, visit);
                path.pop();
            }
        }
        _ => visit(path, value),
    }
}

/// The value under `path` in `value`, when every step names an entry.
fn at<'v>(value: &'v Value, path: &[String]) -> Option<&'v Value> {
    path.iter().try_fold(value, |value, key| entry(value, key))
}

fn entry<'v>(value: &'v Value, key: &str) -> Option<&'v Value> {
    match value {
        Value::Map(entries) => entries
            .iter()
            .find(|member| member.key == key)
            .map(|member| &member.value),
        _ => None,
    }
}
