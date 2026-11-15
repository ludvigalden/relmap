//! Engine discovery, run: `relmap discover`, and the discovery a test
//! run starts with. A discovery command is repository code, so it runs
//! here and nowhere else: never while planning, listing or vetting. A
//! listing is reused from the cache when its key is the one computed
//! now, and run otherwise; either way it is checked before it is used.

use std::collections::BTreeMap;
use std::path::PathBuf;

use run_exec::discover::{Command, Lister};
use run_exec::evidence::{self, Evidence};
use run_exec::proc::Ended;
use run_exec::{EnvMode, Options};
use run_model::cases::PROTOCOL;
use run_model::model::Severity;
use run_model::status::Cause;
use serde_json::json;
use test_model::Suite;
use test_model::cases::{Fault, Source};
use test_model::listing::{self, Listing, PROTOCOLS_VARIABLE};

use super::prerequisites::{self, Prerequisites};
use super::{EnvArg, SeverityArg, World, commits, guard};
use crate::Exit;
use crate::discovery::{self, Cache, Entry, Header, Known};
use crate::tests::Statics;

/// What running discoveries needs, for one invocation.
pub(crate) struct Runner<'a> {
    pub(crate) statics: &'a Statics<'a>,
    pub(crate) cache: &'a Cache,
    pub(crate) lister: &'a Lister<'a>,
    pub(crate) evidence: Option<&'a Evidence>,
    /// The commit the tree is exactly at, when it is: nothing modified,
    /// nothing untracked, no local map document.
    pub(crate) clean_head: Option<String>,
    /// Run each discovery twice and compare what the two say.
    pub(crate) verify: bool,
    /// The repository, whose declarations say which captures each
    /// discovery command names.
    pub(crate) world: &'a World,
    /// What the actions run before the discoveries left of those.
    pub(crate) prerequisites: &'a Prerequisites,
}

/// The commit the work tree is exactly at; `None` where it differs
/// from it in any way, a local map document is read, or git cannot say.
/// What relmap keeps under `map.local/` for this machine is its own.
pub(crate) fn clean_head(world: &World) -> Option<String> {
    if !world.decls.map_local.is_empty() {
        return None;
    }
    let status = commits::git(
        &world.root,
        &[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--no-renames",
        ],
    )?;
    let dirty = status
        .lines()
        .filter_map(|line| line.get(3..))
        .any(|path| !path.starts_with("map.local/"));
    if dirty {
        return None;
    }
    commits::git(&world.root, &["rev-parse", "--verify", "HEAD^{commit}"])
        .filter(|commit| !commit.is_empty())
}

/// The first line of what a command printed to stderr, as evidence.
fn said(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or(String::new(), |line| {
            let cut: String = line.chars().take(200).collect();
            format!(": {cut}")
        })
}

impl Runner<'_> {
    fn keep(&self, suite: &str, run: usize, stdout: &[u8], stderr: &[u8]) {
        let Some(evidence) = self.evidence else {
            return;
        };
        let dir = Evidence::discover_dir(suite);
        let suffix = if run == 0 {
            String::new()
        } else {
            format!(".{}", run + 1)
        };
        let _ = evidence.write(&format!("{dir}/stdout{suffix}"), stdout);
        let _ = evidence.write(&format!("{dir}/stderr{suffix}"), stderr);
    }

    /// Runs the suite's discovery command once and reads what it
    /// printed; the fault it comes to otherwise. `run` tells a second
    /// run's evidence from the first's.
    fn listed(
        &self,
        suite: &Suite,
        captures: &[(String, String)],
        run: usize,
    ) -> Result<(PathBuf, String, Listing), (Fault, String)> {
        let name = &suite.name;
        let Some(discovery) = &suite.engine_discovery else {
            return Err((
                Fault::Failed,
                format!("{name} declares no engine discovery"),
            ));
        };
        let failed = |why: String| (Fault::Failed, format!("discovery of {name} {why}"));
        let ready = self
            .lister
            .ready(&Command {
                suite: name,
                action: &suite.action,
                argv: &discovery.argv,
                timeout_secs: discovery.timeout_secs,
                env: &[(PROTOCOLS_VARIABLE, PROTOCOL.to_string())],
                captures,
            })
            .map_err(|why| failed(format!("could not start: {why}")))?;
        let exe = ready.exe.clone();
        let listed = self
            .lister
            .run(ready)
            .map_err(|why| failed(format!("could not start: {why}")))?;
        let output = &listed.output;
        self.keep(name, run, &output.stdout, &output.stderr);
        match output.ended {
            Some(Ended::Timeout) => {
                return Err(failed(format!(
                    "was killed after {}s, its time limit",
                    listed.limit_secs
                )));
            }
            Some(Ended::Interrupt | Ended::Cancel) => {
                return Err(failed("ended when the run was interrupted".to_owned()));
            }
            None => {}
        }
        match output.exit {
            Some(0) => {}
            Some(code) => {
                return Err(failed(format!("exited {code}{}", said(&output.stderr))));
            }
            None => return Err(failed("was ended by a signal".to_owned())),
        }
        if !output.truncated.is_empty() {
            return Err(failed(format!(
                "printed more than was read ({})",
                output.truncated.join("; ")
            )));
        }
        let stream = String::from_utf8_lossy(&output.stdout).into_owned();
        let listing = listing::read(suite, &stream)?;
        Ok((exe, stream, listing))
    }

    /// What is known of one suite once its discovery ran or its cached
    /// listing was found to be current. A suite no engine lists is what
    /// its static enumerator says. Where the tree is exactly a commit,
    /// the suite's cases are filed under it.
    pub(crate) fn discover(&self, suite: &Suite) -> Known {
        let known = self.discovered(suite);
        if let Some(commit) = &self.clean_head {
            self.cache.file_base(commit, &known.index);
        }
        known
    }

    fn discovered(&self, suite: &Suite) -> Known {
        let name = &suite.name;
        let Some(discovery) = &suite.engine_discovery else {
            return discovery::enumerated(self.statics, suite);
        };
        let Some(inputs_key) = discovery::inputs_key(self.statics, suite) else {
            return discovery::enumerated(self.statics, suite);
        };
        let mut notes = Vec::new();
        // What the command takes from the actions run before it: a
        // value that is not there leaves it without a command.
        let captures = match self
            .prerequisites
            .values(&prerequisites::named(self.world, suite))
        {
            Ok(captures) => captures,
            Err(why) => {
                return discovery::failed(
                    suite,
                    Fault::Failed,
                    format!("discovery of {name} could not start: {why}"),
                );
            }
        };
        // The program is found before anything is run: its content is
        // part of the key.
        let ready = self.lister.ready(&Command {
            suite: name,
            action: &suite.action,
            argv: &discovery.argv,
            timeout_secs: discovery.timeout_secs,
            env: &[],
            captures: &captures,
        });
        let (exe, digest) = match ready {
            Ok(ready) => {
                let exe = ready.exe.clone();
                self.lister.release(ready);
                let digest = discovery::program_digest(&exe);
                (exe, digest)
            }
            Err(why) => {
                return discovery::failed(
                    suite,
                    Fault::Failed,
                    format!("discovery of {name} could not start: {why}"),
                );
            }
        };
        let taken = discovery::taken(&self.world.root, &captures);
        let key = discovery::key(&inputs_key, &exe, &digest, &taken);
        if !self.verify {
            match self.cache.entry(name, &inputs_key) {
                Entry::Held(header, stream) if header.key == key => {
                    match listing::read(suite, &stream) {
                        Ok(listing) => {
                            let mut known = discovery::indexed(
                                self.statics,
                                suite,
                                &listing,
                                Source::Cache,
                                &key,
                            );
                            known.how = Some("cached");
                            return known;
                        }
                        Err(_) => {
                            self.cache.discard(name, &inputs_key);
                            notes.push(format!(
                                "the cached discovery of {name} did not read: it was discarded and the discovery run again"
                            ));
                        }
                    }
                }
                Entry::Corrupt => {
                    self.cache.discard(name, &inputs_key);
                    notes.push(format!(
                        "the cached discovery of {name} did not read: it was discarded and the discovery run again"
                    ));
                }
                Entry::Held(..) | Entry::Missing => {}
            }
        }
        let (stream, listing) = match self.listed(suite, &captures, 0) {
            Ok((_, stream, listing)) => (stream, listing),
            Err((fault, message)) => {
                let mut known = discovery::failed(suite, fault, message);
                known.notes = notes;
                return known;
            }
        };
        if self.verify {
            // The same inputs must give the same records: the one check
            // of an engine's determinism relmap can make.
            let again = match self.listed(suite, &captures, 1) {
                Ok((_, _, listing)) => listing,
                Err((fault, message)) => return discovery::failed(suite, fault, message),
            };
            if again != listing {
                let differing = differing(&listing, &again);
                return discovery::failed(
                    suite,
                    Fault::Disagreement,
                    format!(
                        "two runs of the discovery of {name} over the same tree gave different records: {differing}"
                    ),
                );
            }
        }
        let header = Header {
            suite: name.clone(),
            inputs_key,
            key: key.clone(),
            program: exe.to_string_lossy().into_owned(),
            program_blake3: digest,
            captures: taken,
        };
        if let Err(error) = self.cache.store(&header, &stream) {
            notes.push(format!(
                "the discovery of {name} could not be cached: {error}"
            ));
        }
        let mut known = discovery::indexed(self.statics, suite, &listing, Source::Engine, &key);
        known.how = Some("fresh");
        known.notes.splice(0..0, notes);
        known
    }
}

/// What tells two listings apart, in a line.
fn differing(first: &Listing, second: &Listing) -> String {
    let ids = |listing: &Listing| -> BTreeMap<String, String> {
        listing
            .cases
            .iter()
            .map(|case| (case.id.clone(), discovery::case_record(case).to_string()))
            .collect()
    };
    let (left, right) = (ids(first), ids(second));
    if let Some(id) = left.keys().find(|id| !right.contains_key(*id)) {
        return format!("{id} is listed by the first only");
    }
    if let Some(id) = right.keys().find(|id| !left.contains_key(*id)) {
        return format!("{id} is listed by the second only");
    }
    if let Some(id) = left.keys().find(|id| left.get(*id) != right.get(*id)) {
        return format!("{id} is described differently");
    }
    "what they say beside the cases differs".to_owned()
}

/// The flags of `relmap discover`.
#[derive(Clone, Debug, clap::Args)]
pub(crate) struct DiscoverFlags {
    /// The repository root holding map/ (default: the nearest directory
    /// at or above the current one that holds map/)
    #[arg(long, value_name = "DIR")]
    pub(crate) root: Option<PathBuf>,
    /// Run each discovery twice and report discovery-disagreement when
    /// the two list different records; nothing is read from the cache
    #[arg(long)]
    pub(crate) verify: bool,
    /// The lowest severity of a finding about the declared relations
    /// that fails the run (default: the map's fail-on, else any finding)
    #[arg(long, value_name = "SEVERITY")]
    pub(crate) fail_on: Option<SeverityArg>,
    /// Fetch nothing: a tool is used only where it is already had
    #[arg(long)]
    pub(crate) offline: bool,
    /// Run no tool recipe: a tool is used only where it is installed
    #[arg(long)]
    pub(crate) no_install: bool,
    /// What a discovery command inherits of the caller's environment
    #[arg(long, value_name = "MODE", default_value = "inherit")]
    pub(crate) env: EnvArg,
    /// Pass this variable of the caller's environment to every
    /// discovery command; repeatable, or comma-separated
    #[arg(long = "env-allow", value_name = "NAME", value_delimiter = ',')]
    pub(crate) env_allow: Vec<String>,
    /// Write one JSON record per suite and finding and a summary record
    /// to stdout
    #[arg(long)]
    pub(crate) json: bool,
    /// Keep the run's evidence tree under this directory instead of the
    /// user's state directory
    #[arg(long, value_name = "DIR", conflicts_with = "no_evidence")]
    pub(crate) evidence: Option<PathBuf>,
    /// Keep no evidence tree; the summary then says `evidence: none`
    #[arg(long)]
    pub(crate) no_evidence: bool,
}

fn error(code: &'static diagnostics::Code, message: &str, at: &str) -> String {
    diagnostics::render(diagnostics::Level::Error, code, message, at, None)
}

/// `relmap discover [NS.SUITE]…`: runs the engine discovery of the
/// named suites, or of every suite under the current directory, checks
/// what each lists, fills the cache, and says where the relations the
/// map declares differ from what the engines report. Exit 0 clean, 1 a
/// finding about a declared relation at the threshold, 2 a request or
/// a map that is refused, 3 a discovery that cannot vouch.
pub(crate) fn discover(flags: &DiscoverFlags, named: &[String]) -> Exit {
    let json = flags.json;
    let options = Options {
        offline: flags.offline,
        no_install: flags.no_install,
        env_mode: match flags.env {
            EnvArg::Inherit => EnvMode::Inherit,
            EnvArg::Clean => EnvMode::Clean,
        },
        env_allow: flags.env_allow.clone(),
        json,
        ..Options::default()
    };
    let world = match World::open(flags.root.clone(), json) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let tests = &world.mapped.tests;
    let unknown: Vec<&String> = named
        .iter()
        .filter(|name| !tests.suites.contains_key(*name))
        .collect();
    if !unknown.is_empty() {
        for name in unknown {
            eprintln!(
                "{}",
                error(
                    &diagnostics::SUITE_UNKNOWN,
                    &format!("no suite is named {name}"),
                    "the request"
                )
            );
        }
        super::refusal_record(json, Cause::Usage, Exit::Usage);
        return Exit::Usage;
    }
    let map_index = world.index();
    let suites: Vec<&Suite> = tests
        .suites
        .values()
        .filter(|suite| {
            if !named.is_empty() {
                return named.contains(&suite.name);
            }
            world.cwd == "."
                || test_model::Scope::of(&world.decls, &map_index, suite)
                    .touched(&map_index, &world.cwd)
        })
        .collect();
    // Owned files git does not keep are relmap's to write, before the
    // tree is recorded.
    crate::files::prepare(&world.mapped, &world.root);
    let before = guard::snapshot(&world.root);
    let head = clean_head(&world);
    let tree = if flags.no_evidence {
        None
    } else {
        let parent = flags
            .evidence
            .clone()
            .map(|dir| std::path::absolute(&dir).unwrap_or(dir))
            .or_else(|| evidence::default_parent(&options.env));
        match parent.map(|parent| (Evidence::create(&parent), parent)) {
            Some((Ok(tree), _)) => {
                tree.set(
                    "request",
                    json!({ "verb": "discover", "suites": named, "verify": flags.verify }),
                );
                tree.set("relmap", env!("CARGO_PKG_VERSION").into());
                tree.set("map_local", world.decls.map_local.clone().into());
                let _ = tree.begin();
                Some(tree)
            }
            Some((Err(error), parent)) => {
                eprintln!(
                    "relmap: the evidence tree cannot be made under {}: {error}; pass --evidence DIR or --no-evidence",
                    parent.display()
                );
                super::refusal_record(json, Cause::SpawnFailed, Exit::Withheld);
                return Exit::Withheld;
            }
            None => None,
        }
    };
    let statics = crate::tests::statics(&world.mapped, &world.root, &world.decls);
    let cache = Cache::of(&world.root, &options.env);
    let mut known: Vec<(&Suite, Known)> = Vec::new();
    if suites.iter().any(|suite| suite.engine_discovery.is_some()) {
        let store = match world.store(&options) {
            Ok(store) => store,
            Err(exit) => return exit,
        };
        let lister = match Lister::open(&world.decls, &store, &options, &world.root) {
            Ok(lister) => lister,
            Err(error) => {
                eprintln!("relmap: no scratch directory: {error}");
                super::refusal_record(json, Cause::SpawnFailed, Exit::Withheld);
                return Exit::Withheld;
            }
        };
        // What a discovery command takes from an action is there once
        // that action ran: before any listing, and after the tree was
        // recorded.
        let ran = prerequisites::run(&world, &options, &store, &suites);
        let runner = Runner {
            statics: &statics,
            cache: &cache,
            lister: &lister,
            evidence: tree.as_ref(),
            clean_head: head,
            verify: flags.verify,
            world: &world,
            prerequisites: &ran,
        };
        for suite in &suites {
            known.push((suite, runner.discover(suite)));
        }
    } else {
        for suite in &suites {
            let found = discovery::enumerated(&statics, suite);
            if let Some(commit) = &head {
                cache.file_base(commit, &found.index);
            }
            known.push((suite, found));
        }
    }

    // ---- what each suite came to -----------------------------------------
    let threshold = flags
        .fail_on
        .map(SeverityArg::severity)
        .or(world.decls.fail_on)
        .unwrap_or(Severity::Hint);
    let prefix = format!("{}/", world.root.display());
    let mut records: Vec<String> = Vec::new();
    let mut cause: Option<&'static str> = None;
    let mut failing = false;
    let (mut discovered, mut cached) = (0, 0);
    for (suite, found) in &known {
        let site = suite.site.strip_prefix(&prefix).unwrap_or(&suite.site);
        let index = &found.index;
        let source = index.source.map_or(
            if suite.is_opaque() {
                "opaque"
            } else {
                "not-discovered"
            },
            Source::as_str,
        );
        let discovery = match (found.how, &index.key) {
            (Some(how), Some(key)) => format!("  discovery: {how} key={key}"),
            _ => String::new(),
        };
        eprintln!(
            "suite {}  discovered {} ({source}){discovery}",
            suite.name,
            index.cases.len()
        );
        discovered += usize::from(index.discovered());
        cached += usize::from(found.how == Some("cached"));
        for problem in &index.problems {
            eprintln!("{}", error(problem.fault.code(), &problem.message, site));
            cause.get_or_insert(problem.fault.code().label());
        }
        for split in &found.split {
            eprintln!(
                "{}",
                error(&diagnostics::PARTITION_UNPLANNABLE, split, site)
            );
            cause.get_or_insert(diagnostics::PARTITION_UNPLANNABLE.label());
        }
        let mut findings = Vec::new();
        for drift in &found.drift {
            let level = drift.code.level();
            eprintln!(
                "{}",
                diagnostics::render(level, drift.code, &drift.message, site, None)
            );
            let severity = match level {
                diagnostics::Level::Error => Severity::Error,
                diagnostics::Level::Warning => Severity::Warn,
                _ => Severity::Info,
            };
            failing |= severity >= threshold;
            findings.push(json!({
                "type": "finding",
                "suite": suite.name,
                "rule": drift.code.label(),
                "code": drift.code.code(),
                "severity": severity.as_str(),
                "message": drift.message,
                "path": site,
            }));
        }
        for note in &found.notes {
            eprintln!("note: {note}");
        }
        let (engine, version) = match &index.engine {
            Some((engine, version)) => (Some(engine), Some(version)),
            None => (None, None),
        };
        records.push(
            json!({
                "type": "suite",
                "suite": suite.name,
                "action": suite.action,
                "discovery": {
                    "mode": suite.discovery(),
                    "source": index.source.map(Source::as_str),
                    "how": found.how,
                    "key": index.key,
                    "engine": engine,
                    "engine_version": version,
                    "deps": index.knowledge.as_str(),
                },
                "counts": {
                    "discovered": index.cases.len(),
                    "unresolved": index.unresolved().len(),
                    "problems": index.problems.len(),
                },
                "notes": found.notes,
            })
            .to_string(),
        );
        records.extend(findings.iter().map(ToString::to_string));
    }
    // A discovery lists; one that also writes to the tree is not one
    // whose listing can be trusted.
    if let Some(before) = &before
        && let Some(record) = guard::verdict(&world.root, before)
    {
        let detail = record.detail.clone().unwrap_or_default();
        eprintln!(
            "{}",
            error(&diagnostics::TREE_MODIFIED, &detail, "the work tree")
        );
        cause = Some(Cause::TreeModified.as_str());
        records.push(record.to_json());
    }
    let exit = if cause.is_some() {
        Exit::Withheld
    } else if failing {
        Exit::Findings
    } else {
        Exit::Clean
    };
    let summary = json!({
        "type": "summary",
        "verb": "discover",
        "suites": known.len(),
        "discovered": discovered,
        "cached": cached,
        "state": if cause.is_some() { "withheld" } else { "complete" },
        "cause": cause,
        "exit": exit.code(),
        "map_local": world.decls.map_local,
        "run_id": tree.as_ref().map(Evidence::id),
        "evidence": tree
            .as_ref()
            .map_or("none".to_owned(), |tree| tree.root().to_string_lossy().into_owned()),
    })
    .to_string();
    if json {
        for record in &records {
            println!("{record}");
        }
        println!("{summary}");
    }
    if let Some(tree) = &tree {
        for record in &records {
            tree.journal(record);
        }
        tree.journal(&summary);
        let _ = tree.finish(&summary);
    }
    eprintln!(
        "discover: suites={} discovered={discovered} cached={cached}{}",
        known.len(),
        cause.map_or(String::new(), |cause| format!(" cause={cause}"))
    );
    exit
}
