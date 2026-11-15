//! relmap's case protocol, version 1, as this harness speaks it: the
//! selection listed as discovery records, and a run written as case
//! records beside the lines it prints.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;

use serde_json::json;

use crate::args::Options;
use crate::manifest::Case;
use crate::{Checked, Exit};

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

/// `--list --format relmap-cases`: the selected cases as discovery
/// records. A case is defined at its line of the manifest and reads the
/// fixture, the overlay, the layer and the config home its block names;
/// what it reads of the profile library is not told apart per case, so
/// the dependencies are stated as partial.
pub(crate) fn list(options: &Options, cases: &[Case]) -> Exit {
    if !accepted() {
        eprintln!(
            "relmap-fixtures: the caller takes case protocols {}, and this harness speaks {PROTOCOL}",
            std::env::var("RELMAP_CASES_PROTOCOLS").unwrap_or_default()
        );
        return Exit::Setup;
    }
    let manifest = options.manifest();
    let manifest = manifest
        .strip_prefix(&options.repo)
        .unwrap_or(&manifest)
        .to_string_lossy()
        .into_owned();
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
    for case in cases {
        let mut deps = vec![json!({
            "rel": "uses",
            "path": fixture_path(&case.fixture),
            "role": "fixture",
        })];
        if let Some(overlay) = &case.overlay {
            deps.push(json!({
                "rel": "uses",
                "path": fixture_path(&format!("{}/scenarios/{overlay}", case.fixture)),
                "role": "overlay",
            }));
        }
        if let Some(layer) = &case.layer {
            deps.push(json!({ "rel": "uses", "path": fixture_path(layer), "role": "layer" }));
        }
        if let Some(home) = &case.config_home {
            deps.push(json!({ "rel": "uses", "path": fixture_path(home), "role": "config-home" }));
        }
        println!(
            "{}",
            json!({
                "type": "case",
                "id": case.name,
                "at": { "path": manifest, "line": case.line },
                "deps": deps,
            })
        );
    }
    println!(
        "{}",
        json!({ "type": "end", "cases": cases.len(), "problems": 0 })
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

    /// A case is about to be composed and run.
    pub(crate) fn start(&mut self, case: &Case) {
        self.write(&json!({ "type": "case-start", "id": case.name }));
    }

    /// What a case came to. One that could not be set up is `errored`,
    /// never `failed`: it says nothing of what the case tests.
    pub(crate) fn case(
        &mut self,
        case: &Case,
        verdict: &Result<Checked, Vec<String>>,
        millis: u128,
    ) {
        let millis = u64::try_from(millis).unwrap_or(u64::MAX);
        let record = match verdict {
            Ok(Checked::Passed(_)) => json!({
                "type": "case",
                "id": case.name,
                "status": "passed",
                "duration_ms": millis,
                "checks": case.expects.len(),
            }),
            Ok(Checked::Failed(problems)) => json!({
                "type": "case",
                "id": case.name,
                "status": "failed",
                "duration_ms": millis,
                "checks": case.expects.len(),
                "detail": problems.first(),
            }),
            Err(problems) => json!({
                "type": "case",
                "id": case.name,
                "status": "errored",
                "reason": "setup",
                "duration_ms": millis,
                "detail": problems.first(),
            }),
        };
        self.terminal += 1;
        self.write(&record);
    }

    /// The run handed over `dispatched` cases and ended each.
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
