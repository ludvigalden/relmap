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

/// Replace every fixture hash in each `.json` version file under `dir`
/// by its real commit; how many files changed. A version file lists
/// commits sorted by hash, and real commits sort in another order than
/// the fixture's, so each run of hash-only lines is sorted again.
pub(crate) fn into_version_files(
    dir: &Path,
    map: &BTreeMap<String, String>,
) -> Result<usize, String> {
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
            changed += into_version_files(&path, map)?;
        } else if path.extension().is_some_and(|ext| ext == "json") {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            let mapped = sort_hash_runs(&replace(&text, map.iter()));
            if mapped != text {
                std::fs::write(&path, mapped)
                    .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// `text` with each run of consecutive lines holding one quoted hash
/// each sorted, the comma kept on every line but the run's last.
fn sort_hash_runs(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let hash_of = |line: &str| -> Option<(String, String)> {
        let body = line.trim_end_matches('\n');
        let indent = &body[..body.len() - body.trim_start().len()];
        let quoted = body.trim_start().trim_end_matches(',');
        let hash = quoted.strip_prefix('"')?.strip_suffix('"')?;
        (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| (indent.to_owned(), hash.to_owned()))
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < lines.len() {
        let mut end = at;
        while end < lines.len() && hash_of(lines[end]).is_some() {
            end += 1;
        }
        if end == at {
            out.push_str(lines[at]);
            at += 1;
            continue;
        }
        let last_comma = lines[end - 1].trim_end_matches('\n').ends_with(',');
        let mut run: Vec<(String, String)> =
            lines[at..end].iter().filter_map(|l| hash_of(l)).collect();
        run.sort_by(|a, b| a.1.cmp(&b.1));
        let count = run.len();
        for (index, (indent, hash)) in run.into_iter().enumerate() {
            let comma = if index + 1 < count || last_comma {
                ","
            } else {
                ""
            };
            out.push_str(&format!("{indent}\"{hash}\"{comma}\n"));
        }
        at = end;
    }
    out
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

/// One word of a case's command line with every fixture hash replaced
/// by its real commit, so a case can hand relmap a commit by the name
/// the fixture gives it. A hash that follows `refs/fixture/` stays: it
/// is the name of a ref the materialised repository holds.
pub(crate) fn into_word(word: &str, map: &BTreeMap<String, String>) -> String {
    const FIXTURE_REF: &str = "refs/fixture/";
    let mut out = String::new();
    let mut rest = word;
    'scan: while !rest.is_empty() {
        for (fixture, real) in map {
            if rest.starts_with(fixture.as_str()) {
                out.push_str(if out.ends_with(FIXTURE_REF) {
                    fixture
                } else {
                    real
                });
                rest = &rest[fixture.len()..];
                continue 'scan;
            }
        }
        let next = rest.chars().next().map_or(1, char::len_utf8);
        out.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    out
}
