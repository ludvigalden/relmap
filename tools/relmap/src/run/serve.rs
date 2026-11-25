//! `relmap tools path --library FILE|- NS.TOOL@RANGE`: the tools a
//! carried library declares, served from any directory; no path is
//! printed unless every request was served.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use diagnostics::Level;
use map_kdl::types as read;
use run_model::Declarations;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tool_store::{Library, Served, Store, Unresolved};

use super::exec::ToolsPathArgs;
use super::store::unresolved;
use crate::Exit;

/// The schema of the tool records.
const TOOLS_SCHEMA: &str = "relmap-tools/1";

/// One carried library passed: its profile's name, its digest, what it
/// declares, and how it was passed.
pub(super) struct Carried {
    pub(super) library: Library,
    pub(super) declared: Declarations,
    shown: String,
}

/// One request: the tool, the range asked for and the executable named.
struct Request {
    written: String,
    tool: String,
    range: Option<String>,
    exe: Option<String>,
}

/// A request malformed: said, exit 2.
fn malformed(message: &str) -> Exit {
    eprintln!("relmap: {message}");
    Exit::Usage
}

/// `tools path` with `--library`.
pub(super) fn path(args: ToolsPathArgs) -> Exit {
    if let Some(verify) = &args.verify
        && verify != "full"
    {
        return malformed(&format!("--verify takes full, not {verify}"));
    }
    if args.no_root && args.root.is_some() {
        return malformed("--root and --no-root cannot be given together");
    }
    let here = match std::env::current_dir() {
        Ok(here) => here,
        Err(error) => return malformed(&format!("cannot read the current directory: {error}")),
    };
    // The carried libraries, each read and vetted as one.
    let mut libraries: Vec<Carried> = Vec::new();
    let mut stdin_read = false;
    for spelled in &args.library {
        let (text, shown) = if spelled == "-" {
            if stdin_read {
                return malformed("--library - is given more than once");
            }
            stdin_read = true;
            let mut text = String::new();
            if let Err(error) = std::io::stdin().read_to_string(&mut text) {
                return malformed(&format!(
                    "--library -: standard input does not read: {error}"
                ));
            }
            (text, "standard input".to_owned())
        } else {
            match std::fs::read_to_string(spelled) {
                Ok(text) => (text, spelled.clone()),
                Err(error) => return malformed(&format!("--library {spelled}: {error}")),
            }
        };
        let carried = match carried(&here, &text, &shown) {
            Ok(carried) => carried,
            Err(exit) => return exit,
        };
        if let Some(other) = libraries
            .iter()
            .find(|known| known.library.name == carried.library.name)
        {
            return malformed(&format!(
                "{} and {} are both carried libraries of the namespace {}",
                other.shown, carried.shown, carried.library.name
            ));
        }
        libraries.push(carried);
    }
    // The requests, each of a tool a library passed declares.
    let mut requests: Vec<Request> = Vec::new();
    for written in &args.names {
        let request = match parse_request(written) {
            Ok(request) => request,
            Err(why) => return malformed(&format!("{written}: {why}")),
        };
        let namespace = request.tool.split('.').next().unwrap_or_default();
        let Some(carried) = libraries
            .iter()
            .find(|known| known.library.name == namespace)
        else {
            return malformed(&format!(
                "{written}: no carried library passed declares the namespace {namespace}"
            ));
        };
        if carried.declared.declared_tool(&request.tool).is_none() {
            return malformed(&format!(
                "{written}: the carried library {} declares no tool {}",
                carried.library.name, request.tool
            ));
        }
        requests.push(request);
    }
    if requests.is_empty() {
        return malformed("name a request NS.TOOL[@RANGE] of a carried library passed");
    }
    // The root: the lock's place, and nothing else of it is read.
    let root: Option<PathBuf> = if args.no_root {
        None
    } else if let Some(root) = &args.root {
        if !root.join("map").is_dir() {
            return malformed(&format!("--root {}: it holds no map/", root.display()));
        }
        Some(root.clone())
    } else {
        here.ancestors()
            .find(|dir| dir.join("map").is_dir())
            .map(Path::to_path_buf)
    };
    let root = match root.map(|root| root.canonicalize().unwrap_or(root)) {
        Some(root) if crate::vet::declarations(&root).is_none() => {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::TOOL_LOCK_UNREADABLE,
                    &format!(
                        "the map of {} does not read, so the lock a request would write there cannot be placed; nothing is served",
                        root.display()
                    ),
                    "map",
                    None,
                )
            );
            return Exit::Withheld;
        }
        root => root,
    };
    let repo = root.clone().unwrap_or_else(|| here.clone());
    // Inside a root whose map carries the library, the map's pin of a
    // tool narrows what the library accepts.
    let map = root.as_deref().and_then(crate::vet::declarations);
    let mut tools = Vec::new();
    for carried in &libraries {
        let narrows = map.as_ref().is_some_and(|map| {
            map.carried_profiles()
                .contains_key(carried.library.name.as_str())
        });
        tools.extend(
            super::tools::decls(&carried.declared, &repo, None)
                .into_iter()
                .filter(|tool| tool.name.split('.').next() == Some(carried.library.name.as_str()))
                .map(|mut tool| {
                    tool.narrow = map
                        .as_ref()
                        .filter(|_| narrows)
                        .and_then(|map| map.carried_pin(&tool.name))
                        .map(|(pin, site)| {
                            let at = super::tools::narrowed_at(&tool.name, &site, &repo);
                            (pin, at)
                        });
                    tool
                }),
        );
    }
    let run = run_exec::Options {
        offline: args.offline,
        frozen: args.frozen,
        no_install: args.no_install,
        ..run_exec::Options::default()
    };
    let mut options = super::tools::options(&run, &repo, Some(Vec::new()));
    options.served = true;
    options.refresh = args.refresh;
    options.verify_full = args.verify.is_some();
    let store = match Store::open(options, tools) {
        Ok(store) => store,
        Err(error) => return super::store_refusal(args.json, &error),
    };
    let mut outcomes: Vec<Result<Served, Unresolved>> = Vec::new();
    for request in &requests {
        let namespace = request.tool.split('.').next().unwrap_or_default();
        let library = &libraries
            .iter()
            .find(|known| known.library.name == namespace)
            .expect("each request's library was found above")
            .library;
        let outcome = store
            .serve(
                &request.tool,
                request.range.as_deref(),
                library,
                root.is_some(),
            )
            .and_then(|served| match &request.exe {
                Some(exe) if !served.resolved.bins.iter().any(|(name, _)| name == exe) => {
                    Err(Unresolved {
                        tool: request.tool.clone(),
                        kind: tool_store::Failure::Missing,
                        cause: format!("{} serves no executable {exe}", request.tool),
                        detail: String::new(),
                        installable: false,
                        hints: Vec::new(),
                    })
                }
                _ => Ok(served),
            });
        outcomes.push(outcome);
    }
    let all = outcomes.iter().all(Result::is_ok);
    if args.json {
        println!(
            "{}",
            json!({
                "type": "header",
                "schema": TOOLS_SCHEMA,
                "query": "tools path",
                "root": root,
                "platform": store.platform().id(),
                "store": store.root(),
                "map_local": Vec::<String>::new(),
            })
        );
        for (request, outcome) in requests.iter().zip(&outcomes) {
            let library = libraries
                .iter()
                .find(|known| {
                    request
                        .tool
                        .starts_with(&format!("{}.", known.library.name))
                })
                .map(|known| &known.library);
            println!("{}", record(request, library, outcome, all));
        }
    }
    for (request, outcome) in requests.iter().zip(&outcomes) {
        match outcome {
            Ok(served) => {
                if all && !args.json {
                    for (name, path) in &served.resolved.bins {
                        if request.exe.as_ref().is_some_and(|exe| exe != name) {
                            continue;
                        }
                        println!(
                            "exe {name} tool {} version {} provenance {} path {}",
                            request.tool,
                            served.resolved.version.as_deref().unwrap_or("-"),
                            served.resolved.provenance,
                            path.display()
                        );
                    }
                }
                for note in &served.resolved.notes {
                    eprintln!("note: {}: {note}", request.tool);
                }
            }
            Err(error) => unresolved(error),
        }
    }
    if root.is_some() {
        super::store::write_lock(&store);
    }
    if all { Exit::Clean } else { Exit::Withheld }
}

/// `NS.TOOL[@RANGE][:EXE]`, or why it is no request.
fn parse_request(written: &str) -> Result<Request, String> {
    let (head, exe) = match written.rsplit_once(':') {
        Some((head, exe)) if !exe.is_empty() && !exe.contains(['@', ' ']) => {
            (head, Some(exe.to_owned()))
        }
        _ => (written, None),
    };
    let (tool, range) = match head.split_once('@') {
        Some((tool, range)) => (tool, Some(range.trim().to_owned())),
        None => (head, None),
    };
    let named = tool.split_once('.').is_some_and(|(namespace, name)| {
        let word = |text: &str| {
            text.starts_with(|c: char| c.is_ascii_lowercase())
                && text
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        word(namespace) && word(name)
    });
    if !named {
        return Err("a request is NS.TOOL[@RANGE][:EXE]".to_owned());
    }
    if let Some(range) = &range {
        if range.is_empty() {
            return Err("the range after @ is empty".to_owned());
        }
        let digits = range.strip_prefix('v').unwrap_or(range);
        let rangey = range.starts_with(['^', '~', '>', '<', '=', '*'])
            || digits.starts_with(|c: char| c.is_ascii_digit());
        if !rangey {
            return Err(format!(
                "{range} is a moving name, not a range of versions; leave the range out for the newest"
            ));
        }
        if !run_model::is_range(range) {
            return Err(format!("{range} is not a range of versions"));
        }
    }
    Ok(Request {
        written: written.to_owned(),
        tool: tool.to_owned(),
        range,
        exe,
    })
}

/// A carried library: read, its namespace found, its restrictions held.
pub(super) fn carried(here: &Path, text: &str, shown: &str) -> Result<Carried, Exit> {
    let declared = crate::vet::carried_library(here, text).map_err(|_| {
        eprintln!("relmap: --library {shown} does not read as a carried library");
        Exit::Usage
    })?;
    let mut namespaces: Vec<&str> = declared
        .tools()
        .map(|(name, _)| name.split('.').next().unwrap_or(name))
        .collect();
    namespaces.sort_unstable();
    namespaces.dedup();
    let name = match namespaces.as_slice() {
        [one] => (*one).to_owned(),
        [] => {
            return Err(malformed(&format!(
                "--library {shown} declares no tool; a carried library is a profile of tools"
            )));
        }
        many => {
            return Err(malformed(&format!(
                "--library {shown} declares tools of {} namespaces ({}); a carried library is one profile",
                many.len(),
                many.join(", ")
            )));
        }
    };
    let findings = restrictions(&declared);
    if !findings.is_empty() {
        for (what, why) in &findings {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::CARRIED_LIBRARY,
                    &format!("carried library {name}: {what} {why}"),
                    &format!("--library {shown}"),
                    None,
                )
            );
        }
        return Err(Exit::Usage);
    }
    Ok(Carried {
        library: Library {
            name,
            digest: format!("sha256:{}", hex(&Sha256::digest(text.as_bytes()))),
        },
        declared,
        shown: shown.to_owned(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a carried library may not say: it serves tools, fetched and
/// unpacked with a trusted digest each, and does nothing in a run.
fn restrictions(declared: &Declarations) -> Vec<(String, &'static str)> {
    let mut found: Vec<(String, &'static str)> = Vec::new();
    let runs = "runs commands, or depends on the requesting repository; what is served is the same bytes for every caller";
    let nothing_in_a_run =
        "does work in a run; a carried library serves tools and does nothing in a run";
    for (name, tool) in declared.tools() {
        let tool = &tool.value;
        for provider in &tool.providers {
            let method = provider.method.member();
            if provider.method != read::ProvideMethod::Recipe {
                found.push((
                    format!("tool {name} has provide {method}"),
                    "takes a tool from outside the store; a served tool comes from a checked store entry",
                ));
                continue;
            }
            let mut steps: Vec<&read::RecipeStep> = provider.steps.iter().collect();
            let template = provider
                .from
                .as_ref()
                .and_then(|from| declared.template(from.written()));
            if let Some(template) = template {
                steps.extend(template.value.steps.iter());
                if !template.value.inputs.is_empty() || !template.value.requires.is_empty() {
                    found.push((
                        format!("tool {name} recipe template {}", from_name(provider)),
                        runs,
                    ));
                }
            }
            if steps
                .iter()
                .any(|step| matches!(step, read::RecipeStep::Run(_)))
            {
                found.push((format!("tool {name} has a recipe with a run step"), runs));
            }
            if !provider.inputs.is_empty()
                || !provider.input_units.is_empty()
                || provider.inputs_check.is_some()
            {
                found.push((format!("tool {name} has a recipe keyed by inputs"), runs));
            }
            if !provider.requires.is_empty() {
                found.push((
                    format!("tool {name} has a recipe that requires a tool"),
                    runs,
                ));
            }
            if provider.bins.values().any(|bin| bin.via.is_some()) {
                found.push((format!("tool {name} has a bin run via another tool"), runs));
            }
            for step in &steps {
                if let read::RecipeStep::Fetch(fetch) = step
                    && fetch.sha256.is_none()
                    && fetch.sha256_from.is_none()
                    && fetch.sha512_from.is_none()
                    && fetch.signature.is_none()
                {
                    found.push((
                        format!(
                            "tool {name} fetches {} with no digest",
                            fetch
                                .url
                                .as_ref()
                                .or(fetch.linux.as_ref())
                                .or(fetch.macos.as_ref())
                                .map_or("a file", |url| url.as_str())
                        ),
                        "would be trusted on first use; write sha256, sha256-from, sha512-from or signature",
                    ));
                }
            }
        }
        if !tool.caches.is_empty() {
            found.push((format!("tool {name} declares a cache"), nothing_in_a_run));
        }
        if tool
            .licence
            .as_ref()
            .is_some_and(|licence| licence.accept == read::LicenceAcceptance::Required)
        {
            found.push((
                format!("tool {name} needs its licence accepted"),
                "needs a repository to accept it; nothing is served on a repository's word",
            ));
        }
        if !tool.secret_names.is_empty() || !tool.logins.is_empty() {
            found.push((format!("tool {name} names a secret"), nothing_in_a_run));
        }
    }
    for (name, _) in declared.actions() {
        found.push((format!("action {name}"), nothing_in_a_run));
    }
    for (name, _) in declared.parsers() {
        found.push((format!("parser {name}"), nothing_in_a_run));
    }
    if declared.gates().next().is_some() {
        found.push(("a gate".to_owned(), nothing_in_a_run));
    }
    if declared.fix_orders().next().is_some() {
        found.push(("a fix-order".to_owned(), nothing_in_a_run));
    }
    for (name, _) in declared.files() {
        found.push((format!("owned file {name}"), nothing_in_a_run));
    }
    found
}

fn from_name(provider: &read::Provider) -> String {
    provider
        .from
        .as_ref()
        .map(|from| from.written().to_owned())
        .unwrap_or_default()
}

/// The `relmap-tools/1` record of one request. Where another request was
/// not served, a served one's record says so and holds no path.
fn record(
    request: &Request,
    library: Option<&Library>,
    outcome: &Result<Served, Unresolved>,
    all: bool,
) -> Value {
    let library = library.map(|library| json!({"name": library.name, "digest": library.digest}));
    match outcome {
        Ok(served) => {
            let resolved = &served.resolved;
            let key = match &resolved.provenance {
                tool_store::Provenance::Store(key) => Some(key.clone()),
                _ => None,
            };
            let bins: Vec<Value> = if all {
                resolved
                    .bins
                    .iter()
                    .filter(|(name, _)| request.exe.as_ref().is_none_or(|exe| exe == name))
                    .map(|(name, path)| {
                        let sha256 = served
                            .sha256
                            .iter()
                            .find(|(known, _)| known == name)
                            .map(|(_, digest)| digest);
                        json!({"name": name, "path": path, "sha256": sha256})
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let mut notes = resolved.notes.clone();
            if !all {
                notes.push(
                    "withheld: another request was not served, so no path is given".to_owned(),
                );
            }
            json!({
                "type": "tool",
                "name": resolved.tool,
                "request": request.written,
                "range": served.range,
                "chosen": served.chosen.name(),
                "library": library,
                "used": false,
                "pin": resolved.pin,
                "pin_source": "request",
                "state": "ok",
                "version": resolved.version,
                "provenance": resolved.provenance.to_string(),
                "key": key,
                "prefix": if all { resolved.prefix.clone() } else { None },
                "bins": bins,
                "fetches": resolved.fetches.iter().map(|fetch| json!({
                    "url": fetch.url,
                    "sha256": fetch.digest.strip_prefix("sha256:"),
                    "bytes": fetch.bytes,
                    "origin": fetch.origin.name(),
                })).collect::<Vec<_>>(),
                "verified": served.verified.map(|verified| json!({
                    "paths": verified.paths,
                    "files": verified.files,
                    "bytes": verified.bytes,
                    "rehashed": verified.rehashed,
                    "seconds": verified.seconds,
                })),
                "hold": if all { Some(served.hold.clone()) } else { None },
                "installed": resolved.installed,
                "size": resolved.size,
                "seconds": resolved.seconds,
                "cause": null,
                "detail": null,
                "notes": notes,
                "inputs": null,
                "hints": Vec::<String>::new(),
                "outside_runs": false,
            })
        }
        Err(error) => json!({
            "type": "tool",
            "name": request.tool,
            "request": request.written,
            "range": null,
            "chosen": null,
            "library": library,
            "used": false,
            "pin": request.range,
            "pin_source": "request",
            "state": if error.installable { "installable" } else { error.kind.code() },
            "version": null,
            "provenance": null,
            "key": null,
            "prefix": null,
            "bins": Vec::<Value>::new(),
            "fetches": Vec::<Value>::new(),
            "verified": null,
            "hold": null,
            "installed": false,
            "size": null,
            "seconds": null,
            "cause": error.cause,
            "detail": Some(&error.detail).filter(|detail| !detail.is_empty()),
            "notes": Vec::<String>::new(),
            "inputs": null,
            "hints": Vec::<String>::new(),
            "outside_runs": false,
        }),
    }
}
