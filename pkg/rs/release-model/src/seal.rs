//! What a sealed release froze in its version files (the identity, and
//! for schema 2 the evidence vetting relied on), and whether its
//! records, never edited, still match it.

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::ItemKind;
use changelog_kdl::types::Change;
use changelog_model::{Family, Identity, Index, Settled};
use serde_json::{Value, json};

use crate::identity::hashed;
use crate::pin::{Pin, Pins, Stamp};

/// The domain the evidence digest is taken in.
const EVIDENCE_DOMAIN: &str = "relmap version evidence v1";

/// The domain a notes document's digest is taken in.
const NOTES_DOMAIN: &str = "relmap notes content v1";

/// The digest over a schema 2 file's identity and evidence.
pub fn evidence_digest(
    identity: &str,
    limits: &Value,
    library: &Value,
    notes: Option<&str>,
) -> String {
    hashed(
        EVIDENCE_DOMAIN,
        &json!({
            "schema": 2,
            "identity": identity,
            "limits": limits,
            "library": library,
            "notes": notes,
        }),
    )
}

/// The text limits `settled` puts in force, as a version file records
/// them; `null` where it sets none.
pub fn limits_of(settled: &Settled) -> Value {
    settled
        .config()
        .limits
        .as_ref()
        .and_then(|limits| serde_json::to_value(limits).ok())
        .unwrap_or(Value::Null)
}

/// The digest of the notes document release `line` `version` holds for
/// `unit`; `None` where it holds none.
pub fn notes_digest(index: &Index, line: &str, version: &str, unit: &str) -> Option<String> {
    index.family(Family::Releases).find_map(|entry| {
        let Some(Identity::Notes {
            line: at,
            version: of,
            unit: about,
        }) = entry.identity()
        else {
            return None;
        };
        if at != line || of != version || about != unit {
            return None;
        }
        entry.values().iter().find_map(|value| match value {
            ItemKind::Notes(notes) => Some(hashed(
                NOTES_DOMAIN,
                &serde_json::to_value(notes).unwrap_or(Value::Null),
            )),
            _ => None,
        })
    })
}

/// Why a sealed release's version file no longer stands for its
/// records.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Breach {
    /// The records hash to another identity, or the member's notes to
    /// another digest, than the file froze: a sealed record was edited.
    Edited { pinned: String, now: String },
    /// The file's evidence digest fails: the file was edited by hand.
    EvidenceBroken,
}

/// How `pin`, of release `release`, stands against the records: `None`
/// when they still match. `identity` is what the records hash to now.
pub fn breach(
    index: &Index,
    pin: &Pin,
    line: &str,
    version: &str,
    identity: &str,
) -> Option<Breach> {
    if let Stamp::V2 { intact: false, .. } = pin.stamp {
        return Some(Breach::EvidenceBroken);
    }
    if pin.identity != identity {
        return Some(Breach::Edited {
            pinned: pin.identity.clone(),
            now: identity.to_owned(),
        });
    }
    if let Stamp::V2 { evidence, .. } = &pin.stamp {
        let now = notes_digest(index, line, version, &pin.path);
        if evidence.notes != now {
            return Some(Breach::Edited {
                pinned: evidence
                    .notes
                    .clone()
                    .unwrap_or_else(|| "no notes".to_owned()),
                now: now.unwrap_or_else(|| "no notes".to_owned()),
            });
        }
    }
    None
}

/// One sealed release that has version files.
#[derive(Clone, Debug)]
pub struct Sealed {
    pub line: String,
    pub version: String,
    /// The release record's path, as its files name it.
    pub release: String,
    /// Each file that no longer stands for the records, and why.
    pub breaches: Vec<(String, Breach)>,
    /// The changes the files' identities cover.
    pub covers: BTreeSet<String>,
    /// Whether every file is schema 2, so notes documents are covered.
    pub notes_covered: bool,
    /// The text limits a schema 2 file froze (the first such file's);
    /// `null` where none did.
    pub limits: Value,
}

impl Sealed {
    /// Whether the files stand for the records: the release is pinned,
    /// and its records are judged by what the files froze alone.
    pub fn intact(&self) -> bool {
        self.breaches.is_empty()
    }
}

/// Every sealed release of `index` with version files among `pins`,
/// each file judged against the records as they stand. Reads no git and
/// no map: the identity is taken over what the file pins.
pub fn sealed(index: &Index, pins: &Pins) -> Vec<Sealed> {
    let mut changes: BTreeMap<&str, &Change> = BTreeMap::new();
    for entry in index.family(Family::Changes) {
        for value in entry.values() {
            if let ItemKind::Change(change) = value {
                changes.insert(change.slug.as_str(), change);
            }
        }
    }
    let mut found = Vec::new();
    for entry in index.family(Family::Releases) {
        for value in entry.values() {
            let ItemKind::Release(release) = value else {
                continue;
            };
            if release.sealed.is_none() {
                continue;
            }
            let line = release.line.as_str();
            let version = release.version.as_str();
            let mut sealed = Sealed {
                line: line.to_owned(),
                version: version.to_owned(),
                release: String::new(),
                breaches: Vec::new(),
                covers: BTreeSet::new(),
                notes_covered: true,
                limits: Value::Null,
            };
            let mut any = false;
            for (_, _, pin) in pins
                .iter()
                .filter(|(_, at, pin)| *at == version && pin.line == line)
            {
                any = true;
                sealed.release.clone_from(&pin.release);
                let carried: Vec<(&str, Option<&Change>)> = pin
                    .changes
                    .iter()
                    .map(|(id, _)| (id.as_str(), changes.get(id.as_str()).copied()))
                    .collect();
                let identity = crate::identity::identity(
                    &pin.component,
                    release,
                    &carried,
                    &pin.artifacts,
                    &pin.bump,
                );
                if let Some(breach) = breach(index, pin, line, version, &identity) {
                    sealed.breaches.push((pin.file.clone(), breach));
                }
                sealed
                    .covers
                    .extend(pin.changes.iter().map(|(id, _)| id.clone()));
                sealed.notes_covered &= matches!(pin.stamp, Stamp::V2 { .. });
                if let Stamp::V2 { evidence, .. } = &pin.stamp
                    && sealed.limits.is_null()
                {
                    sealed.limits = evidence.limits.clone();
                }
            }
            if any {
                found.push(sealed);
            }
        }
    }
    found
}
