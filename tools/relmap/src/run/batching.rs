//! What a test request says about how its cases are batched (`--solo`,
//! `--order`), the earlier run it answers (`--confirms`), and how a
//! plan shows what a batch needs of the host before anything is asked
//! of it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use run_exec::Options;
use run_exec::evidence;
use run_model::cases::Batch;
use run_model::model::Decls;
use run_model::providers::shown_size;
use serde_json::json;
use test_model::cases::SuiteIndex;
use test_model::{Suite, Unit};

use super::suites::SuiteFlags;

/// The order cases are handed to an engine that takes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum OrderArg {
    /// By id; what an engine does unasked
    Sorted,
    /// By id, last first
    Reverse,
}

impl OrderArg {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            OrderArg::Sorted => "sorted",
            OrderArg::Reverse => "reverse",
        }
    }
}

/// The flags of a test request that shape its batches.
#[derive(Clone, Debug, Default, clap::Args)]
pub(crate) struct BatchFlags {
    /// Run every selected case in a batch of its own; a suite whose
    /// engine cannot be handed one case refuses
    #[arg(long)]
    pub(crate) solo: bool,
    /// The order the cases of a batch are run in, for the suites whose
    /// engine takes one
    #[arg(long, value_name = "ORDER")]
    pub(crate) order: Option<OrderArg>,
}

impl BatchFlags {
    pub(crate) fn any(&self) -> bool {
        self.solo || self.order.is_some()
    }
}

/// Why a suite cannot run each of its cases alone; `None` for one that
/// can.
pub(crate) fn solo_unsupported(suite: &Suite, whole_unknown: bool) -> Option<String> {
    if suite.is_opaque() || whole_unknown {
        return Some(format!(
            "{} declares no discovery: its cases are unknown, and it runs only whole",
            suite.name
        ));
    }
    match suite.select.unit {
        Unit::Case => None,
        unit => Some(format!(
            "the engine of {} is handed a {} at a time, never one case",
            suite.name,
            if unit == Unit::Group {
                "group"
            } else {
                "whole suite"
            }
        )),
    }
}

/// Whether a suite's engine takes the order of its cases: it says so
/// when it lists them, or, for a suite relmap enumerates itself, its
/// action names `{cases.order}`.
pub(crate) fn takes_order(decls: &Decls, suite: &Suite, index: &SuiteIndex) -> bool {
    if index.ordered {
        return true;
    }
    if suite.engine_discovery.is_some() {
        return false;
    }
    decls.action(&suite.action).is_some_and(|action| {
        action
            .run
            .iter()
            .chain(&action.check)
            .flat_map(|form| &form.argv)
            .chain(action.args.iter().flat_map(|group| &group.argv))
            .any(|arg| arg.contains("{cases.order}"))
    })
}

/// The directory the run's evidence tree is kept under.
pub(crate) fn evidence_parent(flags: &SuiteFlags, options: &Options) -> Option<PathBuf> {
    flags
        .evidence
        .clone()
        .map(|dir| std::path::absolute(&dir).unwrap_or(dir))
        .or_else(|| evidence::default_parent(&options.env))
}

/// An earlier run a request answers.
pub(crate) struct Confirmed {
    /// The run's id.
    pub(crate) run: String,
    /// The cases the run holds a record for that is not `passed`, each
    /// by its suite and its id.
    pub(crate) open: BTreeSet<(String, String)>,
}

/// Reads the run `run` kept under `parent`: it must be there and have
/// finished. Why it cannot be answered, otherwise.
pub(crate) fn confirmed(parent: Option<&Path>, run: &str) -> Result<Confirmed, String> {
    if run.is_empty() || run == "." || run == ".." || run.contains('/') {
        return Err(format!(
            "{run} is no run id: a run is named as its summary names it (`run_id`)"
        ));
    }
    let Some(parent) = parent else {
        return Err(
            "no evidence directory is known: pass --evidence DIR, the one the earlier run was kept under"
                .to_owned(),
        );
    };
    let dir = parent.join(run);
    if !dir.is_dir() {
        return Err(format!("no run {run} is kept under {}", parent.display()));
    }
    let finished = std::fs::read_to_string(dir.join("run.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|document| document.get("summary").is_some());
    if !finished {
        return Err(format!(
            "the run {run} never finished: its run.json holds no summary, so nothing says what its cases came to"
        ));
    }
    let journal = std::fs::read_to_string(dir.join("journal.ndjson"))
        .map_err(|error| format!("the journal of run {run} does not read: {error}"))?;
    let mut open = BTreeSet::new();
    for record in journal
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    {
        let text = |key: &str| record.get(key).and_then(serde_json::Value::as_str);
        if text("type") != Some("case") || text("status") == Some("passed") {
            continue;
        }
        if let (Some(suite), Some(case)) = (text("suite"), text("case")) {
            open.insert((suite.to_owned(), case.to_owned()));
        }
    }
    Ok(Confirmed {
        run: run.to_owned(),
        open,
    })
}

/// What a plan's record says of what a batch needs: nothing for a batch
/// that needs nothing. A probe is not run by a plan; it is pending.
pub(crate) fn plan_members(batch: &Batch) -> Vec<(&'static str, serde_json::Value)> {
    let needs = &batch.needs;
    let mut out = Vec::new();
    if !needs.providers.is_empty() {
        let providers: Vec<serde_json::Value> = needs
            .providers
            .iter()
            .map(|provider| {
                json!({
                    "name": provider.name,
                    "kind": provider.kind,
                    "platforms": provider.platforms,
                    "probe": provider.probe.as_ref().map(|_| "pending"),
                    "precondition": provider.precondition.is_some(),
                    "clean": provider.clean.is_some(),
                })
            })
            .collect();
        out.push(("providers", providers.into()));
    }
    if !needs.memory.is_empty() || !needs.locks.is_empty() || !needs.exclusive_by.is_empty() {
        let memory = needs.memory.iter().map(|claim| {
            json!({
                "kind": "memory",
                "value": claim.bytes,
                "advisory": claim.advisory,
                "by": claim.by,
            })
        });
        let locks = needs.locks.iter().map(|lock| {
            let mut out = json!({
                "kind": "lock",
                "value": lock.key,
                "scope": lock.scope.as_str(),
                "by": lock.by,
            });
            if let Some(count) = lock.count {
                out["count"] = count.into();
            }
            out
        });
        let exclusive = needs.exclusive_by.iter().map(|by| {
            json!({
                "kind": "exclusive",
                "by": by,
            })
        });
        out.push((
            "claims",
            memory
                .chain(locks)
                .chain(exclusive)
                .collect::<Vec<_>>()
                .into(),
        ));
    }
    if let Some(why) = &needs.impossible {
        out.push(("impossible", why.clone().into()));
    }
    out
}

/// The same for the human view of a plan, a line each.
pub(crate) fn plan_lines(batch: &Batch) -> Vec<String> {
    let needs = &batch.needs;
    let mut out = Vec::new();
    for provider in &needs.providers {
        let mut checks: Vec<&str> = Vec::new();
        if provider.probe.is_some() {
            checks.push("probe pending");
        }
        if provider.precondition.is_some() {
            checks.push("precondition around the batch");
        }
        if provider.clean.is_some() {
            checks.push("clean check after it");
        }
        if !provider.platforms.is_empty() {
            checks.push("platform checked at the run");
        }
        out.push(format!(
            "  requires {} ({}): {}",
            provider.name,
            provider.kind,
            if checks.is_empty() {
                "nothing to ask".to_owned()
            } else {
                checks.join(", ")
            }
        ));
    }
    for claim in &needs.memory {
        out.push(format!(
            "  claims memory {}{} ({})",
            shown_size(claim.bytes),
            if claim.advisory { " advisory" } else { "" },
            claim.by
        ));
    }
    for lock in &needs.locks {
        match lock.count {
            Some(count) => out.push(format!(
                "  claims lock {} scope={} count={count} ({}): at most {count} tasks of the run hold it at once; one waits for it before it starts",
                lock.key,
                lock.scope.as_str(),
                lock.by
            )),
            None => out.push(format!(
                "  claims lock {} scope={} ({})",
                lock.key,
                lock.scope.as_str(),
                lock.by
            )),
        }
    }
    for by in &needs.exclusive_by {
        out.push(format!(
            "  claims exclusive ({by}): starts once no other task of the run runs; none starts beside it until it ends"
        ));
    }
    if let Some(why) = &needs.impossible {
        out.push(format!("  partition-impossible: {why}"));
    }
    out
}
