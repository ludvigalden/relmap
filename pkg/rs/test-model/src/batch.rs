//! From a suite's selected cases to the batches its engine is handed.
//! Batching is an execution decision: it never changes which cases are
//! selected, and a plan is a pure function of the selection.

use std::collections::{BTreeMap, BTreeSet};

use run_model::cases::{Batch, BatchCase};

use crate::cases::{Case, Origin, SuiteIndex};
use crate::model::{Suite, Unit};

/// What a partition is made for.
pub struct Dispatch<'a> {
    pub suite: &'a Suite,
    pub index: &'a SuiteIndex,
    /// The ids the selection asks for.
    pub selected: &'a BTreeSet<String>,
    /// The most bytes of unit arguments one invocation may carry.
    pub byte_limit: usize,
    /// The digest of the selection.
    pub selection: &'a str,
    /// `sorted` or `reverse`, when the request asks for an order.
    pub order: Option<&'a str>,
    /// The suite's cases are unknown and the request runs it whole.
    pub whole_unknown: bool,
}

fn origin(case: &Case) -> &'static str {
    match case.origin {
        Origin::Committed => "committed",
        Origin::Work => "work",
    }
}

/// The unit of the engine a case belongs to under `select group`: its
/// group, or itself where the engine gave it none.
fn group_of(case: &Case) -> &str {
    case.group.as_deref().unwrap_or(&case.id)
}

/// The batches that run the selected cases of one suite, in plan order.
/// An engine coarser than the selection is handed what it can take: the
/// cases it runs beside the selected ones are in the batch, marked as
/// not selected. No selected case makes no batch.
pub fn partition(dispatch: &Dispatch<'_>) -> Vec<Batch> {
    let Dispatch {
        suite,
        index,
        selected,
        byte_limit,
        selection,
        order,
        whole_unknown,
    } = dispatch;
    let blank = || Batch {
        suite: suite.name.clone(),
        key: ".".to_owned(),
        protocol: suite.protocol.is_some(),
        checks_required: suite.checks_required,
        order: order.map(str::to_owned),
        selection: (*selection).to_owned(),
        ..Batch::default()
    };
    let case_of = |case: &Case| BatchCase {
        id: case.id.clone(),
        selected: selected.contains(&case.id),
        origin: origin(case),
    };
    if suite.is_opaque() || *whole_unknown {
        return vec![Batch {
            opaque: true,
            ..blank()
        }];
    }
    if selected.is_empty() {
        return Vec::new();
    }
    match suite.select.unit {
        Unit::Suite => {
            let mut batch = blank();
            batch.cases = index.cases.values().map(case_of).collect();
            vec![batch]
        }
        Unit::Group | Unit::Case => {
            // What the engine is handed, each with the cases it runs.
            let mut units: BTreeMap<&str, Vec<&Case>> = BTreeMap::new();
            if suite.select.unit == Unit::Group {
                let wanted: BTreeSet<&str> = index
                    .cases
                    .values()
                    .filter(|case| selected.contains(&case.id))
                    .map(group_of)
                    .collect();
                for case in index.cases.values() {
                    if wanted.contains(group_of(case)) {
                        units.entry(group_of(case)).or_default().push(case);
                    }
                }
            } else {
                for case in index.cases.values() {
                    if selected.contains(&case.id) {
                        units.insert(case.id.as_str(), vec![case]);
                    }
                }
            }
            let most = suite.select.max.unwrap_or(usize::MAX).max(1);
            let mut out: Vec<Batch> = Vec::new();
            let mut bytes = 0;
            for (unit, cases) in units {
                let full = out.last().is_none_or(|batch| {
                    batch.units.len() >= most || bytes + unit.len() + 1 > *byte_limit
                });
                if full {
                    out.push(blank());
                    bytes = 0;
                }
                let batch = out.last_mut().expect("a batch was just opened");
                bytes += unit.len() + 1;
                batch.units.push(unit.to_owned());
                batch.cases.extend(cases.into_iter().map(case_of));
            }
            for batch in &mut out {
                batch.cases.sort_by(|left, right| left.id.cmp(&right.id));
                if *order == Some("reverse") {
                    batch.units.reverse();
                }
            }
            out
        }
    }
}
