//! What a whole changelog reading declares: its changes by slug, its
//! release records, and its settled configuration.

use std::collections::BTreeMap;

use changelog_proc::types::{Change, Release};
use changelog_proc::{ItemKind, Mismatch, Reading, TypedItem};

use crate::config::{Settled, settle};
use crate::releases::Releases;

/// The changes, releases and configuration of one changelog reading.
#[derive(Clone, Debug)]
pub struct Declared {
    pub changes: BTreeMap<String, Change>,
    pub releases: Vec<Release>,
    /// The same release records as the engine's release index, newest
    /// first per line, filled by the caller that built the reading.
    pub records: Releases,
    pub config: Settled,
}

/// Why a reading settles no usable configuration.
#[derive(Debug)]
#[non_exhaustive]
pub enum ConfigProblem {
    /// The settled value does not decode as the configuration.
    Unsettled(Mismatch),
    /// The reading settled no configuration at all.
    Missing,
}

/// The declarations of a linked reading, in stream order. The
/// configuration is `config` when one is given, settled apart from the
/// reading; otherwise the one the reading settles.
pub fn declared(
    reading: &Reading<ItemKind>,
    config: Option<Settled>,
) -> Result<Declared, ConfigProblem> {
    let mut changes = BTreeMap::new();
    let mut releases = Vec::new();
    for item in reading.items() {
        match item {
            TypedItem::Record { value, .. } | TypedItem::Declaration { value, .. } => match value {
                ItemKind::Change(change) => {
                    changes.insert(change.slug.as_str().to_owned(), change.clone());
                }
                ItemKind::Release(release) => releases.push(release.clone()),
                _ => {}
            },
            _ => {}
        }
    }
    Ok(Declared {
        changes,
        releases,
        records: Releases::default(),
        config: match config {
            Some(config) => config,
            None => settle(reading)?,
        },
    })
}
