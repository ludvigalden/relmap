//! Fixture hashes in and out of a materialised history: the fixture's
//! hashes are made up, so the changelog gets the real commits and the
//! output gets the fixture hashes back.

use std::collections::BTreeMap;
use std::path::Path;

/// Replace every fixture hash in each `.kdl` document under `dir` by
/// its real commit; how many documents changed.
pub(crate) fn into_tree(dir: &Path, map: &BTreeMap<String, String>) -> Result<usize, String> {
    let mut changed = 0usize;
    if !dir.is_dir() {
        return Ok(changed);
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            changed += into_tree(&path, map)?;
        } else if path.extension().is_some_and(|ext| ext == "kdl") {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            let mapped = replace(&text, map.iter());
            if mapped != text {
                std::fs::write(&path, mapped)
                    .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// `text` with every real commit of `map` replaced by its fixture hash.
pub(crate) fn out_of(text: &str, map: &BTreeMap<String, String>) -> String {
    replace(text, map.iter().map(|(fixture, real)| (real, fixture)))
}

/// `text` with every `from` replaced by its `to`; hashes are 40 hex
/// digits each, so no replacement can create another.
fn replace<'a>(text: &str, pairs: impl Iterator<Item = (&'a String, &'a String)>) -> String {
    let mut out = text.to_owned();
    for (from, to) in pairs {
        if out.contains(from.as_str()) {
            out = out.replace(from.as_str(), to);
        }
    }
    out
}
