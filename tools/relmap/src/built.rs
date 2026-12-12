//! A line's built digest: the `blake3:` hash of what its fingerprint
//! action prints on stdout. `changes release` compares it with the
//! digest the line's current release was written with.

use std::path::Path;

use map_model::{Finding, Model};
use run_model::model::{ActionKind, Decls, On};
use run_model::plan::{Task, Verb};
use run_model::scope::Scope;
use serde_json::{Value, json};

use crate::Exit;
use crate::session::Session;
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

/// What `relmap built` was asked.
pub(crate) struct Args {
    pub(crate) lines: Vec<String>,
    pub(crate) channel: Option<String>,
    pub(crate) json: bool,
    /// Whether a changed build no pending change reaches is an error.
    pub(crate) reach: bool,
}

/// One line's built digest, judged against its current release.
struct Judged {
    line: String,
    digest: String,
    channel: Option<String>,
    version: Option<String>,
    recorded: Option<String>,
    verdict: &'static str,
    /// The changes that reach the line and wait for its release.
    pending: usize,
    /// The current release's record.
    path: Option<String>,
}

/// Run `relmap built`: each line asked (every line that declares a
/// fingerprint by default) has its fingerprint run in the working tree,
/// and its digest is judged against the `built` digest of its current
/// release: `unchanged`, `changed`, `unrecorded` (the release has no
/// digest) or `unreleased` (the line has no release yet). A `changed`
/// line that no pending change reaches is RELMAP-REL007.
pub(crate) fn run(session: &Session<'_>, args: &Args) -> Exit {
    let loaded = (|| Ok::<_, diagnostics::Failure>((session.root()?, session.mapped()?)))();
    let (root, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let fingerprinted: Vec<&str> = mapped
        .model
        .lines()
        .filter(|line| line.fingerprint.is_some())
        .map(|line| line.name.as_str())
        .collect();
    for asked in &args.lines {
        if !mapped.model.lines().any(|line| line.name.as_str() == asked) {
            eprintln!("relmap: no line {asked} is declared by the map");
            return Exit::Usage;
        }
        if !fingerprinted.contains(&asked.as_str()) {
            eprintln!("relmap: line {asked} declares no fingerprint");
            return Exit::Usage;
        }
    }
    let state = release_model::ReleaseState::new(&declared.records, &declared.config);
    let (_, waiting) = match crate::version::needs_by_line(mapped, declared) {
        Ok(found) => found,
        Err(why) => {
            eprintln!("relmap: {why}");
            return Exit::Findings;
        }
    };
    let mut judged = Vec::new();
    for line in &fingerprinted {
        if !args.lines.is_empty() && !args.lines.iter().any(|asked| asked == line) {
            continue;
        }
        let Some(action) = action_of(mapped, line) else {
            continue;
        };
        let digest = match digest(mapped, root, action) {
            Ok(digest) => digest,
            Err(why) => {
                eprintln!("relmap: line {line}: {why}");
                return Exit::Findings;
            }
        };
        let current = match &args.channel {
            Some(channel) => state.current(line, channel),
            None => state.current_of_line(line),
        };
        let recorded = current
            .and_then(|release| release.built())
            .map(str::to_owned);
        let verdict = match (current, &recorded) {
            (None, _) => "unreleased",
            (Some(_), None) => "unrecorded",
            (Some(_), Some(recorded)) if *recorded == digest => "unchanged",
            (Some(_), Some(_)) => "changed",
        };
        judged.push(Judged {
            line: (*line).to_owned(),
            digest,
            channel: current.map(|release| release.channel().to_owned()),
            version: current.map(|release| release.version().to_owned()),
            recorded,
            verdict,
            pending: waiting.get(*line).map_or(0, Vec::len),
            path: current.map(|release| {
                let path = release.path();
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/")
            }),
        });
    }
    if args.json {
        let rows: Vec<Value> = judged
            .iter()
            .map(|judged| {
                json!({
                    "line": judged.line,
                    "digest": judged.digest,
                    "channel": judged.channel,
                    "release": judged.version,
                    "recorded": judged.recorded,
                    "verdict": judged.verdict,
                    "pending": judged.pending,
                })
            })
            .collect();
        let document = json!({
            "schema": 1,
            "query": "built",
            "lines": rows,
        });
        if let Err(exit) = crate::vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        for judged in &judged {
            outln!(
                "built {} {} release {} {}",
                judged.line,
                judged.digest,
                judged.version.as_deref().unwrap_or("-"),
                judged.verdict
            );
        }
        outln!("built lines={}", judged.len());
    }
    let mut exit = Exit::Clean;
    for unreleased in judged
        .iter()
        .filter(|judged| args.reach && judged.verdict == "changed" && judged.pending == 0)
    {
        eprintln!(
            "{}",
            diagnostics::render(
                diagnostics::Level::Error,
                &diagnostics::UNRELEASED_BUILD,
                &format!(
                    "line {} builds {}, not the built digest of release {}, but no change waits for its release",
                    unreleased.line,
                    unreleased.digest,
                    unreleased.version.as_deref().unwrap_or("-")
                ),
                unreleased.path.as_deref().unwrap_or("changelog"),
                None,
            )
        );
        exit = Exit::Findings;
    }
    exit
}
