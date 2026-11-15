//! The suites of a test run: which are candidates of the request, what
//! is known of their cases, which cases the request selects, and the
//! batches those come to. What is prepared here is handed to the
//! planner as batches and to the executor as the selection to report.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use run_exec::evidence::{self, Evidence};
use run_exec::{CasesContext, Options, Postlude, SuiteContext};
use run_model::cases::SuiteRun;
use run_model::model::ActionKind;
use run_model::scope::Scope;
use run_model::status::Cause;
use test_model::cases::SuiteIndex;
use test_model::{Dispatch, Suite};

use super::{Request, World, guard};
use crate::Exit;

/// The flags of a test run that concern its suites.
#[derive(Clone, Debug, Default, clap::Args)]
pub(crate) struct SuiteFlags {
    /// Keep the run's evidence tree under this directory instead of the
    /// user's state directory
    #[arg(long, value_name = "DIR", conflicts_with = "no_evidence")]
    pub(crate) evidence: Option<PathBuf>,
    /// Keep no evidence tree; the summary then says `evidence: none`
    #[arg(long)]
    pub(crate) no_evidence: bool,
}

fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// The suites the request may run: those whose action the request's
/// `--only` and `--kind` leave in.
fn candidates<'a>(world: &'a World, options: &Options) -> Vec<&'a Suite> {
    if !options.kinds.is_empty() && !options.kinds.contains(&ActionKind::Test) {
        return Vec::new();
    }
    world
        .mapped
        .tests
        .suites
        .values()
        .filter(|suite| world.decls.actions.contains_key(&suite.action))
        .filter(|suite| options.only.is_empty() || options.only.contains(&suite.action))
        .collect()
}

/// A diagnostic of a suite, as the run's report writes it.
fn problem(code: &'static diagnostics::Code, message: &str, at: &str) -> String {
    diagnostics::render(diagnostics::Level::Error, code, message, at, None)
}

/// The members of a suite's record known before it runs.
fn suite_record(suite: &Suite, index: &SuiteIndex, whole: &str) -> Vec<(String, String)> {
    let mut discovery = serde_json::Map::new();
    discovery.insert("mode".into(), suite.discovery().into());
    discovery.insert(
        "source".into(),
        index
            .source
            .map_or(serde_json::Value::Null, |source| source.as_str().into()),
    );
    discovery.insert(
        "key".into(),
        index
            .key
            .clone()
            .map_or(serde_json::Value::Null, Into::into),
    );
    let (engine, version) = match &index.engine {
        Some((engine, version)) => (engine.clone().into(), version.clone().into()),
        None => (serde_json::Value::Null, serde_json::Value::Null),
    };
    discovery.insert("engine".into(), engine);
    discovery.insert("engine_version".into(), version);
    discovery.insert("deps".into(), index.knowledge.as_str().into());
    vec![
        (
            "discovery".to_owned(),
            serde_json::Value::Object(discovery).to_string(),
        ),
        ("whole".to_owned(), quoted(whole)),
    ]
}

/// Prepares the suites of a test run: discovers what can be known of
/// each candidate without running it, selects its cases, and puts the
/// batches, the selection's records and the run's evidence tree into
/// `options`. A request no suite is a candidate of is left as it is.
pub(crate) fn prepare(
    world: &World,
    options: &mut Options,
    request: &Request,
    scope: &Scope,
    flags: &SuiteFlags,
    plan_only: bool,
) -> Result<(), Exit> {
    let suites = candidates(world, options);
    if suites.is_empty() {
        return Ok(());
    }
    let statics = crate::tests::statics(&world.mapped, &world.root, &world.decls);
    let map_index = world.index();
    let mut context = CasesContext::default();
    let mut unresolved: Vec<serde_json::Value> = Vec::new();
    let mut whole_suites: Vec<serde_json::Value> = Vec::new();
    let mut digest = blake3::Hasher::new();
    let byte_limit = super::byte_limit();
    for suite in suites {
        let index = statics.index(suite);
        let suite_scope = test_model::Scope::of(&world.decls, &map_index, suite);
        let reached = scope.is_whole()
            || scope
                .paths
                .iter()
                .any(|path| suite_scope.touched(&map_index, path));
        for found in &index.problems {
            context
                .problems
                .push(problem(found.fault.code(), &found.message, &suite.site));
        }
        let undecided = index.unresolved();
        let mut selected: BTreeSet<String> = BTreeSet::new();
        if reached && index.discovered() {
            selected = index
                .cases
                .keys()
                .filter(|id| !undecided.contains_key(id.as_str()))
                .cloned()
                .collect();
        }
        if reached && !index.discovered() && !suite.is_opaque() {
            // A candidate whose cases are unknown: nothing of it can be
            // selected, and the run cannot vouch for the request.
            let label = index
                .problems
                .iter()
                .find(|found| found.fault.of_suite())
                .map_or("discovery-failed", |found| found.fault.code().label());
            context.selection.get_or_insert(Cause::Discovery(label));
        }
        if reached {
            for (case, why) in &undecided {
                unresolved.push(serde_json::json!({
                    "suite": suite.name, "case": case, "why": why,
                }));
                context.selection.get_or_insert(Cause::SelectionUnresolved);
            }
        }
        let whole = if reached && scope.is_whole() {
            "unscoped"
        } else if reached {
            "scope"
        } else {
            "no"
        };
        if reached && (index.discovered() || suite.is_opaque()) {
            whole_suites.push(serde_json::json!({ "suite": suite.name, "whole": whole }));
        }
        digest.update(suite.name.as_bytes());
        for id in &selected {
            digest.update(b"\0");
            digest.update(id.as_bytes());
        }
        digest.update(b"\n");
        let selection = format!("blake3:{}", digest.clone().finalize().to_hex());
        let batches = if reached {
            test_model::partition(&Dispatch {
                suite,
                index: &index,
                selected: &selected,
                byte_limit,
                selection: &selection,
                order: None,
            })
        } else {
            Vec::new()
        };
        context.explain.push(format!(
            "suite {}  discovered {} ({})  selected {}  unaffected {}  excluded 0  unresolved {}",
            suite.name,
            index.cases.len(),
            index.source.map_or(
                if suite.is_opaque() {
                    "opaque"
                } else {
                    "not-discovered"
                },
                |source| source.as_str()
            ),
            selected.len(),
            index.cases.len() - selected.len() - if reached { undecided.len() } else { 0 },
            if reached { undecided.len() } else { 0 },
        ));
        context.suites.push(SuiteContext {
            suite: suite.name.clone(),
            action: suite.action.clone(),
            record: suite_record(suite, &index, whole),
            discovered: index.cases.len() as u64,
            selected: selected.len() as u64,
            unaffected: (index.cases.len()
                - selected.len()
                - if reached { undecided.len() } else { 0 }) as u64,
            excluded: 0,
            unresolved: if reached { undecided.len() as u64 } else { 0 },
            opaque: suite.is_opaque(),
        });
        options.suites.insert(
            suite.action.clone(),
            SuiteRun {
                suite: suite.name.clone(),
                batches,
            },
        );
    }
    let selection_id = format!("blake3:{}", digest.finalize().to_hex());
    context
        .summary
        .push(("selection_id".to_owned(), quoted(&selection_id)));
    context.summary.push((
        "selection".to_owned(),
        serde_json::json!({
            "complete": context.selection.is_none(),
            "unresolved": unresolved,
            "unattributed": [],
            "removed": [],
        })
        .to_string(),
    ));
    context
        .summary
        .push(("exclusions".to_owned(), "[]".to_owned()));
    context.summary.push((
        "whole_suites".to_owned(),
        serde_json::Value::Array(whole_suites).to_string(),
    ));
    if !plan_only {
        if !flags.no_evidence {
            let parent = flags
                .evidence
                .clone()
                .map(|dir| std::path::absolute(&dir).unwrap_or(dir))
                .or_else(|| evidence::default_parent(&options.env));
            if let Some(parent) = parent {
                for run in evidence::unfinished(&parent) {
                    options.notes.push(format!(
                        "the run {run} under {} never finished: its journal holds what it had done",
                        parent.display()
                    ));
                }
                let tree = Evidence::create(&parent).map_err(|error| {
                    eprintln!(
                        "relmap: the evidence tree cannot be made under {}: {error}; pass --evidence DIR or --no-evidence",
                        parent.display()
                    );
                    super::refusal_record(options.json, Cause::SpawnFailed, Exit::Withheld);
                    Exit::Withheld
                })?;
                tree.set(
                    "request",
                    serde_json::json!({
                        "verb": request.verb.as_str(),
                        "paths": request.paths,
                        "only": options.only,
                        "with": options.with,
                    }),
                );
                tree.set("relmap", env!("CARGO_PKG_VERSION").into());
                tree.set("map_local", world.decls.map_local.clone().into());
                tree.set("selection_id", selection_id.clone().into());
                tree.set("revision", revision(world));
                let lines: Vec<String> = context.records.clone();
                let _ = tree.write("selection.ndjson", (lines.join("\n") + "\n").as_bytes());
                let _ = tree.begin();
                options.evidence = Some(Arc::new(tree));
            }
        }
        if let Some(before) = guard::snapshot(&world.root) {
            let root = world.root.clone();
            options.postlude = Some(Postlude(Arc::new(move || {
                guard::verdict(&root, &before).map(|record| (record, Vec::new()))
            })));
        }
    }
    options.cases = Some(Arc::new(context));
    Ok(())
}

/// The commit the work tree is at and whether it differs from it; null
/// members where git cannot say.
fn revision(world: &World) -> serde_json::Value {
    let git = |args: &[&str]| -> Option<String> {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&world.root)
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    serde_json::json!({
        "head": git(&["rev-parse", "HEAD"]),
        "dirty": git(&["status", "--porcelain"]).map(|status| !status.is_empty()),
    })
}
