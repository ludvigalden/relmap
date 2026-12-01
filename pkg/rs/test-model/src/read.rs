//! From the declarations as read to the test layer's plain structs.
//! The reading is total: a declaration the schema admits and the layer
//! cannot use is read as far as it goes and reported as a [`Shape`].

use map_kdl::types as read;
use map_model::Site;
use regex::Regex;
use run_model::{Declarations, namespace_of};

use crate::model::{
    Check, Claim, DepRule, EngineDiscovery, Enumerator, Exclusion, FileId, Label, LockScope,
    Provider, ProviderKind, Relate, Select, Share, Suite, Tests, Unit, Untested, Whole, parse_size,
};

/// Which declaration a shape problem is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeOf {
    Suite,
    Provider,
    /// An engine discovery that names no input.
    DiscoverInputs,
    /// An engine discovery whose command names a placeholder relmap
    /// does not fill.
    DiscoverPlaceholder,
    /// A `claim exclusive` given a key or a scope, or written twice on
    /// one declaration.
    Exclusive,
}

/// A declaration the schema admits and the test layer cannot use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub of: ShapeOf,
    pub site: Site,
    pub message: String,
}

/// A site as diagnostics show it: `path[:line:column]`.
pub(crate) fn shown_site(site: &Site) -> String {
    match site.position() {
        Some((line, column)) => format!("{}:{line}:{column}", site.path()),
        None => site.path().to_owned(),
    }
}

/// A provider as a declaration in `namespace` names it: `NS.NAME` as
/// written, or `NAME` within the namespace.
pub(crate) fn provider_ref(namespace: &str, written: &str) -> String {
    if written.contains('.') {
        written.to_owned()
    } else {
        format!("{namespace}.{written}")
    }
}

/// The placeholders an argument names.
fn placeholders(argument: &str) -> Vec<String> {
    run_model::expand::tokenize(argument)
        .into_iter()
        .filter_map(|token| match token {
            run_model::expand::Token::Name(name) => Some(name),
            _ => None,
        })
        .collect()
}

fn duration_secs(text: &str) -> Option<u64> {
    diagnostics::time::duration_secs(text)
}

struct Reader<'a> {
    declared: &'a Declarations,
    shapes: Vec<Shape>,
}

impl Reader<'_> {
    fn shape(&mut self, of: ShapeOf, site: &Site, message: String) {
        self.shapes.push(Shape {
            of,
            site: site.clone(),
            message,
        });
    }

    fn claims(
        &mut self,
        of: ShapeOf,
        what: &str,
        site: &Site,
        claims: &[read::ResourceClaim],
    ) -> Vec<Claim> {
        let mut out = Vec::new();
        let mut exclusive = false;
        for claim in claims {
            let value = claim.value.as_deref().unwrap_or_default();
            match claim.kind {
                read::ClaimKind::Exclusive => {
                    // It holds the run and nothing else: a key would make
                    // it a lock, a scope would reach other runs, which
                    // only a lock keeps out.
                    let refused = if claim.value.is_some() {
                        Some(format!(
                            "{what} claims exclusive \"{value}\"; an exclusive claim takes no key: \
                             it holds every other task of the run, and a key is a lock's"
                        ))
                    } else if claim.scope.is_some() {
                        Some(format!(
                            "{what} claims exclusive with a scope; it holds the tasks of its own \
                             run, and only a lock keeps out other runs"
                        ))
                    } else if claim.count.is_some() {
                        Some(format!(
                            "{what} claims exclusive with a count; it holds every other task of \
                             the run, and only a run lock is counted"
                        ))
                    } else if exclusive {
                        Some(format!("{what} claims exclusive twice"))
                    } else {
                        None
                    };
                    match refused {
                        Some(message) => self.shape(ShapeOf::Exclusive, site, message),
                        None => {
                            exclusive = true;
                            out.push(Claim::Exclusive);
                        }
                    }
                }
                read::ClaimKind::Memory => {
                    let advisory = match claim.mode.as_deref() {
                        None => false,
                        Some("advisory") => true,
                        Some(other) => {
                            self.shape(
                                of,
                                site,
                                format!(
                                    "{what} claims memory \"{value}\" {other}; the only word after the size is advisory"
                                ),
                            );
                            false
                        }
                    };
                    if claim.scope.is_some() {
                        self.shape(
                            of,
                            site,
                            format!("{what} gives a memory claim a scope; only a lock has one"),
                        );
                    }
                    if claim.count.is_some() {
                        self.shape(
                            of,
                            site,
                            format!("{what} gives a memory claim a count; only a run lock has one"),
                        );
                    }
                    match parse_size(value) {
                        Some(bytes) => out.push(Claim::Memory { bytes, advisory }),
                        None if claim.value.is_none() => self.shape(
                            of,
                            site,
                            format!("{what} claims memory without a size; write it as 512MiB or 2GiB"),
                        ),
                        None => self.shape(
                            of,
                            site,
                            format!(
                                "{what} claims memory \"{value}\", which is no size; write it as 512MiB or 2GiB"
                            ),
                        ),
                    }
                }
                read::ClaimKind::Lock => {
                    if claim.mode.is_some() {
                        self.shape(
                            of,
                            site,
                            format!(
                                "{what} claims lock \"{value}\" with a second argument; a lock takes its key and scope="
                            ),
                        );
                    }
                    if value.is_empty()
                        || value
                            .chars()
                            .any(|ch| ch == '/' || ch.is_control() || ch.is_whitespace())
                    {
                        self.shape(
                            of,
                            site,
                            format!(
                                "{what} claims lock \"{value}\"; a key is one word without `/`"
                            ),
                        );
                        continue;
                    }
                    let scope = match claim.scope {
                        Some(read::LockScope::Run) => LockScope::Run,
                        Some(read::LockScope::Checkout) => LockScope::Checkout,
                        Some(read::LockScope::Host) => LockScope::Host,
                        None => {
                            self.shape(
                                of,
                                site,
                                format!(
                                    "{what} claims lock \"{value}\" without scope=run|checkout|host"
                                ),
                            );
                            continue;
                        }
                    };
                    let count = match claim.count {
                        None => None,
                        Some(count) if scope != LockScope::Run => {
                            self.shape(
                                of,
                                site,
                                format!(
                                    "{what} claims lock \"{value}\" scope={} count={count}; only a \
                                     lock of scope=run is counted, since another run holds a lock \
                                     whole",
                                    scope.as_str()
                                ),
                            );
                            continue;
                        }
                        Some(count) => match u32::try_from(count) {
                            Ok(count) if count >= 1 => Some(count),
                            _ => {
                                self.shape(
                                    of,
                                    site,
                                    format!(
                                        "{what} claims lock \"{value}\" count={count}; a count is \
                                         how many tasks hold the lock at once, 1 or more"
                                    ),
                                );
                                continue;
                            }
                        },
                    };
                    out.push(Claim::Lock {
                        key: value.to_owned(),
                        scope,
                        count,
                    });
                }
            }
        }
        out
    }

    /// The enumerator and the engine discovery of a suite's `discover`
    /// nodes.
    fn discovers(
        &mut self,
        name: &str,
        site: &Site,
        action: &str,
        discovers: &[read::Discover],
    ) -> (Option<Enumerator>, Option<EngineDiscovery>) {
        let mut enumerator = None;
        let mut engine = None;
        let (mut statics, mut engines) = (0, 0);
        for discover in discovers {
            match discover.mode {
                read::DiscoverMode::Static => {
                    statics += 1;
                    if statics > 1 {
                        self.shape(
                            ShapeOf::Suite,
                            site,
                            format!(
                                "{name} declares two static enumerators; a suite has at most one"
                            ),
                        );
                        continue;
                    }
                    enumerator = self.enumerator(name, site, discover);
                }
                read::DiscoverMode::Engine => {
                    engines += 1;
                    if engines > 1 {
                        self.shape(
                            ShapeOf::Suite,
                            site,
                            format!(
                                "{name} declares two engine discoveries; a suite has at most one"
                            ),
                        );
                        continue;
                    }
                    engine = self.engine(name, site, action, discover);
                }
            }
        }
        (enumerator, engine)
    }

    fn enumerator(
        &mut self,
        name: &str,
        site: &Site,
        discover: &read::Discover,
    ) -> Option<Enumerator> {
        let bad = |reader: &mut Self, reason: String| {
            reader.shape(
                ShapeOf::Suite,
                site,
                format!("discover static of {name}: {reason}"),
            );
        };
        let Some(kind) = discover.enumerator else {
            bad(
                self,
                "it names no enumerator; write dirs, files, lines or markers".to_owned(),
            );
            return None;
        };
        let word = kind.member();
        if discover.run.is_some() || !discover.inputs.is_empty() || discover.timeout.is_some() {
            bad(
                self,
                format!("{word} takes no run, inputs or timeout; those belong to discover engine"),
            );
        }
        let stray = |held: bool, what: &str, owner: &str| {
            held.then(|| format!("{word} takes no {what}; it belongs to {owner}"))
        };
        let dirs = kind == read::Enumerator::Dirs;
        let files = kind == read::Enumerator::Files;
        let lines = kind == read::Enumerator::Lines;
        let markers = kind == read::Enumerator::Markers;
        let strays = [
            stray(
                !dirs && (discover.marker.is_some() || discover.depth.is_some()),
                "marker or depth",
                "dirs",
            ),
            stray(!files && !discover.except.is_empty(), "except", "files"),
            stray(!files && discover.id.is_some(), "id", "files"),
            stray(
                !lines && (discover.case.is_some() || !discover.deps.is_empty()),
                "case or dep",
                "lines",
            ),
            stray(!markers && discover.key.is_some(), "key", "markers"),
            stray(dirs && !discover.patterns.is_empty(), "pattern", "files"),
        ];
        let mut sound = true;
        for reason in strays.into_iter().flatten() {
            bad(self, reason);
            sound = false;
        }
        match kind {
            read::Enumerator::Dirs => {
                if discover
                    .marker
                    .as_ref()
                    .is_some_and(|marker| marker.is_empty() || marker.contains('/'))
                {
                    bad(self, "marker is one file name, without `/`".to_owned());
                    sound = false;
                }
                sound.then(|| Enumerator::Dirs {
                    marker: discover.marker.clone(),
                    depth: discover.depth.map(|depth| depth as u32),
                })
            }
            read::Enumerator::Files => {
                if discover.patterns.is_empty() {
                    bad(self, "files takes at least one pattern".to_owned());
                    sound = false;
                }
                sound.then(|| Enumerator::Files {
                    patterns: discover.patterns.clone(),
                    except: discover.except.clone(),
                    id: match discover.id {
                        Some(read::FileId::Stem) => FileId::Stem,
                        Some(read::FileId::Path) | None => FileId::Path,
                    },
                })
            }
            read::Enumerator::Lines => {
                if discover.patterns.len() != 1 {
                    bad(
                        self,
                        "lines takes exactly one file, from the repository root".to_owned(),
                    );
                    sound = false;
                }
                let case = match &discover.case {
                    Some(case) => {
                        match Regex::new(case.as_str()) {
                            Ok(regex) if regex.capture_names().flatten().any(|n| n == "id") => {}
                            Ok(_) => {
                                bad(
                                    self,
                                    format!(
                                        "case \"{}\" captures no group `id`, the case it opens",
                                        case.as_str()
                                    ),
                                );
                                sound = false;
                            }
                            Err(error) => {
                                bad(
                                    self,
                                    format!("case \"{}\" is no expression: {error}", case.as_str()),
                                );
                                sound = false;
                            }
                        }
                        case.as_str().to_owned()
                    }
                    None => {
                        bad(
                            self,
                            "lines needs a case expression capturing the group `id`".to_owned(),
                        );
                        sound = false;
                        String::new()
                    }
                };
                let mut deps = Vec::new();
                for dep in &discover.deps {
                    match Regex::new(dep.pattern.as_str()) {
                        Ok(regex) if regex.capture_names().flatten().any(|n| n == "path") => {}
                        Ok(_) => {
                            bad(
                                self,
                                format!(
                                    "dep \"{}\" captures no group `path`, the file the case uses",
                                    dep.pattern.as_str()
                                ),
                            );
                            sound = false;
                        }
                        Err(error) => {
                            bad(
                                self,
                                format!(
                                    "dep \"{}\" is no expression: {error}",
                                    dep.pattern.as_str()
                                ),
                            );
                            sound = false;
                        }
                    }
                    deps.push(DepRule {
                        pattern: dep.pattern.as_str().to_owned(),
                        prefix: dep.prefix.clone().unwrap_or_default(),
                    });
                }
                sound.then(|| Enumerator::Lines {
                    file: discover.patterns.first().cloned().unwrap_or_default(),
                    case,
                    deps,
                })
            }
            read::Enumerator::Markers => {
                if discover.patterns.is_empty() {
                    bad(self, "markers takes at least one pattern".to_owned());
                    sound = false;
                }
                let key = discover.key.clone().unwrap_or_default();
                if key.is_empty() {
                    bad(
                        self,
                        "markers needs key=, the top-level key whose scalar names the case"
                            .to_owned(),
                    );
                    sound = false;
                }
                sound.then(|| Enumerator::Markers {
                    patterns: discover.patterns.clone(),
                    key,
                })
            }
        }
    }

    fn engine(
        &mut self,
        name: &str,
        site: &Site,
        action: &str,
        discover: &read::Discover,
    ) -> Option<EngineDiscovery> {
        let mut sound = true;
        if discover.enumerator.is_some()
            || !discover.patterns.is_empty()
            || discover.marker.is_some()
            || discover.depth.is_some()
            || discover.key.is_some()
            || !discover.except.is_empty()
            || discover.case.is_some()
            || !discover.deps.is_empty()
        {
            self.shape(
                ShapeOf::Suite,
                site,
                format!(
                    "discover engine of {name} takes a block with run, inputs and timeout, and nothing else"
                ),
            );
            sound = false;
        }
        let argv = match &discover.run {
            Some(run) => std::iter::once(run.program.as_str().to_owned())
                .chain(run.args.iter().map(|arg| arg.as_str().to_owned()))
                .collect(),
            None => {
                self.shape(
                    ShapeOf::Suite,
                    site,
                    format!("discover engine of {name} declares no run, the command that lists the cases"),
                );
                sound = false;
                Vec::new()
            }
        };
        // A capture is there to take only from an action that runs
        // before the listing: one the suite's action needs.
        let needs = self
            .declared
            .action(action)
            .map(|effective| effective.needs)
            .unwrap_or_default();
        for placeholder in argv.iter().flat_map(|arg| placeholders(arg)) {
            if crate::listing::PLACEHOLDERS.contains(&placeholder.as_str())
                || crate::listing::captured(&placeholder, action, &needs).is_some()
            {
                continue;
            }
            let why = match placeholder.strip_prefix("capture.") {
                Some(rest) if !rest.contains('.') => {
                    ", which names no key; a capture is {capture.ACTION.KEY}".to_owned()
                }
                Some(_) => format!(
                    ", which names no action {action} needs; a discovery command takes a capture only of an action its suite's action needs"
                ),
                None => format!(
                    "; its command takes {{repo}}, {{relmap}}, {{scratch}} and {{capture.ACTION.KEY}} of an action {action} needs"
                ),
            };
            self.shape(
                ShapeOf::DiscoverPlaceholder,
                site,
                format!("discover engine of {name} names {{{placeholder}}}{why}"),
            );
            sound = false;
        }
        if discover.inputs.is_empty() {
            self.shape(
                ShapeOf::DiscoverInputs,
                site,
                format!(
                    "discover engine of {name} names no inputs; they are the files its listing is a function of"
                ),
            );
            sound = false;
        }
        sound.then(|| EngineDiscovery {
            argv,
            inputs: discover.inputs.clone(),
            timeout_secs: discover
                .timeout
                .as_ref()
                .and_then(|timeout| duration_secs(timeout.as_str())),
        })
    }

    fn suite(&mut self, name: &str, suite: &read::Suite, site: &Site) -> Suite {
        let namespace = namespace_of(name);
        let refs = |written: &[read::ProviderName]| -> Vec<String> {
            written
                .iter()
                .map(|provider| provider_ref(namespace, provider.as_str()))
                .collect()
        };
        let (enumerator, engine_discovery) =
            self.discovers(name, site, suite.action.as_str(), &suite.discovers);
        if !suite.discovers.is_empty() && suite.roots.is_empty() {
            self.shape(
                ShapeOf::Suite,
                site,
                format!("{name} discovers cases and names no root; a root is where its case definitions live"),
            );
        }
        let select = match &suite.select {
            Some(select) => {
                let unit = match select.unit {
                    read::SelectUnit::Case => Unit::Case,
                    read::SelectUnit::Group => Unit::Group,
                    read::SelectUnit::Suite => Unit::Suite,
                };
                if unit == Unit::Suite && select.max.is_some() {
                    self.shape(
                        ShapeOf::Suite,
                        site,
                        format!(
                            "select suite of {name} takes no max: the engine is handed nothing"
                        ),
                    );
                }
                Select {
                    unit,
                    max: select.max.map(|max| max as usize),
                }
            }
            None => Select::default(),
        };
        if select.unit != Unit::Suite && suite.discovers.is_empty() {
            self.shape(
                ShapeOf::Suite,
                site,
                format!(
                    "{name} selects by {} and discovers nothing; without discovery its cases are unknown and it runs only whole",
                    select.unit.as_str()
                ),
            );
        }
        if suite.checks.is_some() && suite.protocol.is_none() {
            self.shape(
                ShapeOf::Suite,
                site,
                format!("{name} says checks required without protocol 1; a parser's records carry no checks"),
            );
        }
        for label in &suite.labels {
            if suite
                .labels
                .iter()
                .filter(|other| other.name == label.name)
                .count()
                > 1
            {
                self.shape(
                    ShapeOf::Suite,
                    site,
                    format!("{name} declares label {} more than once", label.name),
                );
                break;
            }
        }
        Suite {
            name: name.to_owned(),
            action: suite.action.as_str().to_owned(),
            about: suite.about.as_ref().map(|about| about.as_str().to_owned()),
            site: shown_site(site),
            roots: suite
                .roots
                .iter()
                .map(|root| root.as_str().to_owned())
                .collect(),
            enumerator,
            engine_discovery,
            select,
            protocol: suite.protocol.map(|protocol| protocol as u32),
            exercises: suite.exercises.clone(),
            uses: suite.uses.clone(),
            requires: refs(&suite.requires),
            tags: suite
                .tags
                .iter()
                .map(|tag| tag.as_str().to_owned())
                .collect(),
            engine: suite.engine.clone(),
            complete: suite.complete.clone(),
            relates: suite
                .relates
                .iter()
                .map(|relate| Relate {
                    cases: relate.cases.clone(),
                    exercises: relate.exercises.clone(),
                    uses: relate.uses.clone(),
                    binds: relate.binds.clone(),
                    requires: refs(&relate.requires),
                    tags: relate
                        .tags
                        .iter()
                        .map(|tag| tag.as_str().to_owned())
                        .collect(),
                })
                .collect(),
            labels: suite
                .labels
                .iter()
                .map(|label| Label {
                    name: label.name.as_str().to_owned(),
                    reason: label.reason.as_str().to_owned(),
                    cases: label.cases.clone(),
                    requires: refs(&label.requires),
                    solo: label.solo.is_some(),
                })
                .collect(),
            excludes: suite
                .excludes
                .iter()
                .map(|exclude| Exclusion {
                    reason: exclude.reason.as_str().to_owned(),
                    cases: exclude.cases.clone(),
                })
                .collect(),
            whole: match suite.whole {
                Some(read::WholePolicy::Allow) => Whole::Allow,
                _ => Whole::Deny,
            },
            checks_required: suite.checks.is_some(),
            claims: self.claims(ShapeOf::Suite, name, site, &suite.claims),
        }
    }

    fn check(
        &mut self,
        name: &str,
        what: &str,
        site: &Site,
        command: &read::ProviderCommand,
    ) -> Check {
        let argv: Vec<String> = std::iter::once(command.program.as_str().to_owned())
            .chain(command.args.iter().map(|arg| arg.as_str().to_owned()))
            .collect();
        if argv.iter().any(|arg| arg.contains('{')) {
            self.shape(
                ShapeOf::Provider,
                site,
                format!("the {what} of {name} uses a placeholder; it is run as written, from the repository root"),
            );
        }
        Check {
            argv,
            ok: if command.ok.is_empty() {
                vec![0]
            } else {
                command.ok.iter().map(|code| *code as i32).collect()
            },
        }
    }

    fn provider(&mut self, name: &str, provider: &read::TestProvider, site: &Site) -> Provider {
        let namespace = namespace_of(name);
        let kind = match provider.kind {
            read::ProviderKind::Capability => ProviderKind::Capability,
            read::ProviderKind::Environment => ProviderKind::Environment,
        };
        if kind == ProviderKind::Capability {
            if !provider.states.is_empty() {
                self.shape(
                    ShapeOf::Provider,
                    site,
                    format!("{name} is a capability and declares a state; only an environment holds state"),
                );
            }
            if provider.clean.is_some() {
                self.shape(
                    ShapeOf::Provider,
                    site,
                    format!("{name} is a capability and declares clean; only an environment leaves residue"),
                );
            }
        }
        let mut states: Vec<(String, Share)> = Vec::new();
        for state in &provider.states {
            if states.iter().any(|(held, _)| held == state.name.as_str()) {
                self.shape(
                    ShapeOf::Provider,
                    site,
                    format!("{name} declares state {} more than once", state.name),
                );
                continue;
            }
            states.push((
                state.name.as_str().to_owned(),
                match state.share {
                    read::ShareMode::Any => Share::Any,
                    read::ShareMode::Same => Share::Same,
                    read::ShareMode::Solo => Share::Solo,
                },
            ));
        }
        let mut platforms: Vec<String> = provider
            .platforms
            .iter()
            .map(|platform| platform.member().to_owned())
            .collect();
        platforms.sort();
        platforms.dedup();
        Provider {
            name: name.to_owned(),
            kind,
            about: provider
                .about
                .as_ref()
                .map(|about| about.as_str().to_owned()),
            site: shown_site(site),
            needs: provider
                .needs
                .iter()
                .map(|need| provider_ref(namespace, need.as_str()))
                .collect(),
            inputs: provider.inputs.clone(),
            platforms,
            probe: provider
                .probe
                .as_ref()
                .map(|probe| self.check(name, "probe", site, probe)),
            precondition: provider
                .precondition
                .as_ref()
                .map(|check| self.check(name, "precondition", site, &check.run)),
            clean: provider
                .clean
                .as_ref()
                .map(|check| self.check(name, "clean check", site, &check.run)),
            claims: self.claims(ShapeOf::Provider, name, site, &provider.claims),
            states,
        }
    }
}

/// The test layer of the declarations, with every declaration it cannot
/// use as written.
pub fn read(declared: &Declarations) -> (Tests, Vec<Shape>) {
    let mut reader = Reader {
        declared,
        shapes: Vec::new(),
    };
    let mut tests = Tests::default();
    for (name, _, suite) in declared.suites() {
        let read = reader.suite(name, &suite.value, &suite.site);
        tests.suites.insert(name.to_owned(), read);
    }
    for (name, _, provider) in declared.providers() {
        let read = reader.provider(name, &provider.value, &provider.site);
        tests.providers.insert(name.to_owned(), read);
    }
    for (_, untested) in declared.untested() {
        let value = &untested.value;
        tests.untested.push(Untested {
            reason: value.reason.as_str().to_owned(),
            paths: value
                .paths
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            globs: value.globs.clone(),
            site: shown_site(&untested.site),
        });
    }
    (tests, reader.shapes)
}
