//! From a suite's selected cases to the batches its engine is handed.
//! Batching is an execution decision: it never changes which cases are
//! selected, and a plan is a pure function of the selection.

use std::collections::{BTreeMap, BTreeSet};

use run_model::cases::{Batch, BatchCase};

use crate::cases::{Case, Origin, SuiteIndex};
use crate::listing::group_of;
use crate::model::{Suite, Tests, Unit};
use crate::providers::{self, Key};

/// What a partition is made for.
pub struct Dispatch<'a> {
    /// The providers the suite's cases may require.
    pub tests: &'a Tests,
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
    /// The request runs every case alone.
    pub solo: bool,
}

fn origin(case: &Case) -> &'static str {
    match case.origin {
        Origin::Committed => "committed",
        Origin::Work => "work",
    }
}

/// What an engine is handed under one key: each unit with the cases it
/// runs.
type Units<'a> = Vec<(&'a str, Vec<&'a Case>)>;

/// The batches that run the selected cases of one suite, in plan order:
/// by key, then by smallest case id. An engine coarser than the
/// selection is handed what it can take: the cases it runs beside the
/// selected ones are in the batch, marked as not selected. No selected
/// case makes no batch.
///
/// Cases are kept apart, in this order, by what the engine can be
/// handed, by the providers they require, by the state they may not
/// share and the labels that run a case alone, and by how many
/// arguments one invocation carries. Where the engine cannot be handed
/// the split that asks for, nothing is guessed: the suite's cases come
/// back as one batch that says why it is never started.
pub fn partition(dispatch: &Dispatch<'_>) -> Vec<Batch> {
    let Dispatch {
        tests,
        suite,
        index,
        selected,
        byte_limit,
        selection,
        order,
        whole_unknown,
        solo,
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
    // What a batch needs of the host follows from the cases it holds.
    let need = |batch: &mut Batch, cases: &[&Case]| {
        let requires: BTreeSet<&str> = suite
            .requires
            .iter()
            .chain(cases.iter().flat_map(|case| &case.requires))
            .map(String::as_str)
            .collect();
        batch.needs = providers::needs(tests, suite, requires.into_iter());
        batch.requires = batch
            .needs
            .providers
            .iter()
            .map(|provider| provider.name.clone())
            .collect();
    };
    if suite.is_opaque() || *whole_unknown {
        let mut batch = Batch {
            opaque: true,
            ..blank()
        };
        need(&mut batch, &[]);
        return vec![batch];
    }
    if selected.is_empty() {
        return Vec::new();
    }
    match suite.select.unit {
        Unit::Suite => {
            let mut batch = blank();
            let cases: Vec<&Case> = index.cases.values().collect();
            batch.cases = cases.iter().map(|case| case_of(case)).collect();
            need(&mut batch, &cases);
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
            // A unit is handed over whole, so its cases must be able to
            // share one invocation.
            let mut keyed: BTreeMap<(String, Key), Units<'_>> = BTreeMap::new();
            let mut impossible: Vec<String> = Vec::new();
            for (unit, cases) in units {
                let key = Key::of(tests, suite, cases[0]);
                let odd = cases[1..]
                    .iter()
                    .find(|case| Key::of(tests, suite, case) != key || key.solo);
                if let Some(odd) = odd {
                    impossible.push(format!(
                        "{} and {} of group {unit} cannot share a batch ({}), and the engine of {} is handed a group whole",
                        cases[0].id,
                        odd.id,
                        key.apart(&Key::of(tests, suite, odd)),
                        suite.name
                    ));
                    keyed
                        .entry((".".to_owned(), Key::default()))
                        .or_default()
                        .push((unit, cases));
                    continue;
                }
                keyed
                    .entry((key.shown(suite), key))
                    .or_default()
                    .push((unit, cases));
            }
            if !impossible.is_empty() {
                let mut batch = blank();
                let mut held: Vec<&Case> = Vec::new();
                for (unit, cases) in keyed.into_values().flatten() {
                    batch.units.push(unit.to_owned());
                    held.extend(cases);
                }
                batch.units.sort();
                held.sort_by(|left, right| left.id.cmp(&right.id));
                batch.cases = held.iter().map(|case| case_of(case)).collect();
                batch.needs.impossible = Some(impossible.join("; "));
                return vec![batch];
            }
            let mut out: Vec<Batch> = Vec::new();
            for ((shown, key), mut units) in keyed {
                // Where the unit is the case, the cases of one group are cut
                // into batches one after another, so the set-up they share
                // is made in fewer of them. A batch can end inside a group.
                if suite.select.unit == Unit::Case {
                    units.sort_by(|(left, held), (right, other)| {
                        (group_of(held[0]), left).cmp(&(group_of(other[0]), right))
                    });
                }
                let most = if key.solo || *solo {
                    1
                } else {
                    suite.select.max.unwrap_or(usize::MAX).max(1)
                };
                let mut open: Option<(Batch, Vec<&Case>)> = None;
                let mut bytes = 0;
                for (unit, cases) in units {
                    let full = open.as_ref().is_none_or(|(batch, _)| {
                        batch.units.len() >= most || bytes + unit.len() + 1 > *byte_limit
                    });
                    if full {
                        if let Some((mut batch, held)) = open.take() {
                            need(&mut batch, &held);
                            out.push(batch);
                        }
                        open = Some((
                            Batch {
                                key: shown.clone(),
                                ..blank()
                            },
                            Vec::new(),
                        ));
                        bytes = 0;
                    }
                    let (batch, held) = open.as_mut().expect("a batch was just opened");
                    bytes += unit.len() + 1;
                    batch.units.push(unit.to_owned());
                    batch.cases.extend(cases.iter().map(|case| case_of(case)));
                    held.extend(cases);
                }
                if let Some((mut batch, held)) = open.take() {
                    need(&mut batch, &held);
                    out.push(batch);
                }
            }
            for batch in &mut out {
                batch.cases.sort_by(|left, right| left.id.cmp(&right.id));
                // The group chose the batch; within it the engine is
                // handed its units by id, as `--order` promises.
                batch.units.sort();
                if *order == Some("reverse") {
                    batch.units.reverse();
                }
            }
            // Two keys that read alike number their batches together.
            out.sort_by(|left, right| {
                let first = |batch: &Batch| batch.cases.first().map(|case| case.id.clone());
                (left.key.as_str(), first(left)).cmp(&(right.key.as_str(), first(right)))
            });
            out
        }
    }
}
