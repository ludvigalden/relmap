//! `relmap env`: what a repository offers, read without running
//! anything; one `relmap-env/1` record per root. `--resolve` adds what
//! `tools doctor` says of each tool.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use map_model::{Repository, origin_key};
use run_exec::Options;
use run_model::model::{Action, Decls};
use run_model::plan::{Role, Verb};
use run_model::scope::Scope;
use run_model::status::SkipReason;
use serde_json::{Map, Value, json};

use super::World;
use super::store::{InUse, Record};
use crate::Exit;
use crate::roots::Marker;

/// The schema of the stream `env --json` writes.
const ENV_SCHEMA: &str = "relmap-env/1";

/// The verbs whose plans a record says, in the order it says them.
const VERBS: [(Verb, &str); 4] = [
    (Verb::Check, "check"),
    (Verb::Fix, "fix"),
    (Verb::Test, "test"),
    (Verb::Install, "install"),
];

#[derive(Debug, clap::Args)]
pub(crate) struct EnvArgs {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/); repeatable
    #[arg(long, value_name = "DIR")]
    root: Vec<PathBuf>,
    /// Every directory holding map/ that this pattern matches, each a
    /// root: an absolute path with one *, which stands for any run of
    /// characters within one path segment; repeatable
    #[arg(long, value_name = "PATTERN")]
    roots: Vec<String>,
    /// Also say, tool by tool, whether each tool in use can be had as
    /// things stand, as `tools doctor` does: probes versions, installs
    /// nothing
    #[arg(long)]
    resolve: bool,
    /// Write the header and one record per root (relmap-env/1) instead
    /// of a summary
    #[arg(long)]
    json: bool,
}

/// `relmap env`.
pub(crate) fn env(args: EnvArgs) -> Exit {
    let roots = if args.root.is_empty() && args.roots.is_empty() {
        let here = match std::env::current_dir() {
            Ok(here) => here,
            Err(error) => {
                eprintln!("relmap: cannot read the current directory: {error}");
                return Exit::Usage;
            }
        };
        match here.ancestors().find(|dir| dir.join("map").is_dir()) {
            Some(root) => vec![root.to_path_buf()],
            None => {
                eprintln!(
                    "relmap: no directory at or above {} holds map/; name a root with --root or --roots",
                    here.display()
                );
                return Exit::Usage;
            }
        }
    } else {
        match crate::roots::expand(&args.root, &args.roots, Marker::Map) {
            Ok(roots) => roots,
            Err(exit) => return exit,
        }
    };
    // A root named that is no directory holding map/ is a usage error;
    // only a map that does not read is a root's own record.
    let mut missing = false;
    for root in &roots {
        if !root.is_dir() {
            eprintln!(
                "relmap: cannot open root {}: no such directory",
                root.display()
            );
            missing = true;
        } else if !root.join("map").is_dir() {
            eprintln!(
                "relmap: {} holds no map/; name a repository root",
                root.display()
            );
            missing = true;
        }
    }
    if missing {
        return Exit::Usage;
    }
    if args.json {
        outln!("{}", header(args.resolve));
    }
    // Each root is read on its own: as many at once as there are
    // processors, written in root order.
    let read = |root: &PathBuf| match World::open(Some(root.clone()), false) {
        Ok(world) => (record(&world, args.resolve), true),
        Err(_) => (unread(root), false),
    };
    let width = std::thread::available_parallelism().map_or(1, usize::from);
    let mut records: Vec<(Value, bool)> = Vec::new();
    for chunk in roots.chunks(width.max(1)) {
        std::thread::scope(|scope| {
            let read = &read;
            let handles: Vec<_> = chunk
                .iter()
                .map(|root| scope.spawn(move || read(root)))
                .collect();
            for (handle, root) in handles.into_iter().zip(chunk) {
                records.push(handle.join().unwrap_or_else(|_| (unread(root), false)));
            }
        });
    }
    let mut exit = Exit::Clean;
    for (at, (record, read)) in records.into_iter().enumerate() {
        if !read {
            exit = Exit::Withheld;
        }
        if args.json {
            outln!("{record}");
        } else {
            if at > 0 {
                outln!();
            }
            summary(&record);
        }
    }
    exit
}

/// The first line of the stream: the schema, and what every record was
/// read by.
fn header(resolve: bool) -> Value {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let platform = tool_store::Platform::detect()
        .ok()
        .map(|platform| platform.id());
    let store = tool_store::location(None, &env)
        .ok()
        .map(|base| base.join("v1"));
    json!({
        "type": "header",
        "schema": ENV_SCHEMA,
        "query": "env",
        "relmap": env!("CARGO_PKG_VERSION"),
        "resolve": resolve,
        "platform": platform,
        "store": store,
    })
}

/// The record of a root whose map does not read: what is known without
/// it, every other member null or empty. Its findings were said.
fn unread(root: &Path) -> Value {
    let checkout = crate::checkout::of(root);
    json!({
        "type": "env",
        "root": root,
        "repository": checkout.as_ref().map(|checkout| &checkout.repository),
        "origin": checkout.as_ref().and_then(|checkout| checkout.origin.as_ref()),
        "relmap": env!("CARGO_PKG_VERSION"),
        "state": "map-invalid",
        "map": null,
        "lock": lock(root),
        "verbs": [],
        "actions": [],
        "labels": [],
        "tools": null,
        "repositories": [],
    })
}

/// One root's record.
fn record(world: &World, resolve: bool) -> Value {
    let root = &world.root;
    let checkout = crate::checkout::of(root);
    let decls = &world.decls;
    let index = world.index();
    // The actions a verb runs of its own accord, prerequisites aside. A
    // suite's action counts: a whole-repository `test` selects every
    // case, which reading the map alone does not.
    let plan = |verb: Verb| -> Vec<String> {
        let options = Options::default();
        let planned = run_model::plan::plan(
            decls,
            &index,
            &options.plan_request(verb, Scope::whole(), root),
        );
        let mut actions: Vec<String> = planned
            .tasks
            .iter()
            .filter(|task| task.role != Role::Prerequisite)
            .map(|task| task.action.clone())
            .collect();
        actions.extend(
            planned
                .skips
                .iter()
                .filter(|skip| {
                    skip.reason == SkipReason::NoTargets
                        && decls.suite_actions.contains_key(&skip.action)
                })
                .map(|skip| skip.action.clone()),
        );
        actions
    };
    // Each verb as typed, with no label. The four plans are independent
    // reads of one map: made side by side.
    let planned: Vec<Vec<String>> = std::thread::scope(|scope| {
        let plan = &plan;
        let handles: Vec<_> = VERBS
            .iter()
            .map(|(verb, _)| scope.spawn(move || plan(*verb)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut verbs = Vec::new();
    for ((_, name), own) in VERBS.iter().zip(planned) {
        verbs.push(json!({
            "verb": name,
            "tasks": own.len(),
            "plans": !own.is_empty(),
        }));
        reached.extend(own);
    }
    let labels = labels(decls);
    let actions: Vec<Value> = entries(world, &reached).into_iter().map(entry).collect();
    json!({
        "type": "env",
        "root": root,
        "repository": checkout.as_ref().map(|checkout| &checkout.repository),
        "origin": checkout.as_ref().and_then(|checkout| checkout.origin.as_ref()),
        "relmap": env!("CARGO_PKG_VERSION"),
        "state": "ok",
        "map": map(world),
        "lock": lock(root),
        "verbs": verbs,
        "actions": actions,
        "labels": labels,
        "tools": tools(world, resolve, checkout.as_ref().map(|checkout| checkout.repository.as_path())),
        "repositories": repositories(world),
    })
}

/// The labels of the actions in effect: what `--with` may name.
fn labels(decls: &Decls) -> Vec<String> {
    let labels: BTreeSet<String> = decls
        .actions
        .values()
        .filter(|resolved| resolved.enabled)
        .flat_map(|resolved| resolved.action.labels.iter().cloned())
        .collect();
    labels.into_iter().collect()
}

/// The entry actions: those in effect the map declares or enables by
/// name, that no verb runs of its own accord (`reached`) or that wait
/// for a label. A library's action the map does not name is none.
fn entries<'a>(world: &'a World, reached: &BTreeSet<String>) -> Vec<&'a Action> {
    let declared = &world.mapped.declared;
    let own: BTreeSet<&str> = declared.own_namespaces().collect();
    world
        .decls
        .actions
        .iter()
        .filter(|(_, resolved)| resolved.enabled)
        .filter(|(name, _)| {
            own.contains(run_model::model::namespace(name)) || declared.enables(name)
        })
        .filter(|(name, resolved)| !resolved.action.labels.is_empty() || !reached.contains(*name))
        .map(|(_, resolved)| &resolved.action)
        .collect()
}

/// One entry action: what it is, how it is asked for, what it needs. A
/// labelled action's verbs run it once `--with` names a label of it; an
/// action with none is run by name (`relmap run` or `relmap deploy`).
fn entry(action: &Action) -> Value {
    let verbs: Vec<&str> = VERBS
        .iter()
        .filter(|(verb, _)| {
            !action.labels.is_empty()
                && verb.kinds().contains(&action.kind)
                && run_model::plan::pick_form(*verb, action).is_some()
        })
        .map(|(_, name)| *name)
        .collect();
    let network = action.network
        || [&action.check, &action.fix, &action.run]
            .into_iter()
            .flatten()
            .any(|form| form.network);
    json!({
        "name": action.name,
        "kind": action.kind.as_str(),
        "about": Some(&action.about).filter(|about| !about.is_empty()),
        "labels": action.labels,
        "verbs": verbs,
        "options": action.options.iter().map(|option| json!({
            "name": option.name,
            "about": Some(&option.about).filter(|about| !about.is_empty()),
            "value": option.value,
            "fixed": option.fixed,
        })).collect::<Vec<_>>(),
        "network": network,
        "interactive": action.interactive,
        "secrets": action.secrets.iter().map(|secret| json!({
            "name": secret.name,
            "optional": secret.optional,
        })).collect::<Vec<_>>(),
    })
}

/// The map's fingerprint: BLAKE3 over every document the map was read
/// from, committed and local, each by its path from the root and its
/// bytes; and the local documents that applied.
fn map(world: &World) -> Value {
    let root = &world.root;
    let mut documents: Vec<PathBuf> =
        changelog_model::documents(&root.join("map")).unwrap_or_default();
    documents.extend(world.mapped.local.iter().map(|local| root.join(local)));
    let mut paths: Vec<(String, PathBuf)> = documents
        .into_iter()
        .map(|path| {
            let shown = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            (shown, path)
        })
        .collect();
    paths.sort();
    paths.dedup();
    let mut hasher = blake3::Hasher::new();
    for (shown, path) in &paths {
        let bytes = std::fs::read(path).unwrap_or_default();
        hasher.update(shown.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    json!({
        "fingerprint": format!("blake3:{}", hasher.finalize().to_hex()),
        "documents": paths.len(),
        "map_local": world.decls.map_local,
    })
}

/// The local tool lock: its path from the root, and the BLAKE3 of its
/// bytes, null where there is none.
fn lock(root: &Path) -> Value {
    let path = "map.local/tools.lock.kdl";
    let digest = std::fs::read(root.join(path))
        .ok()
        .map(|bytes| format!("blake3:{}", blake3::hash(&bytes).to_hex()));
    json!({"path": path, "digest": digest})
}

/// The tools in use, counted by state, with the `relmap-tools/1` record
/// of each that is not `ok` (resolved) or `recorded` (read from the
/// lock alone).
fn tools(world: &World, resolve: bool, repository: Option<&Path>) -> Value {
    let options = if resolve {
        Options {
            no_install: true,
            ..Options::default()
        }
    } else {
        Options {
            frozen: true,
            ..Options::default()
        }
    };
    // Resolving runs what tools doctor runs, the programs that carry a
    // library included; a read alone runs none, so their tools are left
    // out of it.
    let (store, in_use) = if resolve {
        match world.store_carrying(&options) {
            Ok((store, carrying)) => (store, InUse::of(world).carrying(&carrying)),
            Err(_) => return Value::Null,
        }
    } else {
        match world.store(&options) {
            Ok(store) => (store, InUse::of(world)),
            Err(_) => return Value::Null,
        }
    };
    let names = in_use.all();
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut records = Vec::new();
    for name in &names {
        let record = if resolve {
            Record::resolved(&store, &in_use, name, &store.resolve(name))
        } else {
            let record = Record::listed(&store, &in_use, name);
            if store.locked(name).is_some() {
                record
            } else {
                record.with_state("unrecorded")
            }
        };
        *counts.entry(record.state()).or_default() += 1;
        if !matches!(record.state(), "ok" | "recorded") {
            records.push(record.json(&store, repository));
        }
    }
    json!({
        "resolved": resolve,
        "in_use": names.len(),
        "counts": counts,
        "records": records,
    })
}

/// The repositories the map needs, each with what is at its checkout
/// path, read from git's files: `present` (a checkout of it), `other` (a
/// checkout of another origin), `absent` or `unchecked` (no checkout
/// declared).
fn repositories(world: &World) -> Vec<Value> {
    world
        .mapped
        .model
        .repositories()
        .map(|repository| needed(&world.root, repository))
        .collect()
}

fn needed(root: &Path, repository: &Repository) -> Value {
    let found = repository.checkout.as_ref().map(|checkout| {
        let at = root
            .join(checkout)
            .canonicalize()
            .ok()
            .filter(|at| at.join(".git").symlink_metadata().is_ok());
        let checkout = at.as_deref().and_then(crate::checkout::of);
        (at, checkout)
    });
    let state = match &found {
        None => "unchecked",
        Some((None, _)) | Some((_, None)) => "absent",
        Some((_, Some(checkout)))
            if origin_key(&repository.origin).is_some()
                && checkout.origin.as_deref().and_then(origin_key)
                    == origin_key(&repository.origin) =>
        {
            "present"
        }
        Some(_) => "other",
    };
    let (at, checkout) = match found {
        Some((at, Some(checkout))) => (at, Some(checkout)),
        _ => (None, None),
    };
    let mut object = Map::new();
    object.insert("name".into(), json!(repository.name));
    object.insert(
        "origin".into(),
        json!(crate::checkout::without_userinfo(&repository.origin)),
    );
    object.insert("checkout".into(), json!(repository.checkout));
    object.insert("reason".into(), json!(repository.reason));
    object.insert("optional".into(), json!(repository.optional));
    object.insert("state".into(), json!(state));
    object.insert("at".into(), json!(at));
    object.insert(
        "repository".into(),
        json!(checkout.as_ref().map(|checkout| &checkout.repository)),
    );
    object.insert(
        "remote".into(),
        json!(
            checkout
                .as_ref()
                .and_then(|checkout| checkout.origin.as_ref())
        ),
    );
    Value::Object(object)
}

/// The record as a person reads it.
fn summary(record: &Value) {
    let text = |value: &Value| value.as_str().unwrap_or("-").to_owned();
    outln!("root {}", text(&record["root"]));
    outln!(
        "repository {} origin {}",
        text(&record["repository"]),
        text(&record["origin"])
    );
    if record["state"] != "ok" {
        outln!("map does not read: nothing more is known");
        return;
    }
    outln!(
        "relmap {} map {} lock {}",
        text(&record["relmap"]),
        text(&record["map"]["fingerprint"]),
        text(&record["lock"]["digest"])
    );
    let verbs: Vec<String> = record["verbs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|verb| match verb["tasks"].as_u64().unwrap_or(0) {
            0 => format!("{} (nothing)", text(&verb["verb"])),
            1 => format!("{} (1 task)", text(&verb["verb"])),
            tasks => format!("{} ({tasks} tasks)", text(&verb["verb"])),
        })
        .collect();
    outln!("verbs {}", verbs.join(", "));
    for action in record["actions"].as_array().into_iter().flatten() {
        let mut said = format!("action {} {}", text(&action["name"]), text(&action["kind"]));
        let labels: Vec<String> = action["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect();
        if !labels.is_empty() {
            said.push_str(&format!(" with {}", labels.join(",")));
        }
        if action["network"] == true {
            said.push_str(" network");
        }
        let secrets: Vec<String> = action["secrets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|secret| text(&secret["name"]))
            .collect();
        if !secrets.is_empty() {
            said.push_str(&format!(" secrets {}", secrets.join(",")));
        }
        if let Some(about) = action["about"].as_str() {
            said.push_str(&format!(": {about}"));
        }
        outln!("{said}");
    }
    let labels: Vec<String> = record["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(text)
        .collect();
    if !labels.is_empty() {
        outln!("labels {}", labels.join(" "));
    }
    let tools = &record["tools"];
    let counts: Vec<String> = tools["counts"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(state, count)| format!("{count} {state}"))
        .collect();
    outln!(
        "tools {} in use: {}",
        tools["in_use"].as_u64().unwrap_or(0),
        if counts.is_empty() {
            "none".to_owned()
        } else {
            counts.join(", ")
        }
    );
    for tool in tools["records"].as_array().into_iter().flatten() {
        let cause = tool["cause"]
            .as_str()
            .map(|cause| format!(": {cause}"))
            .unwrap_or_default();
        outln!(
            "tool {} {}{cause}",
            text(&tool["name"]),
            text(&tool["state"])
        );
    }
    for repository in record["repositories"].as_array().into_iter().flatten() {
        outln!(
            "repository {} {}{}",
            text(&repository["name"]),
            text(&repository["state"]),
            if repository["optional"] == true {
                " optional"
            } else {
                ""
            }
        );
    }
}
