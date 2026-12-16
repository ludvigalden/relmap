//! From the declarations as read to the engine's plain structs: actions
//! with their `configure` laid over, parsers, tools, gates, fix orders,
//! and the repository's `env` and `fail-on`.

use map_kdl::types as read;

use crate::declared::{Declarations, EffectiveAction, EffectiveTool, Layer, State};
use crate::model::{
    Action, ActionKind, ArgsGroup, Attach, Capture, Choose, Claim, ClaimBase, ClaimForm, ClaimThen,
    Concern, Cond, ConfigKey, Constants, Decls, DeployForms, EnvJoin, EnvSet, Field, FieldMatch,
    FieldSpec, Form, Format, Framing, Gate, Group, JsonTotal, LineRule, LineSection, LineTest, On,
    OptionDecl, OutcomeClass, OutcomeRule, ParseUse, Parser, Prefer, Require, ResolvedAction,
    Selector, Severity, Signal, SignalSource, Stream, SwitchTest, TestSpec, TestStatus, Tool,
    ValueTest, Var, VarRead, Where, WorkDir,
};
use crate::secret;

/// The declarations in effect for a map, with every class `catalog`
/// declares named wherever a class it inherits is.
pub fn decls(declared: &Declarations, catalog: &map_model::Catalog) -> Decls {
    let mut out = Decls::default();
    for (name, _) in declared.actions() {
        let (Some(effective), Some(state)) = (declared.action(name), declared.state(name)) else {
            continue;
        };
        out.actions.insert(
            name.to_owned(),
            ResolvedAction {
                action: action(&effective, state, &site(declared, name)),
                enabled: state == State::On,
                disabled: state == State::Disabled,
            },
        );
    }
    for (name, declared) in declared.parsers() {
        out.parsers
            .insert(name.to_owned(), parser(name, &declared.value));
    }
    for (name, _) in declared.tools() {
        if let Some(effective) = declared.tool(name) {
            out.tools.insert(name.to_owned(), tool(&effective));
        }
    }
    for gate in declared.gates() {
        let gate = &gate.value;
        out.gates.push(Gate {
            library: gate.namespace.as_str().to_owned(),
            kind: kind(gate.kind),
            blocks: gate.blocks.iter().copied().map(kind).collect(),
            level: severity(gate.level),
            speculative: gate.speculative,
        });
    }
    for order in declared.fix_orders() {
        let order = &order.value;
        out.fix_orders.insert(
            order.namespace.as_str().to_owned(),
            order.kinds.iter().copied().map(kind).collect(),
        );
    }
    for (name, value) in declared.env() {
        out.env.retain(|(known, _)| known != name);
        out.env.push((name.to_owned(), value.to_owned()));
    }
    out.fail_on = declared.fail_on().last().map(|level| severity(level.value));
    for choose in declared.chooses() {
        let value = &choose.value;
        let none = value.actions.iter().any(|action| action == "none");
        out.chooses.push(Choose {
            concern: value.concern.as_str().to_owned(),
            actions: if none {
                Vec::new()
            } else {
                value.actions.clone()
            },
            classes: value
                .classes
                .iter()
                .map(|class| class.written().to_owned())
                .collect(),
            local: map_model::is_local(choose.site.path()),
            site: shown_site(&choose.site),
        });
    }
    for prefer in declared.prefers() {
        let value = &prefer.value;
        out.prefers.push(Prefer {
            concern: value.concern.as_str().to_owned(),
            actions: value
                .actions
                .iter()
                .map(|action| action.as_str().to_owned())
                .collect(),
            classes: value
                .classes
                .iter()
                .map(|class| class.written().to_owned())
                .collect(),
            signals: value.signals.iter().filter_map(signal).collect(),
        });
    }
    for source in declared.signal_sources() {
        let value = &source.value;
        out.signal_sources.push(SignalSource {
            script: value.kind == read::SignalSourceKind::Script,
            format: match value.method {
                read::SourceMethod::Json => "json",
                read::SourceMethod::Toml => "toml",
                read::SourceMethod::Yaml => "yaml",
            }
            .to_owned(),
            file: value.file.clone(),
            pointers: value.pointers.clone(),
        });
    }

    for (name, _, suite) in declared.suites() {
        out.suite_actions
            .entry(suite.value.action.as_str().to_owned())
            .or_insert_with(|| name.to_owned());
    }
    out.secrets = secrets(declared);
    out.work_resolver = declared.work().and_then(|work| {
        let resolve = work.value.resolve.as_ref()?;
        Some(crate::work::Resolver {
            tool: resolve.tool.written().to_owned(),
            args: resolve
                .args
                .iter()
                .map(|arg| arg.as_str().to_owned())
                .collect(),
            site: shown_site(&work.site),
        })
    });
    out.secret_files = declared
        .ignore_set(crate::work::SECRET_SET)
        .map(|set| {
            set.value
                .ignores
                .iter()
                .flat_map(|ignore| ignore.patterns.iter())
                .map(|pattern| pattern.trim().to_owned())
                .filter(|pattern| !pattern.is_empty())
                .collect()
        })
        .unwrap_or_default();
    out.no_committed_tests = crate::committed::holds_none(declared);
    inherit(&mut out, catalog);
    out
}

/// Names each class that inherits a class wherever a declaration names
/// that class: an action's selection, claims and covers, the classes of
/// `choose` and `prefer`, and a work block's `test-names class=`.
fn inherit(decls: &mut Decls, catalog: &map_model::Catalog) {
    let heirs: Vec<(&str, Vec<&str>)> = catalog
        .class_names()
        .map(|class| (class, catalog.class_lineage(class).split_off(1)))
        .filter(|(_, inherited)| !inherited.is_empty())
        .collect();
    if heirs.is_empty() {
        return;
    }
    let heirs_of = |named: &str| -> Vec<&str> {
        heirs
            .iter()
            .filter(|(_, inherited)| inherited.contains(&named))
            .map(|(class, _)| *class)
            .collect()
    };
    let widen = |classes: &mut Vec<String>| {
        let added: Vec<String> = heirs
            .iter()
            .filter(|(class, inherited)| {
                !classes.iter().any(|named| named == class)
                    && inherited
                        .iter()
                        .any(|one| classes.iter().any(|named| named == one))
            })
            .map(|(class, _)| (*class).to_owned())
            .collect();
        classes.extend(added);
    };
    for resolved in decls.actions.values_mut() {
        let action = &mut resolved.action;
        widen(&mut action.select.classes);
        widen(&mut action.covers);
        for claim in &mut action.claims {
            widen(&mut claim.classes);
        }
        if let Some(work) = &mut action.work {
            let mut names = Vec::with_capacity(work.test_names.len());
            for written in &work.test_names {
                names.push(written.clone());
                for heir in written.class.as_deref().map(heirs_of).unwrap_or_default() {
                    let named = work.test_names.iter().any(|one| {
                        one.pattern == written.pattern && one.class.as_deref() == Some(heir)
                    });
                    if !named {
                        names.push(crate::work::TestNames {
                            pattern: written.pattern.clone(),
                            class: Some(heir.to_owned()),
                        });
                    }
                }
            }
            work.test_names = names;
        }
    }
    for choose in &mut decls.chooses {
        widen(&mut choose.classes);
    }
    for prefer in &mut decls.prefers {
        widen(&mut prefer.classes);
    }
}

/// The credential declarations: every source, each name's sources (a
/// binding under `map.local/` replaces the map's), and the withheld
/// patterns.
fn secrets(declared: &Declarations) -> secret::Secrets {
    let mut out = secret::Secrets::default();
    for (name, source) in declared.secret_sources() {
        out.sources
            .insert(name.to_owned(), secret_source(name, &source.value));
    }
    let mut layers: std::collections::BTreeMap<String, Layer> = Default::default();
    for (layer, binding) in declared.bindings() {
        let binding = &binding.value;
        let name = binding.name.as_str().to_owned();
        if layers.get(&name).is_some_and(|held| *held > layer) {
            continue;
        }
        layers.insert(name.clone(), layer);
        let own = binding.namespace.as_str();
        let froms = binding
            .sources
            .iter()
            .map(|from| match from {
                read::SecretFrom::From(source) => {
                    let named = source.source.as_str();
                    if named == "env" {
                        secret::From::Env
                    } else if named == "helper" {
                        // vet refuses a helper without a program.
                        let mut argv: Vec<String> = source.value.iter().cloned().collect();
                        argv.extend(source.helper_args.iter().cloned());
                        secret::From::Helper(argv)
                    } else {
                        let reference = source_ref(own, named);
                        let mut args: Vec<(String, String)> = source
                            .args
                            .iter()
                            .map(|(arg, value)| (arg.as_str().to_owned(), value.value.clone()))
                            .collect();
                        // A value written right after the source's name is
                        // its positional arg; vet refuses one a source does
                        // not name, and one given as an arg too.
                        if let (Some(value), Some(arg)) = (
                            &source.value,
                            declared
                                .secret_source(&reference)
                                .and_then(|declared| declared.value.positional.as_ref()),
                        ) {
                            args.push((arg.as_str().to_owned(), value.clone()));
                            args.sort();
                        }
                        secret::From::Source {
                            source: reference,
                            args,
                        }
                    }
                }
                read::SecretFrom::Dotenv(dotenv) => secret::From::Dotenv(dotenv.path.clone()),
            })
            .collect();
        out.bindings.insert(name, froms);
    }
    // The map's own budget; a library declares none.
    out.budget = declared
        .secret_budgets()
        .map(|budget| u64::try_from(budget.value.commands).unwrap_or(0))
        .min();
    for withhold in declared.withholds() {
        for pattern in &withhold.value.patterns {
            let pattern = pattern.as_str().to_owned();
            if !out.withhold.contains(&pattern) {
                out.withhold.push(pattern);
            }
        }
    }
    out
}

/// The source a binding of the repository `own` names: as written
/// when it is `NS.NAME`, the repository's own otherwise.
pub fn source_ref(own: &str, named: &str) -> String {
    if named.contains('.') {
        named.to_owned()
    } else {
        format!("{own}.{named}")
    }
}

fn secret_source(name: &str, declared: &read::SecretSource) -> secret::SecretSource {
    let mut argv = vec![declared.run.program.as_str().to_owned()];
    argv.extend(declared.run.args.iter().map(|arg| arg.as_str().to_owned()));
    secret::SecretSource {
        name: name.to_owned(),
        tool: declared.tool.as_ref().map(|tool| tool.written().to_owned()),
        about: declared
            .about
            .as_ref()
            .map(|about| about.as_str().to_owned())
            .unwrap_or_default(),
        argv,
        format: match declared.run.format {
            read::SourceFormat::Value => secret::SourceFormat::Value,
            read::SourceFormat::Dotenv => secret::SourceFormat::Dotenv,
            read::SourceFormat::Json => secret::SourceFormat::Json,
        },
        value: declared.run.value.as_ref().map(|at| at.as_str().to_owned()),
        handle: declared
            .run
            .handle
            .as_ref()
            .map(|at| at.as_str().to_owned()),
        expires: declared.expires.as_ref().map(|expiry| secret::Expiry {
            pointer: expiry.pointer.as_str().to_owned(),
            min_left_secs: expiry
                .min_left
                .as_ref()
                .and_then(|left| seconds(left.as_str()))
                .unwrap_or(0),
        }),
        release: declared.release.as_ref().map(|release| {
            let mut argv = vec![release.program.as_str().to_owned()];
            argv.extend(release.args.iter().map(|arg| arg.as_str().to_owned()));
            secret::Release {
                argv,
                stdin: release.stdin.map(|input| match input {
                    read::ReleaseInput::Handle => secret::ReleaseInput::Handle,
                    read::ReleaseInput::Value => secret::ReleaseInput::Value,
                }),
            }
        }),
        // vet refuses a batch without a positional arg.
        batch: declared
            .batch
            .as_ref()
            .zip(declared.positional.as_ref())
            .map(|(batch, arg)| {
                let mut argv = vec![batch.program.as_str().to_owned()];
                argv.extend(batch.args.iter().map(|arg| arg.as_str().to_owned()));
                secret::Batch {
                    kind: match batch.kind {
                        read::BatchKind::OpItem => secret::BatchKind::OpItem,
                    },
                    argv,
                    arg: arg.as_str().to_owned(),
                }
            }),
        vars: declared
            .vars
            .iter()
            .map(|(var, value)| (var.as_str().to_owned(), value.default.clone()))
            .collect(),
        env: declared
            .env
            .iter()
            .map(|(var, value)| (var.as_str().to_owned(), value.value.clone()))
            .collect(),
        network: declared.network,
        timeout_secs: declared
            .timeout
            .as_ref()
            .and_then(|timeout| seconds(timeout.as_str())),
    }
}

/// A site as diagnostics show it: `path[:line:column]`.
fn shown_site(site: &map_model::Site) -> String {
    match site.position() {
        Some((line, column)) => format!("{}:{line}:{column}", site.path()),
        None => site.path().to_owned(),
    }
}

/// A KDL scalar as the JSON value a configuration holds.
pub fn json_value(value: &map_kdl::Value) -> serde_json::Value {
    match value {
        map_kdl::Value::Bool(flag) => serde_json::Value::Bool(*flag),
        map_kdl::Value::Number(text) => {
            serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.clone()))
        }
        map_kdl::Value::String(text) => serde_json::Value::String(text.clone()),
        _ => serde_json::Value::Null,
    }
}

/// A value as a condition writes it after `equals=`: `#true`, `#false`,
/// `#null`, a number, a quoted string, or a bare word.
pub fn written_value(text: &str) -> serde_json::Value {
    match text {
        "#true" => serde_json::Value::Bool(true),
        "#false" => serde_json::Value::Bool(false),
        "#null" => serde_json::Value::Null,
        _ => serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .filter(|value| value.is_number() || value.is_string())
            .unwrap_or_else(|| serde_json::Value::String(text.to_owned())),
    }
}

/// `json|toml|yaml FILE POINTER [equals=VALUE]`.
fn value_test(format: &str, rest: &str) -> Option<ValueTest> {
    let mut words = rest.splitn(3, ' ');
    let file = words.next().filter(|word| !word.is_empty())?;
    let pointer = words.next().filter(|word| !word.is_empty())?;
    let equals = match words.next().map(str::trim) {
        None | Some("") => None,
        Some(tail) => Some(written_value(tail.strip_prefix("equals=")?)),
    };
    Some(ValueTest {
        format: format.to_owned(),
        file: file.to_owned(),
        pointer: pointer.to_owned(),
        equals,
    })
}

fn signal(declared: &read::Signal) -> Option<Signal> {
    // The kind is the first argument; the operands follow it.
    let operands = &declared.operands;
    Some(match declared.kind {
        read::SignalKind::Config => Signal::Config,
        read::SignalKind::Dependency => Signal::Dependency(operands.first()?.clone()),
        read::SignalKind::Script => Signal::Script(operands.first()?.clone()),
        read::SignalKind::File => Signal::File(operands.first()?.clone()),
        read::SignalKind::Json | read::SignalKind::Toml | read::SignalKind::Yaml => {
            Signal::Value(ValueTest {
                format: match declared.kind {
                    read::SignalKind::Json => "json",
                    read::SignalKind::Toml => "toml",
                    _ => "yaml",
                }
                .to_owned(),
                file: operands.first()?.clone(),
                pointer: operands.get(1)?.clone(),
                equals: declared.equals.as_ref().map(json_value),
            })
        }
    })
}

fn claim(declared: &read::Claim) -> Claim {
    let form = match declared.form {
        read::ClaimForm::IgnoreFile => ClaimForm::IgnoreFile,
        read::ClaimForm::Includes => ClaimForm::Includes,
        read::ClaimForm::Excludes => ClaimForm::Excludes,
        read::ClaimForm::Switch => ClaimForm::Switch,
        read::ClaimForm::Extends => ClaimForm::Extends,
        read::ClaimForm::Probe => ClaimForm::Probe,
    };
    let base = |base: read::ClaimBase| match base {
        read::ClaimBase::Repo => ClaimBase::Repo,
        read::ClaimBase::Config => ClaimBase::Config,
        read::ClaimBase::Group => ClaimBase::Group,
    };
    let mut out = Claim::new(form, declared.target.as_deref().unwrap_or_default());
    out.at = declared.at.iter().copied().map(base).collect();
    if out.at.is_empty() {
        out.at = vec![ClaimBase::Config];
    }
    out.any = declared.order == Some(read::ClaimOrder::Any);
    out.base = declared.base.map(base).unwrap_or(ClaimBase::Config);
    out.file = declared.file.clone();
    out.test = if let Some(value) = &declared.equals {
        SwitchTest::Equals(json_value(value))
    } else if let Some(pattern) = &declared.matches {
        SwitchTest::Matches(pattern.as_str().to_owned())
    } else if let Some(pattern) = &declared.lacks {
        SwitchTest::Lacks(pattern.as_str().to_owned())
    } else {
        SwitchTest::Present
    };
    out.then = match declared.then {
        Some(read::ClaimThen::Drop) => ClaimThen::Drop,
        Some(read::ClaimThen::Keep) => ClaimThen::Keep,
        _ => ClaimThen::None,
    };
    out.globs = file_patterns(&declared.globs);
    out.classes = declared
        .classes
        .iter()
        .map(|class| class.written().to_owned())
        .collect();
    out.dirs = declared.dirs;
    out.outermost = declared.outermost;
    out.spare_config = declared.spare_config;
    out.probe = declared.run.as_ref().map(|run| {
        let mut argv = vec![run.program.as_str().to_owned()];
        argv.extend(run.args.iter().map(|arg| arg.as_str().to_owned()));
        let mut probe = Form::new(&[]);
        probe.argv = argv;
        probe.parses = declared.parses.iter().map(parse_use).collect();
        probe
    });
    out
}

fn parse_use(parse: &read::ParseUse) -> ParseUse {
    ParseUse {
        parser: parse.parser.written().to_owned(),
        stream: parse.stream.map(stream),
        constants: Constants {
            rule: parse.rule.as_ref().map(|rule| rule.as_str().to_owned()),
            severity: parse.severity.map(severity),
            message: parse
                .message
                .as_ref()
                .map(|message| message.as_str().to_owned()),
            fixable: parse.fixable,
            path: parse.path.as_ref().map(|path| path.as_str().to_owned()),
        },
    }
}

/// A file pattern as the engine matches it: one without `/` names a
/// file at any depth, one with `/` is read from the repository root.
/// [`VERSION_FILES`](crate::model::VERSION_FILES) is kept as written,
/// for the run to expand.
pub fn file_pattern(pattern: &str) -> String {
    if pattern.contains('/') || pattern == "." || pattern == crate::model::VERSION_FILES {
        pattern.strip_prefix("./").unwrap_or(pattern).to_owned()
    } else {
        format!("**/{pattern}")
    }
}

fn file_patterns(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .map(|pattern| file_pattern(pattern))
        .collect()
}

/// Output patterns: as [`file_pattern`], except that one starting with
/// `./` is kept as written, to be read from the task's group directory.
fn output_patterns(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .map(|pattern| {
            if pattern.starts_with("./") {
                pattern.clone()
            } else {
                file_pattern(pattern)
            }
        })
        .collect()
}

fn kind(kind: read::ActionKind) -> ActionKind {
    match kind {
        read::ActionKind::Format => ActionKind::Format,
        read::ActionKind::Lint => ActionKind::Lint,
        read::ActionKind::Typecheck => ActionKind::Typecheck,
        read::ActionKind::Test => ActionKind::Test,
        read::ActionKind::Build => ActionKind::Build,
        read::ActionKind::Generate => ActionKind::Generate,
        read::ActionKind::Install => ActionKind::Install,
        read::ActionKind::Run => ActionKind::Run,
        read::ActionKind::Deploy => ActionKind::Deploy,
    }
}

fn severity(level: read::Level) -> Severity {
    match level {
        read::Level::Error => Severity::Error,
        read::Level::Warn => Severity::Warn,
        read::Level::Info => Severity::Info,
        read::Level::Hint => Severity::Hint,
    }
}

fn stream(stream: read::Stream) -> Stream {
    match stream {
        read::Stream::Stdout => Stream::Stdout,
        read::Stream::Stderr => Stream::Stderr,
        read::Stream::Both => Stream::Both,
    }
}

/// A duration as written (`90s`, `10m`, `1h`) in seconds.
fn seconds(duration: &str) -> Option<u64> {
    diagnostics::time::duration_secs(duration)
}

/// A condition as `when`, `unless` and a concern write it: conditions
/// joined by ` and `, each optionally after `not `.
pub fn condition(condition: &str) -> Option<Cond> {
    let condition = condition.trim();
    let parts: Vec<&str> = condition.split(" and ").collect();
    if parts.len() > 1 {
        return parts
            .into_iter()
            .map(self::condition)
            .collect::<Option<Vec<Cond>>>()
            .map(Cond::All);
    }
    if let Some(negated) = condition.strip_prefix("not ") {
        return self::condition(negated).map(|cond| Cond::Not(Box::new(cond)));
    }
    let (head, rest) = condition.split_once(' ').unwrap_or((condition, ""));
    let rest = rest.trim();
    match (head, rest) {
        ("config", "") => Some(Cond::Config),
        ("fix", "") => Some(Cond::Fix),
        ("narrowed", "") => Some(Cond::Narrowed),
        ("work", "") => Some(Cond::Work),
        ("file", path) if !path.is_empty() => Some(Cond::File(path.to_owned())),
        ("var", name) if !name.is_empty() && !name.contains(' ') => {
            Some(Cond::Var(name.to_owned()))
        }
        ("version", bound) if !bound.is_empty() => {
            Some(Cond::Version(bound.split_whitespace().collect()))
        }
        ("claim", form) if !form.is_empty() && !form.contains(' ') => {
            Some(Cond::Claim(form.to_owned()))
        }
        ("option", name) if !name.is_empty() && !name.contains(' ') => {
            Some(Cond::Option(name.to_owned()))
        }
        ("json" | "toml" | "yaml", rest) => value_test(head, rest).map(Cond::Value),
        _ => None,
    }
}

fn requires(requirements: &[read::Requirement]) -> Vec<Require> {
    requirements
        .iter()
        .map(|requirement| Require {
            value: requirement.value.as_str().to_owned(),
            at_least: requirement
                .at_least
                .as_ref()
                .map(|bound| bound.as_str().to_owned()),
            at_most: requirement
                .at_most
                .as_ref()
                .map(|bound| bound.as_str().to_owned()),
            equals: requirement
                .equals
                .as_ref()
                .map(|bound| bound.as_str().to_owned()),
            why: requirement
                .why
                .as_ref()
                .map(|why| why.as_str().to_owned())
                .unwrap_or_default(),
            when: requirement
                .when
                .as_ref()
                .and_then(|when| condition(when.as_str())),
        })
        .collect()
}

fn wheres(conditions: &[read::Where]) -> Vec<Where> {
    conditions
        .iter()
        .map(|condition| Where {
            path: condition.path.as_str().to_owned(),
            equals: condition.equals.clone(),
            differs: condition.differs.clone(),
            exists: condition.exists,
        })
        .collect()
}

fn form(invocation: &read::Invocation) -> Form {
    let mut argv = vec![invocation.program.as_str().to_owned()];
    argv.extend(invocation.args.iter().map(|arg| arg.as_str().to_owned()));
    let codes = |codes: &[i64]| -> Vec<i32> {
        codes
            .iter()
            .filter_map(|code| i32::try_from(*code).ok())
            .collect()
    };
    Form {
        argv,
        ok: if invocation.ok.is_empty() {
            vec![0]
        } else {
            codes(&invocation.ok)
        },
        findings: codes(&invocation.findings),
        stream: invocation.stream.map(stream).unwrap_or_default(),
        parses: invocation.parses.iter().map(parse_use).collect(),
        captures: invocation
            .captures
            .iter()
            .map(|capture| Capture {
                key: capture.key.as_str().to_owned(),
                value: capture.value.as_str().to_owned(),
                prefix: capture.prefix.clone(),
                stream: capture.stream.map(stream),
                wheres: wheres(&capture.r#where),
            })
            .collect(),
        outcomes: invocation
            .outcomes
            .iter()
            .map(|outcome| OutcomeRule {
                class: match outcome.class {
                    read::OutcomeClass::Clean => OutcomeClass::Clean,
                    read::OutcomeClass::Findings => OutcomeClass::Findings,
                    read::OutcomeClass::Error => OutcomeClass::Error,
                    read::OutcomeClass::Skip => OutcomeClass::Skip,
                    read::OutcomeClass::Absent => OutcomeClass::Absent,
                },
                exit: outcome.exit.and_then(|code| i32::try_from(code).ok()),
                pattern: outcome
                    .r#match
                    .as_ref()
                    .map(|pattern| pattern.as_str().to_owned()),
                stream: outcome.stream.map(stream),
                reason: outcome
                    .reason
                    .as_ref()
                    .map(|reason| reason.as_str().to_owned()),
            })
            .collect(),
        network: invocation.network.unwrap_or(false),
        secrets: invocation.secrets.as_ref().map(|secrets| {
            secrets
                .names
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect()
        }),
    }
}

/// Where a `cwd` says the tasks run.
pub fn work_dir(text: &str) -> WorkDir {
    match text {
        "repo" | "." => WorkDir::Repo,
        "group" => WorkDir::Group,
        "unit" => WorkDir::Unit,
        path => WorkDir::Path(
            path.strip_prefix("./")
                .unwrap_or(path)
                .trim_end_matches('/')
                .to_owned(),
        ),
    }
}

pub(crate) fn var(name: &str, declared: &read::Var) -> Var {
    let mut reads: Vec<VarRead> = Vec::new();
    for reader in &declared.readers {
        let Some(method) = reader.method else {
            continue;
        };
        let operand = |at: usize| reader.operands.get(at).cloned().unwrap_or_default();
        let read = if method == read::ExtractMethod::Inherit {
            // The workspace's manifest is the one the reader before
            // names, read at the workspace's root.
            let before = reads.iter().rev().find(|read| read.format != "inherit");
            VarRead {
                format: "inherit".to_owned(),
                via: before.map(|read| read.format.clone()),
                capture: None,
                file: before.map(|read| read.file.clone()).unwrap_or_default(),
                key: operand(0),
                from: Some(
                    reader
                        .from
                        .map_or("workspace", |from| from.member())
                        .to_owned(),
                ),
            }
        } else {
            VarRead {
                format: method.member().to_owned(),
                via: None,
                capture: reader.capture.clone(),
                file: operand(0),
                key: operand(1),
                from: None,
            }
        };
        reads.push(read);
    }
    Var {
        name: name.to_owned(),
        reads,
        default: declared.default.clone(),
    }
}

/// Where the action `name` is declared, as a diagnostic shows it.
fn site(declared: &Declarations, name: &str) -> String {
    let Some(action) = declared.declared_action(name) else {
        return String::new();
    };
    shown_site(&action.site)
}

fn action(effective: &EffectiveAction, state: State, site: &str) -> Action {
    let declared = &effective.action;
    let on = match declared.on.level {
        read::ScopeLevel::Files => On::Files,
        read::ScopeLevel::Dirs => On::Dirs,
        read::ScopeLevel::Units => On::Units,
        read::ScopeLevel::Workspaces => On::Workspaces,
        read::ScopeLevel::Repo => On::Repo,
        read::ScopeLevel::Commits => On::Commits,
    };
    let written = |refs: &[read::TagRef]| -> Vec<String> {
        refs.iter().map(|tag| tag.written().to_owned()).collect()
    };
    let args = |args: &[read::Arg]| -> Vec<String> {
        args.iter().map(|arg| arg.as_str().to_owned()).collect()
    };
    Action {
        name: effective.name.clone(),
        kind: kind(declared.kind),
        tool: declared.tool.as_ref().map(|tool| tool.written().to_owned()),
        about: declared
            .about
            .as_ref()
            .map(|about| about.as_str().to_owned())
            .unwrap_or_default(),
        site: site.to_owned(),
        on,
        select: Selector {
            classes: declared
                .on
                .classes
                .iter()
                .map(|class| class.written().to_owned())
                .collect(),
            tags: written(&declared.on.tags),
            not_tags: written(&declared.on.not_tags),
            kinds: declared
                .on
                .kinds
                .iter()
                .map(|kind| kind.written().to_owned())
                .collect(),
            globs: file_patterns(&declared.on.globs),
            range: declared
                .on
                .range
                .as_ref()
                .map(|range| range.as_str().to_owned()),
        },
        except: file_patterns(&declared.except),
        accepts: declared
            .accepts
            .iter()
            .zip(&effective.accept_sites)
            .filter_map(|(accept, at)| {
                Some(crate::model::FindingAccept {
                    file: accept.file.as_ref()?.as_str().to_owned(),
                    sha256: accept.sha256.as_ref()?.as_str().to_owned(),
                    reason: accept.reason.as_ref()?.as_str().to_owned(),
                    site: shown_site(at),
                })
            })
            .collect(),
        group: declared.group.as_ref().map(|group| match group.as_str() {
            "config" => Group::Config,
            kind => Group::Kind(kind.to_owned()),
        }),
        member: match (declared.member.is_empty(), on) {
            (false, _) => args(&declared.member),
            (true, On::Repo) => Vec::new(),
            (true, On::Commits) => vec!["{commit.sha}".to_owned()],
            (true, _) => vec!["{path}".to_owned()],
        },
        batch: declared.batch.and_then(|batch| u32::try_from(batch).ok()),
        slots: declared.slots.and_then(|slots| u32::try_from(slots).ok()),
        narrow_skip: declared.narrow == Some(read::Narrow::Skip),
        narrow_widen: declared.narrow == Some(read::Narrow::Widen),
        config: declared
            .config
            .as_ref()
            .map(|config| config.names.clone())
            .unwrap_or_default(),
        config_required: declared
            .config
            .as_ref()
            .is_some_and(|config| config.required),
        config_keys: declared
            .config_keys
            .iter()
            .map(|key| ConfigKey {
                file: key.file.clone(),
                pointer: key.pointer.clone(),
            })
            .collect(),
        concerns: declared
            .concerns
            .iter()
            .map(|concern| Concern {
                name: concern.name.as_str().to_owned(),
                when: concern
                    .when
                    .as_ref()
                    .and_then(|when| condition(when.as_str())),
                rules: concern
                    .rules
                    .iter()
                    .map(|rule| rule.as_str().to_owned())
                    .collect(),
            })
            .collect(),
        claims: declared.claims.iter().map(claim).collect(),
        covers: declared
            .covers
            .iter()
            .map(|class| class.written().to_owned())
            .collect(),
        vars: declared
            .vars
            .iter()
            .map(|(name, declared)| var(name.as_str(), declared))
            .collect(),
        env: declared
            .env
            .iter()
            .map(|(name, value)| EnvSet {
                name: name.as_str().to_owned(),
                value: value
                    .value
                    .as_ref()
                    .or(value.append.as_ref())
                    .or(value.prepend.as_ref())
                    .cloned()
                    .unwrap_or_default(),
                join: (value.append.is_some() || value.prepend.is_some()).then(|| EnvJoin {
                    prepend: value.prepend.is_some(),
                    sep: value
                        .sep
                        .clone()
                        .unwrap_or_else(|| EnvJoin::DEFAULT_SEP.to_owned()),
                }),
                when: value
                    .when
                    .as_ref()
                    .and_then(|when| condition(when.as_str())),
                unless: value
                    .unless
                    .as_ref()
                    .and_then(|unless| condition(unless.as_str())),
            })
            .collect(),
        timeout_secs: declared
            .timeout
            .as_ref()
            .and_then(|timeout| seconds(timeout.as_str())),
        grace_secs: declared
            .grace
            .as_ref()
            .and_then(|grace| seconds(grace.as_str())),
        memory: crate::providers::Memory::written(
            &declared.memory,
            &format!("action {}", effective.name),
        )
        .ok()
        .flatten(),
        exclusive: args(&declared.exclusive),
        subsumes: declared
            .subsumes
            .iter()
            .map(|subsumed| subsumed.written().to_owned())
            .collect(),
        needs: effective.needs.clone(),
        tool_needs: declared
            .tool_needs
            .iter()
            .map(|need| {
                (
                    need.tools
                        .iter()
                        .map(|tool| tool.written().to_owned())
                        .collect(),
                    need.when.as_ref().and_then(|when| condition(when.as_str())),
                )
            })
            .collect(),
        requires: requires(&declared.requires),
        attach: declared
            .attach
            .iter()
            .flat_map(|attach| {
                attach.units.iter().map(|unit| Attach {
                    pattern: unit.trim_end_matches('/').to_owned(),
                    deps: attach.deps,
                })
            })
            .collect(),
        inputs: file_patterns(&declared.inputs),
        references: declared.references.clone(),
        outputs: output_patterns(&declared.outputs),
        labels: declared
            .labels
            .iter()
            .map(|label| label.as_str().to_owned())
            .collect(),
        platforms: {
            let mut platforms: Vec<String> = declared
                .platforms
                .iter()
                .map(|platform| platform.member().to_owned())
                .collect();
            platforms.sort();
            platforms.dedup();
            platforms
        },
        options: declared
            .options
            .iter()
            .map(|option| OptionDecl {
                name: option.name.as_str().to_owned(),
                about: option
                    .about
                    .as_ref()
                    .map(|about| about.as_str().to_owned())
                    .unwrap_or_default(),
                value: option.value || option.fixed.is_some(),
                fixed: option.fixed.clone(),
            })
            .collect(),
        scoped: declared.scoped.unwrap_or(false),
        default_on: state != State::OptIn,
        args: declared
            .args
            .iter()
            .map(|group| ArgsGroup {
                name: group.name.as_str().to_owned(),
                argv: args(&group.args),
                when: group
                    .when
                    .as_ref()
                    .and_then(|when| condition(when.as_str())),
                unless: group
                    .unless
                    .as_ref()
                    .and_then(|unless| condition(unless.as_str())),
            })
            .collect(),
        check: declared.check.as_ref().map(form),
        fix: declared.fix.as_ref().map(form),
        run: declared.run.as_ref().map(form),
        deploy: DeployForms {
            probe: declared.probe.as_ref().map(form),
            plan: declared.plan.as_ref().map(form),
            apply: declared.apply.as_ref().map(form),
            drift: declared.drift.as_ref().map(form),
            destroy: declared.destroy.as_ref().map(form),
        },
        network: declared.network.unwrap_or(false),
        interactive: declared.interactive.unwrap_or(false),
        provision: declared.provision.unwrap_or(false),
        cwd: declared
            .cwd
            .as_ref()
            .map(|cwd| work_dir(cwd.as_str()))
            .unwrap_or_default(),
        secrets: declared
            .secrets
            .iter()
            .map(|secret| secret::SecretUse {
                name: secret.name.as_str().to_owned(),
                optional: secret.optional,
                file: secret.r#as == read::SecretDelivery::File,
            })
            .collect(),
        work: declared.work.as_ref().map(work_spec),
    }
}

/// An argument group as the engine reads it.
fn args_group(group: &read::ArgGroup) -> ArgsGroup {
    ArgsGroup {
        name: group.name.as_str().to_owned(),
        argv: group
            .args
            .iter()
            .map(|arg| arg.as_str().to_owned())
            .collect(),
        when: group
            .when
            .as_ref()
            .and_then(|when| condition(when.as_str())),
        unless: group
            .unless
            .as_ref()
            .and_then(|unless| condition(unless.as_str())),
    }
}

/// The operations of an edit, as an owned file's: a merge fragment is
/// read in the file's format when the edit is applied (vet reports one
/// that does not read).
fn edit_ops(ops: &[read::EditOp]) -> Vec<file_model::Edit> {
    use crate::owned::value_of;
    use file_model::Edit;
    let mut out = Vec::new();
    for op in ops {
        match op {
            read::EditOp::Merge(merge) => out.push(Edit::Merge(merge.fragment.clone())),
            read::EditOp::Set(set) => {
                out.push(Edit::Set(set.pointer.clone(), value_of(&set.value)))
            }
            read::EditOp::Delete(delete) => out.push(Edit::Delete(delete.pointer.clone())),
            read::EditOp::Append(append) => {
                out.push(Edit::Append(
                    append.pointer.clone(),
                    append.values.iter().map(value_of).collect(),
                ));
                if !append.items.is_empty() {
                    out.push(Edit::AppendItems(
                        append.pointer.clone(),
                        append.items.clone(),
                    ));
                }
            }
            read::EditOp::Remove(remove) => {
                out.push(Edit::Remove(
                    remove.pointer.clone(),
                    remove.values.iter().map(value_of).collect(),
                ));
                if !remove.items.is_empty() {
                    out.push(Edit::RemoveItems(
                        remove.pointer.clone(),
                        remove.items.clone(),
                    ));
                }
            }
        }
    }
    out
}

/// A test action's `work` block.
pub fn work_spec(work: &read::WorkSpec) -> crate::work::WorkSpec {
    use crate::work::{Edit, EditMethod, Place, PlaceMethod, TestNames, WorkSpec};
    WorkSpec {
        test_names: work
            .test_names
            .iter()
            .map(|names| TestNames {
                pattern: names.pattern.as_str().to_owned(),
                class: names.class.as_ref().map(|class| class.written().to_owned()),
            })
            .collect(),
        places: work
            .places
            .iter()
            .map(|place| Place {
                method: match place.method {
                    read::PlaceMethod::Overlay => PlaceMethod::Overlay,
                    read::PlaceMethod::Template => PlaceMethod::Template,
                    read::PlaceMethod::Copy => PlaceMethod::Copy,
                },
                when: place.when.clone(),
                mapping: place.mapping.as_ref().map(|mapping| mapping.object.clone()),
                name: place.name.as_ref().map(|name| name.as_str().to_owned()),
                qualify: place.qualify.as_ref().map(|qualify| crate::work::Qualify {
                    path: qualify.path.as_str().to_owned(),
                    separator: qualify.separator.clone(),
                    strip: qualify.strip.clone(),
                }),
                files: place
                    .files
                    .iter()
                    .map(|file| {
                        let mut text = file.lines.join("\n");
                        text.push('\n');
                        (file.name.clone(), text)
                    })
                    .collect(),
                edits: place
                    .edits
                    .iter()
                    .map(|edit| Edit {
                        method: match edit.method {
                            read::EditMethod::AppendLine => EditMethod::AppendLine,
                            read::EditMethod::Json => EditMethod::Json,
                            read::EditMethod::Toml => EditMethod::Toml,
                        },
                        file: edit.file.as_str().to_owned(),
                        fallbacks: edit
                            .fallbacks
                            .iter()
                            .map(|file| file.as_str().to_owned())
                            .collect(),
                        text: edit.text.clone(),
                        ops: edit_ops(&edit.ops),
                    })
                    .collect(),
            })
            .collect(),
        projects: work.projects.clone(),
        vars: work
            .vars
            .iter()
            .map(|(name, declared)| var(name.as_str(), declared))
            .collect(),
        env: work
            .env
            .iter()
            .map(|(name, value)| (name.as_str().to_owned(), value.value.clone()))
            .collect(),
        args: work.args.iter().map(args_group).collect(),
    }
}

fn field(source: &read::FieldSource) -> FieldSpec {
    FieldSpec {
        path: source
            .path
            .as_ref()
            .map(|path| path.as_str().to_owned())
            .unwrap_or_default(),
        default: source.default.clone(),
        maps: source
            .values
            .iter()
            .map(|(from, to)| (from.clone(), to.value.clone()))
            .collect(),
        likes: source
            .likes
            .iter()
            .map(|like| (like.regex.as_str().to_owned(), like.value.clone()))
            .collect(),
        prefix: source
            .prefix
            .as_ref()
            .map(|prefix| prefix.as_str().to_owned()),
        strip_prefix: source
            .strip_prefix
            .as_ref()
            .map(|prefix| prefix.as_str().to_owned()),
        ..FieldSpec::default()
    }
}

fn status(status: read::TestStatus) -> TestStatus {
    match status {
        read::TestStatus::Passed => TestStatus::Passed,
        read::TestStatus::Failed => TestStatus::Failed,
        read::TestStatus::Skipped => TestStatus::Skipped,
    }
}

fn parser(name: &str, declared: &read::Parser) -> Parser {
    let format = match declared.format {
        read::ParserFormat::Lines => Format::Lines,
        read::ParserFormat::Json => Format::Json,
        read::ParserFormat::Sarif => Format::Sarif,
        read::ParserFormat::Junit => Format::Junit,
        read::ParserFormat::Exit => Format::Exit,
        read::ParserFormat::Adapter => Format::Adapter,
    };
    let mut out = Parser::new(name, format);
    out.framing = match declared.framing {
        Some(read::Framing::Lines) => Framing::Lines,
        Some(read::Framing::Stream) => Framing::Stream,
        Some(read::Framing::Document) | None => Framing::Document,
    };
    out.incomplete = declared.incomplete;
    out.records = declared
        .records
        .as_ref()
        .map(|records| records.as_str().to_owned());
    out.entries = declared
        .entries
        .as_ref()
        .map(|entries| entries.path.as_ref().map(|path| path.as_str().to_owned()));
    out.wheres = wheres(&declared.r#where);
    for rule in &declared.rules {
        match rule {
            read::ParseRule::Match(found) => match (format, found.operands.as_slice()) {
                (Format::Json, [path, pattern]) => out.matches.push(FieldMatch {
                    path: path.clone(),
                    pattern: pattern.clone(),
                    // A record whose text holds no position is still a
                    // finding, by its own fields.
                    else_record: true,
                }),
                (_, [pattern]) => out.lines.push(LineRule::Match(pattern.clone())),
                _ => {}
            },
            read::ParseRule::Header(pattern) => out
                .lines
                .push(LineRule::Header(pattern.regex.as_str().to_owned())),
            read::ParseRule::Amend(pattern) => out
                .lines
                .push(LineRule::Amend(pattern.regex.as_str().to_owned())),
            read::ParseRule::Skip(pattern) => out
                .lines
                .push(LineRule::Skip(pattern.regex.as_str().to_owned())),
            read::ParseRule::Stop(pattern) => out
                .lines
                .push(LineRule::Stop(pattern.regex.as_str().to_owned())),
        }
    }
    let fields = [
        (Field::Path, &declared.path),
        (Field::Line, &declared.line),
        (Field::Column, &declared.column),
        (Field::EndLine, &declared.end_line),
        (Field::EndColumn, &declared.end_column),
        (Field::Rule, &declared.rule),
        (Field::Message, &declared.message),
        (Field::Detail, &declared.detail),
    ];
    for (name, source) in fields {
        if let Some(source) = source {
            out.fields.push((name, field(source)));
        }
    }
    if let Some(source) = &declared.severity {
        out.fields.push((
            Field::Severity,
            FieldSpec {
                path: source
                    .path
                    .as_ref()
                    .map(|path| path.as_str().to_owned())
                    .unwrap_or_default(),
                default: source.default.map(|level| level.member().to_owned()),
                maps: source
                    .levels
                    .iter()
                    .map(|(from, to)| (from.clone(), to.level.member().to_owned()))
                    .collect(),
                likes: source
                    .likes
                    .iter()
                    .map(|like| {
                        (
                            like.regex.as_str().to_owned(),
                            like.level.member().to_owned(),
                        )
                    })
                    .collect(),
                ..FieldSpec::default()
            },
        ));
    }
    if let Some(source) = &declared.fixable {
        out.fields.push((
            Field::Fixable,
            FieldSpec {
                path: source.path.as_str().to_owned(),
                contains: source.contains.clone(),
                equals: source.equals.clone(),
                exists: source.exists,
                ..FieldSpec::default()
            },
        ));
    }
    for test in &declared.tests {
        let maps: Vec<(String, TestStatus)> = test
            .statuses
            .iter()
            .map(|(from, to)| (from.clone(), status(to.status)))
            .collect();
        match &test.r#match {
            Some(pattern) => out.line_tests.push(LineTest {
                pattern: pattern.as_str().to_owned(),
                maps,
                section: test.section.as_ref().map(|section| LineSection {
                    pattern: section.regex.as_str().to_owned(),
                    until: section
                        .until
                        .as_ref()
                        .map(|until| until.as_str().to_owned()),
                }),
                locate: test
                    .locate
                    .as_ref()
                    .map(|pattern| pattern.as_str().to_owned()),
            }),
            None => out.tests.push(TestSpec {
                key: test
                    .key
                    .iter()
                    .flatten()
                    .map(|path| path.as_str().to_owned())
                    .collect(),
                status: test
                    .status
                    .as_ref()
                    .map(|path| path.as_str().to_owned())
                    .unwrap_or_default(),
                maps,
                output: test.output.as_ref().map(|path| path.as_str().to_owned()),
                dir: test.dir.as_ref().map(field),
                locate: test
                    .locate
                    .as_ref()
                    .map(|pattern| pattern.as_str().to_owned()),
            }),
        }
    }
    if let Some(total) = &declared.total {
        let path =
            |path: &Option<read::JsonPath>| path.as_ref().map(|path| path.as_str().to_owned());
        match &total.r#match {
            Some(pattern) => out.totals.push(pattern.as_str().to_owned()),
            None => {
                out.json_total = Some(JsonTotal {
                    wheres: wheres(&total.r#where),
                    passed: path(&total.passed),
                    failed: path(&total.failed),
                    skipped: path(&total.skipped),
                    total: path(&total.total),
                });
            }
        }
    }
    if let Some(command) = &declared.adapter {
        out.adapter = vec![command.program.as_str().to_owned()];
        out.adapter
            .extend(command.args.iter().map(|arg| arg.as_str().to_owned()));
        out.adapter_env = command
            .env
            .iter()
            .map(|(name, value)| (name.as_str().to_owned(), value.value.clone()))
            .collect();
    }
    out.adapter_tool = declared.tool.as_ref().map(|tool| tool.written().to_owned());
    out
}

fn tool(effective: &EffectiveTool) -> Tool {
    let own = crate::declared::local_name(&effective.name);
    let mut bins: Vec<String> = Vec::new();
    for provider in &effective.tool.providers {
        for bin in provider.bins.keys() {
            let bin = bin.as_str();
            if bin != own && !bins.iter().any(|known| known == bin) {
                bins.push(bin.to_owned());
            }
        }
    }
    Tool {
        name: effective.name.clone(),
        requires: requires(&effective.tool.requires),
        needs: effective.needs.clone(),
        bins,
        prune: effective.tool.prune.clone(),
        secret_names: effective
            .tool
            .secret_names
            .iter()
            .map(|name| name.as_str().to_owned())
            .collect(),
        logins: effective
            .tool
            .logins
            .iter()
            .map(|login| secret::Login {
                path: login.path.as_str().to_owned(),
                hint: login.hint.as_ref().map(|hint| hint.as_str().to_owned()),
            })
            .collect(),
        outside_runs: effective.tool.outside_runs.unwrap_or(false),
    }
}
