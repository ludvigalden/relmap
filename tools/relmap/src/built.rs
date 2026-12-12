//! A line's built digest: the `blake3:` hash of what its fingerprint
//! action prints on stdout. `changes release` compares it with the
//! digest the line's current release was written with.

use std::path::Path;

use map_model::{Finding, Model};
use run_model::model::{ActionKind, Decls, On};
use run_model::plan::{Task, Verb};
use run_model::scope::Scope;

use crate::vet::Mapped;

/// Every finding of the lines' fingerprints: each must name a
/// `kind=run` action on repo the map declares.
pub(crate) fn findings(model: &Model, decls: &Decls) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (line, site) in model.line_sites() {
        let Some(fingerprint) = &line.fingerprint else {
            continue;
        };
        let action = fingerprint.action.as_str();
        let reason = match decls.action(action) {
            None => "names no action the map declares".to_owned(),
            Some(found) if found.kind != ActionKind::Run => {
                format!("is a kind={} action, not kind=run", found.kind.as_str())
            }
            Some(found) if found.on != On::Repo => {
                "does not run on repo; a fingerprint prints one digest for the line".to_owned()
            }
            Some(found) if found.interactive => {
                "is interactive; a fingerprint's output is read, never shown".to_owned()
            }
            Some(_) => continue,
        };
        findings.push(Finding::new(
            &diagnostics::FINGERPRINT_DECLARATION,
            format!(
                "line {} has fingerprint {action}, which {reason}",
                line.name.as_str()
            ),
            site.clone(),
        ));
    }
    findings
}

/// The fingerprint action `line` declares, when it declares one.
pub(crate) fn action_of<'m>(mapped: &'m Mapped, line: &str) -> Option<&'m str> {
    mapped
        .model
        .lines()
        .find(|declared| declared.name.as_str() == line)
        .and_then(|declared| declared.fingerprint.as_ref())
        .map(|fingerprint| fingerprint.action.as_str())
}

/// Runs the fingerprint `action` in the working tree at `root` and
/// returns the digest of what it printed on stdout. `Err` says why
/// there is none: the action is not declared, did not run, did not
/// exit 0, or printed nothing.
pub(crate) fn digest(mapped: &Mapped, root: &Path, action: &str) -> Result<String, String> {
    let decls = crate::run::decls_of(mapped, root);
    if decls.action(action).is_none() {
        return Err(format!(
            "fingerprint {action} names no action the map declares"
        ));
    }
    let options = run_exec::Options::default();
    let store = crate::run::store_of(mapped, &decls, &options, root)
        .map_err(|_| "the tool store cannot be opened".to_owned())?;
    let index = run_model::mapped::MapIndex::new(&mapped.index, root);
    let mut request = options.plan_request(Verb::Run, Scope::whole(), root);
    request.only = vec![action.to_owned()];
    request.byte_limit = usize::MAX / 2;
    let plan = run_model::plan::plan(&decls, &index, &request);
    let Some(task) = plan.tasks.iter().find(|task| task.action == action) else {
        let why = plan
            .errors
            .iter()
            .map(ToString::to_string)
            .chain(plan.skips.iter().map(|skip| format!("{skip:?}")))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "fingerprint {action} plans no task{}",
            if why.is_empty() {
                String::new()
            } else {
                format!(": {why}")
            }
        ));
    };
    // A run action's output is echoed as it comes: on stderr, as under
    // --json, since stdout is the verb's own.
    let mut echoed = options.clone();
    echoed.json = true;
    let session = run_exec::Session {
        decls: &decls,
        index: &index,
        store: &store,
        request: &request,
        repo_root: root,
        options: &echoed,
        reindex: None,
    };
    let needs: Vec<Task> = plan
        .tasks
        .iter()
        .filter(|needed| needed.action != action)
        .cloned()
        .collect();
    let ran = run_exec::deploy::run_after(&session, &needs, task, &[]);
    if let Some(why) = ran.refused {
        return Err(format!("fingerprint {action} did not run: {why}"));
    }
    if ran.timed_out {
        return Err(format!("fingerprint {action} timed out"));
    }
    if ran.exit != Some(0) {
        // stderr comes back with every known secret value masked.
        let stderr = String::from_utf8_lossy(&ran.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(12).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "fingerprint {action} exited {}{}",
            ran.exit
                .map_or("by a signal".to_owned(), |code| code.to_string()),
            if tail.is_empty() {
                String::new()
            } else {
                format!(":\n{}", tail.join("\n"))
            }
        ));
    }
    if ran.stdout.is_empty() {
        return Err(format!("fingerprint {action} printed nothing on stdout"));
    }
    Ok(of_bytes(&ran.stdout))
}

/// The built digest of `stdout`.
pub(crate) fn of_bytes(stdout: &[u8]) -> String {
    format!("blake3:{}", blake3::hash(stdout).to_hex())
}
