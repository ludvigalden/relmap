//! The run declarations of a linked reading: every tool, parser and
//! action by its `NS.NAME`, the nodes that switch actions on and off,
//! and the `configure` nodes, ordered by the layer each is written in.

use std::collections::{BTreeMap, BTreeSet};

use map_kdl::types::{
    Action, Choose, Comments, Commits, Configure, ConfigureLayer, File, FixOrder, Gate,
    GitAttributes, Gitignore, Ignore, IgnoreSet, Level, Lfs, Parser, PatternSet, Policy, Prefer,
    RecipeTemplate, Scan, SecretBinding, SecretBudget, SecretSource, SignalSource, Style, Suite,
    Switch, TestProvider, TestsAllow, Tool, Track, Untested, Withhold, Work,
};
use map_kdl::{Item, Reading, TypedItem};
use map_model::Site;

/// The layer a `configure` is written in, lowest precedence first: a
/// higher layer's field replaces a lower one's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Core,
    Ecosystem,
    Structure,
    /// A committed map document.
    Repo,
    /// A document under `map.local/`.
    Local,
}

impl Layer {
    /// The layer as a declaration spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Layer::Core => "core",
            Layer::Ecosystem => "ecosystem",
            Layer::Structure => "structure",
            Layer::Repo => "repo",
            Layer::Local => "local",
        }
    }
}

/// A declaration with where it was written.
#[derive(Clone, Debug)]
pub struct Declared<T> {
    pub value: T,
    pub site: Site,
}

/// Whether an action applies to the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// In effect: its library is imported and nothing switches it off.
    On,
    /// The map disables it.
    Disabled,
    /// Declared `default=off` and not enabled by the map.
    OptIn,
}

/// An action with every `configure` that names it, or its library,
/// laid over it.
#[derive(Clone, Debug)]
pub struct EffectiveAction {
    /// `NS.NAME`.
    pub name: String,
    /// The declaration, each configured field replaced or added to.
    /// Its `needs` are the declared ones alone; see [`Self::needs`].
    pub action: Action,
    /// The actions planned before this one, by `NS.NAME`: the declared
    /// ones, then the ones each `configure` adds.
    pub needs: Vec<String>,
    /// Each `configure` applied, lowest layer first.
    pub configured: Vec<(Layer, Site)>,
    /// Where each of the action's `accept`s is written, in their order.
    pub accept_sites: Vec<Site>,
}

/// A tool with every `configure` that names it laid over it.
#[derive(Clone, Debug)]
pub struct EffectiveTool {
    /// `NS.NAME`.
    pub name: String,
    /// The declaration, each configured field replaced or added to.
    /// Its `needs` are the declared ones alone; see [`Self::needs`].
    pub tool: Tool,
    /// The tools put before this one on a task's PATH, by `NS.NAME`.
    pub needs: Vec<String>,
    /// Each `configure` applied, lowest layer first.
    pub configured: Vec<(Layer, Site)>,
    /// The layer that wrote the pin sources in effect: the declaration's
    /// own, or that of the last `configure` that replaced them.
    pub pins_layer: Layer,
    /// The layer that wrote the default version in effect, if any.
    pub default_version_layer: Option<Layer>,
}

impl EffectiveTool {
    /// Whether the repository wrote the tool's pin sources and gave no
    /// default version of its own: a library's default version is not
    /// the version a repository says where to read.
    pub fn pins_required(&self) -> bool {
        self.pins_layer >= Layer::Repo
            && !self.tool.pins.is_empty()
            && self
                .default_version_layer
                .is_none_or(|layer| layer < Layer::Repo)
    }
}

/// The run declarations of a map and of the libraries it imports.
#[derive(Clone, Debug, Default)]
pub struct Declarations {
    tools: BTreeMap<String, Declared<Tool>>,
    templates: BTreeMap<String, Declared<RecipeTemplate>>,
    /// The tools whose licence the map accepts.
    accepted: Vec<Declared<String>>,
    parsers: BTreeMap<String, Declared<Parser>>,
    actions: BTreeMap<String, Declared<Action>>,
    gates: Vec<Declared<Gate>>,
    fix_orders: Vec<Declared<FixOrder>>,
    /// In the order they apply: by layer, a whole-library configure
    /// before one of a single declaration, then as written.
    configures: Vec<(Layer, Declared<Configure>)>,
    enabled: BTreeSet<String>,
    disabled: BTreeSet<String>,
    env: Vec<Declared<(String, String)>>,
    fail_on: Vec<Declared<Level>>,
    secret_sources: BTreeMap<String, Declared<SecretSource>>,
    /// Each with the layer it is written in: a committed map document,
    /// or one under `map.local/`.
    bindings: Vec<(Layer, Declared<SecretBinding>)>,
    withholds: Vec<Declared<Withhold>>,
    secret_budgets: Vec<Declared<SecretBudget>>,
    /// The map's choices of tool, in the order read.
    chooses: Vec<Declared<Choose>>,
    /// Library and map preferences, in the order read.
    prefers: Vec<Declared<Prefer>>,
    /// Where dependency and script signals look.
    signal_sources: Vec<Declared<SignalSource>>,
    /// The namespaces declared by documents of the map itself.
    own: BTreeSet<String>,
    /// The namespaces declared by library documents.
    libraries: BTreeSet<String>,
    /// Each repository-level `work` node, with the layer it is written
    /// in.
    work: Vec<(Layer, Declared<Work>)>,
    /// Owned files, by `NS.NAME`.
    files: BTreeMap<String, Declared<File>>,
    /// The files the map has adopted, each where it says so.
    adopted: Vec<Declared<String>>,
    /// Every `style`, with the layer it is written in.
    styles: Vec<(Layer, Declared<Style>)>,
    /// The git files' declarations, each with the layer it is written
    /// in: `gitignore`, `track`, `ignore`, `attributes`, `lfs` and
    /// `commits`, in the order read; the ignore sets by `NS.NAME`.
    gitignores: Vec<(Layer, Declared<Gitignore>)>,
    tracks: Vec<(Layer, Declared<Track>)>,
    ignores: Vec<(Layer, Declared<Ignore>)>,
    ignore_sets: BTreeMap<String, (Layer, Declared<IgnoreSet>)>,
    attributes: Vec<(Layer, Declared<GitAttributes>)>,
    lfs: Vec<(Layer, Declared<Lfs>)>,
    commits: Vec<(Layer, Declared<Commits>)>,
    /// The test layer: suites and providers by `NS.NAME`, and what the
    /// map says needs no test, each with the layer it is written in.
    suites: BTreeMap<String, (Layer, Declared<Suite>)>,
    providers: BTreeMap<String, (Layer, Declared<TestProvider>)>,
    untested: Vec<(Layer, Declared<Untested>)>,
    /// Every `enable` and `disable` entry written under `map.local/`.
    local_switches: Vec<Declared<String>>,
    /// Every `policy` block, with the layer it is written in, in the
    /// order read.
    policies: Vec<(Layer, Declared<Policy>)>,
    /// Every `tests allow` line, with the layer it is written in, in
    /// the order read.
    tests_allow: Vec<(Layer, Declared<TestsAllow>)>,
    /// Every `scan` block, with the layer it is written in, in the order
    /// read.
    scans: Vec<(Layer, Declared<Scan>)>,
    /// The pattern sets, by `NS.NAME`, each with its layer.
    pattern_sets: BTreeMap<String, (Layer, Declared<PatternSet>)>,
    /// Every `comments` block, with the layer it is written in, in the
    /// order read.
    comments: Vec<(Layer, Declared<Comments>)>,
}

impl Declarations {
    /// The run declarations a linked reading of a map holds.
    pub fn read(reading: &Reading<Item>) -> Self {
        let mut declared = Self::default();
        for item in reading.items() {
            let (value, site, own) = match item {
                TypedItem::Record {
                    value,
                    site,
                    origin,
                    ..
                }
                | TypedItem::Declaration {
                    value,
                    site,
                    origin,
                    ..
                } => (
                    value,
                    Site::new(
                        origin.path.clone(),
                        site.map(|at| (at.span.start.line, at.span.start.column)),
                    ),
                    !is_library(&origin.path),
                ),
                _ => continue,
            };
            let mut namespace = |name: &str| {
                if own {
                    declared.own.insert(name.to_owned());
                } else {
                    declared.libraries.insert(name.to_owned());
                }
            };
            match value {
                Item::Tool(tool) => {
                    namespace(tool.namespace.as_str());
                    let name = format!("{}.{}", tool.namespace, tool.name);
                    let value = tool.clone();
                    declared.tools.insert(name, Declared { value, site });
                }
                Item::RecipeTemplate(template) => {
                    namespace(template.namespace.as_str());
                    let name = format!("{}.{}", template.namespace, template.name);
                    let value = template.clone();
                    declared.templates.insert(name, Declared { value, site });
                }
                Item::AcceptLicence(accept) => {
                    for tool in &accept.tools {
                        declared.accepted.push(Declared {
                            value: tool.written().to_owned(),
                            site: site.clone(),
                        });
                    }
                }
                Item::Parser(parser) => {
                    namespace(parser.namespace.as_str());
                    let name = format!("{}.{}", parser.namespace, parser.name);
                    let value = parser.clone();
                    declared.parsers.insert(name, Declared { value, site });
                }
                Item::Action(action) => {
                    namespace(action.namespace.as_str());
                    let name = format!("{}.{}", action.namespace, action.name);
                    let value = action.clone();
                    declared.actions.insert(name, Declared { value, site });
                }
                Item::Gate(gate) => {
                    namespace(gate.namespace.as_str());
                    let value = gate.clone();
                    declared.gates.push(Declared { value, site });
                }
                Item::FixOrder(order) => {
                    namespace(order.namespace.as_str());
                    let value = order.clone();
                    declared.fix_orders.push(Declared { value, site });
                }
                Item::Configure(configure) => {
                    namespace(configure.namespace.as_str());
                    let layer = layer_of(configure, &site);
                    let value = configure.clone();
                    declared.configures.push((layer, Declared { value, site }));
                }
                Item::Enable(enable) => {
                    for action in &enable.actions {
                        let name = action.written().to_owned();
                        if map_model::is_local(site.path()) {
                            declared.local_switches.push(Declared {
                                value: name.clone(),
                                site: site.clone(),
                            });
                        }
                        declared.enabled.insert(name);
                    }
                }
                Item::Disable(disable) => {
                    for action in &disable.actions {
                        let name = action.written().to_owned();
                        if map_model::is_local(site.path()) {
                            declared.local_switches.push(Declared {
                                value: name.clone(),
                                site: site.clone(),
                            });
                        }
                        declared.disabled.insert(name);
                    }
                }
                Item::RepoEnv(env) => declared.env.push(Declared {
                    value: (env.name.as_str().to_owned(), env.value.clone()),
                    site,
                }),
                Item::FailOn(fail_on) => declared.fail_on.push(Declared {
                    value: fail_on.severity,
                    site,
                }),
                Item::SecretSource(source) => {
                    namespace(source.namespace.as_str());
                    let name = format!("{}.{}", source.namespace, source.name);
                    let value = source.clone();
                    declared
                        .secret_sources
                        .insert(name, Declared { value, site });
                }
                Item::SecretBinding(binding) => {
                    let layer = if map_model::is_local(site.path()) {
                        Layer::Local
                    } else {
                        Layer::Repo
                    };
                    let value = binding.clone();
                    declared.bindings.push((layer, Declared { value, site }));
                }
                Item::Withhold(withhold) => {
                    let value = withhold.clone();
                    declared.withholds.push(Declared { value, site });
                }
                Item::SecretBudget(budget) => {
                    let value = budget.clone();
                    declared.secret_budgets.push(Declared { value, site });
                }
                Item::Choose(choose) => declared.chooses.push(Declared {
                    value: choose.clone(),
                    site,
                }),
                Item::Prefer(prefer) => {
                    namespace(prefer.namespace.as_str());
                    declared.prefers.push(Declared {
                        value: prefer.clone(),
                        site,
                    });
                }
                Item::SignalSource(source) => {
                    namespace(source.namespace.as_str());
                    declared.signal_sources.push(Declared {
                        value: source.clone(),
                        site,
                    });
                }
                Item::Work(work) => {
                    let layer = if map_model::is_local(site.path()) {
                        Layer::Local
                    } else if own {
                        Layer::Repo
                    } else {
                        Layer::Core
                    };
                    declared.work.push((
                        layer,
                        Declared {
                            value: work.clone(),
                            site,
                        },
                    ));
                }
                Item::File(file) => {
                    namespace(file.namespace.as_str());
                    let name = format!("{}.{}", file.namespace, file.name);
                    let value = file.clone();
                    declared.files.insert(name, Declared { value, site });
                }
                Item::Adopt(adopt) => {
                    for file in &adopt.files {
                        declared.adopted.push(Declared {
                            value: file.as_str().to_owned(),
                            site: site.clone(),
                        });
                    }
                }
                Item::Style(style) => {
                    let layer = style_layer(&site, own);
                    let value = style.clone();
                    declared.styles.push((layer, Declared { value, site }));
                }
                Item::Gitignore(gitignore) => {
                    let layer = style_layer(&site, own);
                    let value = gitignore.clone();
                    declared.gitignores.push((layer, Declared { value, site }));
                }
                Item::Track(track) => {
                    let layer = style_layer(&site, own);
                    let value = track.clone();
                    declared.tracks.push((layer, Declared { value, site }));
                }
                Item::Ignore(ignore) => {
                    let layer = style_layer(&site, own);
                    let value = ignore.clone();
                    declared.ignores.push((layer, Declared { value, site }));
                }
                Item::IgnoreSet(set) => {
                    namespace(set.namespace.as_str());
                    let layer = style_layer(&site, own);
                    let name = format!("{}.{}", set.namespace, set.name);
                    let value = set.clone();
                    declared
                        .ignore_sets
                        .insert(name, (layer, Declared { value, site }));
                }
                Item::GitAttributes(attributes) => {
                    let layer = style_layer(&site, own);
                    let value = attributes.clone();
                    declared.attributes.push((layer, Declared { value, site }));
                }
                Item::Lfs(lfs) => {
                    let layer = style_layer(&site, own);
                    let value = lfs.clone();
                    declared.lfs.push((layer, Declared { value, site }));
                }
                Item::Commits(commits) => {
                    let layer = style_layer(&site, own);
                    let value = commits.clone();
                    declared.commits.push((layer, Declared { value, site }));
                }
                Item::Suite(suite) => {
                    let layer = style_layer(&site, own);
                    let name = format!("{}.{}", suite.namespace, suite.name);
                    let value = suite.clone();
                    declared
                        .suites
                        .insert(name, (layer, Declared { value, site }));
                }
                Item::TestProvider(provider) => {
                    let layer = style_layer(&site, own);
                    let name = format!("{}.{}", provider.namespace, provider.name);
                    let value = provider.clone();
                    declared
                        .providers
                        .insert(name, (layer, Declared { value, site }));
                }
                Item::Untested(untested) => {
                    let layer = style_layer(&site, own);
                    let value = untested.clone();
                    declared.untested.push((layer, Declared { value, site }));
                }
                Item::Policy(policy) => {
                    let layer = style_layer(&site, own);
                    let value = policy.clone();
                    declared.policies.push((layer, Declared { value, site }));
                }
                Item::TestsAllow(allow) => {
                    let layer = style_layer(&site, own);
                    let value = allow.clone();
                    declared.tests_allow.push((layer, Declared { value, site }));
                }
                Item::Comments(comments) => {
                    let layer = style_layer(&site, own);
                    let value = comments.clone();
                    declared.comments.push((layer, Declared { value, site }));
                }
                Item::Scan(scan) => {
                    let layer = style_layer(&site, own);
                    let value = scan.clone();
                    declared.scans.push((layer, Declared { value, site }));
                }
                Item::PatternSet(set) => {
                    namespace(set.namespace.as_str());
                    let layer = style_layer(&site, own);
                    let name = format!("{}.{}", set.namespace, set.name);
                    let value = set.clone();
                    declared
                        .pattern_sets
                        .insert(name, (layer, Declared { value, site }));
                }
                _ => {}
            }
        }
        // A stable sort: within one layer and breadth, the order the
        // documents were read in stands.
        declared.configures.sort_by_key(|(layer, configure)| {
            (*layer, configure.value.target.as_str().contains('.'))
        });
        declared.styles.sort_by_key(|(layer, _)| *layer);
        declared.tracks.sort_by_key(|(layer, _)| *layer);
        declared.ignores.sort_by_key(|(layer, _)| *layer);
        declared.attributes.sort_by_key(|(layer, _)| *layer);
        declared
    }

    /// Every `gitignore` block, lowest layer first.
    pub fn gitignores(&self) -> impl Iterator<Item = (Layer, &Declared<Gitignore>)> {
        self.gitignores.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `track`, lowest layer first.
    pub fn tracks(&self) -> impl Iterator<Item = (Layer, &Declared<Track>)> {
        self.tracks.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `ignore` of the map, lowest layer first.
    pub fn ignores(&self) -> impl Iterator<Item = (Layer, &Declared<Ignore>)> {
        self.ignores.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every ignore set, by `NS.NAME`, with its layer.
    pub fn ignore_sets(&self) -> impl Iterator<Item = (&str, Layer, &Declared<IgnoreSet>)> {
        self.ignore_sets
            .iter()
            .map(|(name, (layer, set))| (name.as_str(), *layer, set))
    }

    /// The ignore set named `NS.NAME`.
    pub fn ignore_set(&self, name: &str) -> Option<&Declared<IgnoreSet>> {
        self.ignore_sets.get(name).map(|(_, set)| set)
    }

    /// Whether the ignore set `NS.NAME` applies: `disable` wins over
    /// `enable`, and one declared `default=off` applies only where the
    /// map enables it.
    pub fn ignore_set_state(&self, name: &str) -> Option<State> {
        let (_, set) = self.ignore_sets.get(name)?;
        Some(if self.disabled.contains(name) {
            State::Disabled
        } else if set.value.default == Switch::Off && !self.enabled.contains(name) {
            State::OptIn
        } else {
            State::On
        })
    }

    /// Every `attributes` line, lowest layer first, in the order read.
    pub fn git_attributes(&self) -> impl Iterator<Item = (Layer, &Declared<GitAttributes>)> {
        self.attributes.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `lfs` rule, with its layer, in the order read.
    pub fn lfs(&self) -> impl Iterator<Item = (Layer, &Declared<Lfs>)> {
        self.lfs.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `commits` block, with its layer.
    pub fn commits(&self) -> impl Iterator<Item = (Layer, &Declared<Commits>)> {
        self.commits.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every owned file, by `NS.NAME`, as declared.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Declared<File>)> {
        self.files.iter().map(|(name, file)| (name.as_str(), file))
    }

    /// The owned file named `NS.NAME`, as declared.
    pub fn declared_file(&self, name: &str) -> Option<&Declared<File>> {
        self.files.get(name)
    }

    /// Every `adopt` entry, where it is written.
    pub fn adopted(&self) -> impl Iterator<Item = &Declared<String>> {
        self.adopted.iter()
    }

    /// Every `style`, lowest layer first.
    pub fn styles(&self) -> impl Iterator<Item = (Layer, &Declared<Style>)> {
        self.styles.iter().map(|(layer, style)| (*layer, style))
    }

    /// Whether the map enables `NS.NAME` itself.
    pub fn enables(&self, name: &str) -> bool {
        self.enabled.contains(name)
    }

    /// Whether the map disables `NS.NAME`.
    pub fn disables(&self, name: &str) -> bool {
        self.disabled.contains(name)
    }

    /// Whether the owned file `NS.NAME` applies: `disable` wins over
    /// `enable`, and a file declared `default=off` applies only where
    /// the map enables it.
    pub fn file_state(&self, name: &str) -> Option<State> {
        let file = self.files.get(name)?;
        Some(if self.disabled.contains(name) {
            State::Disabled
        } else if file.value.default == Switch::Off && !self.enabled.contains(name) {
            State::OptIn
        } else {
            State::On
        })
    }

    /// The map's `choose` records, in the order read.
    pub fn chooses(&self) -> impl Iterator<Item = &Declared<Choose>> {
        self.chooses.iter()
    }

    /// Every `prefer`, in the order read.
    pub fn prefers(&self) -> impl Iterator<Item = &Declared<Prefer>> {
        self.prefers.iter()
    }

    /// Every `signal-source`, in the order read.
    pub fn signal_sources(&self) -> impl Iterator<Item = &Declared<SignalSource>> {
        self.signal_sources.iter()
    }

    /// Every tool, by `NS.NAME`, as declared.
    pub fn tools(&self) -> impl Iterator<Item = (&str, &Declared<Tool>)> {
        self.tools.iter().map(|(name, tool)| (name.as_str(), tool))
    }

    /// Every recipe template, by `NS.NAME`.
    pub fn templates(&self) -> impl Iterator<Item = (&str, &Declared<RecipeTemplate>)> {
        self.templates
            .iter()
            .map(|(name, template)| (name.as_str(), template))
    }

    /// The recipe template named `NS.NAME`.
    pub fn template(&self, name: &str) -> Option<&Declared<RecipeTemplate>> {
        self.templates.get(name)
    }

    /// The tools whose licence the map accepts, each where it is written.
    pub fn accepted_licences(&self) -> impl Iterator<Item = &Declared<String>> {
        self.accepted.iter()
    }

    /// Every parser, by `NS.NAME`.
    pub fn parsers(&self) -> impl Iterator<Item = (&str, &Declared<Parser>)> {
        self.parsers
            .iter()
            .map(|(name, parser)| (name.as_str(), parser))
    }

    /// The parser named `NS.NAME`.
    pub fn parser(&self, name: &str) -> Option<&Declared<Parser>> {
        self.parsers.get(name)
    }

    /// Every action, by `NS.NAME`, as declared.
    pub fn actions(&self) -> impl Iterator<Item = (&str, &Declared<Action>)> {
        self.actions
            .iter()
            .map(|(name, action)| (name.as_str(), action))
    }

    /// The action named `NS.NAME`, as declared.
    pub fn declared_action(&self, name: &str) -> Option<&Declared<Action>> {
        self.actions.get(name)
    }

    /// The tool named `NS.NAME`, as declared.
    pub fn declared_tool(&self, name: &str) -> Option<&Declared<Tool>> {
        self.tools.get(name)
    }

    /// Every gate, each ordering the actions of its own namespace.
    pub fn gates(&self) -> impl Iterator<Item = &Declared<Gate>> {
        self.gates.iter()
    }

    /// Every fix order, each ordering the fixers of its own namespace.
    pub fn fix_orders(&self) -> impl Iterator<Item = &Declared<FixOrder>> {
        self.fix_orders.iter()
    }

    /// Every `configure`, in the order they apply, with its layer.
    pub fn configures(&self) -> impl Iterator<Item = (Layer, &Declared<Configure>)> {
        self.configures
            .iter()
            .map(|(layer, configure)| (*layer, configure))
    }

    /// The variables the map sets for every task, in the order written;
    /// a later one of the same name stands.
    pub fn env(&self) -> impl Iterator<Item = (&str, &str)> {
        self.env
            .iter()
            .map(|env| (env.value.0.as_str(), env.value.1.as_str()))
    }

    /// The lowest finding severity that fails a run, when the map sets
    /// one; each place it is written.
    pub fn fail_on(&self) -> impl Iterator<Item = &Declared<Level>> {
        self.fail_on.iter()
    }

    /// Every secret source, by `NS.NAME`.
    pub fn secret_sources(&self) -> impl Iterator<Item = (&str, &Declared<SecretSource>)> {
        self.secret_sources
            .iter()
            .map(|(name, source)| (name.as_str(), source))
    }

    /// The secret source named `NS.NAME`.
    pub fn secret_source(&self, name: &str) -> Option<&Declared<SecretSource>> {
        self.secret_sources.get(name)
    }

    /// Every binding of a secret's name to its sources, with the layer
    /// it is written in, in the order the documents were read.
    pub fn bindings(&self) -> impl Iterator<Item = (Layer, &Declared<SecretBinding>)> {
        self.bindings
            .iter()
            .map(|(layer, binding)| (*layer, binding))
    }

    /// Every `secret-budget` of the map.
    pub fn secret_budgets(&self) -> impl Iterator<Item = &Declared<SecretBudget>> {
        self.secret_budgets.iter()
    }

    /// Every `withhold`, of the libraries and of the map.
    pub fn withholds(&self) -> impl Iterator<Item = &Declared<Withhold>> {
        self.withholds.iter()
    }

    /// Every suite, by `NS.NAME`, with the layer it is written in.
    pub fn suites(&self) -> impl Iterator<Item = (&str, Layer, &Declared<Suite>)> {
        self.suites
            .iter()
            .map(|(name, (layer, suite))| (name.as_str(), *layer, suite))
    }

    /// The suite named `NS.NAME`.
    pub fn suite(&self, name: &str) -> Option<&Declared<Suite>> {
        self.suites.get(name).map(|(_, suite)| suite)
    }

    /// The suites bound to the action `NS.NAME`, by their own names.
    pub fn suites_of(&self, action: &str) -> Vec<&str> {
        self.suites
            .iter()
            .filter(|(_, (_, suite))| suite.value.action.as_str() == action)
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// Every provider, by `NS.NAME`, with the layer it is written in.
    pub fn providers(&self) -> impl Iterator<Item = (&str, Layer, &Declared<TestProvider>)> {
        self.providers
            .iter()
            .map(|(name, (layer, provider))| (name.as_str(), *layer, provider))
    }

    /// The provider named `NS.NAME`.
    pub fn provider(&self, name: &str) -> Option<&Declared<TestProvider>> {
        self.providers.get(name).map(|(_, provider)| provider)
    }

    /// Every `untested` block, with the layer it is written in.
    pub fn untested(&self) -> impl Iterator<Item = (Layer, &Declared<Untested>)> {
        self.untested.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `policy` block, with the layer it is written in, in the
    /// order read.
    pub fn policies(&self) -> impl Iterator<Item = (Layer, &Declared<Policy>)> {
        self.policies.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `tests allow` line, with the layer it is written in, in
    /// the order read.
    pub fn tests_allow(&self) -> impl Iterator<Item = (Layer, &Declared<TestsAllow>)> {
        self.tests_allow
            .iter()
            .map(|(layer, value)| (*layer, value))
    }

    /// Every `scan` block, with the layer it is written in, in the order
    /// read.
    pub fn scans(&self) -> impl Iterator<Item = (Layer, &Declared<Scan>)> {
        self.scans.iter().map(|(layer, value)| (*layer, value))
    }

    /// Every `comments` block, with the layer it is written in, in the
    /// order read.
    pub fn comments(&self) -> impl Iterator<Item = (Layer, &Declared<Comments>)> {
        self.comments.iter().map(|(layer, value)| (*layer, value))
    }

    /// The pattern set named `NS.NAME`, with its layer.
    pub fn pattern_set(&self, name: &str) -> Option<(Layer, &Declared<PatternSet>)> {
        self.pattern_sets
            .get(name)
            .map(|(layer, set)| (*layer, set))
    }

    /// Every `enable` and `disable` entry a document under `map.local/`
    /// writes, by the name it switches.
    pub fn local_switches(&self) -> impl Iterator<Item = &Declared<String>> {
        self.local_switches.iter()
    }

    /// Every repository-level `work` node with its layer (a library's
    /// is `core`), in the order read.
    pub fn works(&self) -> impl Iterator<Item = (Layer, &Declared<Work>)> {
        self.work.iter().map(|(layer, work)| (*layer, work))
    }

    /// The repository-level `work` node in effect: the one of the
    /// highest layer, a map's over a library's and a local document's
    /// over the map's.
    pub fn work(&self) -> Option<&Declared<Work>> {
        self.work
            .iter()
            .max_by_key(|(layer, _)| *layer)
            .map(|(_, work)| work)
    }

    /// The namespaces the map's own documents declare in: the
    /// repository's name, when it declares anything.
    pub fn own_namespaces(&self) -> impl Iterator<Item = &str> {
        self.own.iter().map(String::as_str)
    }

    /// The profiles the tools' `carries-library` name, each with the
    /// tool that carries it, as every `configure` leaves them.
    pub fn carried_profiles(&self) -> BTreeMap<String, String> {
        self.tools
            .keys()
            .filter_map(|name| {
                let carried = self.tool(name)?.tool.carries_library?;
                Some((carried.profile.as_str().to_owned(), name.clone()))
            })
            .collect()
    }

    /// The pin a map writes for `NS.NAME`, a tool of a library a tool of
    /// the map carries, with where it is written: one version or range,
    /// the last `configure` that writes one winning.
    pub fn carried_pin(&self, name: &str) -> Option<(String, Site)> {
        let mut found = None;
        for (_, configure) in &self.configures {
            if configure.value.target.as_str() != name {
                continue;
            }
            if let Some([pin]) = configure.value.pins.as_deref()
                && let [value] = pin.source.as_slice()
            {
                found = Some((value.clone(), configure.site.clone()));
            }
        }
        found
    }

    /// The namespaces of the libraries the map imports.
    pub fn library_namespaces(&self) -> impl Iterator<Item = &str> {
        self.libraries.iter().map(String::as_str)
    }

    /// Whether the action `NS.NAME` applies: `disable` wins over
    /// `enable`, and an action declared `default=off` applies only
    /// where the map enables it.
    pub fn state(&self, name: &str) -> Option<State> {
        let action = self.actions.get(name)?;
        Some(if self.disabled.contains(name) {
            State::Disabled
        } else if action.value.default == Switch::Off && !self.enabled.contains(name) {
            State::OptIn
        } else {
            State::On
        })
    }

    /// The action `NS.NAME` with every `configure` laid over it, lowest
    /// layer first: one of its whole library, then one of the action.
    /// `except` and `env` add to the action's and `needs` to its
    /// prerequisites; every other field written replaces the action's,
    /// a form (`check`, `fix`, `run`) as a whole.
    ///
    /// `secrets-of OTHER` adds the secrets OTHER receives once its own
    /// configures are laid over it (not those OTHER takes from a third
    /// action), each one of the action's own of the same name winning.
    pub fn action(&self, name: &str) -> Option<EffectiveAction> {
        let mut effective = self.configured_action(name)?;
        let borrowed = effective
            .action
            .secrets_of
            .as_ref()
            .map(|other| other.written().to_owned())
            .filter(|other| other != name)
            .and_then(|other| self.configured_action(&other));
        if let Some(other) = borrowed {
            let own = std::mem::take(&mut effective.action.secrets);
            let mut secrets: Vec<_> = other
                .action
                .secrets
                .into_iter()
                .filter(|secret| !own.iter().any(|held| held.name == secret.name))
                .collect();
            secrets.extend(own);
            effective.action.secrets = secrets;
        }
        Some(effective)
    }

    /// The action `NS.NAME` with its configures laid over it, before
    /// any `secrets-of`.
    fn configured_action(&self, name: &str) -> Option<EffectiveAction> {
        let declared = self.actions.get(name)?;
        let mut effective = EffectiveAction {
            name: name.to_owned(),
            needs: declared
                .value
                .needs
                .iter()
                .map(|need| need.written().to_owned())
                .collect(),
            action: declared.value.clone(),
            configured: Vec::new(),
            accept_sites: vec![declared.site.clone(); declared.value.accepts.len()],
        };
        let library = namespace_of(name);
        for (layer, configure) in &self.configures {
            let target = configure.value.target.as_str();
            if target != name && target != library {
                continue;
            }
            lay_over_action(&mut effective, &configure.value);
            let added = effective.action.accepts.len() - effective.accept_sites.len();
            effective
                .accept_sites
                .extend(std::iter::repeat_n(configure.site.clone(), added));
            effective.configured.push((*layer, configure.site.clone()));
        }
        Some(effective)
    }

    /// The tool `NS.NAME` with every `configure` that names it laid
    /// over it, lowest layer first. `env` adds to the tool's, `prune`
    /// to its directories and `needs` to the tools before it on PATH;
    /// every other field written replaces the tool's.
    pub fn tool(&self, name: &str) -> Option<EffectiveTool> {
        let declared = self.tools.get(name)?;
        let mut effective = EffectiveTool {
            name: name.to_owned(),
            needs: declared
                .value
                .needs
                .iter()
                .map(|need| need.written().to_owned())
                .collect(),
            tool: declared.value.clone(),
            configured: Vec::new(),
            pins_layer: Layer::Core,
            default_version_layer: None,
        };
        let own = self.own.contains(namespace_of(name)) && !is_library(declared.site.path());
        effective.pins_layer = style_layer(&declared.site, own);
        if declared.value.default_version.is_some() {
            effective.default_version_layer = Some(effective.pins_layer);
        }
        // A name both a tool and an action hold is the action's.
        if self.actions.contains_key(name) {
            return Some(effective);
        }
        for (layer, configure) in &self.configures {
            if configure.value.target.as_str() != name {
                continue;
            }
            lay_over_tool(&mut effective, &configure.value);
            if configure.value.pins.is_some() {
                effective.pins_layer = *layer;
            }
            if configure.value.default_version.is_some() {
                effective.default_version_layer = Some(*layer);
            }
            effective.configured.push((*layer, configure.site.clone()));
        }
        Some(effective)
    }
}

/// The namespace of `NS.NAME`; the whole text when it holds no dot.
pub fn namespace_of(name: &str) -> &str {
    name.split_once('.')
        .map_or(name, |(namespace, _)| namespace)
}

/// The name of `NS.NAME` within its namespace.
pub fn local_name(name: &str) -> &str {
    name.split_once('.').map_or(name, |(_, local)| local)
}

/// Whether the document at `path`, as a reading shows it, belongs to a
/// library and not to the map: it was reached through a named source,
/// or lies under neither `map/` nor `map.local/`.
pub(crate) fn is_library(path: &str) -> bool {
    path.starts_with('$')
        || !(path.starts_with("map/") || path.contains("/map/") || map_model::is_local(path))
}

/// The layer a `style` belongs to: `local` under `map.local/`, `repo`
/// in the map, and a library's by its namespace: `core` for the core
/// library, `ecosystem` for any other.
fn style_layer(site: &Site, own: bool) -> Layer {
    if map_model::is_local(site.path()) {
        Layer::Local
    } else if own {
        Layer::Repo
    } else if site.path().contains("profiles/core/") {
        Layer::Core
    } else {
        Layer::Ecosystem
    }
}

/// The layer a `configure` belongs to: `local` under `map.local/`,
/// `repo` in any other document of the map, and the one a library
/// document writes.
fn layer_of(configure: &Configure, site: &Site) -> Layer {
    if map_model::is_local(site.path()) {
        return Layer::Local;
    }
    if !is_library(site.path()) {
        return Layer::Repo;
    }
    match configure.layer {
        Some(ConfigureLayer::Core) => Layer::Core,
        Some(ConfigureLayer::Structure) => Layer::Structure,
        // A library that writes no layer, or one above its own kind,
        // is reported when the map is vetted; it is read as the
        // highest layer a library has.
        _ => Layer::Ecosystem,
    }
}

fn lay_over_action(effective: &mut EffectiveAction, configure: &Configure) {
    let action = &mut effective.action;
    for pattern in configure.except.iter().flatten() {
        if !action.except.contains(pattern) {
            action.except.push(pattern.clone());
        }
    }
    for accept in configure.accepts.iter().flatten() {
        if !action.accepts.contains(accept) {
            action.accepts.push(accept.clone());
        }
    }
    for (name, value) in configure.env.iter().flatten() {
        action.env.insert(name.clone(), value.clone());
    }
    for need in configure.needs.iter().flatten() {
        if !effective.needs.iter().any(|held| held == need.as_str()) {
            effective.needs.push(need.as_str().to_owned());
        }
    }
    // A secret of a name the action already receives is replaced.
    for secret in configure.secrets.iter().flatten() {
        match action
            .secrets
            .iter_mut()
            .find(|held| held.name == secret.name)
        {
            Some(held) => *held = secret.clone(),
            None => action.secrets.push(secret.clone()),
        }
    }
    macro_rules! replace {
        ($($field:ident),*) => {
            $(if let Some(value) = &configure.$field {
                action.$field = value.clone();
            })*
        };
    }
    macro_rules! replace_optional {
        ($($field:ident),*) => {
            $(if configure.$field.is_some() {
                action.$field = configure.$field.clone();
            })*
        };
    }
    replace!(
        member,
        vars,
        exclusive,
        attach,
        inputs,
        outputs,
        labels,
        args,
        requires,
        config_keys
    );
    replace_optional!(
        group, batch, slots, narrow, config, timeout, check, fix, run, probe, plan, apply, drift,
        destroy, network, cwd, work
    );
}

fn lay_over_tool(effective: &mut EffectiveTool, configure: &Configure) {
    let tool = &mut effective.tool;
    for (name, value) in configure.env.iter().flatten() {
        // A tool's environment takes a plain value only; vet refuses
        // the rest.
        if let Some(set) = &value.value {
            tool.env.insert(
                name.clone(),
                map_kdl::types::EnvValue {
                    value: set.clone(),
                    when: value.when.clone(),
                    unless: value.unless.clone(),
                },
            );
        }
    }
    for name in configure.prune.iter().flatten() {
        if !tool.prune.contains(name) {
            tool.prune.push(name.clone());
        }
    }
    for name in configure.secret_names.iter().flatten() {
        if !tool.secret_names.contains(name) {
            tool.secret_names.push(name.clone());
        }
    }
    for login in configure.logins.iter().flatten() {
        if !tool.logins.contains(login) {
            tool.logins.push(login.clone());
        }
    }
    for need in configure.needs.iter().flatten() {
        if !effective.needs.iter().any(|held| held == need.as_str()) {
            effective.needs.push(need.as_str().to_owned());
        }
    }
    if configure.version.is_some() {
        tool.version = configure.version.clone();
    }
    if let Some(value) = &configure.env_drop {
        tool.env_drop = value.clone();
    }
    if let Some(value) = &configure.task_env_drop {
        tool.task_env_drop = value.clone();
    }
    if let Some(value) = &configure.pins {
        tool.pins = value.clone();
    }
    if let Some(value) = &configure.requires {
        tool.requires = value.clone();
    }
    if let Some(value) = &configure.caches {
        tool.caches = value.clone();
    }
    if let Some(value) = &configure.providers {
        tool.providers = value.clone();
    }
    if configure.versions.is_some() {
        tool.versions = configure.versions.clone();
    }
    if configure.default_version.is_some() {
        tool.default_version = configure.default_version.clone();
    }
    if configure.outside_runs.is_some() {
        tool.outside_runs = configure.outside_runs;
    }
    if configure.carries_library.is_some() {
        tool.carries_library = configure.carries_library.clone();
    }
}
