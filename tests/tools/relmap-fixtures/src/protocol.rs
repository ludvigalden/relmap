//! relmap's case protocol, version 1, as this harness speaks it: the
//! selection listed as discovery records, and a run written as case
//! records beside the lines it prints.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;

use serde_json::json;

use crate::cases::Group;
use crate::{Exit, Part, Verdict};

const PROTOCOL: u64 = 1;
const ENGINE: &str = "relmap-fixtures";

/// Whether the caller takes the version spoken here. It names the ones
/// it takes in `RELMAP_CASES_PROTOCOLS`; a caller that names none is
/// taken to read this one.
fn accepted() -> bool {
    match std::env::var("RELMAP_CASES_PROTOCOLS") {
        Ok(versions) => versions
            .split(|at: char| at == ',' || at.is_whitespace())
            .any(|version| version.parse() == Ok(PROTOCOL)),
        Err(_) => true,
    }
}

/// A path under the fixtures directory, from the repository's root.
fn fixture_path(inside: &str) -> String {
    format!("tests/fixtures/{inside}")
}

/// `--list --format relmap-cases`: the selected groups as discovery
/// records. A group is one case for relmap, defined by its file, and
/// reads the fixtures, overlays, layers and config homes its cases name;
/// what they read of the profile library is not told apart per case, so
/// the dependencies are stated as partial.
pub(crate) fn list(groups: &[Group]) -> Exit {
    if !accepted() {
        eprintln!(
            "relmap-fixtures: the caller takes case protocols {}, and this harness speaks {PROTOCOL}",
            std::env::var("RELMAP_CASES_PROTOCOLS").unwrap_or_default()
        );
        return Exit::Setup;
    }
    println!(
        "{}",
        json!({
            "type": "hello",
            "protocol": PROTOCOL,
            "engine": ENGINE,
            "engine_version": env!("CARGO_PKG_VERSION"),
            "select": "case",
            "deps": "partial",
        })
    );
    for group in groups {
        let mut deps: BTreeSet<(String, &str)> = BTreeSet::new();
        for case in &group.cases {
            deps.insert((fixture_path(&case.fixture), "fixture"));
            if let Some(overlay) = &case.overlay {
                deps.insert((
                    fixture_path(&format!("{}/scenarios/{overlay}", case.fixture)),
                    "overlay",
                ));
            }
            for layer in &case.layers {
                deps.insert((fixture_path(&layer.dir), "layer"));
            }
            if let Some(home) = &case.config_home {
                deps.insert((fixture_path(home), "config-home"));
            }
        }
        let deps: Vec<_> = deps
            .into_iter()
            .map(|(path, role)| json!({ "rel": "uses", "path": path, "role": role }))
            .collect();
        println!(
            "{}",
            json!({
                "type": "case",
                "id": group.stem,
                "at": { "path": group.path },
                "deps": deps,
            })
        );
    }
    println!(
        "{}",
        json!({ "type": "end", "cases": groups.len(), "problems": 0 })
    );
    Exit::Passed
}

/// The case records of one run, written as each case ends so that a run
/// that is cut short leaves what had happened.
pub(crate) struct Records {
    out: File,
    terminal: usize,
    failure: Option<String>,
}

impl Records {
    pub(crate) fn create(path: &Path) -> Result<Records, String> {
        let out = File::create(path)
            .map_err(|error| format!("cannot write the records to {}: {error}", path.display()))?;
        Ok(Records {
            out,
            terminal: 0,
            failure: None,
        })
    }

    fn write(&mut self, record: &serde_json::Value) {
        let written = writeln!(self.out, "{record}").and_then(|()| self.out.flush());
        if let Err(error) = written {
            self.failure
                .get_or_insert(format!("cannot write the records: {error}"));
        }
    }

    /// A group is about to be composed and run.
    pub(crate) fn start(&mut self, group: &Group) {
        self.write(&json!({ "type": "case-start", "id": group.stem }));
    }

    /// What a group came to, each of its cases and checks a part. It
    /// failed when a part failed; it erred, with the reason `setup`, when
    /// no part failed and one could not be set up, which says nothing of
    /// what that part tests.
    pub(crate) fn group(&mut self, group: &Group, parts: &[Part], millis: u128) {
        let millis = u64::try_from(millis).unwrap_or(u64::MAX);
        let failed = parts
            .iter()
            .any(|part| matches!(part.verdict, Verdict::Failed(_)));
        let errored = parts
            .iter()
            .any(|part| matches!(part.verdict, Verdict::Errored(_)));
        let checks: usize = parts
            .iter()
            .filter(|part| !matches!(part.verdict, Verdict::Errored(_)))
            .map(|part| part.checks)
            .sum();
        let sub: Vec<_> = parts
            .iter()
            .map(|part| match &part.verdict {
                Verdict::Passed(_) => json!({ "name": part.name, "status": "passed" }),
                Verdict::Failed(_) => json!({ "name": part.name, "status": "failed" }),
                Verdict::Errored(_) => {
                    json!({ "name": part.name, "status": "errored", "reason": "setup" })
                }
            })
            .collect();
        let detail = parts.iter().find_map(|part| match &part.verdict {
            Verdict::Failed(problems) | Verdict::Errored(problems) => problems
                .first()
                .map(|problem| format!("{}: {problem}", part.name)),
            Verdict::Passed(_) => None,
        });
        let mut record = json!({
            "type": "case",
            "id": group.stem,
            "status": "passed",
            "duration_ms": millis,
            "checks": checks,
            "sub": sub,
        });
        if failed {
            record["status"] = json!("failed");
        } else if errored {
            record["status"] = json!("errored");
            record["reason"] = json!("setup");
        }
        if let Some(detail) = detail {
            record["detail"] = json!(detail);
        }
        self.terminal += 1;
        self.write(&record);
    }

    /// The run handed over `dispatched` groups and ended each.
    pub(crate) fn end(&mut self, dispatched: usize) {
        let terminal = self.terminal;
        self.write(&json!({ "type": "end", "dispatched": dispatched, "terminal": terminal }));
    }

    /// `Err` when a record could not be written: the run then says so
    /// and fails, since its caller reads the records as the verdict.
    pub(crate) fn finish(self) -> Result<(), String> {
        self.failure.map_or(Ok(()), Err)
    }
}
