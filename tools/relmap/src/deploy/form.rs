//! One form of a deployment's deploy action, planned in the action's
//! `run` slot with the `{deploy.*}` values and run as one task, and the
//! reading of what its probe answers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use release_model::deploy::{Candidate, Direction, Live, LiveState, Tagged};
use run_model::model::{DeployForm, Form};
use run_model::secret::Redactor;
use serde_json::{Value, json};

use super::{Deployment, INPUT_SCHEMA, LIVE_SCHEMA, World, artifact_json, report};

/// The name the probe's output is kept under, and that of the probe
/// after an apply.
pub(super) const PROBE: &str = "probe";
pub(super) const PROBE_AFTER: &str = "probe-after";

/// What a form is run for: the version it is handed, and for an apply
/// what is live and where the plan is.
#[derive(Clone, Default)]
pub(super) struct Facts<'a> {
    /// The release the form is handed: the target, or for a drift form
    /// the one live.
    pub(super) candidate: Option<&'a Candidate>,
    /// What the probe saw live, for `previous`.
    pub(super) previous: Option<&'a Live>,
    pub(super) direction: Option<Direction>,
    /// `RELMAP_DEPLOY_PLAN`.
    pub(super) plan: Option<PathBuf>,
    /// Each file's local path under `--files`, by name.
    pub(super) files: Option<&'a BTreeMap<String, String>>,
    /// The name its output is kept under, where not the form's own.
    pub(super) kept_as: Option<&'a str>,
}

/// What one form came to.
pub(super) struct Ran {
    pub(super) exit: Option<i32>,
    /// As the form printed it, for relmap to read; anything shown or
    /// kept of it goes through `redactor` first.
    pub(super) stdout: Vec<u8>,
    /// Every known secret value masked.
    pub(super) stderr: Vec<u8>,
    pub(super) seconds: u64,
    /// The secret values the form knew.
    pub(super) redactor: Redactor,
}

/// Why a form came to no exit of its own.
pub(super) enum NotRun {
    /// It did not start: the action, its tool, a secret or the program
    /// could not be had.
    Refused(String),
    /// It ran past its timeout, in seconds when one is declared.
    TimedOut(Option<u64>),
}

impl std::fmt::Display for NotRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotRun::Refused(why) => write!(f, "did not run: {why}"),
            NotRun::TimedOut(Some(secs)) => write!(f, "timed out after {secs}s"),
            NotRun::TimedOut(None) => write!(f, "timed out"),
        }
    }
}

/// The deploy form `form` of `deployment`'s action, as declared.
pub(super) fn declared<'w>(
    world: &'w World<'_>,
    deployment: &Deployment,
    form: DeployForm,
) -> Option<&'w Form> {
    world
        .decls
        .action(&deployment.action)
        .and_then(|action| action.deploy.form(form))
}

/// Whether the deployment's action has a plan form.
pub(super) fn has_plan(world: &World<'_>, deployment: &Deployment) -> bool {
    declared(world, deployment, DeployForm::Plan).is_some()
}

/// Run `form` of `deployment`'s action with `facts`. `Err` says why it
/// came to no exit of its own.
pub(super) fn run(
    world: &World<'_>,
    deployment: &Deployment,
    form: DeployForm,
    facts: &Facts<'_>,
) -> Result<Ran, NotRun> {
    let refused = NotRun::Refused;
    let Some(action) = world.decls.action(&deployment.action) else {
        return Err(refused(format!(
            "target {} deploys through {}, which the map does not declare",
            deployment.target, deployment.action
        )));
    };
    let Some(declared) = action.deploy.form(form).cloned() else {
        return Err(refused(format!(
            "action {} has no {} form",
            deployment.action,
            form.as_str()
        )));
    };
    let store = world.store().map_err(refused)?;
    let dir = Private::new().map_err(refused)?;
    let input = dir.path.join("input.json");
    let vars = dir.path.join("vars.json");
    let notes = dir.path.join("notes.md");
    let notes_text = dir.path.join("notes.txt");
    let (input_doc, vars_doc) = documents(deployment, form, facts);
    for (path, document) in [(&input, &input_doc), (&vars, &vars_doc)] {
        let text = serde_json::to_string_pretty(&super::sorted(document.clone()))
            .map_err(|error| refused(format!("cannot encode {}: {error}", path.display())))?;
        std::fs::write(path, format!("{text}\n"))
            .map_err(|error| refused(format!("cannot write {}: {error}", path.display())))?;
    }
    // The notes as files a form reads as they are: empty when it is
    // handed no release.
    for (path, key) in [(&notes, "markdown"), (&notes_text, "text")] {
        std::fs::write(path, input_doc["notes"][key].as_str().unwrap_or_default())
            .map_err(|error| refused(format!("cannot write {}: {error}", path.display())))?;
    }
    let plan = match (&facts.plan, has_plan(world, deployment)) {
        (Some(plan), true) => Some(plan.clone()),
        _ => None,
    };
    let paths = Paths {
        input: &input,
        vars: &vars,
        notes: &notes,
        notes_text: &notes_text,
        plan: plan.as_deref(),
    };
    let values = placeholders(deployment, facts, &input_doc, &paths);
    let env = variables(deployment, form, &input_doc, &paths);
    // The form takes the `run` slot of the action it belongs to: one
    // task of one action, planned and expanded as any other.
    let mut decls = world.decls.clone();
    if let Some(resolved) = decls.actions.get_mut(&deployment.action) {
        resolved.action.run = Some(declared);
    }
    let index = run_model::mapped::MapIndex::new(&world.mapped.index, world.root);
    let mut request = world.options.plan_request(
        run_model::plan::Verb::Deploy,
        run_model::scope::Scope::whole(),
        world.root,
    );
    request.only = vec![deployment.action.clone()];
    request.deploy = values;
    request.byte_limit = usize::MAX / 2;
    let plan_made = run_model::plan::plan(&decls, &index, &request);
    // The plan holds the action's needs before its own task: those run
    // first and must pass, and the form is the action's own task, never
    // the first one planned.
    let Some(task) = plan_made
        .tasks
        .iter()
        .find(|task| task.action == deployment.action)
    else {
        let why = plan_made
            .errors
            .iter()
            .map(ToString::to_string)
            .chain(plan_made.skips.iter().map(|skip| format!("{skip:?}")))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(refused(format!(
            "the {} form of {} plans no task{}",
            form.as_str(),
            deployment.action,
            if why.is_empty() {
                String::new()
            } else {
                format!(": {why}")
            }
        )));
    };
    let session = run_exec::Session {
        decls: &decls,
        index: &index,
        store,
        request: &request,
        repo_root: world.root,
        options: &world.options,
        reindex: None,
    };
    let needs: Vec<run_model::plan::Task> = plan_made
        .tasks
        .iter()
        .filter(|needed| needed.action != deployment.action)
        .cloned()
        .collect();
    let ran = run_exec::deploy::run_after(&session, &needs, task, &env);
    drop(dir);
    if world.keep_output && ran.printed {
        let name = facts.kept_as.unwrap_or(form.as_str());
        let stdout = ran.redactor.bytes(&ran.stdout);
        for missing in &ran.missing {
            eprintln!(
                "note: {}: the output of its {name} form was not all read: {missing}",
                deployment.id
            );
        }
        let kept = world.keep(store, deployment, name, &stdout, &ran.stderr);
        // Shown where a success could not be kept, and where the form was
        // stopped; the caller shows what one that failed printed.
        let stopped = ran.refused.is_some() || ran.timed_out;
        if matches!(form, DeployForm::Plan | DeployForm::Apply)
            && (stopped || (!kept && ran.exit == Some(0)))
        {
            echo(&stdout);
            echo(&ran.stderr);
        }
    }
    if let Some(why) = ran.refused {
        return Err(refused(why));
    }
    if ran.timed_out {
        return Err(NotRun::TimedOut(task.timeout_secs));
    }
    Ok(Ran {
        exit: ran.exit,
        stdout: ran.stdout,
        stderr: ran.stderr,
        seconds: ran.seconds.max(0.0) as u64,
        redactor: ran.redactor,
    })
}

/// A private directory (mode 0700, made fresh under the temp
/// directory), removed with it: for a form's two files, and for the plan
/// file of an apply that was handed none.
pub(super) struct Private {
    path: PathBuf,
}

impl Private {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn new() -> Result<Private, String> {
        use std::os::unix::fs::DirBuilderExt;
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir();
        for _ in 0..16 {
            let path = base.join(format!(
                "relmap-deploy-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::SeqCst)
            ));
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Private { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!("cannot create {}: {error}", path.display()));
                }
            }
        }
        Err("cannot create a private directory for the deploy files".to_owned())
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The input document and the vars file of one form.
fn documents(deployment: &Deployment, form: DeployForm, facts: &Facts<'_>) -> (Value, Value) {
    let candidate = facts.candidate;
    let build_commit = candidate.and_then(|candidate| match &candidate.tagged {
        Tagged::Published { commit, .. } => Some(commit.clone()),
        _ => None,
    });
    let held = |state: LiveState| {
        facts.previous.and_then(|live| {
            (live.state == state).then(|| json!({ "version": live.version, "build": live.build }))
        })
    };
    let previous = held(LiveState::Live);
    // What the probe saw handed over and waiting, which a deploy that
    // moves past it replaces.
    let pending = held(LiveState::Pending);
    let artifact = candidate.map_or(Value::Null, |candidate| {
        artifact_json(deployment, candidate, Some(&local_paths(facts)))
    });
    let mut input = json!({
        "schema": INPUT_SCHEMA,
        "form": form.as_str(),
        "id": deployment.id,
        "target": { "name": deployment.target, "kind": deployment.target_kind.member() },
        "environment": {
            "name": deployment.env,
            "deployment": deployment.name,
            "channel": deployment.channel,
            "settings": deployment.settings,
        },
        "line": deployment.line,
        "component": deployment.component,
        "channel": deployment.channel,
        "version": candidate.map(|candidate| &candidate.version),
        "build": candidate.map(|candidate| &candidate.build),
        "tag": candidate.map(|candidate| &candidate.tag),
        "build_commit": build_commit,
        "direction": facts.direction.map(Direction::as_str),
        "previous": previous,
        "pending": pending,
        "artifact": artifact,
        "before_code": deployment.before_code,
        "notes": candidate
            .and_then(|candidate| deployment.notes.get(&candidate.version))
            .cloned()
            .unwrap_or(Value::Null),
    });
    // The release's built digest, for a stamp to carry: only where its
    // line declares a fingerprint.
    if let Some(built) = candidate.and_then(|candidate| candidate.built.as_ref()) {
        input["built"] = json!(built);
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let vars = json!({
        "relmap": {
            "id": deployment.id,
            "environment": deployment.env,
            "deployment": deployment.name,
            "line": deployment.line,
            "channel": deployment.channel,
            "version": text(&input["version"]),
            "build": text(&input["build"]),
            "build_commit": text(&input["build_commit"]),
            "tag": text(&input["tag"]),
            "direction": facts.direction.map(Direction::as_str).unwrap_or_default(),
            "previous_version": text(&input["previous"]["version"]),
            "previous_build": text(&input["previous"]["build"]),
            "image": text(&input["artifact"]["image"]["ref"]),
            "files": file_locations(deployment, facts),
            "settings": deployment.settings,
            "notes": text(&input["notes"]["text"]),
        }
    });
    (input, vars)
}

/// Each file's local path under `--files`, by name.
fn local_paths(facts: &Facts<'_>) -> BTreeMap<String, String> {
    facts.files.cloned().unwrap_or_default()
}

/// Each file of the target version, by name, with its local path under
/// `--files`, else the first URL a source gives it.
fn file_locations(deployment: &Deployment, facts: &Facts<'_>) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let Some(candidate) = facts.candidate else {
        return found;
    };
    let Some(shipped) = deployment.shipped.get(&candidate.version) else {
        return found;
    };
    let local = local_paths(facts);
    for (name, _) in &shipped.files {
        let location = local.get(name).cloned().or_else(|| {
            shipped.sources.iter().find_map(|source| {
                source["url"]
                    .as_str()
                    .filter(|url| url.rsplit('/').next() == Some(name.as_str()))
                    .map(str::to_owned)
            })
        });
        if let Some(location) = location {
            found.insert(name.clone(), location);
        }
    }
    found
}

/// Where a form's two files, its two notes files and its plan file lie.
struct Paths<'p> {
    input: &'p Path,
    vars: &'p Path,
    notes: &'p Path,
    notes_text: &'p Path,
    plan: Option<&'p Path>,
}

/// The `{deploy.*}` values of one form, by the name after `deploy.`.
fn placeholders(
    deployment: &Deployment,
    facts: &Facts<'_>,
    input_doc: &Value,
    paths: &Paths<'_>,
) -> BTreeMap<String, String> {
    let Paths {
        input,
        vars,
        notes,
        notes_text,
        plan,
    } = *paths;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut values: BTreeMap<String, String> = [
        ("id", deployment.id.clone()),
        ("env", deployment.env.clone()),
        ("deployment", deployment.name.clone()),
        ("line", deployment.line.clone()),
        ("channel", deployment.channel.clone()),
        ("version", text(&input_doc["version"])),
        ("build", text(&input_doc["build"])),
        ("built", text(&input_doc["built"])),
        ("build-commit", text(&input_doc["build_commit"])),
        ("tag", text(&input_doc["tag"])),
        ("image", text(&input_doc["artifact"]["image"]["ref"])),
        ("previous-version", text(&input_doc["previous"]["version"])),
        ("input", input.to_string_lossy().into_owned()),
        ("vars", vars.to_string_lossy().into_owned()),
        ("notes", notes.to_string_lossy().into_owned()),
        ("notes-text", notes_text.to_string_lossy().into_owned()),
        (
            "plan",
            plan.map(|plan| plan.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect();
    for (name, value) in &deployment.settings {
        values.insert(format!("setting.{name}"), value.clone());
    }
    for (name, location) in file_locations(deployment, facts) {
        values.insert(format!("file.{name}"), location);
    }
    values
}

/// The `RELMAP_DEPLOY_*` variables of one form: the facts, and each
/// setting as `RELMAP_DEPLOY_SETTING_<NAME>` (upper case, every other
/// character than a letter or digit `_`), unset when the deployment has
/// no such setting.
fn variables(
    deployment: &Deployment,
    form: DeployForm,
    input_doc: &Value,
    paths: &Paths<'_>,
) -> Vec<(String, String)> {
    let Paths {
        input,
        vars,
        notes,
        notes_text,
        plan,
    } = *paths;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut env = vec![
        ("FORM", form.as_str().to_owned()),
        ("FILE", input.to_string_lossy().into_owned()),
        ("VARS", vars.to_string_lossy().into_owned()),
        ("NOTES", notes.to_string_lossy().into_owned()),
        ("NOTES_TEXT", notes_text.to_string_lossy().into_owned()),
        ("ID", deployment.id.clone()),
        ("ENV", deployment.env.clone()),
        ("NAME", deployment.name.clone()),
        ("VERSION", text(&input_doc["version"])),
        ("BUILD", text(&input_doc["build"])),
        ("BUILT", text(&input_doc["built"])),
        ("BUILD_COMMIT", text(&input_doc["build_commit"])),
        ("TAG", text(&input_doc["tag"])),
        ("IMAGE", text(&input_doc["artifact"]["image"]["ref"])),
        ("PREVIOUS_VERSION", text(&input_doc["previous"]["version"])),
        ("PREVIOUS_BUILD", text(&input_doc["previous"]["build"])),
    ];
    if let Some(plan) = plan {
        env.push(("PLAN", plan.to_string_lossy().into_owned()));
    }
    let mut env: Vec<(String, String)> = env
        .into_iter()
        .map(|(name, value)| (format!("RELMAP_DEPLOY_{name}"), value))
        .collect();
    for (name, value) in &deployment.settings {
        env.push((setting_variable(name), value.clone()));
    }
    env
}

/// The variable a setting reaches a form's task in.
pub(super) fn setting_variable(name: &str) -> String {
    let spelled: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("RELMAP_DEPLOY_SETTING_{spelled}")
}

/// Probe one deployment: what is live, and the probe's exit and
/// seconds. A probe that fails or answers nothing readable is reported
/// (`RELMAP-DEP001`) and is `Err`.
pub(super) fn probe_one(
    world: &World<'_>,
    deployment: &Deployment,
    candidate: Option<&Candidate>,
    kept_as: &str,
) -> Result<(Live, (Option<i32>, u64)), ()> {
    let facts = Facts {
        candidate,
        kept_as: Some(kept_as),
        ..Facts::default()
    };
    let unreadable = |reason: String| {
        report(
            &diagnostics::PROBE_UNREADABLE,
            &format!("{}: the probe {reason}", deployment.id),
            &deployment.id,
        );
    };
    let ran = match run(world, deployment, DeployForm::Probe, &facts) {
        Ok(ran) => ran,
        Err(why) => {
            unreadable(why.to_string());
            return Err(());
        }
    };
    let Some(form) = declared(world, deployment, DeployForm::Probe) else {
        return Err(());
    };
    let exit = (ran.exit, ran.seconds);
    if form.absent(ran.exit, &ran.stdout, &ran.stderr) {
        return Ok((Live::absent(), exit));
    }
    let ok = if form.ok.is_empty() {
        vec![0]
    } else {
        form.ok.clone()
    };
    if !ran.exit.is_some_and(|code| ok.contains(&code)) {
        echo(&ran.stderr);
        unreadable(match ran.exit {
            Some(code) => format!("exited {code}, which is neither ok nor an outcome of its form"),
            None => "was ended by a signal".to_owned(),
        });
        return Err(());
    }
    match answer(world, form, &ran.stdout) {
        // What the probe said is shown and kept: no secret in it.
        Ok(mut live) => {
            live.detail = live.detail.map(|detail| ran.redactor.text(&detail));
            Ok((live, exit))
        }
        Err(reason) => {
            echo(&ran.stderr);
            unreadable(reason);
            Err(())
        }
    }
}

/// What a task said on stderr, shown as it came.
pub(super) fn echo(stderr: &[u8]) {
    let text = String::from_utf8_lossy(stderr);
    for line in text.lines() {
        eprintln!("  | {line}");
    }
}

/// The answer a probe printed: a `relmap.deploy-live/1.0` document, or
/// one read from the tool's JSON by a json parser's `live` node.
fn answer(world: &World<'_>, form: &Form, stdout: &[u8]) -> Result<Live, String> {
    let document: Value = serde_json::from_slice(stdout)
        .map_err(|error| format!("printed no JSON document: {error}"))?;
    let spec = form.parses.iter().find_map(|parse| {
        world
            .mapped
            .declared
            .parser(&parse.parser)
            .and_then(|parser| parser.value.live.clone())
    });
    let Some(spec) = spec else {
        return live_document(&document);
    };
    let Some(at) = value_at(&document, spec.path.as_str()) else {
        if spec.absent_when_missing {
            return Ok(Live::absent());
        }
        return Err(format!("printed nothing at {}", spec.path.as_str()));
    };
    live_of_fields(&spec, at)
}

/// A live answer read field by field from the value at a `live` node's
/// path: each field's path, `default`, `map`, then `strip-prefix` and
/// `prefix` as literal text.
fn live_of_fields(spec: &map_kdl::types::LiveSource, at: &Value) -> Result<Live, String> {
    let sources = [
        &spec.state,
        &spec.version,
        &spec.build,
        &spec.built,
        &spec.since,
        &spec.detail,
    ];
    if sources.iter().all(|source| source.is_none()) {
        return live_document(at);
    }
    let field = |source: &Option<map_kdl::types::LiveField>| -> Option<String> {
        let source = source.as_ref()?;
        let raw = match &source.path {
            Some(path) => value_at(at, path.as_str()).and_then(|value| match value {
                Value::String(text) => Some(text.clone()),
                Value::Null => None,
                other => Some(other.to_string()),
            }),
            None => None,
        };
        let raw = raw.or_else(|| source.default.clone())?;
        let mut value = source
            .values
            .get(&raw)
            .map_or(raw, |mapped| mapped.value.clone());
        if let Some(strip) = &source.strip_prefix
            && let Some(rest) = value.strip_prefix(strip.as_str())
        {
            value = rest.to_owned();
        }
        if let Some(prefix) = &source.prefix {
            value = format!("{}{value}", prefix.as_str());
        }
        Some(value)
    };
    let state = field(&spec.state).unwrap_or_else(|| "live".to_owned());
    let (version, build) = (field(&spec.version), field(&spec.build));
    // A resource no deploy has stamped yet: nothing relmap deployed.
    if spec.absent_when_unstamped && state == "live" && version.is_none() && build.is_none() {
        return Ok(Live::absent());
    }
    let live = Live {
        state: LiveState::parse(&state).ok_or_else(|| {
            format!("answered state {state:?}, not live, pending, absent or unknown")
        })?,
        version,
        build,
        built: field(&spec.built),
        since: field(&spec.since),
        drift: None,
        detail: field(&spec.detail),
    };
    checked(live)
}

/// A `relmap.deploy-live/1.0` document read.
fn live_document(document: &Value) -> Result<Live, String> {
    if !super::schema_is(document, LIVE_SCHEMA) {
        return Err(format!("printed no {LIVE_SCHEMA} document"));
    }
    let state = document["state"].as_str().unwrap_or_default();
    let text = |key: &str| document[key].as_str().map(str::to_owned);
    let live = Live {
        state: LiveState::parse(state).ok_or_else(|| {
            format!("answered state {state:?}, not live, pending, absent or unknown")
        })?,
        version: text("version"),
        build: text("build"),
        built: text("built"),
        since: text("since"),
        // relmap's to say, when a drift form ran.
        drift: None,
        detail: text("detail"),
    };
    checked(live)
}

/// A live or pending answer must name what is live or pending.
fn checked(mut live: Live) -> Result<Live, String> {
    let held = matches!(live.state, LiveState::Live | LiveState::Pending);
    if held && (live.version.is_none() || live.build.is_none()) {
        return Err(format!(
            "answered {} without its version and build",
            live.state.as_str()
        ));
    }
    if let Some(since) = &live.since
        && release_model::deploy::parse_time(since).is_none()
    {
        return Err(format!(
            "answered since {since:?}, which is no RFC 3339 time"
        ));
    }
    if !held {
        live.version = None;
        live.build = None;
        live.built = None;
        live.since = None;
    }
    Ok(live)
}

/// The value at a dotted path, one value for one field: `[*]` takes the
/// first element, `[key]` the first whose key is truthy, `[key=value]`
/// the first whose key holds the value.
fn value_at<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    let mut at = value;
    let mut rest = path;
    while !rest.is_empty() {
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        let key = &rest[..end];
        if !key.is_empty() {
            at = at.get(key)?;
        }
        rest = &rest[end..];
        while let Some(inside) = rest.strip_prefix('[') {
            let close = inside.find(']')?;
            let selector = &inside[..close];
            let items = at.as_array()?;
            at = match selector.split_once('=') {
                Some((field, wanted)) => items
                    .iter()
                    .find(|item| item.get(field).and_then(Value::as_str) == Some(wanted))?,
                None if selector == "*" => items.first()?,
                None => items.iter().find(|item| {
                    item.get(selector)
                        .is_some_and(|value| !matches!(value, Value::Null | Value::Bool(false)))
                })?,
            };
            rest = &inside[close + 1..];
        }
        rest = rest.strip_prefix('.').unwrap_or(rest);
    }
    (!at.is_null()).then_some(at)
}

/// A form's exit and its seconds, as a document's `tasks` record them.
pub(super) type Task = (Option<i32>, u64);

/// Run the drift form of a live deployment: whether it drifted, with
/// the form's exit and seconds; `None` when the action has none.
pub(super) fn drift(
    world: &World<'_>,
    deployment: &Deployment,
    candidate: Option<&Candidate>,
    live: &Live,
) -> Result<Option<(bool, Task)>, ()> {
    let Some(form) = declared(world, deployment, DeployForm::Drift) else {
        return Ok(None);
    };
    // A drift form is handed what is live: would re-applying it change
    // anything. The release stamped live first, else one of its build.
    let same_build = |known: &&Candidate| Some(known.build.as_str()) == live.build.as_deref();
    let live_candidate = deployment
        .candidates
        .iter()
        .find(|known| same_build(known) && Some(known.version.as_str()) == live.version.as_deref())
        .or_else(|| deployment.candidates.iter().find(same_build))
        .or(candidate);
    let facts = Facts {
        candidate: live_candidate,
        previous: Some(live),
        ..Facts::default()
    };
    let ran = match run(world, deployment, DeployForm::Drift, &facts) {
        Ok(ran) => ran,
        Err(why) => {
            report(
                &diagnostics::PROBE_UNREADABLE,
                &format!("{}: the drift form {why}", deployment.id),
                &deployment.id,
            );
            return Err(());
        }
    };
    let ok = if form.ok.is_empty() {
        vec![0]
    } else {
        form.ok.clone()
    };
    let task = (ran.exit, ran.seconds);
    match ran.exit {
        Some(code) if ok.contains(&code) => Ok(Some((false, task))),
        Some(code) if form.findings.contains(&code) => Ok(Some((true, task))),
        exit => {
            echo(&ran.stderr);
            report(
                &diagnostics::PROBE_UNREADABLE,
                &format!(
                    "{}: the drift form exited {}, which is neither ok nor findings",
                    deployment.id,
                    exit.map_or("by a signal".to_owned(), |code| code.to_string())
                ),
                &deployment.id,
            );
            Err(())
        }
    }
}

/// Run the plan form into `dir/<id>/plan`, with what it printed beside
/// it (`plan.txt`, every known secret masked) and `prepared.json`
/// saying what it was prepared for. `dir/<id>/` is private (0700): a
/// saved plan can hold a stack's values in clear.
pub(super) fn prepare(
    world: &World<'_>,
    deployment: &Deployment,
    candidate: &Candidate,
    live: &Live,
    direction: Option<Direction>,
    dir: &Path,
) -> Result<Value, ()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let at = dir.join(&deployment.id);
    let made = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&at)
        .and_then(|()| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700)));
    if let Err(error) = made {
        eprintln!("relmap: cannot create {}: {error}", at.display());
        return Err(());
    }
    let plan = at.join("plan");
    let facts = Facts {
        candidate: Some(candidate),
        previous: Some(live),
        direction,
        plan: Some(plan.clone()),
        files: None,
        kept_as: None,
    };
    let ran = match run(world, deployment, DeployForm::Plan, &facts) {
        Ok(ran) => ran,
        Err(why) => {
            eprintln!("relmap: {}: the plan form {why}", deployment.id);
            return Err(());
        }
    };
    if ran.exit != Some(0) {
        echo(&ran.stderr);
        eprintln!(
            "relmap: {}: the plan form exited {}",
            deployment.id,
            ran.exit
                .map_or("by a signal".to_owned(), |code| code.to_string())
        );
        return Err(());
    }
    let prepared = json!({
        "path": format!("{}/plan", deployment.id),
        "version": candidate.version,
        "build": candidate.build,
    });
    let written =
        std::fs::write(at.join("plan.txt"), ran.redactor.bytes(&ran.stdout)).and_then(|()| {
            std::fs::write(
                at.join("prepared.json"),
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&super::sorted(prepared.clone()))
                        .unwrap_or_default()
                ),
            )
        });
    if let Err(error) = written {
        eprintln!("relmap: cannot write into {}: {error}", at.display());
        return Err(());
    }
    Ok(prepared)
}
