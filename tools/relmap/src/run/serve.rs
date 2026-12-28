//! `relmap tools path --library FILE|- NS.TOOL@RANGE` (or `--builtin`,
//! relmap's own libraries read as carried ones): tools served from any
//! directory, or the host's with `--prefer-host`. No path is printed
//! unless every request was served.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use diagnostics::{Code, Level};
use map_kdl::types as read;
use run_model::Declarations;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tool_store::{Failure, Library, Served, Store, Unresolved};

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
    /// One of relmap's built-in libraries, served through its recipes
    /// alone.
    builtin: bool,
}

/// One request: the tool, the range asked for and the executable named.
struct Request {
    written: String,
    tool: String,
    range: Option<String>,
    exe: Option<String>,
}

/// A request refused before anything is served: its code, what it
/// says, where it is sited, the request, tool and library it concerns,
/// and the exit it ends the call in.
pub(super) struct Refusal {
    code: &'static Code,
    message: String,
    at: String,
    request: Option<String>,
    tool: Option<String>,
    library: Option<String>,
    exit: Exit,
}

impl Refusal {
    fn new(code: &'static Code, message: impl Into<String>, exit: Exit) -> Self {
        Self {
            code,
            message: message.into(),
            at: "tools path".to_owned(),
            request: None,
            tool: None,
            library: None,
            exit,
        }
    }

    /// The refusal of the request `written`, of the tool `tool` where it
    /// names one.
    fn of_request(mut self, written: &str, tool: Option<&str>) -> Self {
        self.at = written.to_owned();
        self.request = Some(written.to_owned());
        self.tool = tool.map(str::to_owned);
        self
    }

    /// The refusal of the library `shown`, sited at `at`.
    fn of_library(mut self, shown: &str, at: String) -> Self {
        self.at = at;
        self.library = Some(shown.to_owned());
        self
    }

    pub(super) fn code(&self) -> &'static Code {
        self.code
    }

    pub(super) fn message(&self) -> &str {
        &self.message
    }

    /// The refusal as a diagnostic on stderr.
    pub(super) fn say(&self) {
        eprintln!(
            "{}",
            diagnostics::render(Level::Error, self.code, &self.message, &self.at, None)
        );
    }

    /// The `refusal` record of the `relmap-tools/1` stream.
    fn record(&self) -> Value {
        json!({
            "type": "refusal",
            "code": self.code.code(),
            "rule": self.code.label(),
            "message": self.message,
            "request": self.request,
            "tool": self.tool,
            "library": self.library,
            "exit": self.exit.code(),
        })
    }
}

/// A request malformed: `RELMAP-REQ042`, exit 2.
fn malformed(message: impl Into<String>) -> Refusal {
    Refusal::new(&diagnostics::MALFORMED_REQUEST, message, Exit::Usage)
}

/// Each refusal said on stderr, and under `--json` a header and one
/// `refusal` record each on stdout; the call ends in the first's exit.
fn refuse(json: bool, refusals: &[Refusal]) -> Exit {
    for refusal in refusals {
        refusal.say();
    }
    if json {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        outln!(
            "{}",
            header(
                None,
                None,
                tool_store::Platform::detect()
                    .ok()
                    .map(|platform| platform.id()),
                tool_store::location(None, &env)
                    .ok()
                    .map(|base| base.join("v1")),
            )
        );
        for refusal in refusals {
            outln!("{}", refusal.record());
        }
    }
    refusals.first().map_or(Exit::Usage, |refusal| refusal.exit)
}

/// The first line of the stream.
fn header(
    root: Option<&Path>,
    repository: Option<&Path>,
    platform: Option<String>,
    store: Option<PathBuf>,
) -> Value {
    json!({
        "type": "header",
        "schema": TOOLS_SCHEMA,
        "query": "tools path",
        "root": root,
        "repository": repository,
        "platform": platform,
        "store": store,
        "map_local": Vec::<String>::new(),
    })
}

/// `tools path` with `--library`.
pub(super) fn path(args: ToolsPathArgs) -> Exit {
    let json = args.json;
    if let Some(verify) = &args.verify
        && verify != "full"
    {
        return refuse(
            json,
            &[malformed(format!("--verify takes full, not {verify}"))],
        );
    }
    if args.no_root && args.root.is_some() {
        return refuse(
            json,
            &[malformed("--root and --no-root cannot be given together")],
        );
    }
    let here = match std::env::current_dir() {
        Ok(here) => here,
        Err(error) => {
            return refuse(
                json,
                &[malformed(format!(
                    "cannot read the current directory: {error}"
                ))],
            );
        }
    };
    // The carried libraries, each read and vetted as one.
    let mut libraries: Vec<Carried> = Vec::new();
    let mut stdin_read = false;
    for spelled in &args.library {
        let (text, shown) = if spelled == "-" {
            if stdin_read {
                return refuse(json, &[malformed("--library - is given more than once")]);
            }
            stdin_read = true;
            let mut text = String::new();
            if let Err(error) = std::io::stdin().read_to_string(&mut text) {
                return refuse(
                    json,
                    &[unusable(
                        "standard input",
                        format!("--library -: standard input does not read: {error}"),
                    )],
                );
            }
            (text, "standard input".to_owned())
        } else {
            match std::fs::read_to_string(spelled) {
                Ok(text) => (text, spelled.clone()),
                Err(error) => {
                    return refuse(
                        json,
                        &[unusable(spelled, format!("--library {spelled}: {error}"))],
                    );
                }
            }
        };
        let carried = match carried(&here, &text, &shown) {
            Ok(carried) => carried,
            Err(refusals) => return refuse(json, &refusals),
        };
        if let Some(other) = libraries
            .iter()
            .find(|known| known.library.name == carried.library.name)
        {
            return refuse(
                json,
                &[malformed(format!(
                    "{} and {} are both carried libraries of the namespace {}",
                    other.shown, carried.shown, carried.library.name
                ))
                .of_library(&carried.shown, format!("--library {}", carried.shown))],
            );
        }
        libraries.push(carried);
    }
    // The requests, each of a tool a library passed declares, or with
    // --builtin one of relmap's own libraries.
    let mut requests: Vec<Request> = Vec::new();
    for written in &args.names {
        let request = match parse_request(written) {
            Ok(request) => request,
            Err((why, tool)) => {
                return refuse(
                    json,
                    &[malformed(format!("{written}: {why}")).of_request(written, tool.as_deref())],
                );
            }
        };
        let namespace = request.tool.split('.').next().unwrap_or_default();
        if args.builtin
            && !libraries
                .iter()
                .any(|known| known.library.name == namespace)
        {
            match builtin(&here, namespace) {
                Ok(carried) => libraries.push(carried),
                Err(refusal) => {
                    let refusal = Refusal {
                        message: format!("{written}: {}", refusal.message),
                        ..*refusal
                    };
                    return refuse(json, &[refusal.of_request(written, Some(&request.tool))]);
                }
            }
        }
        let Some(carried) = libraries
            .iter()
            .find(|known| known.library.name == namespace)
        else {
            return refuse(
                json,
                &[Refusal::new(
                    &diagnostics::NAMESPACE_UNDECLARED,
                    format!(
                        "{written}: no carried library passed declares the namespace {namespace}"
                    ),
                    Exit::Usage,
                )
                .of_request(written, Some(&request.tool))],
            );
        };
        if carried.declared.declared_tool(&request.tool).is_none() {
            let refusal = Refusal::new(
                &diagnostics::TOOL_UNDECLARED,
                format!(
                    "{written}: the {} library {} declares no tool {}",
                    if carried.builtin {
                        "built-in"
                    } else {
                        "carried"
                    },
                    carried.library.name,
                    request.tool
                ),
                Exit::Usage,
            )
            .of_request(written, Some(&request.tool));
            let refusal = Refusal {
                library: Some(carried.shown.clone()),
                ..refusal
            };
            return refuse(json, &[refusal]);
        }
        requests.push(request);
    }
    if requests.is_empty() {
        return refuse(
            json,
            &[malformed(if args.builtin {
                "name a request NS.TOOL[@RANGE] of a built-in library"
            } else {
                "name a request NS.TOOL[@RANGE] of a carried library passed"
            })],
        );
    }
    // The root: the lock's place, and nothing else of it is read.
    let root: Option<PathBuf> = if args.no_root {
        None
    } else if let Some(root) = &args.root {
        if !root.join("map").is_dir() {
            return refuse(
                json,
                &[malformed(format!(
                    "--root {}: it holds no map/",
                    root.display()
                ))],
            );
        }
        Some(root.clone())
    } else {
        here.ancestors()
            .find(|dir| dir.join("map").is_dir())
            .map(Path::to_path_buf)
    };
    let root = match root.map(|root| root.canonicalize().unwrap_or(root)) {
        Some(root) if crate::vet::declarations(&root).is_none() => {
            let mut refusal = Refusal::new(
                &diagnostics::TOOL_LOCK_UNREADABLE,
                format!(
                    "the map of {} does not read, so the lock a request would write there cannot be placed; nothing is served",
                    root.display()
                ),
                Exit::Withheld,
            );
            refusal.at = "map".to_owned();
            return refuse(json, &[refusal]);
        }
        root => root,
    };
    let repo = root.clone().unwrap_or_else(|| here.clone());
    // Inside a root whose map carries the library, the map's pin of a
    // tool narrows what the library accepts.
    let map = root.as_deref().and_then(crate::vet::declarations);
    let mut tools = Vec::new();
    // A built-in tool no recipe of its library may serve: why, by name.
    let mut unservable: BTreeMap<String, Unresolved> = BTreeMap::new();
    for carried in &libraries {
        let narrows = !carried.builtin
            && map.as_ref().is_some_and(|map| {
                map.carried_profiles()
                    .contains_key(carried.library.name.as_str())
            });
        let requested = |name: &str| requests.iter().any(|request| request.tool == name);
        tools.extend(
            super::tools::decls(&carried.declared, &repo, None)
                .into_iter()
                .filter(|tool| tool.name.split('.').next() == Some(carried.library.name.as_str()))
                .filter(|tool| !carried.builtin || requested(&tool.name))
                .map(|tool| {
                    if !carried.builtin {
                        return tool;
                    }
                    let (tool, refused) = recipes_only(tool);
                    if let Some(refused) = refused {
                        unservable.insert(refused.tool.clone(), refused);
                    }
                    tool
                })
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
    let mut options = super::tools::options(&run, &repo, Some(super::tools::no_files()));
    options.served = true;
    options.refresh = args.refresh;
    options.verify_full = args.verify.is_some();
    let store = match Store::open(options, tools) {
        Ok(store) => store,
        Err(error) => {
            let (code, message, at) = super::store_refused(&error);
            let mut refusal = Refusal::new(code, message, Exit::Withheld);
            refusal.at = at.to_owned();
            return refuse(json, &[refusal]);
        }
    };
    let mut outcomes: Vec<Result<Served, Unresolved>> = Vec::new();
    for request in &requests {
        let namespace = request.tool.split('.').next().unwrap_or_default();
        let carried = libraries
            .iter()
            .find(|known| known.library.name == namespace)
            .expect("each request's library was found above");
        let library = &carried.library;
        // A built-in tool the map declares keeps the lock entry the map's
        // resolution writes: a request for it is served unrecorded.
        let record = root.is_some()
            && !(carried.builtin
                && map
                    .as_ref()
                    .is_some_and(|map| map.declared_tool(&request.tool).is_some()));
        // The host's executable first, where asked for and in range; why
        // it was not taken is a note of what the store serves instead.
        let mut not_host = None;
        if args.prefer_host {
            match store.serve_host(
                &request.tool,
                request.range.as_deref(),
                library,
                request.exe.as_deref(),
            ) {
                Ok(Ok(served)) => {
                    outcomes.push(Ok(served));
                    continue;
                }
                Ok(Err(why)) => not_host = Some(format!("not host: {why}")),
                Err(refused) => {
                    outcomes.push(Err(refused));
                    continue;
                }
            }
        }
        let outcome = match unservable.get(&request.tool) {
            Some(refused) => Err(refused.clone()),
            None => store.serve(&request.tool, request.range.as_deref(), library, record),
        };
        let outcome = outcome
            .map(|mut served| {
                if let Some(note) = &not_host {
                    std::sync::Arc::make_mut(&mut served.resolved)
                        .notes
                        .push(note.clone());
                }
                if root.is_some() && !record {
                    std::sync::Arc::make_mut(&mut served.resolved)
                        .notes
                        .push(format!(
                            "not recorded: the map declares {}, whose lock entry is its own",
                            request.tool
                        ));
                }
                served
            })
            .map_err(|mut refused| {
                if let Some(note) = &not_host {
                    refused.cause = format!("{}; {note}", refused.cause);
                }
                refused
            })
            .and_then(|served| match &request.exe {
                Some(exe) if !served.resolved.bins.iter().any(|(name, _)| name == exe) => {
                    Err(Unresolved {
                        tool: request.tool.clone(),
                        kind: tool_store::Failure::Missing,
                        cause: format!("{} serves no executable {exe}", request.tool),
                        detail: String::new(),
                        installable: false,
                        busy: false,
                        hints: Vec::new(),
                    })
                }
                _ => Ok(served),
            });
        outcomes.push(outcome);
    }
    let all = outcomes.iter().all(Result::is_ok);
    let repository = root.as_deref().and_then(super::store::repository);
    if args.json {
        outln!(
            "{}",
            header(
                root.as_deref(),
                repository.as_deref(),
                Some(store.platform().id()),
                Some(store.root().to_path_buf()),
            )
        );
        for (request, outcome) in requests.iter().zip(&outcomes) {
            let carried = libraries.iter().find(|known| {
                request
                    .tool
                    .starts_with(&format!("{}.", known.library.name))
            });
            outln!(
                "{}",
                record(request, carried, outcome, all, repository.as_deref())
            );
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
                        outln!(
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

/// `NS.TOOL[@RANGE][:EXE]`, or why it is no request and the tool it
/// names, where it names one.
fn parse_request(written: &str) -> Result<Request, (String, Option<String>)> {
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
        return Err(("a request is NS.TOOL[@RANGE][:EXE]".to_owned(), None));
    }
    let named = |why: String| (why, Some(tool.to_owned()));
    if let Some(range) = &range {
        if range.is_empty() {
            return Err(named("the range after @ is empty".to_owned()));
        }
        let digits = range.strip_prefix('v').unwrap_or(range);
        let rangey = range.starts_with(['^', '~', '>', '<', '=', '*'])
            || digits.starts_with(|c: char| c.is_ascii_digit());
        if !rangey {
            return Err(named(format!(
                "{range} is a moving name, not a range of versions; leave the range out for the newest"
            )));
        }
        if !run_model::is_range(range) {
            return Err(named(format!("{range} is not a range of versions")));
        }
    }
    Ok(Request {
        written: written.to_owned(),
        tool: tool.to_owned(),
        range,
        exe,
    })
}

/// A library that cannot be used: `RELMAP-REQ043`, exit 2.
fn unusable(shown: &str, message: impl Into<String>) -> Refusal {
    Refusal::new(&diagnostics::LIBRARY_UNUSABLE, message, Exit::Usage)
        .of_library(shown, format!("--library {shown}"))
}

/// A carried library: read, its namespace found, its restrictions held;
/// or why it is refused, nothing of it said yet.
pub(super) fn carried(here: &Path, text: &str, shown: &str) -> Result<Carried, Vec<Refusal>> {
    let declared = crate::vet::carried_library(here, text).map_err(|_| {
        vec![unusable(
            shown,
            format!("--library {shown} does not read as a carried library"),
        )]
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
            return Err(vec![unusable(
                shown,
                format!(
                    "--library {shown} declares no tool; a carried library is a profile of tools"
                ),
            )]);
        }
        many => {
            return Err(vec![unusable(
                shown,
                format!(
                    "--library {shown} declares tools of {} namespaces ({}); a carried library is one profile",
                    many.len(),
                    many.join(", ")
                ),
            )]);
        }
    };
    let findings = restrictions(&declared);
    if !findings.is_empty() {
        return Err(findings
            .iter()
            .map(|(what, why)| {
                Refusal::new(
                    &diagnostics::CARRIED_LIBRARY,
                    format!("carried library {name}: {what} {why}"),
                    Exit::Usage,
                )
                .of_library(shown, format!("--library {shown}"))
            })
            .collect());
    }
    Ok(Carried {
        library: Library {
            name,
            digest: format!("sha256:{}", hex(&Sha256::digest(text.as_bytes()))),
        },
        declared,
        shown: shown.to_owned(),
        builtin: false,
    })
}

/// The built-in library of `namespace`, read alone as a carried library
/// is: its name, the digest of its document's bytes and what it
/// declares. A namespace relmap has no library of is undeclared.
fn builtin(here: &Path, namespace: &str) -> Result<Carried, Box<Refusal>> {
    let path = format!("profiles/{namespace}/tools.kdl");
    let Some(text) = crate::library::file(&path) else {
        return Err(Box::new(Refusal::new(
            &diagnostics::NAMESPACE_UNDECLARED,
            format!(
                "relmap has no built-in library of the namespace {namespace}, and no carried library passed declares it"
            ),
            Exit::Usage,
        )));
    };
    let shown = format!("$relmap/{path}");
    let declared = crate::vet::builtin_library(here, namespace).map_err(|_| {
        Box::new(Refusal {
            library: Some(shown.clone()),
            ..Refusal::new(
                &diagnostics::LIBRARY_UNUSABLE,
                format!("the built-in library {namespace} does not read alone"),
                Exit::Usage,
            )
        })
    })?;
    Ok(Carried {
        library: Library {
            name: namespace.to_owned(),
            digest: format!("sha256:{}", hex(&Sha256::digest(text.as_bytes()))),
        },
        declared,
        shown,
        builtin: true,
    })
}

/// A built-in tool as a carried library may declare it: only recipes
/// that fetch and unpack with a trusted digest, and no hints or caches.
/// A tool that needs another, or has no such recipe, is refused.
fn recipes_only(mut tool: tool_store::ToolDecl) -> (tool_store::ToolDecl, Option<Unresolved>) {
    use tool_store::{Provide, Step};
    let mut dropped: Vec<&'static str> = Vec::new();
    let mut untrusted = false;
    tool.provides.retain(|provide| {
        let Provide::Recipe(recipe) = provide else {
            dropped.push(match provide {
                Provide::Host { .. } => "the host",
                Provide::Env { .. } => "a variable",
                _ => "a build of the checkout",
            });
            return false;
        };
        if recipe.steps.iter().any(|step| matches!(step, Step::Run(_))) {
            dropped.push("a recipe that runs an installer");
            return false;
        }
        if !recipe.inputs.is_empty()
            || recipe.inputs_check.is_some()
            || recipe.units
            || !recipe.requires.is_empty()
            || recipe.refused.is_some()
            || recipe.bins.iter().any(|bin| bin.via.is_some())
        {
            dropped.push("a recipe that depends on a repository or another tool");
            return false;
        }
        let trusted = recipe.steps.iter().all(|step| match step {
            Step::Fetch(fetch) => {
                !fetch.sha256.is_empty()
                    || fetch.sha256_from.is_some()
                    || fetch.sha512_from.is_some()
                    || fetch.signature.is_some()
            }
            _ => true,
        });
        if !trusted {
            untrusted = true;
            dropped.push("a recipe with a download no digest vouches for");
        }
        trusted
    });
    let licence = tool
        .licence
        .as_ref()
        .is_some_and(|licence| licence.required);
    let refusal = if licence {
        Some((
            Failure::LicenceRefused,
            "it needs its licence accepted, which only a repository does".to_owned(),
        ))
    } else if tool.provides.is_empty() {
        let mut causes = dropped.clone();
        causes.dedup();
        let kind = if untrusted {
            Failure::DigestUntrusted
        } else {
            Failure::Missing
        };
        let cause = if causes.is_empty() {
            "its library gives no way to have it".to_owned()
        } else {
            format!(
                "no recipe of relmap's built-in library serves it: it is had from {}",
                causes.join(", ")
            )
        };
        Some((kind, cause))
    } else if !tool.needs.is_empty() {
        // A served path is one executable: what it needs on PATH to run
        // would not be there, and serving it would hand out a tool that
        // fails when it is run.
        Some((
            Failure::Unusable,
            format!(
                "it needs {} on PATH to run, which a served path does not bring; serve that too and put it on PATH, or have the tool through a map",
                tool.needs.join(", ")
            ),
        ))
    } else {
        None
    };
    tool.hints.clear();
    tool.caches.clear();
    tool.needs.clear();
    let refused = refusal.map(|(kind, cause)| Unresolved {
        tool: tool.name.clone(),
        kind,
        cause,
        detail: String::new(),
        installable: false,
        busy: false,
        hints: Vec::new(),
    });
    (tool, refused)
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
    carried: Option<&Carried>,
    outcome: &Result<Served, Unresolved>,
    all: bool,
    repository: Option<&Path>,
) -> Value {
    let library = carried.map(|carried| {
        json!({
            "name": carried.library.name,
            "digest": carried.library.digest,
            "builtin": carried.builtin,
        })
    });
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
                "hold": if all { served.hold.clone() } else { None },
                "installed": resolved.installed,
                "size": resolved.size,
                "seconds": resolved.seconds,
                "cause": null,
                "code": null,
                "detail": null,
                "notes": notes,
                "inputs": null,
                "hints": Vec::<String>::new(),
                "outside_runs": false,
                "repository": repository,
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
            "code": super::store::failure_code(error).code(),
            "detail": Some(&error.detail).filter(|detail| !detail.is_empty()),
            "notes": Vec::<String>::new(),
            "inputs": null,
            "hints": Vec::<String>::new(),
            "outside_runs": false,
            "repository": repository,
        }),
    }
}
