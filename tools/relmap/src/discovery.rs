//! What is kept of an engine's discovery between runs. A listing is a
//! function of files, so it is cached: under the tool store, in the
//! directory of this checkout, never in the repository. An entry is
//! reused only when its key is the one computed now; nothing ages out.
//! Beside the entries, the cases of a suite as they stood at a commit
//! are filed under that commit when the tree was exactly that commit:
//! what a later selection knows of a path that is gone.
//!
//! Nothing here runs a command. `known` is what `plan` and the listing
//! verbs read; it never writes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use run_model::glob::GlobSet;
use serde_json::{Value, json};
use test_model::cases::{Case, Fault, Rel, Source, SuiteIndex};
use test_model::listing::{self, Drift, Listing};
use test_model::{Suite, Tests};

use crate::tests::Statics;

/// The most entries kept per suite, and the most commits its cases are
/// filed under: the oldest go first.
const ENTRIES: usize = 8;
const COMMITS: usize = 32;

fn hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// A suite's name as one path segment.
fn segment(suite: &str) -> String {
    suite
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// The first line of a cache entry: what it is the listing of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) suite: String,
    /// The key of everything but the program: the declarations, the
    /// command as written and the content of every input.
    pub(crate) inputs_key: String,
    /// The whole key.
    pub(crate) key: String,
    /// The executable the listing came from, and the digest of its
    /// content.
    pub(crate) program: String,
    pub(crate) program_blake3: String,
    /// What the command took from the actions run before it.
    pub(crate) captures: Vec<Taken>,
}

/// One value a discovery command took from an action run before it:
/// the placeholder that names it, the value, and the digest of the
/// file the value names, `-` where it names none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    pub(crate) placeholder: String,
    pub(crate) value: String,
    pub(crate) blake3: String,
}

/// The values a discovery command is handed, each with the digest of
/// the file it names as that file is now.
pub(crate) fn taken(root: &Path, values: &[(String, String)]) -> Vec<Taken> {
    values
        .iter()
        .map(|(placeholder, value)| Taken {
            placeholder: placeholder.clone(),
            value: value.clone(),
            blake3: program_digest(&root.join(value)),
        })
        .collect()
}

/// What the cache holds for one suite and one state of its inputs.
pub(crate) enum Entry {
    Missing,
    /// A file that is no entry: it was damaged or cut short.
    Corrupt,
    Held(Header, String),
}

/// The discovery cache of one checkout.
pub(crate) struct Cache {
    root: PathBuf,
    env: BTreeMap<String, String>,
}

impl Cache {
    pub(crate) fn of(root: &Path, env: &BTreeMap<String, String>) -> Cache {
        Cache {
            root: root.to_path_buf(),
            env: env.clone(),
        }
    }

    /// The suite's directory; with `create` it is made and the
    /// checkout recorded beside the cache, so `store gc` can tell when
    /// the checkout is gone.
    fn dir(&self, suite: &str, create: bool) -> Option<PathBuf> {
        let dir = tool_store::checkout_cache(&self.env, &self.root, "relmap", "discovery", create)
            .ok()?;
        let dir = dir.join(segment(suite));
        if create {
            std::fs::create_dir_all(&dir).ok()?;
        }
        Some(dir)
    }

    /// The entry filed under `inputs_key`, if any.
    pub(crate) fn entry(&self, suite: &str, inputs_key: &str) -> Entry {
        let Some(path) = self
            .dir(suite, false)
            .map(|dir| dir.join(format!("{inputs_key}.ndjson")))
        else {
            return Entry::Missing;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return if path.exists() {
                Entry::Corrupt
            } else {
                Entry::Missing
            };
        };
        let Some((first, stream)) = text.split_once('\n') else {
            return Entry::Corrupt;
        };
        let Ok(head) = serde_json::from_str::<Value>(first) else {
            return Entry::Corrupt;
        };
        let member = |key: &str| head.get(key).and_then(Value::as_str).map(str::to_owned);
        let (Some(held), Some(inputs), Some(key), Some(program), Some(program_blake3)) = (
            member("suite"),
            member("inputs_key"),
            member("key"),
            member("program"),
            member("program_blake3"),
        ) else {
            return Entry::Corrupt;
        };
        if head.get("type").and_then(Value::as_str) != Some("discovery")
            || held != suite
            || inputs != inputs_key
        {
            return Entry::Corrupt;
        }
        let mut captures = Vec::new();
        for capture in head
            .get("captures")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |key: &str| capture.get(key).and_then(Value::as_str).map(str::to_owned);
            let (Some(placeholder), Some(value), Some(blake3)) =
                (text("placeholder"), text("value"), text("blake3"))
            else {
                return Entry::Corrupt;
            };
            captures.push(Taken {
                placeholder,
                value,
                blake3,
            });
        }
        Entry::Held(
            Header {
                suite: held,
                inputs_key: inputs,
                key,
                program,
                program_blake3,
                captures,
            },
            stream.to_owned(),
        )
    }

    /// Removes the entry filed under `inputs_key`.
    pub(crate) fn discard(&self, suite: &str, inputs_key: &str) {
        if let Some(dir) = self.dir(suite, false) {
            let _ = std::fs::remove_file(dir.join(format!("{inputs_key}.ndjson")));
        }
    }

    /// Files a listing as its engine printed it. Written beside and
    /// renamed: a reader sees the entry whole or not at all.
    pub(crate) fn store(&self, header: &Header, stream: &str) -> std::io::Result<()> {
        let dir = self
            .dir(&header.suite, true)
            .ok_or_else(|| std::io::Error::other("the tool store has no location"))?;
        let mut head = json!({
            "type": "discovery",
            "suite": header.suite,
            "inputs_key": header.inputs_key,
            "key": header.key,
            "program": header.program,
            "program_blake3": header.program_blake3,
        });
        if !header.captures.is_empty() {
            head["captures"] = header
                .captures
                .iter()
                .map(|taken| {
                    json!({
                        "placeholder": taken.placeholder,
                        "value": taken.value,
                        "blake3": taken.blake3,
                    })
                })
                .collect();
        }
        let target = dir.join(format!("{}.ndjson", header.inputs_key));
        let partial = dir.join(format!(
            ".{}.{}.partial",
            header.inputs_key,
            std::process::id()
        ));
        std::fs::write(&partial, format!("{head}\n{stream}"))?;
        std::fs::rename(&partial, &target)?;
        prune(&dir, ENTRIES);
        Ok(())
    }

    /// Files the suite's cases, as discovery left them, under the
    /// commit the tree is at.
    pub(crate) fn file_base(&self, commit: &str, index: &SuiteIndex) {
        if !index.discovered() {
            return;
        }
        let Some(dir) = self.dir(&index.suite, true).map(|dir| dir.join("base")) else {
            return;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let lines: Vec<String> = index
            .cases
            .values()
            .map(|case| case_record(case).to_string())
            .collect();
        let body = lines.join("\n");
        let head = json!({
            "type": "base",
            "suite": index.suite,
            "commit": commit,
            "key": index.key,
            "cases": lines.len(),
            "digest": hex(body.as_bytes()),
        });
        let target = dir.join(format!("{commit}.ndjson"));
        let partial = dir.join(format!(".{commit}.{}.partial", std::process::id()));
        if std::fs::write(&partial, format!("{head}\n{body}\n")).is_ok() {
            let _ = std::fs::rename(&partial, &target);
        }
        prune(&dir, COMMITS);
    }

    /// The suite's cases as they were filed under `commit`; `None`
    /// where nothing was, or what is there does not read.
    pub(crate) fn base(&self, suite: &str, commit: &str) -> Option<BTreeMap<String, Case>> {
        let path = self
            .dir(suite, false)?
            .join("base")
            .join(format!("{commit}.ndjson"));
        let text = std::fs::read_to_string(path).ok()?;
        let (first, body) = text.split_once('\n')?;
        let head: Value = serde_json::from_str(first).ok()?;
        let body = body.strip_suffix('\n').unwrap_or(body);
        if head.get("type").and_then(Value::as_str) != Some("base")
            || head.get("suite").and_then(Value::as_str) != Some(suite)
            || head.get("commit").and_then(Value::as_str) != Some(commit)
            || head.get("digest").and_then(Value::as_str) != Some(hex(body.as_bytes()).as_str())
        {
            return None;
        }
        let mut cases = BTreeMap::new();
        for line in body.lines().filter(|line| !line.is_empty()) {
            let case = case_read(&serde_json::from_str(line).ok()?)?;
            cases.insert(case.id.clone(), case);
        }
        Some(cases)
    }
}

/// Keeps the `most` newest entries of a directory.
fn prune(dir: &Path, most: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ndjson"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(most);
    for (_, path) in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

/// One case as a selection compares it between two commits: where it
/// is defined and everything it depends on, in one order.
pub(crate) fn case_record(case: &Case) -> Value {
    let mut deps: Vec<(&str, &str)> = case
        .deps
        .iter()
        .map(|dep| (dep.rel.as_str(), dep.path.as_str()))
        .collect();
    deps.sort_unstable();
    deps.dedup();
    json!({
        "id": case.id,
        "at": case.at,
        "group": case.group,
        "tags": case.tags,
        "covers": case.covers,
        "deps": deps.iter().map(|(rel, path)| json!([rel, path])).collect::<Vec<_>>(),
        "requires": case.requires,
        "state": case.state,
    })
}

fn case_read(record: &Value) -> Option<Case> {
    let texts = |key: &str| -> BTreeSet<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect()
    };
    let mut case = Case {
        id: record.get("id")?.as_str()?.to_owned(),
        at: record.get("at")?.as_str()?.to_owned(),
        group: record
            .get("group")
            .and_then(Value::as_str)
            .map(str::to_owned),
        tags: texts("tags"),
        covers: texts("covers"),
        requires: texts("requires"),
        ..Case::default()
    };
    for dep in record.get("deps")?.as_array()? {
        let rel = match dep.get(0)?.as_str()? {
            "exercises" => Rel::Exercises,
            "uses" => Rel::Uses,
            _ => return None,
        };
        case.depend(rel, dep.get(1)?.as_str()?, None, "base");
    }
    for (scope, token) in record.get("state")?.as_object()? {
        case.state.insert(scope.clone(), token.as_str()?.to_owned());
    }
    Some(case)
}

/// A declaration as the key reads it: everything it says, and not
/// where it is written.
fn declared(suite: &Suite, tests: &Tests) -> String {
    let mut plain = suite.clone();
    plain.site = String::new();
    let mut text = format!("{plain:?}\n");
    for name in suite.named_providers() {
        for provider in tests.provider_chain(name) {
            let mut plain = provider.clone();
            plain.site = String::new();
            text.push_str(&format!("{plain:?}\n"));
        }
    }
    text
}

/// The key of everything a listing is a function of but the program
/// that prints it: the protocol, the suite's declaration and those of
/// the providers it names, the command as written, the content of each
/// argument that names a file of the repository, and the path and
/// content of every file the discovery's `inputs` select. A touch
/// changes nothing; an edit, an addition or a removal changes the key.
pub(crate) fn inputs_key(statics: &Statics<'_>, suite: &Suite) -> Option<String> {
    let discovery = suite.engine_discovery.as_ref()?;
    let mut hasher = blake3::Hasher::new();
    let mut put = |part: &str| {
        hasher.update(part.as_bytes());
        hasher.update(b"\0");
    };
    put(&format!("relmap-cases {}", run_model::cases::PROTOCOL));
    put(&declared(suite, statics.tests));
    for arg in &discovery.argv {
        put(arg);
        let path = statics.root.join(arg);
        if !arg.contains('{') && path.is_file() {
            put(&std::fs::read(&path).map_or_else(|_| "-".to_owned(), |bytes| hex(&bytes)));
        }
    }
    let inputs = GlobSet::new(&discovery.inputs);
    let mut files: BTreeSet<String> = map_model::Tree::whole(statics.root, statics.model)
        .map(|tree| tree.files().map(str::to_owned).collect())
        .unwrap_or_default();
    files.extend(statics.walked(suite));
    for file in files.iter().filter(|file| inputs.matches(file)) {
        put(file);
        put(&std::fs::read(statics.root.join(file))
            .map_or_else(|_| "-".to_owned(), |bytes| hex(&bytes)));
    }
    Some(hasher.finalize().to_hex().to_string())
}

/// The digest of a program's content.
pub(crate) fn program_digest(exe: &Path) -> String {
    std::fs::read(exe).map_or_else(|_| "-".to_owned(), |bytes| hex(&bytes))
}

/// The whole key of a listing: its inputs' key, the program that
/// prints it, by path and content, and each value the command took
/// from an action run before it, with the content of the file the
/// value names. A program that was built again and came out different
/// is another key, wherever in the command it is named.
pub(crate) fn key(inputs_key: &str, exe: &Path, digest: &str, captures: &[Taken]) -> String {
    let mut text = format!("{inputs_key}\0{}\0{digest}", exe.display());
    for taken in captures {
        text.push_str(&format!(
            "\0{}\0{}\0{}",
            taken.placeholder, taken.value, taken.blake3
        ));
    }
    format!("blake3:{}", hex(text.as_bytes()))
}

/// What is known of one suite's cases, and what came with knowing it.
pub(crate) struct Known {
    pub(crate) index: SuiteIndex,
    /// What the listing says of the relations the map declares.
    pub(crate) drift: Vec<Drift>,
    /// Why the engine cannot be handed what the suite's labels and
    /// exclusions ask.
    pub(crate) split: Vec<String>,
    pub(crate) notes: Vec<String>,
    /// `fresh`, `cached`, or nothing for a suite no engine lists.
    pub(crate) how: Option<&'static str>,
}

impl Known {
    fn bare(index: SuiteIndex) -> Known {
        Known {
            index,
            drift: Vec::new(),
            split: Vec::new(),
            notes: Vec::new(),
            how: None,
        }
    }
}

/// The suite's index from a listing its engine printed: checked against
/// what relmap enumerates itself, the declared relations laid over it,
/// and every case validated.
pub(crate) fn indexed(
    statics: &Statics<'_>,
    suite: &Suite,
    listing: &Listing,
    source: Source,
    key: &str,
) -> Known {
    let walked = statics.walked(suite);
    let enumerated = suite
        .enumerator
        .is_some()
        .then(|| statics.enumerated(suite, &walked));
    let mut index = listing::index(suite, listing, enumerated.as_ref(), source, key);
    let drift = listing::drift(suite, &index);
    statics.finish(suite, &walked, &mut index);
    let split = listing::split_groups(suite, &index);
    Known {
        index,
        drift,
        split,
        notes: listing
            .remarks
            .iter()
            .map(|remark| format!("the engine of {} remarks: {remark}", suite.name))
            .collect(),
        how: None,
    }
}

/// What the static enumerator alone knows of a suite.
pub(crate) fn enumerated(statics: &Statics<'_>, suite: &Suite) -> Known {
    let index = statics.index(suite);
    let split = listing::split_groups(suite, &index);
    Known {
        split,
        ..Known::bare(index)
    }
}

/// What is known of a suite with nothing run and nothing written: the
/// cached listing where an entry matches the inputs as they are, the
/// program it came from is still the file it was, and so is every file
/// its command took from an action run before it; else what the static
/// enumerator knows, which for a suite only its engine can list is
/// nothing. No action is run to ask what it would capture now: what
/// was built is compared as it lies on disk.
pub(crate) fn known(statics: &Statics<'_>, cache: &Cache, suite: &Suite) -> Known {
    if let Some(inputs_key) = inputs_key(statics, suite)
        && let Entry::Held(header, stream) = cache.entry(&suite.name, &inputs_key)
        && program_digest(Path::new(&header.program)) == header.program_blake3
        && header
            .captures
            .iter()
            .all(|taken| program_digest(&statics.root.join(&taken.value)) == taken.blake3)
        && let Ok(listing) = listing::read(suite, &stream)
    {
        let mut known = indexed(statics, suite, &listing, Source::Cache, &header.key);
        known.how = Some("cached");
        return known;
    }
    enumerated(statics, suite)
}

/// A suite whose discovery came to nothing: not discovered, with why.
pub(crate) fn failed(suite: &Suite, fault: Fault, message: String) -> Known {
    let mut index = SuiteIndex::unknown(&suite.name);
    index.fault(fault, None, message);
    Known::bare(index)
}
