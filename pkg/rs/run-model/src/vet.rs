//! What the schema cannot say about run declarations: expressions must
//! compile, placeholders resolve, forms fit their kind, `configure` reach
//! a declaration, claims and concerns read, and no two tools claim one
//! file for one concern.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use map_kdl::types::{
    Action, ActionKind, BinPath, ClaimForm, ClaimThen, Command, Configure, ConfigureLayer,
    DigestFormat, FieldSource, Invocation, ParseRule, Parser, ParserFormat, Pin, ProvideMethod,
    Provider, RecipeStep, RecipeTemplate, Requirement, Resolve, ResolveMethod, ScopeLevel,
    SignatureKind, Tool, VersionMethod,
};
use map_model::{Catalog, Finding, Index, Site};
use regex::Regex;

use crate::declared::{Declarations, EffectiveAction, State, is_library, local_name, namespace_of};
use crate::work as run_model_work;

mod secrets;

/// The groups an expression that makes or amends a finding may capture.
const FINDING_GROUPS: &[&str] = &[
    "path",
    "line",
    "column",
    "end_line",
    "end_column",
    "severity",
    "rule",
    "message",
    "detail",
];

/// The group a version probe and a line pin capture unless they name
/// another.
const VERSION_GROUP: &str = "version";

/// Every finding of the run declarations of a map: `declared` against
/// the kinds of `catalog` and the files of `index`, with configuration
/// files looked up under `root`.
pub fn vet(declared: &Declarations, catalog: &Catalog, index: &Index, root: &Path) -> Vec<Finding> {
    let mut vet = Vet {
        declared,
        catalog,
        index,
        root,
        findings: Vec::new(),
    };
    vet.namespaces();
    for (name, tool) in declared.tools() {
        vet.tool(name, &tool.value, &tool.site);
    }
    for (name, template) in declared.templates() {
        vet.template(name, &template.value, &template.site);
    }
    for (name, parser) in declared.parsers() {
        vet.parser(name, &parser.value, &parser.site);
    }
    let effective: Vec<EffectiveAction> = declared
        .actions()
        .filter_map(|(name, _)| declared.action(name))
        .collect();
    for action in &effective {
        let site = declared
            .declared_action(&action.name)
            .map(|declared| declared.site.clone());
        if let Some(site) = site {
            vet.action(action, &site);
            if action.action.provision == Some(true)
                && (action.action.kind != ActionKind::Install
                    || action.action.check.is_none()
                    || action.action.run.is_none())
            {
                vet.report(
                    &diagnostics::PROVISION_KIND,
                    format!(
                        "{} provisions, which only an install action with a check and a run form can: check and test run its install where its probe does not hold",
                        action.name
                    ),
                    &site,
                );
            }
            if action.action.interactive == Some(true) && action.action.kind != ActionKind::Run {
                vet.report(
                    &diagnostics::INTERACTIVE_KIND,
                    format!(
                        "{} is interactive, which only an action of kind run can be: nothing but `relmap run` hands it the terminal",
                        action.name
                    ),
                    &site,
                );
            }
        }
    }
    for (name, action) in declared.actions() {
        vet.accepts(name, &action.value.accepts, &action.site);
    }
    for (_, configure) in declared.configures() {
        if let Some(accepts) = &configure.value.accepts {
            vet.accepts(configure.value.target.as_str(), accepts, &configure.site);
        }
    }
    vet.work_nodes();
    vet.configures();
    vet.repeated();
    vet.chooses(&effective);
    vet.choices();
    vet.secrets(&effective);
    let mut findings = vet.findings;
    findings.sort();
    findings.dedup();
    findings
}

struct Vet<'a> {
    declared: &'a Declarations,
    catalog: &'a Catalog,
    index: &'a Index,
    root: &'a Path,
    findings: Vec<Finding>,
}

/// What a recipe's steps may name, beside the fixed placeholders.
struct RecipeNames {
    tools: BTreeSet<String>,
    args: BTreeSet<String>,
    resolved: BTreeSet<String>,
    /// The options an action of the tool takes with a value: a run
    /// step may name them, and runs only where the request gives them.
    options: BTreeSet<String>,
    /// A step before these fetched a file.
    fetched: bool,
}

/// The placeholders every place of a recipe expands.
const RECIPE_PLACEHOLDERS: &[&str] = &[
    "version",
    "version.major",
    "version.minor",
    "version.patch",
    "version.pre",
    "version.build",
    "version.raw",
    "os",
    "arch",
    "triple",
    "libc",
    "platform",
    "repo",
    "host.distro",
    "host.distro.id",
    "host.distro.version",
    "host.distro.compact",
];

/// What the placeholders of one place may name.
#[derive(Clone, Default)]
struct Names {
    /// Names written whole: `files`, `group.root`.
    plain: BTreeSet<String>,
    /// `var.NAME`.
    vars: BTreeSet<String>,
    /// `tool.NAME`.
    tools: BTreeSet<String>,
    /// `fact.NAME`.
    facts: BTreeSet<String>,
    /// `capture.ACTION.KEY`, by the action's name in its namespace.
    captures: BTreeSet<String>,
    /// A deploy action: `deploy.setting.NAME` and `deploy.file.NAME`
    /// name any setting and file.
    deploy: bool,
}

/// The `{deploy.*}` placeholders a deploy action's forms, environment,
/// exclusive keys and directory take beside the settings and files.
pub const DEPLOY_PLACEHOLDERS: &[&str] = &[
    "deploy.id",
    "deploy.env",
    "deploy.deployment",
    "deploy.line",
    "deploy.channel",
    "deploy.version",
    "deploy.build",
    "deploy.built",
    "deploy.build-commit",
    "deploy.tag",
    "deploy.image",
    "deploy.previous-version",
    "deploy.input",
    "deploy.vars",
    "deploy.notes",
    "deploy.notes-text",
    "deploy.plan",
];

impl Vet<'_> {
    fn report(&mut self, code: &'static diagnostics::Code, message: String, site: &Site) {
        self.findings
            .push(Finding::new(code, message, site.clone()));
    }

    /// A tool and an action of one namespace must not share a name, and
    /// the repository must not be named like a library it imports.
    fn namespaces(&mut self) {
        let declared = self.declared;
        for (name, action) in declared.actions() {
            if declared.declared_tool(name).is_some() {
                self.report(
                    &diagnostics::TOOL_ACTION_NAME,
                    format!(
                        "{name} names both a tool and an action; a configure could not tell them apart, so rename one"
                    ),
                    &action.site,
                );
            }
        }
        let libraries: BTreeSet<&str> = declared.library_namespaces().collect();
        for own in declared
            .own_namespaces()
            .filter(|own| libraries.contains(own))
        {
            let site = declared
                .actions()
                .map(|(name, action)| (name, &action.site))
                .chain(declared.tools().map(|(name, tool)| (name, &tool.site)))
                .chain(
                    declared
                        .parsers()
                        .map(|(name, parser)| (name, &parser.site)),
                )
                .filter(|(name, site)| namespace_of(name) == own && !site.path().starts_with('$'))
                .map(|(_, site)| site.clone())
                .min()
                .unwrap_or_else(|| Site::new("map".to_owned(), None));
            self.report(
                &diagnostics::NAMESPACE_COLLISION,
                format!(
                    "the repository is named {own}, as a library it imports; their declarations would share one namespace"
                ),
                &site,
            );
        }
    }

    /// Compile `text`, written at `place`. Every group of `required`
    /// must be captured, at least one of `any` when it is not empty,
    /// and no group outside `allowed` when that is given.
    fn regex(
        &mut self,
        text: &str,
        place: &str,
        site: &Site,
        required: &[&str],
        any: &[&str],
        allowed: Option<&[&str]>,
    ) -> Option<Regex> {
        let regex = match Regex::new(text) {
            Ok(regex) => regex,
            Err(error) => {
                let reason = error.to_string();
                let reason = reason
                    .lines()
                    .last()
                    .unwrap_or_default()
                    .trim_start_matches("error: ");
                self.report(
                    &diagnostics::INVALID_REGEX,
                    format!("{place} is no regular expression: {reason}"),
                    site,
                );
                return None;
            }
        };
        let groups: BTreeSet<&str> = regex.capture_names().flatten().collect();
        for group in required.iter().filter(|group| !groups.contains(*group)) {
            self.report(
                &diagnostics::REGEX_GROUPS,
                format!("{place}: the expression captures no group named {group}"),
                site,
            );
        }
        if !any.is_empty() && !any.iter().any(|group| groups.contains(group)) {
            self.report(
                &diagnostics::REGEX_GROUPS,
                format!(
                    "{place}: the expression captures none of the groups {}",
                    any.join(", ")
                ),
                site,
            );
        }
        if let Some(allowed) = allowed {
            for group in groups.iter().filter(|group| !allowed.contains(*group)) {
                self.report(
                    &diagnostics::REGEX_GROUPS,
                    format!(
                        "{place}: the group {group} is read by nothing; the groups read here are {}",
                        allowed.join(", ")
                    ),
                    site,
                );
            }
        }
        Some(regex)
    }

    /// Every placeholder of `text`, written at `place`, must be one of
    /// `names`.
    fn placeholders(&mut self, text: &str, place: &str, names: &Names, site: &Site) {
        for placeholder in placeholders(text) {
            // No placeholder expands to a secret's value or to the
            // caller's environment: a secret reaches a task through its
            // environment only.
            if let Some(name) = placeholder
                .strip_prefix("secret.")
                .or_else(|| placeholder.strip_prefix("env."))
            {
                self.report(
                    &diagnostics::SECRET_IN_ARGV,
                    format!(
                        "{place} uses {{{placeholder}}}, which would put the value of {name} into a command line; a secret reaches a task through its environment only: declare `secret {name}` on the action"
                    ),
                    site,
                );
                continue;
            }
            let known = if let Some(var) = placeholder.strip_prefix("var.") {
                names.vars.contains(var)
            } else if let Some(tool) = placeholder.strip_prefix("tool.") {
                names.tools.contains(tool)
            } else if let Some(fact) = placeholder.strip_prefix("fact.") {
                names.facts.contains(fact)
            } else if names.deploy
                && ["deploy.setting.", "deploy.file."].iter().any(|prefix| {
                    placeholder
                        .strip_prefix(prefix)
                        .is_some_and(|rest| !rest.is_empty())
                })
            {
                true
            } else if let Some(capture) = placeholder.strip_prefix("capture.") {
                capture
                    .split_once('.')
                    .is_some_and(|(action, key)| !key.is_empty() && names.captures.contains(action))
            } else {
                names.plain.contains(placeholder)
            };
            if known {
                continue;
            }
            let reason = match placeholder.split_once('.').map(|(head, _)| head) {
                Some("var") => "names no var the action declares".to_owned(),
                Some("tool") => {
                    "names no executable of the tool in use or of a tool it needs".to_owned()
                }
                Some("fact") => "names no group the tool's version probe captures".to_owned(),
                Some("capture") => {
                    "names no action this one needs; write {capture.ACTION.KEY}".to_owned()
                }
                _ => format!(
                    "names nothing expanded here; this place expands {}",
                    listed(names)
                ),
            };
            self.report(
                &diagnostics::UNKNOWN_PLACEHOLDER,
                format!("{place} uses {{{placeholder}}}, which {reason}"),
                site,
            );
        }
    }

    // ---- tools ----------------------------------------------------------

    fn tool(&mut self, name: &str, tool: &Tool, site: &Site) {
        let Some(effective) = self.declared.tool(name) else {
            return;
        };
        let tool_names = self.tool_names(name);
        let facts = facts_of(&effective.tool);
        if let Some(probe) = &tool.version {
            self.regex(
                probe.r#match.as_str(),
                &format!("the version match of tool {name}"),
                site,
                &[VERSION_GROUP],
                &[],
                None,
            );
            let names = Names {
                plain: plain(&["repo"]),
                ..Names::default()
            };
            let place = format!("the version probe of tool {name}");
            self.placeholders(probe.program.as_str(), &place, &names, site);
            for arg in &probe.args {
                self.placeholders(arg.as_str(), &place, &names, site);
            }
        }
        let env_names = Names {
            plain: plain(&["repo"]),
            ..Names::default()
        };
        for (key, value) in &tool.env {
            self.placeholders(
                &value.value,
                &format!("env {key} of tool {name}"),
                &env_names,
                site,
            );
        }
        self.pins(name, &tool.pins, site);
        self.versions(name, tool, site);
        let require_names = Names {
            facts,
            ..Names::default()
        };
        self.requirements(
            &format!("tool {name}"),
            &tool.requires,
            &require_names,
            site,
        );
        for provider in &tool.providers {
            self.provider(name, provider, &tool_names, site);
        }
        // A hint is shown, never run: it takes the pin and the tool's
        // executable and nothing else. Its `when` is a provider's
        // condition, which the schema holds to the conditions there are.
        let hint_names = Names {
            plain: plain(&["version", "exe"]),
            ..Names::default()
        };
        for hint in &tool.hints {
            self.placeholders(
                hint.command.as_str(),
                &format!("a hint of tool {name}"),
                &hint_names,
                site,
            );
        }
    }

    /// A tool's versions: the expression must compile, and a pin that
    /// is a range needs versions to be resolved against.
    fn versions(&mut self, name: &str, tool: &Tool, site: &Site) {
        let shape = |vet: &mut Self, reason: String| {
            vet.report(
                &diagnostics::VERSIONS_SHAPE,
                format!("tool {name} {reason}"),
                site,
            );
        };
        if let Some(versions) = &tool.versions {
            if let Some(tag) = &versions.tag {
                self.regex(
                    tag.as_str(),
                    &format!("the versions tag of tool {name}"),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
            let method = versions.method.member();
            if versions.alias_path.is_some() && versions.method != VersionMethod::Json {
                shape(
                    self,
                    format!("gives versions {method} alias-path=, which only json reads"),
                );
            }
            if versions.path.is_some() && versions.method != VersionMethod::Json {
                shape(
                    self,
                    format!("gives versions {method} path=, which only json reads"),
                );
            }
            if versions.keys && versions.method != VersionMethod::Json {
                shape(
                    self,
                    format!("gives versions {method} keys=, which only json reads"),
                );
            }
            if !versions.r#where.is_empty() && versions.method != VersionMethod::Json {
                shape(
                    self,
                    format!("gives versions {method} a where, which only json reads"),
                );
            }
            let names = Names {
                plain: plain(&["repo"]),
                ..Names::default()
            };
            match (&versions.location, versions.method) {
                (Some(location), VersionMethod::Git | VersionMethod::Json) => {
                    self.placeholders(
                        location.as_str(),
                        &format!("the versions of tool {name}"),
                        &names,
                        site,
                    );
                }
                (None, VersionMethod::Git | VersionMethod::Json) => shape(
                    self,
                    format!("gives versions {method} no location to list them from"),
                ),
                (Some(_), VersionMethod::Recipes) => shape(
                    self,
                    "gives versions recipes a location; its versions are those its recipes name"
                        .to_owned(),
                ),
                (None, VersionMethod::Recipes) => {
                    if versions.tag.is_some() || versions.require_asset {
                        shape(
                            self,
                            "gives versions recipes tag= or require-asset=, which only git and json read"
                                .to_owned(),
                        );
                    }
                    let named = tool.providers.iter().any(|provider| {
                        provider.method == ProvideMethod::Recipe
                            && provider
                                .when
                                .as_ref()
                                .is_some_and(|when| recipe_version(when.as_str()).is_some())
                    });
                    if !named {
                        shape(
                            self,
                            "lists versions recipes and no recipe names a version with when=\"version = V\""
                                .to_owned(),
                        );
                    }
                }
            }
            if versions.require_asset
                && !tool
                    .providers
                    .iter()
                    .any(|provider| provider.method == ProvideMethod::Recipe)
            {
                shape(
                    self,
                    "requires an asset and has no recipe to download one with".to_owned(),
                );
            }
        }
        let moving = |value: &str| {
            let digits = value.strip_prefix('v').unwrap_or(value);
            !digits.starts_with(|c: char| c.is_ascii_digit())
        };
        if let Some(default) = &tool.default_version
            && (moving(default) || default.contains(['^', '~', '*', ' ']))
        {
            shape(
                self,
                format!("gives default-version \"{default}\", which is not one version"),
            );
        }
        if let Some(accept) = &tool.accept
            && !is_range(accept)
        {
            shape(
                self,
                format!("gives accept \"{accept}\", which is not a range of versions"),
            );
        }
        for pin in &tool.pins {
            let literal = match pin.source.as_slice() {
                [version] => Some(version.as_str()),
                _ => None,
            };
            let range = pin.range
                || literal.is_some_and(|value| {
                    value.starts_with(['^', '~', '>', '<', '='])
                        || value.contains("||")
                        || value
                            .split(['.', '-'])
                            .any(|part| matches!(part, "x" | "X" | "*"))
                });
            if range && tool.versions.is_none() {
                shape(
                    self,
                    "pins a range of versions and declares no versions to resolve it against"
                        .to_owned(),
                );
            }
            if let Some(pattern) = &pin.r#match {
                self.regex(
                    pattern.as_str(),
                    &format!("the pin match of tool {name}"),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
        }
    }

    fn pins(&mut self, tool: &str, pins: &[Pin], site: &Site) {
        for pin in pins {
            let source: Vec<&str> = pin.source.iter().map(String::as_str).collect();
            let problem = match source.as_slice() {
                [version] if !version.is_empty() => pin.capture.is_some().then(|| {
                    "writes capture beside a version; only a line pin captures".to_owned()
                }),
                ["toml" | "json" | "yaml", _file, _key] => pin
                    .capture
                    .is_some()
                    .then(|| "writes capture beside a key; only a line pin captures".to_owned()),
                ["line", _file, expression] => {
                    let group = pin.capture.as_deref().unwrap_or(VERSION_GROUP);
                    self.regex(
                        expression,
                        &format!("the line pin of tool {tool}"),
                        site,
                        &[group],
                        &[],
                        None,
                    );
                    None
                }
                _ => Some(format!(
                    "is written \"{}\"; write one version, or toml, json, yaml or line with a file and a key or expression",
                    source.join("\" \"")
                )),
            };
            if let Some(problem) = problem {
                self.report(
                    &diagnostics::INVALID_PIN,
                    format!("pin of {tool} {problem}"),
                    site,
                );
            }
        }
    }

    fn requirements(
        &mut self,
        owner: &str,
        requirements: &[Requirement],
        names: &Names,
        site: &Site,
    ) {
        for requirement in requirements {
            let value = requirement.value.as_str();
            let compared = [
                &requirement.at_least,
                &requirement.at_most,
                &requirement.equals,
            ];
            if compared.iter().all(|bound| bound.is_none()) {
                self.report(
                    &diagnostics::EMPTY_REQUIREMENT,
                    format!("require \"{value}\" of {owner} states no at-least, at-most or equals"),
                    site,
                );
            }
            let place = format!("a require of {owner}");
            self.placeholders(value, &place, names, site);
            for bound in compared.into_iter().flatten() {
                self.placeholders(bound.as_str(), &place, names, site);
            }
        }
    }

    fn provider(&mut self, tool: &str, provider: &Provider, tools: &BTreeSet<String>, site: &Site) {
        let method = provider.method.member();
        let problem = |vet: &mut Self, reason: &str| {
            vet.report(
                &diagnostics::PROVIDER_SHAPE,
                format!("provide {method} of {tool} {reason}"),
                site,
            );
        };
        if provider.method != ProvideMethod::Recipe && provider.from.is_some() {
            problem(self, "names a template, which only a recipe takes");
        }
        if provider.method != ProvideMethod::Build && provider.capture.is_some() {
            problem(self, "names a capture, which only a build takes");
        }
        let template = provider
            .from
            .as_ref()
            .and_then(|from| self.declared.template(from.written()))
            .map(|template| template.value.clone());
        match provider.method {
            ProvideMethod::Env => match provider.values.as_slice() {
                [] => problem(self, "names no variable; write provide env \"VAR\""),
                [var] if !is_env_name(var) => {
                    problem(self, &format!("names {var}, which is no variable name"));
                }
                [_] => {}
                _ => problem(self, "names more than one variable"),
            },
            // Each value is an executable PATH must hold.
            ProvideMethod::Host => {
                if provider.names == Some(false) && !provider.values.is_empty() {
                    problem(
                        self,
                        "lists executables and says names=#false; write one or the other",
                    );
                }
            }
            ProvideMethod::Build => {
                if provider.names.is_some() {
                    problem(self, "takes no names=; its capture is what it provides");
                }
                match provider.values.as_slice() {
                    [] => problem(
                        self,
                        "names no action; write provide build NS.ACTION capture=\"KEY\"",
                    ),
                    [action] => match self.declared.declared_action(action) {
                        None => problem(
                            self,
                            &format!("names {action}, which is no action the map imports"),
                        ),
                        Some(declared) if declared.value.kind != ActionKind::Build => problem(
                            self,
                            &format!(
                                "names {action}, which is an action of kind {}; a tool is built by an action of kind build",
                                declared.value.kind.member()
                            ),
                        ),
                        Some(declared)
                            if declared.value.tool.as_ref().is_some_and(|own| {
                                own.written() == tool || local_name(own.written()) == tool
                            }) =>
                        {
                            problem(
                                self,
                                &format!("names {action}, which runs {tool} itself to build it"),
                            );
                        }
                        Some(_) => {}
                    },
                    _ => problem(self, "names more than one action"),
                }
                if provider.capture.is_none() {
                    problem(
                        self,
                        "names no capture; write capture=\"KEY\", the key of the build's capture that holds the executable",
                    );
                }
                if !provider.steps.is_empty()
                    || !provider.bins.is_empty()
                    || !provider.inputs.is_empty()
                    || !provider.input_units.is_empty()
                    || !provider.requires.is_empty()
                {
                    problem(
                        self,
                        "has recipe steps, executables or inputs; a build's action says how it is built",
                    );
                }
            }
            ProvideMethod::Recipe => {
                if !provider.values.is_empty() {
                    problem(self, "takes no value; its steps go in a block");
                }
                if provider.names.is_some() {
                    problem(self, "takes no names=; its bin names are what it provides");
                }
                let template_steps = template.as_ref().is_some_and(|t| !t.steps.is_empty());
                let template_bins = template.as_ref().is_some_and(|t| !t.bins.is_empty());
                if provider.steps.is_empty() && !template_steps {
                    problem(self, "has no fetch, unpack or run step");
                }
                if provider.bins.is_empty() && !template_bins {
                    problem(self, "names no executable; write bin NAME \"PATH\"");
                }
            }
        }
        if provider.method != ProvideMethod::Recipe {
            return;
        }
        // The template's arguments: each given one declared, each one
        // without a default given.
        if let Some(from) = &provider.from {
            match &template {
                None => {}
                Some(template) => {
                    for (name, arg) in &template.args {
                        if arg.default.is_none() && !provider.args.contains_key(name) {
                            self.report(
                                &diagnostics::TEMPLATE_ARGS,
                                format!(
                                    "provide recipe of {tool} gives {} no arg {name}, which has no default",
                                    from.written()
                                ),
                                site,
                            );
                        }
                    }
                    for name in provider.args.keys() {
                        if !template.args.contains_key(name) {
                            self.report(
                                &diagnostics::TEMPLATE_ARGS,
                                format!(
                                    "provide recipe of {tool} gives arg {name}, which {} does not declare",
                                    from.written()
                                ),
                                site,
                            );
                        }
                    }
                }
            }
        } else if !provider.args.is_empty() {
            problem(self, "gives arg values and names no template with from=");
        }
        let mut required: BTreeSet<String> = tools.clone();
        let requires = template
            .iter()
            .flat_map(|template| template.requires.iter())
            .chain(&provider.requires);
        for need in requires {
            required.insert(local_name(need.written()).to_owned());
        }
        let place = format!("the recipe of tool {tool}");
        // A template's own steps were vetted where it is declared.
        let steps: Vec<&RecipeStep> = template
            .iter()
            .flat_map(|template| template.steps.iter())
            .collect();
        let mut resolved = BTreeSet::new();
        for step in &steps {
            if let RecipeStep::Resolve(resolve) = step {
                resolved.extend(self.resolve_names(resolve));
            }
        }
        self.recipe_steps(
            &provider.steps,
            provider.bins.values(),
            RecipeNames {
                tools: required,
                args: BTreeSet::new(),
                resolved,
                options: self.tool_options(tool),
                fetched: !steps.is_empty(),
            },
            &place,
            &format!("provide recipe of {tool}"),
            site,
        );
    }

    /// The names a resolve step gives `{resolved.NAME}`.
    fn resolve_names(&self, resolve: &Resolve) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = resolve
            .values
            .keys()
            .map(|name| name.as_str().to_owned())
            .collect();
        if let Some(pattern) = &resolve.r#match
            && let Ok(regex) = Regex::new(pattern.as_str())
        {
            names.extend(regex.capture_names().flatten().map(str::to_owned));
        }
        names
    }

    /// The steps and executables of a recipe or a template: what each
    /// may name, and the shape of each.
    #[allow(clippy::too_many_arguments)]
    fn recipe_steps<'b>(
        &mut self,
        steps: &[RecipeStep],
        bins: impl Iterator<Item = &'b BinPath>,
        mut known: RecipeNames,
        place: &str,
        owner: &str,
        site: &Site,
    ) {
        let problem = |vet: &mut Self, reason: &str| {
            vet.report(
                &diagnostics::PROVIDER_SHAPE,
                format!("{owner} {reason}"),
                site,
            );
        };
        let names = |known: &RecipeNames, extra: &[&str]| {
            let mut plain = plain(RECIPE_PLACEHOLDERS);
            plain.extend(extra.iter().map(|name| (*name).to_owned()));
            plain.extend(known.resolved.iter().map(|name| format!("resolved.{name}")));
            plain.extend(known.args.iter().map(|name| format!("arg.{name}")));
            Names {
                plain,
                tools: known.tools.clone(),
                ..Names::default()
            }
        };
        let mut fetched = known.fetched;
        for step in steps {
            match step {
                RecipeStep::Resolve(resolve) => {
                    let here = names(&known, &[]);
                    self.placeholders(resolve.url.as_str(), place, &here, site);
                    for path in resolve.values.values() {
                        self.placeholders(path.path.as_str(), place, &here, site);
                    }
                    match resolve.method {
                        ResolveMethod::Json if resolve.values.is_empty() => {
                            problem(self, "has a resolve json with no value NAME \"PATH\"");
                        }
                        ResolveMethod::Text => {
                            if !resolve.values.is_empty() {
                                problem(
                                    self,
                                    "has a resolve text with value nodes; its expression's groups are the values",
                                );
                            }
                            match &resolve.r#match {
                                Some(pattern) => {
                                    self.regex(
                                        pattern.as_str(),
                                        &format!("the resolve of {owner}"),
                                        site,
                                        &[],
                                        &[],
                                        None,
                                    );
                                }
                                None => problem(self, "has a resolve text with no match="),
                            }
                        }
                        ResolveMethod::Json => {}
                    }
                    let found = self.resolve_names(resolve);
                    known.resolved.extend(found);
                }
                RecipeStep::Fetch(fetch) => {
                    fetched = true;
                    let here = names(&known, &[]);
                    let urls: Vec<&str> = [&fetch.url, &fetch.linux, &fetch.macos]
                        .into_iter()
                        .flatten()
                        .map(|url| url.as_str())
                        .collect();
                    for url in &urls {
                        self.placeholders(url, place, &here, site);
                    }
                    if fetch.url.is_some() && (fetch.linux.is_some() || fetch.macos.is_some()) {
                        problem(
                            self,
                            "gives a fetch a URL and per-system URLs; write one or the other",
                        );
                    }
                    if urls.is_empty() {
                        problem(
                            self,
                            "has a fetch with no URL; write fetch \"URL\" or linux= and macos=",
                        );
                    }
                    let digest = names(&known, &["url", "file"]);
                    for (label, from) in [
                        ("sha256-from", &fetch.sha256_from),
                        ("sha512-from", &fetch.sha512_from),
                    ] {
                        let Some(from) = from else {
                            continue;
                        };
                        self.placeholders(from.url.as_str(), place, &digest, site);
                        if let Some(name) = &from.name {
                            self.placeholders(name.as_str(), place, &digest, site);
                        }
                        if let Some(path) = &from.path {
                            self.placeholders(path.as_str(), place, &digest, site);
                        }
                        if fetch.sha256.is_some() {
                            problem(
                                self,
                                &format!(
                                    "gives a fetch both sha256 and {label}; write the digest, or where upstream publishes it"
                                ),
                            );
                        }
                        match from.format {
                            DigestFormat::Json if from.path.is_none() => {
                                problem(self, &format!("reads {label} as json with no path="));
                            }
                            DigestFormat::Json | DigestFormat::Single
                                if from.name.is_some() || from.column.is_some() =>
                            {
                                problem(
                                    self,
                                    &format!(
                                        "gives {label} name= or column=, which only format=list reads"
                                    ),
                                );
                            }
                            DigestFormat::List | DigestFormat::Single if from.path.is_some() => {
                                problem(
                                    self,
                                    &format!("gives {label} path=, which only format=json reads"),
                                );
                            }
                            _ => {}
                        }
                    }
                    if fetch.sha256_from.is_some() && fetch.sha512_from.is_some() {
                        problem(self, "gives a fetch both sha256-from and sha512-from");
                    }
                    if let Some(signature) = &fetch.signature {
                        self.placeholders(signature.url.as_str(), place, &digest, site);
                        match signature.kind {
                            SignatureKind::Minisign if signature.key.is_none() => {
                                problem(self, "checks a minisign signature with no key=");
                            }
                            SignatureKind::Pgp if signature.keyring.is_none() => {
                                problem(self, "checks a pgp signature with no keyring=");
                            }
                            _ => {}
                        }
                    }
                    if fetch.sha256.as_ref().is_some_and(|sums| {
                        [
                            &sums.any,
                            &sums.linux_x64,
                            &sums.linux_arm64,
                            &sums.macos_x64,
                            &sums.macos_arm64,
                        ]
                        .iter()
                        .all(|digest| digest.is_none())
                    }) {
                        problem(self, "gives a fetch a sha256 with no digest");
                    }
                }
                RecipeStep::Unpack(unpack) => {
                    if !fetched {
                        problem(self, "unpacks before any fetch");
                    }
                    if let Some(prefix) = &unpack.strip_prefix {
                        self.placeholders(prefix.as_str(), place, &names(&known, &[]), site);
                    }
                }
                RecipeStep::Run(command) => {
                    let options: Vec<String> = known
                        .options
                        .iter()
                        .map(|option| format!("option.{option}"))
                        .collect();
                    let mut extra = vec!["prefix", "work"];
                    extra.extend(options.iter().map(String::as_str));
                    let here = names(&known, &extra);
                    self.command(command, place, &here, site);
                }
            }
        }
        let here = names(&known, &[]);
        for path in bins {
            self.placeholders(path.path.as_str(), place, &here, site);
        }
    }

    /// The options the actions of the tool `name` take with a value.
    fn tool_options(&self, name: &str) -> BTreeSet<String> {
        self.declared
            .actions()
            .filter(|(_, action)| {
                action
                    .value
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.written() == name)
            })
            .flat_map(|(_, action)| &action.value.options)
            .filter(|option| option.value || option.fixed.is_some())
            .map(|option| option.name.as_str().to_owned())
            .collect()
    }

    /// A recipe template: its steps may name its own arguments.
    fn template(&mut self, name: &str, template: &RecipeTemplate, site: &Site) {
        let mut tools: BTreeSet<String> = BTreeSet::new();
        for need in &template.requires {
            tools.insert(local_name(need.written()).to_owned());
        }
        self.recipe_steps(
            &template.steps,
            template.bins.values(),
            RecipeNames {
                tools,
                args: template
                    .args
                    .keys()
                    .map(|arg| arg.as_str().to_owned())
                    .collect(),
                resolved: BTreeSet::new(),
                options: BTreeSet::new(),
                fetched: false,
            },
            &format!("the recipe template {name}"),
            &format!("recipe-template {name}"),
            site,
        );
    }

    fn command(&mut self, command: &Command, place: &str, names: &Names, site: &Site) {
        self.placeholders(command.program.as_str(), place, names, site);
        for arg in &command.args {
            self.placeholders(arg.as_str(), place, names, site);
        }
        for value in command.env.values() {
            self.placeholders(&value.value, place, names, site);
        }
    }

    /// The names `{tool.NAME}` may take where the tool `name` is in
    /// use: the tool and each tool it needs, by their names in their
    /// namespaces, and every executable their recipes name.
    fn tool_names(&self, name: &str) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let Some(tool) = self.declared.tool(name) else {
            return names;
        };
        let needed = tool
            .needs
            .iter()
            .filter_map(|need| self.declared.tool(need));
        for tool in std::iter::once(tool.clone()).chain(needed) {
            names.insert(local_name(&tool.name).to_owned());
            for provider in &tool.tool.providers {
                names.extend(provider.bins.keys().map(|bin| bin.as_str().to_owned()));
            }
        }
        names
    }

    // ---- parsers --------------------------------------------------------

    fn parser(&mut self, name: &str, parser: &Parser, site: &Site) {
        let shape = |vet: &mut Self, reason: String| {
            vet.report(
                &diagnostics::PARSER_SHAPE,
                format!("parser {name} {reason}"),
                site,
            );
        };
        let format = parser.format;
        if parser.framing.is_some() && format != ParserFormat::Json {
            shape(
                self,
                "writes framing, which only format=json reads".to_owned(),
            );
        }
        if parser.records.is_some() && parser.entries.is_some() {
            shape(
                self,
                "writes both records and entries; the records come from one of them".to_owned(),
            );
        }
        if format == ParserFormat::Adapter {
            if parser.adapter.is_none() {
                shape(
                    self,
                    "is an adapter with no program; write run \"PROGRAM\" \"ARG\"…".to_owned(),
                );
            }
        } else if parser.tool.is_some() {
            shape(
                self,
                "names a tool, which only format=adapter uses".to_owned(),
            );
        }
        if let Some(command) = &parser.adapter {
            // An adapter every user of which is bound by a suite may
            // be told what its batch was handed.
            let mut users = self
                .declared
                .actions()
                .filter(|(_, action)| {
                    let action = &action.value;
                    [&action.check, &action.fix, &action.run]
                        .into_iter()
                        .flatten()
                        .flat_map(|form| &form.parses)
                        .any(|parse| parse.parser.written() == name)
                })
                .map(|(user, _)| user)
                .peekable();
            let batched = users.peek().is_some()
                && users.all(|user| !self.declared.suites_of(user).is_empty());
            let mut known = vec!["repo", "scratch", "relmap"];
            if batched {
                known.extend(["cases", "cases.file", "records.file"]);
            }
            let names = Names {
                plain: plain(&known),
                tools: parser
                    .tool
                    .as_ref()
                    .map(|tool| self.tool_names(tool.written()))
                    .unwrap_or_default(),
                ..Names::default()
            };
            self.command(
                command,
                &format!("the program of parser {name}"),
                &names,
                site,
            );
        }
        for rule in &parser.rules {
            match rule {
                ParseRule::Match(found) => {
                    let operands: Vec<&str> = found.operands.iter().map(String::as_str).collect();
                    match (format, operands.as_slice()) {
                        (ParserFormat::Lines, [expression]) => {
                            self.regex(
                                expression,
                                &format!("a match of parser {name}"),
                                site,
                                &[],
                                &["path", "message"],
                                Some(FINDING_GROUPS),
                            );
                        }
                        (ParserFormat::Json, [path, expression]) => {
                            if !is_json_path(path) {
                                shape(
                                    self,
                                    format!("matches inside \"{path}\", which is no field path"),
                                );
                            }
                            self.regex(
                                expression,
                                &format!("a match of parser {name}"),
                                site,
                                &[],
                                FINDING_GROUPS,
                                Some(FINDING_GROUPS),
                            );
                        }
                        (ParserFormat::Lines, _) => shape(
                            self,
                            "writes a match with other than one expression".to_owned(),
                        ),
                        _ => shape(
                            self,
                            "writes a match with other than a field path and an expression"
                                .to_owned(),
                        ),
                    }
                }
                ParseRule::Header(pattern) | ParseRule::Amend(pattern) => {
                    let what = if matches!(rule, ParseRule::Header(_)) {
                        "header"
                    } else {
                        "amend"
                    };
                    self.regex(
                        pattern.regex.as_str(),
                        &format!("a {what} of parser {name}"),
                        site,
                        &[],
                        FINDING_GROUPS,
                        Some(FINDING_GROUPS),
                    );
                }
                ParseRule::Skip(pattern) | ParseRule::Stop(pattern) => {
                    let what = if matches!(rule, ParseRule::Skip(_)) {
                        "skip"
                    } else {
                        "stop"
                    };
                    self.regex(
                        pattern.regex.as_str(),
                        &format!("a {what} of parser {name}"),
                        site,
                        &[],
                        &[],
                        None,
                    );
                }
            }
        }
        let fields: [(&str, &Option<FieldSource>); 8] = [
            ("path", &parser.path),
            ("line", &parser.line),
            ("column", &parser.column),
            ("end-line", &parser.end_line),
            ("end-column", &parser.end_column),
            ("rule", &parser.rule),
            ("message", &parser.message),
            ("detail", &parser.detail),
        ];
        let prefixes = Names {
            plain: plain(&["group.root", "group.id", "repo"]),
            ..Names::default()
        };
        for (field, source) in fields {
            let Some(source) = source else {
                continue;
            };
            self.field(name, field, source, format, &prefixes, site);
        }
        if let Some(severity) = &parser.severity {
            if format == ParserFormat::Lines && severity.path.is_some() {
                shape(
                    self,
                    "gives severity a field path; in format=lines the value is the group severity"
                        .to_owned(),
                );
            }
            for like in &severity.likes {
                self.regex(
                    like.regex.as_str(),
                    &format!("a like of severity in parser {name}"),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
        }
        for test in &parser.tests {
            match (format, &test.r#match) {
                (ParserFormat::Lines, Some(expression)) => {
                    self.regex(
                        expression.as_str(),
                        &format!("a test of parser {name}"),
                        site,
                        &["status"],
                        &["name", "count"],
                        None,
                    );
                }
                (ParserFormat::Lines, None) => shape(
                    self,
                    "writes a test with no expression; in format=lines a test is test REGEX { map … }".to_owned(),
                ),
                (_, Some(_)) => shape(
                    self,
                    "writes a test with an expression; in format=json a test is test { key …; status … }".to_owned(),
                ),
                (_, None) => {}
            }
            if let Some(section) = &test.section {
                if format == ParserFormat::Lines {
                    self.regex(
                        section.regex.as_str(),
                        &format!("the section of a test in parser {name}"),
                        site,
                        &["name"],
                        &[],
                        None,
                    );
                    if let Some(until) = &section.until {
                        self.regex(
                            until.as_str(),
                            &format!("the until of a test's section in parser {name}"),
                            site,
                            &[],
                            &[],
                            None,
                        );
                    }
                } else {
                    shape(
                        self,
                        "writes a test with a section; in format=json a test's output is output \"PATH\"".to_owned(),
                    );
                }
            } else if format == ParserFormat::Lines && test.locate.is_some() {
                shape(
                    self,
                    "writes a test that locates failures in no section; in format=lines locate reads the section REGEX a test writes".to_owned(),
                );
            }
            if let Some(locate) = &test.locate {
                self.regex(
                    locate.as_str(),
                    &format!("the locate of a test in parser {name}"),
                    site,
                    &["path"],
                    &[],
                    Some(&["path", "line", "column"]),
                );
            }
            if let Some(dir) = &test.dir {
                self.field(name, "dir", dir, format, &prefixes, site);
            }
        }
        if let Some(total) = &parser.total {
            let paths = [&total.passed, &total.failed, &total.skipped, &total.total];
            match (format, &total.r#match) {
                (ParserFormat::Lines, Some(expression)) => {
                    self.regex(
                        expression.as_str(),
                        &format!("the total of parser {name}"),
                        site,
                        &[],
                        &["passed", "failed", "skipped", "total"],
                        Some(&["passed", "failed", "skipped", "total"]),
                    );
                    if paths.iter().any(|path| path.is_some()) || !total.r#where.is_empty() {
                        shape(
                            self,
                            "gives its total field paths; in format=lines a total is total REGEX".to_owned(),
                        );
                    }
                }
                (ParserFormat::Lines, None) => shape(
                    self,
                    "writes a total with no expression; in format=lines a total is total REGEX".to_owned(),
                ),
                (_, Some(_)) => shape(
                    self,
                    "writes a total with an expression; in format=json a total is total { passed \"PATH\"; … }".to_owned(),
                ),
                (_, None) => {
                    if paths.iter().all(|path| path.is_none()) {
                        shape(
                            self,
                            "writes a total that reads no count; write passed, failed, skipped or total".to_owned(),
                        );
                    }
                }
            }
        }
    }

    fn field(
        &mut self,
        parser: &str,
        field: &str,
        source: &FieldSource,
        format: ParserFormat,
        prefixes: &Names,
        site: &Site,
    ) {
        let problem = match (format, &source.path) {
            (ParserFormat::Lines, Some(_)) => Some(format!(
                "gives {field} a field path; in format=lines the value is the group of that name"
            )),
            (ParserFormat::Json, None) if source.default.is_none() => {
                Some(format!("gives {field} neither a field path nor a default"))
            }
            _ => None,
        };
        if let Some(problem) = problem {
            self.report(
                &diagnostics::PARSER_SHAPE,
                format!("parser {parser} {problem}"),
                site,
            );
        }
        for like in &source.likes {
            self.regex(
                like.regex.as_str(),
                &format!("a like of {field} in parser {parser}"),
                site,
                &[],
                &[],
                None,
            );
        }
        let place = format!("{field} of parser {parser}");
        for prefix in [&source.prefix, &source.strip_prefix].into_iter().flatten() {
            self.placeholders(prefix.as_str(), &place, prefixes, site);
        }
    }

    // ---- actions --------------------------------------------------------

    fn action(&mut self, effective: &EffectiveAction, site: &Site) {
        let name = effective.name.as_str();
        let action = &effective.action;
        self.forms(name, action, site);
        self.verdicts(name, action, site);
        self.group(name, action, site);
        self.handed(name, action, site);
        let tool = action.tool.as_ref().map(|tool| tool.written().to_owned());
        let probed = tool
            .as_deref()
            .and_then(|tool| self.declared.tool(tool))
            .is_some_and(|tool| tool.tool.version.is_some());
        for group in action
            .args
            .iter()
            .chain(action.work.iter().flat_map(|work| &work.args))
        {
            for condition in [&group.when, &group.unless].into_iter().flatten() {
                self.condition(
                    &format!("args {} of {name}", group.name),
                    condition.as_str(),
                    action,
                    probed,
                    site,
                );
            }
        }
        for requirement in &action.requires {
            if let Some(when) = &requirement.when {
                self.condition(
                    &format!("a require of {name}"),
                    when.as_str(),
                    action,
                    probed,
                    site,
                );
            }
        }
        for need in &action.tool_needs {
            if let Some(when) = &need.when {
                self.condition(
                    &format!("needs-tool of {name}"),
                    when.as_str(),
                    action,
                    probed,
                    site,
                );
            }
        }
        for (key, value) in &action.env {
            for condition in [&value.when, &value.unless].into_iter().flatten() {
                self.condition(
                    &format!("env {key} of {name}"),
                    condition.as_str(),
                    action,
                    probed,
                    site,
                );
            }
        }
        self.options(name, action, site);
        self.concerns(name, action, probed, site);
        self.claims(name, action, site);
        // What an argument, an environment value and a key may name.
        let level = action.on.level;
        let mut common = plain(&[
            "scratch",
            "repo",
            "relmap",
            "group.root",
            "group.id",
            "base",
            "slots",
        ]);
        if action.config.is_some() || !action.config_keys.is_empty() {
            common.insert("config".to_owned());
        }
        let deploy = action.kind == ActionKind::Deploy;
        if deploy {
            common.extend(plain(DEPLOY_PLACEHOLDERS));
        }
        // A claim that reads files names them: `{claim.ignore-file}`.
        for claim in &action.claims {
            if claim.form == ClaimForm::IgnoreFile {
                common.insert(format!("claim.{}", claim.form.member()));
            }
        }
        let member: &[&str] = match level {
            ScopeLevel::Files => &["path", "dir", "schema"],
            ScopeLevel::Dirs => &["dir"],
            ScopeLevel::Units => &["unit.id", "unit.root", "unit.path"],
            ScopeLevel::Workspaces => &["workspace.root", "workspace.path"],
            ScopeLevel::Repo => &[],
            ScopeLevel::Commits => &["commit.sha", "commit.message-file"],
        };
        // Units, workspaces and commits run one invocation each unless
        // grouped, so a member's own values may stand in the command
        // line.
        if matches!(
            level,
            ScopeLevel::Units | ScopeLevel::Workspaces | ScopeLevel::Commits
        ) {
            common.extend(plain(member));
        }
        let lists: &[&str] = match level {
            ScopeLevel::Files => &["members", "files", "request"],
            ScopeLevel::Dirs => &["members", "dirs", "request"],
            ScopeLevel::Units | ScopeLevel::Workspaces | ScopeLevel::Commits => {
                &["members", "request"]
            }
            ScopeLevel::Repo => &["request"],
        };
        for group in &action.args {
            let reserved = group.name.as_str();
            if common.contains(reserved) || member.contains(&reserved) || lists.contains(&reserved)
            {
                self.report(
                    &diagnostics::UNKNOWN_PLACEHOLDER,
                    format!(
                        "args {reserved} of {name} uses {{{reserved}}}, which is a name relmap expands itself; name the group otherwise"
                    ),
                    site,
                );
            }
        }
        let facts = tool
            .as_deref()
            .and_then(|tool| self.declared.tool(tool))
            .map(|tool| facts_of(&tool.tool))
            .unwrap_or_default();
        // A test action with a work block expands the work placeholders
        // in its arguments and environment.
        if action.work.is_some() {
            common.extend(plain(run_model_work::ARG_PLACEHOLDERS));
        }
        // A suite-bound action is handed its cases and may write its
        // records to a file relmap names.
        if !self.declared.suites_of(name).is_empty() {
            common.extend(plain(crate::cases::PLACEHOLDERS));
        }
        // The value of each option the action takes with one, or fixes.
        common.extend(
            action
                .options
                .iter()
                .filter(|option| option.value || option.fixed.is_some())
                .map(|option| format!("option.{}", option.name.as_str())),
        );
        let value_names = Names {
            plain: common.clone(),
            vars: action
                .vars
                .keys()
                .map(|var| var.as_str().to_owned())
                .collect(),
            tools: tool
                .as_deref()
                .map(|tool| self.tool_names(tool))
                .unwrap_or_default()
                .into_iter()
                .chain(
                    action
                        .tool_needs
                        .iter()
                        .flat_map(|need| &need.tools)
                        .flat_map(|tool| self.tool_names(tool.written())),
                )
                .collect(),
            facts,
            captures: effective
                .needs
                .iter()
                .map(|need| local_name(need).to_owned())
                .collect(),
            deploy,
        };
        let mut args_names = value_names.clone();
        args_names.plain.extend(plain(lists));
        let mut form_names = args_names.clone();
        form_names.plain.extend(
            action
                .args
                .iter()
                .chain(action.work.iter().flat_map(|work| &work.args))
                .map(|group| group.name.as_str().to_owned()),
        );
        if let Some(work) = &action.work {
            self.work(name, action, work, &args_names, &value_names, site);
        }
        let mut member_names = value_names.clone();
        member_names.plain.extend(plain(member));
        for arg in &action.member {
            self.placeholders(
                arg.as_str(),
                &format!("member of {name}"),
                &member_names,
                site,
            );
        }
        for group in &action.args {
            for arg in &group.args {
                self.placeholders(
                    arg.as_str(),
                    &format!("args {} of {name}", group.name),
                    &args_names,
                    site,
                );
            }
        }
        for (key, value) in &action.env {
            for text in [&value.value, &value.append, &value.prepend]
                .into_iter()
                .flatten()
            {
                self.placeholders(text, &format!("env {key} of {name}"), &value_names, site);
            }
            if value.sep.is_some() && value.append.is_none() && value.prepend.is_none() {
                self.report(
                    &diagnostics::CONFIGURE_FIELD,
                    format!(
                        "env {key} of {name} writes sep without append or prepend, which are what it separates"
                    ),
                    site,
                );
            }
        }
        for key in &action.exclusive {
            self.placeholders(
                key.as_str(),
                &format!("exclusive of {name}"),
                &value_names,
                site,
            );
        }
        self.requirements(
            &format!("action {name}"),
            &action.requires,
            &value_names,
            site,
        );
        for (var, declared) in &action.vars {
            for reader in &declared.readers {
                if reader
                    .method
                    .is_some_and(|method| method.member() == "line")
                    && let Some(expression) = reader.operands.get(1)
                {
                    self.regex(
                        expression,
                        &format!("the line reader of var {var} in {name}"),
                        site,
                        &[],
                        &[],
                        None,
                    );
                }
            }
        }
        let forms = [
            ("check", &action.check),
            ("fix", &action.fix),
            ("run", &action.run),
            ("probe", &action.probe),
            ("plan", &action.plan),
            ("apply", &action.apply),
            ("drift", &action.drift),
            ("destroy", &action.destroy),
        ];
        for (form, invocation) in forms {
            if let Some(invocation) = invocation {
                self.invocation(name, form, invocation, &form_names, site);
            }
        }
    }

    /// The repository-level `work` nodes: one a layer, and a resolver
    /// whose arguments take the work references of a run and nothing
    /// else.
    fn work_nodes(&mut self) {
        let declared = self.declared;
        let mut seen: BTreeMap<crate::Layer, &Site> = BTreeMap::new();
        for (layer, work) in declared.works() {
            if layer != crate::Layer::Core {
                if let Some(first) = seen.get(&layer) {
                    let at = Path::new(first.path()).strip_prefix(self.root).map_or_else(
                        |_| first.path().to_owned(),
                        |rest| rest.to_string_lossy().into_owned(),
                    );
                    self.report(
                        &diagnostics::WORK_DECLARATION,
                        format!(
                            "work: the {} layer has a work node already (at {at}); a layer writes one",
                            layer.as_str(),
                        ),
                        &work.site,
                    );
                } else {
                    seen.insert(layer, &work.site);
                }
            }
            let Some(resolve) = &work.value.resolve else {
                continue;
            };
            let named: Vec<String> = resolve
                .args
                .iter()
                .flat_map(|arg| placeholders(arg.as_str()))
                .map(str::to_owned)
                .collect();
            if !named.iter().any(|name| name == "ref") {
                self.report(
                    &diagnostics::WORK_DECLARATION,
                    format!(
                        "work: the run of resolve holds no {}, so the resolver is never given a work reference",
                        run_model_work::REF
                    ),
                    &work.site,
                );
            }
            for name in named.iter().filter(|name| *name != "ref") {
                self.report(
                    &diagnostics::WORK_DECLARATION,
                    format!(
                        "work: the run of resolve names {{{name}}}; {} is the one placeholder it expands",
                        run_model_work::REF
                    ),
                    &work.site,
                );
            }
        }
    }

    /// A work block: test names that compile, place rules each of one
    /// method's shape, and placeholders their places expand.
    fn work(
        &mut self,
        name: &str,
        action: &Action,
        work: &map_kdl::types::WorkSpec,
        args_names: &Names,
        value_names: &Names,
        site: &Site,
    ) {
        use map_kdl::types::{EditMethod, EditOp, PlaceMethod};
        let shape = |vet: &mut Self, reason: String| {
            vet.report(
                &diagnostics::WORK_DECLARATION,
                format!("the work block of {name}: {reason}"),
                site,
            );
        };
        if action.kind != ActionKind::Test {
            shape(
                self,
                "only a test action runs work tests; make it kind=test or drop the block"
                    .to_owned(),
            );
        }
        // A project runs where it lies, as a whole, and its tool names
        // its tests: it needs no test names and no place rule, and takes
        // neither.
        let projects = !work.projects.is_empty();
        for project in &work.projects {
            if project.is_empty() || project.contains('/') || project == "." || project == ".." {
                shape(
                    self,
                    format!(
                        "project \"{project}\" is not a file name; a project is the directory that holds a file of that name"
                    ),
                );
            }
        }
        if projects && (!work.test_names.is_empty() || !work.places.is_empty()) {
            shape(
                self,
                "a project runs where it lies and its tool names its tests: drop the test-names and place rules beside project, or move them to an action of their own".to_owned(),
            );
        }
        if projects && !self.declared.suites_of(name).is_empty() {
            shape(
                self,
                "the action is bound to a suite, whose engine is handed work cases: it runs no project".to_owned(),
            );
        }
        // A suite-bound action takes work cases, which its suite's
        // discovery finds: it needs no test names.
        if !projects && work.test_names.is_empty() && self.declared.suites_of(name).is_empty() {
            shape(
                self,
                "it declares no test-names, so no work file is ever a work test of it".to_owned(),
            );
        }
        for names in &work.test_names {
            self.regex(
                &format!("(?m){}", names.pattern.as_str()),
                &format!("test-names of the work block of {name}"),
                site,
                &[],
                &[],
                None,
            );
        }
        if !projects && work.places.is_empty() {
            shape(
                self,
                "it declares no place rule, so no work test of it is ever placed".to_owned(),
            );
        }
        // A suite's engine runs in the repository and reads each work
        // case where it lies: nothing is placed for it, and a work copy
        // of the whole tree is no place to run a suite.
        if !self.declared.suites_of(name).is_empty()
            && work
                .places
                .iter()
                .any(|place| place.method != PlaceMethod::Template)
        {
            shape(
                self,
                "the action is bound to a suite, whose work cases are handed to the engine where they lie: write place template, not overlay or copy"
                    .to_owned(),
            );
        }
        for group in &work.args {
            for arg in &group.args {
                self.placeholders(
                    arg.as_str(),
                    &format!("args {} of the work block of {name}", group.name),
                    args_names,
                    site,
                );
            }
        }
        for (key, value) in &work.env {
            self.placeholders(
                &value.value,
                &format!("env {key} of the work block of {name}"),
                value_names,
                site,
            );
        }
        let vars: BTreeSet<String> = action
            .vars
            .keys()
            .chain(work.vars.keys())
            .map(|var| var.as_str().to_owned())
            .collect();
        let item_names = Names {
            plain: plain(run_model_work::ITEM_PLACEHOLDERS),
            vars: vars.clone(),
            ..Names::default()
        };
        let name_names = Names {
            plain: plain(&["work.stem", "work.name"]),
            vars,
            ..Names::default()
        };
        for (number, place) in work.places.iter().enumerate() {
            let method = match place.method {
                PlaceMethod::Overlay => "overlay",
                PlaceMethod::Template => "template",
                PlaceMethod::Copy => "copy",
            };
            let which = format!("place {method} (rule {})", number + 1);
            for condition in &place.when {
                let ok = condition
                    .split_once(' ')
                    .is_some_and(|(head, rest)| head == "path" && !rest.trim().is_empty());
                if !ok {
                    self.report(
                        &diagnostics::UNKNOWN_CONDITION,
                        format!(
                            "{which} of the work block of {name} tests \"{condition}\", which is no condition; write path GLOB"
                        ),
                        site,
                    );
                }
            }
            let mut wrong: Vec<&str> = Vec::new();
            match place.method {
                PlaceMethod::Overlay => {
                    if place.mapping.is_none() {
                        shape(self, format!("{which} needs mapping json {{ object KEY }}"));
                    }
                    if place.name.is_none() {
                        shape(
                            self,
                            format!(
                                "{which} needs a name: an overlay places a file beside the ones it must not shadow"
                            ),
                        );
                    }
                    if !place.files.is_empty() {
                        wrong.push("file");
                    }
                    if !place.edits.is_empty() {
                        wrong.push("edit");
                    }
                }
                PlaceMethod::Template => {
                    if place.files.is_empty() {
                        shape(self, format!("{which} renders no file"));
                    }
                    if place.mapping.is_some() {
                        wrong.push("mapping");
                    }
                    if place.name.is_some() {
                        wrong.push("name");
                    }
                    if !place.edits.is_empty() {
                        wrong.push("edit");
                    }
                }
                PlaceMethod::Copy => {
                    if place.mapping.is_some() {
                        wrong.push("mapping");
                    }
                }
            }
            if let Some(qualify) = &place.qualify {
                let names = Names {
                    plain: plain(&["work.stem", "work.name", "work.parent", "unit.path"]),
                    vars: name_names.vars.clone(),
                    ..Names::default()
                };
                self.placeholders(
                    qualify.path.as_str(),
                    &format!("the qualify of {which} of {name}"),
                    &names,
                    site,
                );
                if qualify.separator.is_empty() {
                    shape(
                        self,
                        format!("the qualify of {which} has an empty separator"),
                    );
                }
            }
            for node in wrong {
                shape(self, format!("{which} cannot hold {node}"));
            }
            if let Some(placed) = &place.name {
                self.placeholders(
                    placed.as_str(),
                    &format!("the name of {which} of {name}"),
                    &name_names,
                    site,
                );
                if placed.as_str().contains('/') {
                    shape(
                        self,
                        format!(
                            "the name of {which} holds a /: a work file is placed in the directory it mirrors"
                        ),
                    );
                }
            }
            // A copy renders its files per work test, from its unit's
            // root, with the item's values; a template renders them into
            // the scratch by plain name.
            let copy = place.method == PlaceMethod::Copy;
            for file in &place.files {
                let allowed = if copy {
                    run_model_work::ITEM_PLACEHOLDERS
                } else {
                    run_model_work::TEMPLATE_PLACEHOLDERS
                };
                let text = format!("{}\n{}", file.name, file.lines.join("\n"));
                for placeholder in run_model_work::template_names(&text) {
                    let var = copy
                        && placeholder
                            .strip_prefix("var.")
                            .is_some_and(|var| name_names.vars.contains(var));
                    if !allowed.contains(&placeholder.as_str()) && !var {
                        self.report(
                            &diagnostics::UNKNOWN_PLACEHOLDER,
                            format!(
                                "file {} of {which} of {name} uses {{%{placeholder}%}}, which names nothing a template expands; it expands {}",
                                file.name,
                                allowed.join(", ")
                            ),
                            site,
                        );
                    }
                }
                let plain_name = !file.name.contains('/')
                    && (!file.name.starts_with('.') || file.name.len() >= 3);
                let inside =
                    !file.name.starts_with('/') && !file.name.split('/').any(|part| part == "..");
                if (!copy && !plain_name) || (copy && !inside) {
                    shape(
                        self,
                        format!("file {} of {which} is no plain file name", file.name),
                    );
                }
            }
            for edit in &place.edits {
                let what = format!("edit of {which} of {name}");
                for file in std::iter::once(&edit.file).chain(&edit.fallbacks) {
                    self.placeholders(file.as_str(), &what, &item_names, site);
                }
                match edit.method {
                    EditMethod::AppendLine => {
                        match &edit.text {
                            Some(text) => self.placeholders(text, &what, &item_names, site),
                            None => shape(self, format!("{what}: append-line needs the line")),
                        }
                        if !edit.ops.is_empty() {
                            shape(self, format!("{what}: append-line takes no operation"));
                        }
                    }
                    EditMethod::Json | EditMethod::Toml => {
                        let format = if edit.method == EditMethod::Json {
                            file_model::Format::Json
                        } else {
                            file_model::Format::Toml
                        };
                        if edit.text.is_some() {
                            shape(
                                self,
                                format!(
                                    "{what}: a {} edit takes operations, not a line",
                                    format.as_str()
                                ),
                            );
                        }
                        if edit.ops.is_empty() {
                            shape(
                                self,
                                format!("{what}: a {} edit names no operation", format.as_str()),
                            );
                        }
                        // Every string an operation writes takes the item's
                        // placeholders.
                        let mut strings: Vec<String> = Vec::new();
                        for op in &edit.ops {
                            match op {
                                EditOp::Merge(merge) => {
                                    if let Ok(value) =
                                        file_model::read_fragment(format, &merge.fragment)
                                    {
                                        strings
                                            .extend(value.strings().into_iter().map(str::to_owned));
                                    }
                                }
                                EditOp::Set(set) => scalar_string(&set.value, &mut strings),
                                EditOp::Append(append) => {
                                    append
                                        .values
                                        .iter()
                                        .for_each(|value| scalar_string(value, &mut strings));
                                    item_strings(format, &append.items, &mut strings);
                                }
                                EditOp::Remove(remove) => {
                                    remove
                                        .values
                                        .iter()
                                        .for_each(|value| scalar_string(value, &mut strings));
                                    item_strings(format, &remove.items, &mut strings);
                                }
                                EditOp::Delete(_) => {}
                            }
                        }
                        for text in &strings {
                            self.placeholders(text, &what, &item_names, site);
                        }
                        for op in &edit.ops {
                            let pointer = match op {
                                EditOp::Merge(merge) => {
                                    if let Err(error) =
                                        file_model::read_fragment(format, &merge.fragment)
                                    {
                                        shape(
                                            self,
                                            format!(
                                                "{what}: the merge fragment does not read as {}: {error}",
                                                format.as_str()
                                            ),
                                        );
                                    }
                                    None
                                }
                                EditOp::Set(set) => Some(&set.pointer),
                                EditOp::Delete(delete) => Some(&delete.pointer),
                                EditOp::Append(append) => {
                                    for error in item_errors(format, &append.items, &what) {
                                        shape(self, error);
                                    }
                                    Some(&append.pointer)
                                }
                                EditOp::Remove(remove) => {
                                    for error in item_errors(format, &remove.items, &what) {
                                        shape(self, error);
                                    }
                                    Some(&remove.pointer)
                                }
                            };
                            if let Some(pointer) = pointer
                                && let Err(error) = file_model::value::segments(pointer)
                            {
                                shape(self, format!("{what}: {error}"));
                            }
                        }
                    }
                }
            }
        }
    }

    fn forms(&mut self, name: &str, action: &Action, site: &Site) {
        let problem = |vet: &mut Self, reason: &str| {
            vet.report(
                &diagnostics::ACTION_FORMS,
                format!("action {name} {reason}"),
                site,
            );
        };
        let kind = action.kind;
        let checks = matches!(
            kind,
            ActionKind::Format | ActionKind::Lint | ActionKind::Typecheck
        );
        let deploy_forms = [
            ("probe", action.probe.is_some()),
            ("plan", action.plan.is_some()),
            ("apply", action.apply.is_some()),
            ("drift", action.drift.is_some()),
            ("destroy", action.destroy.is_some()),
        ];
        if kind == ActionKind::Deploy {
            for (form, given) in [
                ("probe", action.probe.is_some()),
                ("apply", action.apply.is_some()),
            ] {
                if !given {
                    problem(
                        self,
                        &format!("has no {form} form, which a deploy action needs"),
                    );
                }
            }
            for (form, given) in [
                ("check", action.check.is_some()),
                ("fix", action.fix.is_some()),
                ("run", action.run.is_some()),
            ] {
                if given {
                    problem(
                        self,
                        &format!(
                            "has a {form} form; a deploy action has probe, plan, apply and drift"
                        ),
                    );
                }
            }
            if action.on.level != ScopeLevel::Repo {
                problem(self, "is a deploy action, which runs on repo");
            }
            for invocation in [&action.plan, &action.apply, &action.drift, &action.destroy]
                .into_iter()
                .flatten()
            {
                if invocation
                    .outcomes
                    .iter()
                    .any(|outcome| outcome.class.member() == "absent")
                {
                    problem(self, "writes outcome absent outside its probe form");
                }
            }
            return;
        }
        for (form, given) in deploy_forms {
            if given {
                problem(
                    self,
                    &format!("has a {form} form, which only a deploy action has"),
                );
            }
        }
        if [&action.check, &action.fix, &action.run]
            .into_iter()
            .flatten()
            .any(|invocation| {
                invocation
                    .outcomes
                    .iter()
                    .any(|outcome| outcome.class.member() == "absent")
            })
        {
            problem(
                self,
                "writes outcome absent, which only a deploy probe reads",
            );
        }
        if action.check.is_none() && action.run.is_none() {
            problem(self, "has neither a check nor a run form");
        } else if checks && action.check.is_none() {
            problem(
                self,
                "has no check form, which a format, lint or typecheck action is read by",
            );
        } else if !checks && action.run.is_none() {
            problem(
                self,
                "has no run form, which a test, build, generate, install or run action is run by",
            );
        }
        if checks && action.run.is_some() {
            problem(
                self,
                "has a run form; a format, lint or typecheck action has check and fix",
            );
        }
        if action.fix.is_some() && !matches!(kind, ActionKind::Format | ActionKind::Lint) {
            problem(self, "has a fix form; only a format or lint action fixes");
        }
        if !action.outputs.is_empty() && kind != ActionKind::Generate {
            problem(self, "declares outputs; only a generate action owns files");
        }
        for input in action
            .inputs
            .iter()
            .filter(|input| input.contains(['{', '}']))
        {
            if input != crate::model::VERSION_FILES {
                problem(
                    self,
                    &format!(
                        "declares input {input}; the one placeholder an input takes is {}",
                        crate::model::VERSION_FILES
                    ),
                );
            }
        }
        if !action.attach.is_empty() && action.on.level != ScopeLevel::Repo {
            problem(
                self,
                "declares attach; only an action on the repository is attached to units",
            );
        }
        if !action.references.is_empty() && action.on.level != ScopeLevel::Files {
            problem(
                self,
                "declares references; only an action on files reads them in its members",
            );
        }
        if !action.member.is_empty() && action.on.level == ScopeLevel::Repo {
            problem(
                self,
                "declares member, and an action on the repository has none",
            );
        }
    }

    /// A test action must read test verdicts: a run counts what it
    /// executed, and an exit code counts nothing.
    fn verdicts(&mut self, name: &str, action: &Action, site: &Site) {
        if action.kind != ActionKind::Test {
            return;
        }
        let Some(run) = &action.run else {
            return;
        };
        // An engine that speaks the case protocol writes its verdicts
        // as records relmap reads itself.
        let speaks = self.declared.suites_of(name).iter().any(|suite| {
            self.declared
                .suite(suite)
                .is_some_and(|suite| suite.value.protocol.is_some())
        });
        if speaks {
            return;
        }
        let mut named = Vec::new();
        for parse in &run.parses {
            let written = parse.parser.written();
            let Some(parser) = self.declared.parser(written) else {
                // An undeclared parser is reported where it is named.
                return;
            };
            let parser = &parser.value;
            if !parser.tests.is_empty()
                || matches!(parser.format, ParserFormat::Junit | ParserFormat::Adapter)
            {
                return;
            }
            named.push(written.to_owned());
        }
        let parsers = if named.is_empty() {
            "no parser".to_owned()
        } else {
            named.join(", ")
        };
        self.report(
            &diagnostics::TEST_WITHOUT_VERDICTS,
            format!(
                "test action {name} reads its output only with {parsers}, which read no test verdict; give it a parser with test rules, a junit report or an adapter, or make it kind=run"
            ),
            site,
        );
    }

    /// An action on files or directories whose forms hand its tool none
    /// of them runs over its whole group whatever is asked: every narrower
    /// request widens it. That is worth saying unless `narrow` says it.
    fn handed(&mut self, name: &str, action: &Action, site: &Site) {
        let level = action.on.level;
        if !matches!(level, ScopeLevel::Files | ScopeLevel::Dirs) || action.narrow.is_some() {
            return;
        }
        // A directory that is its own group and the task's working
        // directory is handed by where the tool runs.
        if level == ScopeLevel::Dirs
            && action.group.is_none()
            && action
                .cwd
                .as_ref()
                .is_none_or(|cwd| cwd.as_str() == "group")
        {
            return;
        }
        let group = |wanted: &str| {
            action
                .args
                .iter()
                .find(|group| group.name.as_str() == wanted)
                .map(|group| {
                    group
                        .args
                        .iter()
                        .map(|arg| arg.as_str().to_owned())
                        .collect()
                })
        };
        for (form, invocation) in [
            ("check", &action.check),
            ("fix", &action.fix),
            ("run", &action.run),
        ] {
            let Some(invocation) = invocation else {
                continue;
            };
            let argv: Vec<&str> = std::iter::once(invocation.program.as_str())
                .chain(invocation.args.iter().map(|arg| arg.as_str()))
                .collect();
            if crate::expand::hands_members(
                &argv,
                level == ScopeLevel::Files,
                level == ScopeLevel::Dirs,
                &group,
            ) {
                continue;
            }
            let lists = if level == ScopeLevel::Files {
                "{files}"
            } else {
                "{dirs}"
            };
            self.report(
                &diagnostics::MEMBERS_NOT_HANDED,
                format!(
                    "the {form} form of {name} hands its tool none of the {} it selects (no {lists} or {{members}}): it runs over its whole group, and a narrower request is widened; hand them, or declare `narrow widen` or `narrow skip`",
                    if level == ScopeLevel::Files { "files" } else { "directories" }
                ),
                site,
            );
        }
    }

    fn group(&mut self, name: &str, action: &Action, site: &Site) {
        let Some(group) = &action.group else {
            return;
        };
        let group = group.as_str();
        let level = action.on.level;
        let problem = if level == ScopeLevel::Repo {
            Some("groups nothing: an action on the repository is one invocation")
        } else if group == "config" {
            action
                .config
                .is_none()
                .then_some("needs the config node the action lacks")
        } else if self.catalog.is_workspace_kind(group) {
            None
        } else if self.catalog.is_component_kind(group) {
            (level == ScopeLevel::Workspaces)
                .then_some("is a unit kind, and workspaces group only by a workspace kind")
        } else {
            Some("is neither config nor a unit or workspace kind")
        };
        if let Some(problem) = problem {
            self.report(
                &diagnostics::UNKNOWN_GROUP,
                format!("action {name} groups by {group}, which {problem}"),
                site,
            );
        }
    }

    /// An action's options: each declared once, and `filter`, which
    /// `relmap test --filter EXPR` gives, with a value.
    fn options(&mut self, name: &str, action: &Action, site: &Site) {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for option in &action.options {
            let option_name = option.name.as_str();
            if !seen.insert(option_name) {
                self.report(
                    &diagnostics::OPTION_SHAPE,
                    format!("{name} declares the option {option_name} twice"),
                    site,
                );
            }
            if option.value && option.fixed.is_some() {
                self.report(
                    &diagnostics::OPTION_SHAPE,
                    format!(
                        "{name} declares the option {option_name} with value=#true and fixed; a fixed option carries its value: drop value=#true"
                    ),
                    site,
                );
            }
            if option_name == "filter" && !option.value && option.fixed.is_none() {
                self.report(
                    &diagnostics::OPTION_SHAPE,
                    format!(
                        "{name} declares the option filter as a switch; relmap test --filter EXPR gives it a value: write option filter value=#true"
                    ),
                    site,
                );
            }
        }
    }

    /// A condition of `args`, `require` or `concern`, at `place`.
    fn condition(
        &mut self,
        place: &str,
        condition: &str,
        declared: &Action,
        probed: bool,
        site: &Site,
    ) {
        let condition = condition.trim();
        let parts: Vec<&str> = condition.split(" and ").collect();
        if parts.len() > 1 {
            for part in parts {
                self.condition(place, part, declared, probed, site);
            }
            return;
        }
        if let Some(negated) = condition.strip_prefix("not ") {
            self.condition(place, negated, declared, probed, site);
            return;
        }
        let configured = declared.config.is_some() || !declared.config_keys.is_empty();
        let (head, rest) = condition.split_once(' ').unwrap_or((condition, ""));
        let problem = match (head, rest) {
            ("config", "") => (!configured).then_some("needs the config node the action lacks"),
            ("fix", "") => declared
                .fix
                .is_none()
                .then_some("needs the fix form the action lacks"),
            ("narrowed", "") => None,
            ("work", "") => None,
            ("file", path) if !path.is_empty() => None,
            ("var", name) if !name.is_empty() && !name.contains(' ') => (!declared
                .vars
                .keys()
                .any(|declared| declared.as_str() == name))
            .then_some("names a variable the action does not declare"),
            ("version", bound) if is_version_bound(bound) => {
                (!probed).then_some("needs a tool with a version probe")
            }
            ("claim", form) if !form.is_empty() && !form.contains(' ') => (!declared
                .claims
                .iter()
                .any(|claim| claim.form.member() == form))
            .then_some("names a claim form the action does not declare"),
            ("option", option) if !option.is_empty() && !option.contains(' ') => (!declared
                .options
                .iter()
                .any(|declared| declared.name.as_str() == option))
            .then_some("names an option the action does not declare: declare it with option NAME"),
            ("json" | "toml" | "yaml", rest)
                if rest.split(' ').filter(|word| !word.is_empty()).count() >= 2 =>
            {
                (rest.starts_with("{config} ") && !configured)
                    .then_some("reads {config}, which needs the config node the action lacks")
            }
            _ => Some(
                "is no condition; write config, fix, narrowed, work, file PATH, var NAME, version >=N, claim FORM, option NAME or json|toml|yaml FILE POINTER [equals=VALUE], each optionally after not, several joined by and",
            ),
        };
        if let Some(problem) = problem {
            self.report(
                &diagnostics::UNKNOWN_CONDITION,
                format!("{place} tests \"{condition}\", which {problem}"),
                site,
            );
        }
    }

    /// An action's concerns: a condition that reads, rules that compile,
    /// and a selection that can serve a file.
    fn concerns(&mut self, name: &str, action: &Action, probed: bool, site: &Site) {
        let level = action.on.level;
        let by_file = matches!(level, ScopeLevel::Files | ScopeLevel::Dirs);
        if !action.covers.is_empty() && by_file {
            self.report(
                &diagnostics::CONCERN_SHAPE,
                format!(
                    "concern {} of {name} takes covers, which only an action on units, workspaces or the repository reads: an action on files serves the files it selects",
                    action
                        .concerns
                        .first()
                        .map_or("-", |concern| concern.name.as_str())
                ),
                site,
            );
        }
        for concern in &action.concerns {
            let concern_name = concern.name.as_str();
            if !by_file && action.covers.is_empty() {
                self.report(
                    &diagnostics::CONCERN_SHAPE,
                    format!(
                        "concern {concern_name} of {name} never serves a file: an action on {} names the classes of its files it serves with covers",
                        level.member()
                    ),
                    site,
                );
            }
            if let Some(when) = &concern.when {
                self.condition(
                    &format!("concern {concern_name} of {name}"),
                    when.as_str(),
                    action,
                    probed,
                    site,
                );
            }
            for rule in &concern.rules {
                self.regex(
                    rule.as_str(),
                    &format!("rule of concern {concern_name} in {name}"),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
        }
    }

    /// Each claim states what its form reads, and nothing else.
    fn claims(&mut self, name: &str, action: &Action, site: &Site) {
        let configured = action.config.is_some() || !action.config_keys.is_empty();
        for claim in &action.claims {
            let form = claim.form;
            let mut problems: Vec<&str> = Vec::new();
            let only = |written: bool, forms: &[ClaimForm]| written && !forms.contains(&form);
            if form != ClaimForm::Probe && claim.target.is_none() {
                problems.push(if form == ClaimForm::IgnoreFile {
                    "names no ignore file"
                } else {
                    "names no pointer into the configuration"
                });
            }
            if form == ClaimForm::Probe && claim.target.is_some() {
                problems.push("takes no value; its command says what it reads");
            }
            if form == ClaimForm::Probe && claim.run.is_none() {
                problems.push("needs a run command the tool lists its files with");
            }
            if form != ClaimForm::Probe && (claim.run.is_some() || !claim.parses.is_empty()) {
                problems.push("runs nothing; only claim probe has run and parse");
            }
            if only(!claim.at.is_empty(), &[ClaimForm::IgnoreFile]) {
                problems.push("takes no at; only claim ignore-file is looked for in directories");
            }
            if only(
                claim.order.is_some() || claim.dirs || claim.outermost || claim.spare_config,
                &[ClaimForm::Includes],
            ) {
                problems.push(
                    "takes no order, dirs, outermost or spare-config; only claim includes does",
                );
            }
            if only(
                claim.equals.is_some()
                    || claim.matches.is_some()
                    || claim.lacks.is_some()
                    || claim.then.is_some()
                    || !claim.classes.is_empty()
                    || !claim.globs.is_empty(),
                &[ClaimForm::Switch],
            ) {
                problems.push(
                    "takes no equals, matches, lacks, then, classes or glob; only claim switch does",
                );
            }
            if only(
                claim.base.is_some() || claim.file.is_some(),
                &[ClaimForm::Includes, ClaimForm::Excludes, ClaimForm::Switch],
            ) {
                problems.push(
                    "takes no base or file; only includes, excludes and switch read a list or value",
                );
            }
            let tests = [
                claim.equals.is_some(),
                claim.matches.is_some(),
                claim.lacks.is_some(),
            ];
            if tests.iter().filter(|written| **written).count() > 1 {
                problems.push("tests its value one way: equals, matches or lacks");
            }
            if form == ClaimForm::Switch
                && matches!(claim.then, Some(ClaimThen::Drop | ClaimThen::Keep))
                && claim.classes.is_empty()
                && claim.globs.is_empty()
            {
                problems.push("names no classes or glob to drop or keep; write them, or then none");
            }
            let reads_config = matches!(
                form,
                ClaimForm::Includes | ClaimForm::Excludes | ClaimForm::Switch | ClaimForm::Extends
            ) && claim.file.is_none();
            if reads_config && !configured {
                problems.push(
                    "reads the action's configuration, which it does not name: write config or config-key, or file",
                );
            }
            for pattern in [&claim.matches, &claim.lacks].into_iter().flatten() {
                self.regex(
                    pattern.as_str(),
                    &format!("claim {} of {name}", form.member()),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
            for problem in problems {
                self.report(
                    &diagnostics::CLAIM_SHAPE,
                    format!("claim {} of {name} {problem}", form.member()),
                    site,
                );
            }
        }
    }

    fn invocation(
        &mut self,
        action: &str,
        form: &str,
        invocation: &Invocation,
        names: &Names,
        site: &Site,
    ) {
        let place = format!("{form} of {action}");
        self.placeholders(invocation.program.as_str(), &place, names, site);
        for arg in &invocation.args {
            self.placeholders(arg.as_str(), &place, names, site);
        }
        for outcome in &invocation.outcomes {
            if let Some(expression) = &outcome.r#match {
                self.regex(
                    expression.as_str(),
                    &format!("an outcome of {place}"),
                    site,
                    &[],
                    &[],
                    None,
                );
            }
            if outcome.exit.is_none() && outcome.r#match.is_none() {
                self.report(
                    &diagnostics::ACTION_FORMS,
                    format!(
                        "action {action} writes an outcome of its {form} form with neither exit nor match"
                    ),
                    site,
                );
            }
        }
        let rewrite = Names {
            plain: plain(&["path", "name", "dir", "group.root", "group.id"]),
            ..Names::default()
        };
        for parse in &invocation.parses {
            if let Some(path) = &parse.path {
                self.placeholders(
                    path.as_str(),
                    &format!("path of a parse in {place}"),
                    &rewrite,
                    site,
                );
            }
        }
    }

    // ---- configure ------------------------------------------------------

    /// Each `accept` of an action's findings names a file of the
    /// repository, the digest of its bytes and a reason.
    fn accepts(&mut self, owner: &str, accepts: &[map_kdl::types::FindingAccept], site: &Site) {
        for accept in accepts {
            let file = accept.file.as_ref().map(|file| file.as_str());
            let shown = file.map_or_else(|| "(no file)".to_owned(), |file| format!("{file:?}"));
            let reason = match (file, &accept.sha256, &accept.reason) {
                (None, _, _) => Some("names no file: write file=\"PATH\"".to_owned()),
                (_, None, _) => Some(
                    "is not bound to the file's content: write sha256= of its bytes, so that an edit makes it stale"
                        .to_owned(),
                ),
                (_, _, None) => Some("gives no reason: write reason=\"…\"".to_owned()),
                (Some(file), _, _) if !self.root.join(file).is_file() => {
                    Some("names no file of the repository; remove the acceptance".to_owned())
                }
                _ => None,
            };
            if let Some(reason) = reason {
                self.report(
                    &diagnostics::FINDING_ACCEPT_SHAPE,
                    format!("accept {shown} of {owner} {reason}"),
                    site,
                );
            }
        }
    }

    fn configures(&mut self) {
        let declared = self.declared;
        let libraries: BTreeSet<&str> = declared
            .library_namespaces()
            .chain(declared.own_namespaces())
            .collect();
        let carried = declared.carried_profiles();
        for (name, _) in declared.tools() {
            let Some(effective) = declared.tool(name) else {
                continue;
            };
            let Some(carries) = &effective.tool.carries_library else {
                continue;
            };
            let profile = carries.profile.as_str();
            let site = &effective.configured.last().map_or_else(
                || declared.declared_tool(name).map(|tool| tool.site.clone()),
                |(_, site)| Some(site.clone()),
            );
            let Some(site) = site else {
                continue;
            };
            let problem = if carries.args.is_empty() {
                Some("names no argument that makes the tool print its carried library".to_owned())
            } else if libraries.contains(profile)
                || declared
                    .tools()
                    .any(|(tool, _)| namespace_of(tool) == profile)
            {
                Some(format!(
                    "names the profile {profile}, a namespace the map's own tools hold; a carried library's tools must be named apart"
                ))
            } else if carried.get(profile).is_some_and(|carrier| carrier != name) {
                Some(format!(
                    "names the profile {profile}, which {} carries too",
                    carried[profile]
                ))
            } else {
                None
            };
            if let Some(problem) = problem {
                self.report(
                    &diagnostics::CARRIED_LIBRARY,
                    format!("tool {name} carries-library {problem}"),
                    site,
                );
            }
        }
        for (layer, configure) in declared.configures() {
            let site = &configure.site;
            let value = &configure.value;
            let target = value.target.as_str();
            let library = is_library(site.path());
            let problem = match (library, value.layer) {
                (false, Some(_)) => Some(format!(
                    "writes layer; a map document's layer is {}, as its place decides",
                    layer.as_str()
                )),
                (true, None) => Some(
                    "writes no layer; a library says layer=core, ecosystem or structure".to_owned(),
                ),
                (true, Some(ConfigureLayer::Repo | ConfigureLayer::Local)) => Some(
                    "writes a layer of the map; a library says layer=core, ecosystem or structure"
                        .to_owned(),
                ),
                _ => None,
            };
            if let Some(problem) = problem {
                self.report(
                    &diagnostics::CONFIGURE_LAYER,
                    format!("configure {target} {problem}"),
                    site,
                );
            }
            let written = written(value);
            let fields = |allowed: &[&str]| -> Vec<&'static str> {
                written
                    .iter()
                    .copied()
                    .filter(|field| !allowed.contains(field))
                    .collect()
            };
            let (kind, refused, reason) = if declared.declared_action(target).is_some() {
                ("action", fields(ACTION_FIELDS), "an action does not have")
            } else if declared.declared_tool(target).is_some() {
                ("tool", fields(TOOL_FIELDS), "a tool does not have")
            } else if declared.declared_file(target).is_some() {
                ("file", fields(FILE_FIELDS), "an owned file does not have")
            } else if !target.contains('.') && libraries.contains(target) {
                (
                    "action",
                    fields(LIBRARY_FIELDS),
                    "cannot be set for every action of a library at once; a library takes except, env, needs and timeout",
                )
            } else if target.contains('.') && carried.contains_key(namespace_of(target)) {
                let literal = value.pins.as_deref().is_none_or(|pins| {
                    matches!(pins, [pin] if pin.capture.is_none()
                        && pin.r#match.is_none()
                        && matches!(pin.source.as_slice(), [one] if is_range(one)))
                });
                if !literal {
                    self.report(
                        &diagnostics::CONFIGURE_FIELD,
                        format!(
                            "configure {target} writes a pin that is not one version or range; a tool of a carried library is pinned by one, inside what the library accepts"
                        ),
                        site,
                    );
                }
                (
                    "carried",
                    fields(&["pin"]),
                    "a tool of a carried library does not take: a map may only narrow what the library accepts, with pin",
                )
            } else {
                self.report(
                    &diagnostics::UNKNOWN_CONFIGURE_TARGET,
                    format!(
                        "configure {target} names no action, tool, owned file or library the map imports"
                    ),
                    site,
                );
                continue;
            };
            for field in refused {
                self.report(
                    &diagnostics::CONFIGURE_FIELD,
                    format!("configure {target} writes {field}, which {reason}"),
                    site,
                );
            }
            // A tool's environment holds for every task of the tool:
            // only an action's sets a variable on a condition.
            if kind == "tool" {
                for (key, env) in value.env.iter().flatten() {
                    if env.value.is_none() || env.sep.is_some() {
                        self.report(
                            &diagnostics::CONFIGURE_FIELD,
                            format!(
                                "configure {target} writes env {key} with append, prepend or sep, which a tool's environment does not take: an action's env does"
                            ),
                            site,
                        );
                    }
                    if env.when.is_some() || env.unless.is_some() {
                        self.report(
                            &diagnostics::CONFIGURE_FIELD,
                            format!(
                                "configure {target} writes env {key} with a condition, which a tool's environment does not take: an action's env does"
                            ),
                            site,
                        );
                    }
                }
            }
            for need in value.needs.iter().flatten() {
                let need = need.as_str();
                let known = if kind == "tool" {
                    declared.declared_tool(need).is_some()
                } else {
                    declared.declared_action(need).is_some()
                };
                if !known {
                    self.report(
                        &diagnostics::UNKNOWN_NEED,
                        format!(
                            "configure {target} needs {need}, which is no {kind} the map imports"
                        ),
                        site,
                    );
                }
            }
            if kind == "tool"
                && let Some(pins) = &value.pins
            {
                self.pins(target, pins, site);
            }
        }
    }

    /// The nodes that stand once: `fail-on` in a map, and a gate of one
    /// kind and a `fix-order` in a namespace.
    fn repeated(&mut self) {
        let declared = self.declared;
        let mut fail_on = declared.fail_on();
        if let Some(first) = fail_on.next() {
            for again in fail_on {
                self.findings.push(
                    Finding::new(
                        &diagnostics::REPEATED_RUN_NODE,
                        "fail-on is declared more than once".to_owned(),
                        again.site.clone(),
                    )
                    .with_earlier(first.site.clone()),
                );
            }
        }
        let mut gates: BTreeMap<(String, &str), &Site> = BTreeMap::new();
        for gate in declared.gates() {
            let key = (
                gate.value.namespace.as_str().to_owned(),
                gate.value.kind.member(),
            );
            if let Some(first) = gates.get(&key) {
                self.findings.push(
                    Finding::new(
                        &diagnostics::REPEATED_RUN_NODE,
                        format!(
                            "gate {} is declared more than once in {}; list everything it blocks in one node",
                            key.1, key.0
                        ),
                        gate.site.clone(),
                    )
                    .with_earlier((*first).clone()),
                );
            } else {
                gates.insert(key, &gate.site);
            }
        }
        let mut orders: BTreeMap<&str, &Site> = BTreeMap::new();
        for order in declared.fix_orders() {
            let namespace = order.value.namespace.as_str();
            if let Some(first) = orders.get(namespace) {
                self.findings.push(
                    Finding::new(
                        &diagnostics::REPEATED_RUN_NODE,
                        format!("fix-order is declared more than once in {namespace}"),
                        order.site.clone(),
                    )
                    .with_earlier((*first).clone()),
                );
            } else {
                orders.insert(namespace, &order.site);
            }
        }
    }

    // ---- tool choice ------------------------------------------------------

    /// Each `choose` names a concern an action in effect serves, and
    /// actions the map has in effect that serve it, or `none` alone.
    fn chooses(&mut self, effective: &[EffectiveAction]) {
        let served: BTreeSet<&str> = effective
            .iter()
            .filter(|action| self.declared.state(&action.name) == Some(State::On))
            .flat_map(|action| {
                action
                    .action
                    .concerns
                    .iter()
                    .map(|concern| concern.name.as_str())
            })
            .collect();
        for choose in self.declared.chooses() {
            let concern = choose.value.concern.as_str();
            let mut problems: Vec<(String, String)> = Vec::new();
            if !served.contains(concern) {
                problems.push((
                    concern.to_owned(),
                    "no action in effect serves as a concern".to_owned(),
                ));
            }
            let none = choose.value.actions.iter().any(|name| name == "none");
            if none && choose.value.actions.len() > 1 {
                problems.push(("none".to_owned(), "cannot stand beside actions".to_owned()));
            }
            for name in choose.value.actions.iter().filter(|name| *name != "none") {
                let reason = match self.declared.state(name) {
                    None => Some("is no action the map imports".to_owned()),
                    Some(State::On) => {
                        let serves = effective.iter().any(|action| {
                            action.name == *name
                                && action
                                    .action
                                    .concerns
                                    .iter()
                                    .any(|declared| declared.name.as_str() == concern)
                        });
                        (!serves).then(|| format!("does not serve {concern}"))
                    }
                    Some(_) => Some("is not in effect; enable it".to_owned()),
                };
                if let Some(reason) = reason {
                    problems.push((name.clone(), reason));
                }
            }
            for (name, reason) in problems {
                self.report(
                    &diagnostics::CHOOSE_UNKNOWN,
                    format!("choose {concern} names {name}, which {reason}"),
                    &choose.site,
                );
            }
        }
    }

    /// Tool choice over the whole tree, as a check of everything would
    /// plan it: two tools claiming one file for a concern that nothing
    /// decides, configurations no claim can read, and classes no action
    /// claims for a concern its actions serve.
    fn choices(&mut self) {
        let mut decls = crate::convert::decls(self.declared, self.catalog);
        let prefix = format!("{}/", self.root.display());
        for choose in &mut decls.chooses {
            if let Some(shown) = choose.site.strip_prefix(&prefix) {
                choose.site = shown.to_owned();
            }
        }
        if !decls
            .actions
            .values()
            .any(|resolved| resolved.enabled && !resolved.action.concerns.is_empty())
        {
            return;
        }
        let index = crate::mapped::MapIndex::new(self.index, self.root);
        let request =
            crate::plan::PlanRequest::new(crate::plan::Verb::Check, crate::scope::Scope::whole());
        let plan = crate::plan::plan(&decls, &index, &request);
        let site_of = |vet: &Self, action: &str| {
            vet.declared
                .declared_action(action)
                .map(|declared| declared.site.clone())
                .unwrap_or_else(|| Site::new("map".to_owned(), None))
        };
        for error in &plan.errors {
            if let crate::plan::PlanError::ChoiceConflict { actions, .. } = error {
                let last = actions.last().map_or("", |(name, _)| name.as_str());
                let site = site_of(self, last);
                self.report(&diagnostics::CHOICE_CONFLICT, error.to_string(), &site);
            }
        }
        for unreadable in &plan.unreadable {
            let concern = decls
                .action(&unreadable.action)
                .and_then(|action| action.concerns.first())
                .map_or("CONCERN", |concern| concern.name.as_str());
            let site = site_of(self, &unreadable.action);
            self.report(
                &diagnostics::CLAIM_UNREADABLE,
                format!(
                    "{} reads {}, which relmap cannot read ({}): it claims every file it selects there; add `choose {concern} {} {{ classes … }}` where another tool should serve them",
                    unreadable.action, unreadable.config, unreadable.reason, unreadable.action
                ),
                &site,
            );
        }
        for (concern, class, actions) in &plan.unowned {
            let site = site_of(self, actions.first().map_or("", String::as_str));
            self.report(
                &diagnostics::CONCERN_UNOWNED,
                format!(
                    "no action claims {class} files for {concern}: {} select(s) them and their claims leave every one out",
                    actions.join(", ")
                ),
                &site,
            );
        }
    }
}

/// The fields a `configure` of an action may write.
const ACTION_FIELDS: &[&str] = &[
    "except",
    "accept",
    "group",
    "member",
    "batch",
    "slots",
    "narrow",
    "config",
    "var",
    "env",
    "timeout",
    "exclusive",
    "needs",
    "attach",
    "inputs",
    "outputs",
    "label",
    "args",
    "require",
    "check",
    "fix",
    "run",
    "network",
    "cwd",
    "secret",
    "work",
];

/// The fields a `configure` of a tool may write.
const TOOL_FIELDS: &[&str] = &[
    "env",
    "needs",
    "require",
    "version",
    "env-drop",
    "task-env-drop",
    "pin",
    "prune",
    "cache",
    "provide",
    "versions",
    "default-version",
    "secret-name",
    "login",
    "outside-runs",
    "carries-library",
];

/// The fields a `configure` of an owned file may write.
const FILE_FIELDS: &[&str] = &[
    "var",
    "commit",
    "header",
    "content",
    "merge",
    "set",
    "delete",
    "append",
    "remove",
    "lines",
    "drop-lines",
];

/// The fields a `configure` of a whole library may write.
const LIBRARY_FIELDS: &[&str] = &["except", "env", "needs", "timeout"];

/// The strings of the elements an edit writes in its file's format.
fn item_strings(format: file_model::Format, items: &[String], out: &mut Vec<String>) {
    for item in items {
        if let Ok(value) = file_model::read_item(format, item) {
            out.extend(value.strings().into_iter().map(str::to_owned));
        }
    }
}

/// Each element an edit writes in its file's format that does not read.
fn item_errors(format: file_model::Format, items: &[String], what: &str) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| file_model::read_item(format, item).err())
        .map(|error| {
            format!(
                "{what}: an item does not read as {}: {error}",
                format.as_str()
            )
        })
        .collect()
}

/// A scalar a declaration writes, when it is a string.
fn scalar_string(value: &map_kdl::Value, out: &mut Vec<String>) {
    if let map_kdl::Value::String(text) = value {
        out.push(text.clone());
    }
}

fn written(configure: &Configure) -> Vec<&'static str> {
    let mut fields = Vec::new();
    macro_rules! written {
        ($($field:ident => $node:literal),* $(,)?) => {
            $(if configure.$field.is_some() {
                fields.push($node);
            })*
        };
    }
    written!(
        except => "except", accepts => "accept", group => "group", member => "member", batch => "batch",
        slots => "slots", narrow => "narrow", config => "config", vars => "var", env => "env",
        timeout => "timeout", exclusive => "exclusive", needs => "needs", attach => "attach",
        inputs => "inputs", outputs => "outputs", labels => "label", args => "args",
        requires => "require", check => "check", fix => "fix", run => "run",
        probe => "probe", plan => "plan", apply => "apply", drift => "drift",
        destroy => "destroy",
        version => "version", env_drop => "env-drop", task_env_drop => "task-env-drop",
        pins => "pin", prune => "prune",
        caches => "cache", providers => "provide", network => "network", cwd => "cwd",
        versions => "versions", default_version => "default-version",
        secrets => "secret", secret_names => "secret-name", logins => "login",
        versions => "versions", default_version => "default-version", work => "work",
        commit => "commit", header => "header", outside_runs => "outside-runs",
        carries_library => "carries-library",
    );
    for edit in &configure.edits {
        let node = match edit {
            map_kdl::types::FileEdit::Content(_) => "content",
            map_kdl::types::FileEdit::Merge(_) => "merge",
            map_kdl::types::FileEdit::Set(_) => "set",
            map_kdl::types::FileEdit::Delete(_) => "delete",
            map_kdl::types::FileEdit::Append(_) => "append",
            map_kdl::types::FileEdit::Remove(_) => "remove",
            map_kdl::types::FileEdit::Lines(_) => "lines",
            map_kdl::types::FileEdit::DropLines(_) => "drop-lines",
        };
        if !fields.contains(&node) {
            fields.push(node);
        }
    }
    fields
}

/// The facts a tool's version probe yields: the groups its expression
/// names.
fn facts_of(tool: &Tool) -> BTreeSet<String> {
    tool.version
        .as_ref()
        .and_then(|probe| Regex::new(probe.r#match.as_str()).ok())
        .map(|regex| regex.capture_names().flatten().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Every `{name}` of an argument; a doubled brace is a literal one.
fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(literal) = after.strip_prefix('{') {
            rest = literal;
            continue;
        }
        let Some(close) = after.find('}') else {
            break;
        };
        found.push(&after[..close]);
        rest = &after[close + 1..];
    }
    found
}

/// What a place expands, for a message.
fn listed(names: &Names) -> String {
    let mut all: Vec<String> = names
        .plain
        .iter()
        .map(|name| format!("{{{name}}}"))
        .collect();
    if !names.vars.is_empty() {
        all.push("{var.NAME}".to_owned());
    }
    if !names.tools.is_empty() {
        all.push("{tool.NAME}".to_owned());
    }
    if !names.facts.is_empty() {
        all.push("{fact.NAME}".to_owned());
    }
    if !names.captures.is_empty() {
        all.push("{capture.ACTION.KEY}".to_owned());
    }
    if all.is_empty() {
        "nothing".to_owned()
    } else {
        all.join(" ")
    }
}

/// The names of `names`, owned.
fn plain(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Whether `text` is a path into a JSON record, as a parser field
/// spells one.
fn is_json_path(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|segment| {
            let key = segment.split('[').next().unwrap_or_default();
            !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && segment.matches('[').count() == segment.matches(']').count()
        })
}

fn is_version_bound(bound: &str) -> bool {
    let version = bound.trim_start_matches(['>', '<', '=']);
    version.len() < bound.len() && version.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `text` can name an environment variable.
fn is_env_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// The version a recipe's condition names with `version = V`, where it
/// names one.
pub fn recipe_version(when: &str) -> Option<&str> {
    when.split(" and ").find_map(|condition| {
        let rest = condition.trim().strip_prefix("version")?.trim_start();
        let rest = rest.strip_prefix('=')?.trim();
        (!rest.is_empty()).then_some(rest)
    })
}

/// Whether `text` reads as a range of versions in the syntax pins use:
/// alternatives joined by `||`, each of comparisons, carets, tildes,
/// wildcards or versions joined by spaces.
pub fn is_range(text: &str) -> bool {
    !text.trim().is_empty()
        && text.split("||").all(|alternative| {
            let words: Vec<&str> = alternative.split_whitespace().collect();
            !words.is_empty()
                && words.iter().all(|word| {
                    let rest = word.trim_start_matches(['>', '<', '=', '^', '~']);
                    let rest = rest.strip_prefix('v').unwrap_or(rest);
                    rest.is_empty() && word.len() <= 2
                        || rest == "*"
                        || rest.starts_with(|c: char| c.is_ascii_digit())
                            && rest.split(['-', '+']).next().is_some_and(|core| {
                                core.split('.').all(|part| {
                                    part == "*"
                                        || part.eq_ignore_ascii_case("x")
                                        || !part.is_empty()
                                            && part.bytes().all(|b| b.is_ascii_digit())
                                })
                            })
                })
        })
}
