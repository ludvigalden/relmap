//! The map's tool declarations as the store takes them, and the store
//! opened for a repository.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use map_kdl::types as read;
use run_model::Declarations;
use run_model::expand::substitute;
use tool_store::{
    Bin, CacheDecl, CacheHandover, CacheScope, DigestFormat, DigestFrom, Fetch, Hint, InputFiles,
    Licence, Lister, PinSelect, PinSource, PinnedBytes, PinnedDigest, Provide, Recipe, Require,
    Resolve, ResolveMethod, Run, Signature, SignatureKind, Step, Store, StoreError, ToolDecl,
    Unpack, UnpackKind, ValueWhere, VersionMethod, VersionProbe, VersionSource,
};

use map_model::{Catalog, Direction, EdgeKind, Finding, INPUT_PREFIX, Index, Model, Tree};

use crate::vet::{self, Documents, Mapped};

/// The variable that names a fault for the store to inject; a way to
/// show what a damaged entry does, never set in ordinary use.
const FAULT: &str = "RELMAP_STORE_FAULT";

/// What a map says of its tools, whether or not the tree was classified
/// against it.
#[derive(Clone, Copy)]
pub(crate) struct MapView<'a> {
    pub(crate) model: &'a Model,
    pub(crate) catalog: &'a Catalog,
    pub(crate) declared: &'a Declarations,
    pub(crate) local: &'a [String],
    /// The classified tree; without it a recipe with `inputs unit=` is
    /// refused.
    pub(crate) index: Option<&'a Index>,
}

impl<'a> From<&'a Mapped> for MapView<'a> {
    fn from(mapped: &'a Mapped) -> Self {
        Self {
            model: &mapped.model,
            catalog: &mapped.catalog,
            declared: &mapped.declared,
            local: &mapped.local,
            index: Some(&mapped.index),
        }
    }
}

impl<'a> From<&'a Documents> for MapView<'a> {
    fn from(documents: &'a Documents) -> Self {
        Self {
            model: &documents.model,
            catalog: &documents.catalog,
            declared: &documents.declared,
            local: &documents.local,
            index: None,
        }
    }
}

/// The units of a map, for a recipe's `inputs unit=`.
#[derive(Clone, Copy)]
pub(crate) struct Units<'a> {
    pub(crate) index: &'a Index,
    pub(crate) catalog: &'a Catalog,
}

/// The edges a build follows: what a unit is built from.
const BUILD_EDGES: [EdgeKind; 4] = [
    EdgeKind::Build,
    EdgeKind::Generates,
    EdgeKind::Contract,
    EdgeKind::Data,
];

impl Units<'_> {
    /// The files of the unit `KIND:ROOT`, of every unit it reaches by a
    /// build edge, and of every declared input those name, with the
    /// manifests of the workspaces they lie in; `Err` says why the
    /// spelling names no unit.
    pub(crate) fn files(&self, spec: &str) -> Result<Vec<String>, String> {
        let Some((kind, root)) = spec.split_once(':') else {
            return Err("is not written KIND:ROOT".to_owned());
        };
        let root = if root.is_empty() { "." } else { root };
        match self.index.unit(root) {
            Some(unit) if unit.kinds.contains(kind) => {}
            Some(unit) => {
                return Err(format!(
                    "is no unit: the unit at {root} is of the kind(s) {}",
                    unit.kinds.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
            None => {
                return Err(format!(
                    "is no unit: no unit of the map has the root {root}"
                ));
            }
        }
        let reached = self
            .index
            .reach_with_witness([root], Direction::Dependencies, &BUILD_EDGES);
        let mut files = std::collections::BTreeSet::new();
        let mut workspaces = std::collections::BTreeSet::new();
        for node in reached.keys() {
            if let Some(name) = node.strip_prefix(INPUT_PREFIX) {
                if let Some(input) = self.index.input(name) {
                    files.extend(input.files.iter().cloned());
                }
                continue;
            }
            let Some(unit) = self.index.unit(node) else {
                continue;
            };
            workspaces.extend(unit.workspaces.iter());
        }
        for file in self.index.files() {
            if file.units.values().any(|held| reached.contains_key(held)) {
                files.insert(file.path.clone());
            }
        }
        for (kind, root) in workspaces {
            let manifests = self.catalog.kind_manifests(kind);
            for file in self.index.files() {
                let dir = file.path.rsplit_once('/').map_or(".", |(dir, _)| dir);
                if dir == root.as_str()
                    && file
                        .class
                        .as_ref()
                        .is_some_and(|class| manifests.contains(class))
                {
                    files.insert(file.path.clone());
                }
            }
        }
        Ok(files.into_iter().collect())
    }
}

/// A repository path as an `inputs` glob: the path itself, a `*` in a
/// name read as the one character it stands for.
fn literal_glob(path: &str) -> String {
    path.replace('*', "?")
}

/// Every tool the map and its libraries declare, each with its
/// `configure` nodes laid over it. `root` is the repository root, which
/// `{repo}` in a probe or an `env` value stands for; `units` expands a
/// recipe's `inputs unit=`, which without it refuses the recipe.
pub(crate) fn decls(
    declared: &Declarations,
    root: &Path,
    units: Option<Units<'_>>,
) -> Vec<ToolDecl> {
    let values: BTreeMap<String, String> =
        [("repo".to_owned(), root.to_string_lossy().into_owned())].into();
    let mut tools = Vec::new();
    for (name, _) in declared.tools() {
        let Some(effective) = declared.tool(name) else {
            continue;
        };
        let tool = &effective.tool;
        let own = run_model::local_name(name);
        tools.push(ToolDecl {
            name: name.to_owned(),
            version: tool.version.as_ref().map(|probe| {
                let mut argv = vec![substitute(probe.program.as_str(), &values)];
                argv.extend(
                    probe
                        .args
                        .iter()
                        .map(|arg| substitute(arg.as_str(), &values)),
                );
                VersionProbe {
                    argv,
                    pattern: Some(probe.r#match.as_str().to_owned()),
                }
            }),
            env: tool
                .env
                .iter()
                .map(|(key, value)| (key.as_str().to_owned(), substitute(&value.value, &values)))
                .collect(),
            env_drop: tool
                .env_drop
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
            task_env_drop: tool
                .task_env_drop
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
            pins: tool.pins.iter().filter_map(pin).collect(),
            provides: tool
                .providers
                .iter()
                .map(|provider| provide(declared, provider, own, units))
                .collect(),
            versions: tool.versions.as_ref().map(versions),
            default_version: tool.default_version.clone(),
            accept: tool.accept.clone(),
            pins_required: effective.pins_required(),
            licence: tool.licence.as_ref().map(|licence| Licence {
                name: licence.name.as_str().to_owned(),
                url: licence.url.clone(),
                required: licence.accept == read::LicenceAcceptance::Required,
            }),
            requires: tool
                .requires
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
                })
                .collect(),
            needs: effective.needs.clone(),
            hints: tool
                .hints
                .iter()
                .map(|hint| Hint {
                    command: hint.command.as_str().to_owned(),
                    when: hint.when.as_ref().map(|when| when.as_str().to_owned()),
                })
                .collect(),
            caches: tool
                .caches
                .iter()
                .map(|(name, cache)| CacheDecl {
                    name: name.as_str().to_owned(),
                    env: cache.env.as_str().to_owned(),
                    scope: match cache.scope {
                        read::CacheScope::Checkout => CacheScope::Checkout,
                        read::CacheScope::Repository => CacheScope::Repository,
                        read::CacheScope::User => CacheScope::User,
                        read::CacheScope::Run => CacheScope::Run,
                    },
                    handover: cache.handover.map(|handover| match handover {
                        read::CacheHandover::Cargo => CacheHandover::Cargo,
                    }),
                })
                .collect(),
            carried: None,
            narrow: None,
        });
    }
    // A recipe keyed by units also takes the files its required tools
    // read their pins from: the toolchain the build runs with.
    let pin_files: BTreeMap<String, Vec<String>> = tools
        .iter()
        .map(|tool| {
            let files = tool
                .pins
                .iter()
                .filter_map(|pin| match pin {
                    PinSource::File { path, .. } if root.join(path).is_file() => Some(path.clone()),
                    _ => None,
                })
                .collect();
            (tool.name.clone(), files)
        })
        .collect();
    for tool in &mut tools {
        for provide in &mut tool.provides {
            let Provide::Recipe(recipe) = provide else {
                continue;
            };
            if !recipe.units {
                continue;
            }
            for required in &recipe.requires {
                for path in pin_files.get(required).into_iter().flatten() {
                    let glob = literal_glob(path);
                    if !recipe.inputs.contains(&glob) {
                        recipe.inputs.push(glob);
                    }
                }
            }
        }
    }
    tools
}

/// The tools whose licence the map accepts.
pub(crate) fn accepted(declared: &Declarations) -> Vec<String> {
    declared
        .accepted_licences()
        .map(|accepted| accepted.value.clone())
        .collect()
}

fn wheres(conditions: &[read::Where]) -> Vec<ValueWhere> {
    conditions
        .iter()
        .map(|condition| ValueWhere {
            path: condition.path.as_str().to_owned(),
            equals: condition.equals.clone(),
            differs: condition.differs.clone(),
            exists: condition.exists,
        })
        .collect()
}

fn versions(source: &read::VersionSource) -> VersionSource {
    VersionSource {
        method: match source.method {
            read::VersionMethod::Git => VersionMethod::Git,
            read::VersionMethod::Json => VersionMethod::Json,
            read::VersionMethod::Recipes => VersionMethod::Recipes,
        },
        location: source
            .location
            .as_ref()
            .map(|location| location.as_str().to_owned())
            .unwrap_or_default(),
        tag: source.tag.as_ref().map(|tag| tag.as_str().to_owned()),
        path: source.path.as_ref().map(|path| path.as_str().to_owned()),
        alias_path: source
            .alias_path
            .as_ref()
            .map(|path| path.as_str().to_owned()),
        require_asset: source.require_asset,
        keys: source.keys,
        wheres: wheres(&source.r#where),
        aliases: source
            .aliases
            .iter()
            .map(|alias| (alias.name.clone(), wheres(&alias.r#where)))
            .collect(),
    }
}

fn pin(pin: &read::Pin) -> Option<PinSource> {
    let source: Vec<&str> = pin.source.iter().map(String::as_str).collect();
    let file = |path: &str, select: PinSelect| PinSource::File {
        path: path.to_owned(),
        select,
        pattern: pin
            .r#match
            .as_ref()
            .map(|pattern| pattern.as_str().to_owned()),
        range: pin.range,
    };
    Some(match source.as_slice() {
        [version] => PinSource::Literal((*version).to_owned()),
        ["toml", path, key] => file(path, PinSelect::Toml((*key).to_owned())),
        ["json", path, key] => file(path, PinSelect::Json((*key).to_owned())),
        ["yaml", path, key] => file(path, PinSelect::Yaml((*key).to_owned())),
        ["line", path, pattern] => file(
            path,
            PinSelect::Line {
                pattern: (*pattern).to_owned(),
                capture: pin.capture.clone(),
            },
        ),
        _ => return None,
    })
}

fn provide(
    declared: &Declarations,
    provider: &read::Provider,
    own: &str,
    units: Option<Units<'_>>,
) -> Provide {
    let when = provider.when.as_ref().map(|when| when.as_str().to_owned());
    match provider.method {
        read::ProvideMethod::Host => Provide::Host {
            names: provider.values.clone(),
            unnamed: provider.names == Some(false),
            when,
            env: provider
                .env
                .iter()
                .map(|(name, value)| (name.as_str().to_owned(), value.value.clone()))
                .collect(),
        },
        read::ProvideMethod::Env => Provide::Env {
            var: provider.values.first().cloned().unwrap_or_default(),
            unnamed: provider.names == Some(false),
            when,
        },
        read::ProvideMethod::Recipe => Provide::Recipe(recipe(declared, provider, own, units)),
        read::ProvideMethod::Build => Provide::Build {
            action: provider.values.first().cloned().unwrap_or_default(),
            capture: provider.capture.clone().unwrap_or_default(),
            when,
        },
    }
}

/// `{arg.NAME}` replaced by the provider's value, else the template's
/// default; a name neither gives stays, for vet to name.
fn fill(text: &str, args: &BTreeMap<String, String>) -> String {
    let mut out = text.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{arg.{name}}}"), value);
    }
    out
}

/// What the recipe of a provider says: the steps of the template it
/// names, filled with its arguments, then its own; the executables,
/// inputs and requirements of both.
fn recipe(
    declared: &Declarations,
    provider: &read::Provider,
    own: &str,
    units: Option<Units<'_>>,
) -> Recipe {
    let template = provider
        .from
        .as_ref()
        .and_then(|from| declared.template(from.written()))
        .map(|template| &template.value);
    let mut args: BTreeMap<String, String> = BTreeMap::new();
    if let Some(template) = template {
        for (name, arg) in &template.args {
            if let Some(default) = &arg.default {
                args.insert(name.as_str().to_owned(), default.clone());
            }
        }
    }
    for (name, value) in &provider.args {
        args.insert(name.as_str().to_owned(), value.value.clone());
    }
    let fill = |text: &str| fill(text, &args);
    let mut steps = Vec::new();
    let mut all_steps: Vec<&read::RecipeStep> = Vec::new();
    if let Some(template) = template {
        all_steps.extend(template.steps.iter());
    }
    all_steps.extend(provider.steps.iter());
    for (at, step) in all_steps.iter().enumerate() {
        match step {
            read::RecipeStep::Resolve(resolve) => steps.push(Step::Resolve(Resolve {
                method: match resolve.method {
                    read::ResolveMethod::Json => ResolveMethod::Json,
                    read::ResolveMethod::Text => ResolveMethod::Text,
                },
                url: fill(resolve.url.as_str()),
                values: resolve
                    .values
                    .iter()
                    .map(|(name, value)| (name.as_str().to_owned(), fill(value.path.as_str())))
                    .collect(),
                pattern: resolve.r#match.as_ref().map(|regex| fill(regex.as_str())),
            })),
            read::RecipeStep::Fetch(fetch) => {
                let spellings = |pairs: &[(&str, &Option<String>)]| -> Vec<(String, String)> {
                    pairs
                        .iter()
                        .filter_map(|(name, value)| {
                            Some(((*name).to_owned(), fill(value.as_ref()?)))
                        })
                        .collect()
                };
                let digests = fetch.sha256.as_ref().map_or_else(Vec::new, |sums| {
                    [
                        (None, &sums.any),
                        (Some("linux-x64"), &sums.linux_x64),
                        (Some("linux-arm64"), &sums.linux_arm64),
                        (Some("macos-x64"), &sums.macos_x64),
                        (Some("macos-arm64"), &sums.macos_arm64),
                    ]
                    .into_iter()
                    .filter_map(|(platform, digest)| {
                        Some(PinnedDigest {
                            platform: platform.map(str::to_owned),
                            hex: digest.as_ref()?.as_str().to_owned(),
                        })
                    })
                    .collect()
                });
                let digest_from = |from: &read::DigestSource| DigestFrom {
                    url: fill(from.url.as_str()),
                    format: match from.format {
                        read::DigestFormat::Single => DigestFormat::Single,
                        read::DigestFormat::List => DigestFormat::List,
                        read::DigestFormat::Json => DigestFormat::Json,
                    },
                    name: from.name.as_ref().map(|name| fill(name.as_str())),
                    column: from.column.and_then(|column| u32::try_from(column).ok()),
                    path: from.path.as_ref().map(|path| fill(path.as_str())),
                    sri: from.encoding == read::DigestEncoding::Sri,
                };
                let signature = fetch.signature.as_ref().map(|signature| {
                    let keyring = signature.keyring.as_ref().map(|path| fill(path));
                    let embedded = keyring
                        .as_deref()
                        .and_then(|path| path.strip_prefix("$relmap/"))
                        .and_then(crate::library::file);
                    Signature {
                        kind: match signature.kind {
                            read::SignatureKind::Minisign => SignatureKind::Minisign,
                            read::SignatureKind::Pgp => SignatureKind::Pgp,
                        },
                        url: fill(signature.url.as_str()),
                        key: signature.key.as_ref().map(|key| fill(key)),
                        keyring: if embedded.is_some() { None } else { keyring },
                        keyring_text: embedded.map(str::to_owned),
                    }
                });
                steps.push(Step::Fetch(Box::new(Fetch {
                    url: fetch
                        .url
                        .as_ref()
                        .map(|url| fill(url.as_str()))
                        .unwrap_or_default(),
                    urls: [("linux", &fetch.linux), ("macos", &fetch.macos)]
                        .into_iter()
                        .filter_map(|(os, url)| Some((os.to_owned(), fill(url.as_ref()?.as_str()))))
                        .collect(),
                    os: fetch.os.as_ref().map_or_else(Vec::new, |os| {
                        spellings(&[("linux", &os.linux), ("macos", &os.macos)])
                    }),
                    arch: fetch.arch.as_ref().map_or_else(Vec::new, |arch| {
                        spellings(&[("x64", &arch.x64), ("arm64", &arch.arm64)])
                    }),
                    triple: fetch.triple.as_ref().map_or_else(Vec::new, |triple| {
                        spellings(&[
                            ("linux-x64", &triple.linux_x64),
                            ("linux-arm64", &triple.linux_arm64),
                            ("macos-x64", &triple.macos_x64),
                            ("macos-arm64", &triple.macos_arm64),
                            ("linux-x64-musl", &triple.linux_x64_musl),
                            ("linux-arm64-musl", &triple.linux_arm64_musl),
                        ])
                    }),
                    libc: fetch.libc.as_ref().map_or_else(Vec::new, |libc| {
                        spellings(&[("gnu", &libc.gnu), ("musl", &libc.musl)])
                    }),
                    sha256: digests,
                    bytes: fetch.bytes.as_ref().map_or_else(Vec::new, |sizes| {
                        [
                            (None, sizes.any),
                            (Some("linux-x64"), sizes.linux_x64),
                            (Some("linux-arm64"), sizes.linux_arm64),
                            (Some("macos-x64"), sizes.macos_x64),
                            (Some("macos-arm64"), sizes.macos_arm64),
                        ]
                        .into_iter()
                        .filter_map(|(platform, bytes)| {
                            Some(PinnedBytes {
                                platform: platform.map(str::to_owned),
                                bytes: u64::try_from(bytes?).ok()?,
                            })
                        })
                        .collect()
                    }),
                    sha256_from: fetch.sha256_from.as_ref().map(digest_from),
                    sha512_from: fetch.sha512_from.as_ref().map(digest_from),
                    signature,
                })));
                // A file no step unpacks is itself what the recipe puts
                // in the directory, under the name `as` gives it.
                let unpacked = matches!(all_steps.get(at + 1), Some(read::RecipeStep::Unpack(_)));
                if !unpacked {
                    steps.push(Step::Unpack(Unpack {
                        kind: UnpackKind::None,
                        name: fetch.r#as.as_ref().map(|name| fill(name)),
                        strip: 0,
                        strip_prefix: None,
                    }));
                }
            }
            read::RecipeStep::Unpack(unpack) => steps.push(Step::Unpack(Unpack {
                kind: match unpack.format {
                    read::UnpackFormat::Gunzip => UnpackKind::Gunzip,
                    read::UnpackFormat::Tar => UnpackKind::Tar,
                    read::UnpackFormat::Unzip => UnpackKind::Zip,
                    read::UnpackFormat::Pkg => UnpackKind::Pkg,
                    read::UnpackFormat::Deb => UnpackKind::Deb,
                    read::UnpackFormat::Auto => UnpackKind::Auto,
                },
                name: unpack.r#as.as_ref().map(|name| fill(name)),
                strip: unpack
                    .strip
                    .and_then(|strip| u32::try_from(strip).ok())
                    .unwrap_or(0),
                strip_prefix: unpack
                    .strip_prefix
                    .as_ref()
                    .map(|prefix| fill(prefix.as_str())),
            })),
            read::RecipeStep::Run(command) => {
                let mut argv = vec![fill(command.program.as_str())];
                argv.extend(command.args.iter().map(|arg| fill(arg.as_str())));
                steps.push(Step::Run(Run {
                    argv,
                    env: command
                        .env
                        .iter()
                        .map(|(key, value)| (key.as_str().to_owned(), fill(&value.value)))
                        .collect(),
                    ..Run::default()
                }));
            }
        }
    }
    // The tool's own executable comes first: it is what `{tool.NAME}`
    // and the version probe mean. The provider's bins replace the
    // template's of the same name.
    let mut named: BTreeMap<String, &read::BinPath> = BTreeMap::new();
    if let Some(template) = template {
        for (name, path) in &template.bins {
            named.insert(name.as_str().to_owned(), path);
        }
    }
    for (name, path) in &provider.bins {
        named.insert(name.as_str().to_owned(), path);
    }
    let mut bins: Vec<Bin> = named
        .into_iter()
        .map(|(name, path)| Bin {
            name,
            path: fill(path.path.as_str()),
            glob: path.glob,
            via: path.via.as_ref().map(|tool| tool.written().to_owned()),
        })
        .collect();
    bins.sort_by_key(|bin| bin.name != own);
    let mut inputs: Vec<String> = Vec::new();
    let mut requires: Vec<String> = Vec::new();
    for (more_inputs, more_requires) in template
        .map(|template| (&template.inputs, &template.requires))
        .into_iter()
        .chain([(&provider.inputs, &provider.requires)])
    {
        for input in more_inputs {
            let input = fill(input);
            if !inputs.contains(&input) {
                inputs.push(input);
            }
        }
        for tool in more_requires {
            let tool = tool.written().to_owned();
            if !requires.contains(&tool) {
                requires.push(tool);
            }
        }
    }
    // `inputs unit=`: the unit's files and what it is built from, each
    // by its path.
    let mut refused = None;
    for spec in &provider.input_units {
        let expanded = match units {
            Some(units) => units.files(spec),
            None => Err("cannot be read here: the map's units are not known".to_owned()),
        };
        match expanded {
            Ok(files) => {
                for file in files {
                    let glob = literal_glob(&file);
                    if !inputs.contains(&glob) {
                        inputs.push(glob);
                    }
                }
            }
            Err(why) => {
                refused.get_or_insert(format!("inputs unit=\"{spec}\" {why}"));
            }
        }
    }
    Recipe {
        relocatable: provider.relocatable,
        steps,
        bins,
        inputs,
        units: !provider.input_units.is_empty(),
        inputs_check: provider
            .inputs_check
            .as_ref()
            .map(|check| check.depfile.as_str().to_owned()),
        refused,
        requires,
        when: provider.when.as_ref().map(|when| when.as_str().to_owned()),
        env: provider
            .env
            .iter()
            .map(|(name, value)| (name.as_str().to_owned(), fill(&value.value)))
            .collect(),
        size: provider
            .size
            .as_ref()
            .and_then(|size| parse_size(size.as_str())),
        ..Recipe::default()
    }
}

/// `784MB` in bytes; units are powers of 1000.
pub(crate) fn parse_size(text: &str) -> Option<u64> {
    let (number, unit) = text
        .find(|c: char| c.is_ascii_alphabetic())
        .map(|at| text.split_at(at))?;
    let factor = match unit {
        "B" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    let value: f64 = number.parse().ok()?;
    Some((value * factor).round() as u64)
}

/// The store options a run's options ask for, the local lock read by
/// its schema.
pub(crate) fn options(
    run: &run_exec::Options,
    root: &Path,
    files: Option<Lister>,
) -> tool_store::Options {
    let mut options = run.store_options(root, Arc::new(vet::tool_lock));
    options.files = files;
    options.fault = run.env.get(FAULT).cloned();
    // A commit that waits for an install says what for.
    if run.hook {
        options.progress = Some(Arc::new(|line| eprintln!("hook checks: {line}")));
    }
    options
}

/// The store of the repository at `root`, opened over the map's tools.
pub(crate) fn open<'m>(
    map: impl Into<MapView<'m>>,
    run: &run_exec::Options,
    root: &Path,
    refresh: bool,
) -> Result<Store, StoreError> {
    open_with(map.into(), run, root, refresh, Vec::new())
}

/// What reaching the carried libraries the map's tools carry came to.
#[derive(Default)]
pub(crate) struct Carrying {
    /// The tools of the libraries read: the map's tools for `tools`.
    pub(crate) names: Vec<String>,
    /// A library could not be had; each cause was written.
    pub(crate) failed: bool,
}

/// The store of the repository at `root`, opened over the map's tools
/// and the tools of every carried library a tool of the map carries
/// (`carries-library`): each such tool resolved, run to print its
/// library, the library vetted as one a request passes and kept in the
/// store by the executable's digest and the arguments, so it is read
/// once per build of the program. A map's pin of a carried tool
/// narrows what the library accepts.
pub(crate) fn open_carrying(
    mapped: &Mapped,
    run: &run_exec::Options,
    root: &Path,
    refresh: bool,
) -> Result<(Store, Carrying), StoreError> {
    let store = open(mapped, run, root, refresh)?;
    let profiles = mapped.declared.carried_profiles();
    if profiles.is_empty() {
        return Ok((store, Carrying::default()));
    }
    let mut carrying = Carrying::default();
    let mut extra = Vec::new();
    for (profile, carrier) in &profiles {
        match carried_tools(&store, &mapped.declared, root, run, profile, carrier) {
            Ok(tools) => {
                carrying
                    .names
                    .extend(tools.iter().map(|tool| tool.name.clone()));
                extra.extend(tools);
            }
            Err(cause) => {
                carrying.failed = true;
                eprintln!(
                    "{}",
                    diagnostics::render(
                        diagnostics::Level::Error,
                        &diagnostics::CARRIED_LIBRARY,
                        &format!("{carrier}: carries-library {profile}: {cause}"),
                        carrier,
                        None,
                    )
                );
            }
        }
    }
    drop(store);
    let store = open_with(mapped.into(), run, root, refresh, extra)?;
    Ok((store, carrying))
}

/// The tools of the carried library `profile` that `carrier` prints.
fn carried_tools(
    store: &Store,
    declared: &Declarations,
    root: &Path,
    run: &run_exec::Options,
    profile: &str,
    carrier: &str,
) -> Result<Vec<ToolDecl>, String> {
    let Some(carries) = declared
        .tool(carrier)
        .and_then(|effective| effective.tool.carries_library)
    else {
        return Err("the tool carries no library".to_owned());
    };
    let resolved = store
        .resolve(carrier)
        .map_err(|error| format!("{carrier} did not resolve: {}", error.cause))?;
    let exe = resolved
        .exe()
        .ok_or_else(|| format!("{carrier} has no executable"))?
        .clone();
    let shown = format!("{} {}", exe.display(), carries.args.join(" "));
    // Kept by what was run: the executable's bytes and the arguments.
    let bytes = std::fs::read(&exe).map_err(|error| format!("{}: {error}", exe.display()))?;
    let mut key = <sha2::Sha256 as sha2::Digest>::new();
    sha2::Digest::update(&mut key, &bytes);
    for arg in &carries.args {
        sha2::Digest::update(&mut key, b"\0");
        sha2::Digest::update(&mut key, arg.as_bytes());
    }
    let key: String = sha2::Digest::finalize(key)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let kept = store.root().join("libraries").join(format!("{key}.kdl"));
    let (text, read_now) = match std::fs::read_to_string(&kept) {
        Ok(text) => (text, false),
        Err(_) => {
            let mut path_dirs = resolved.path_dirs();
            path_dirs.extend(
                std::env::split_paths(run.env.get("PATH").map_or("", String::as_str))
                    .collect::<Vec<_>>(),
            );
            let output = std::process::Command::new(&exe)
                .args(&carries.args)
                .env_clear()
                .envs(&run.env)
                .env("PATH", std::env::join_paths(&path_dirs).unwrap_or_default())
                .current_dir(root)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::inherit())
                .output()
                .map_err(|error| format!("{shown} did not start: {error}"))?;
            if !output.status.success() {
                return Err(format!("{shown} exited {}", output.status));
            }
            let text =
                String::from_utf8(output.stdout).map_err(|_| format!("{shown} printed no text"))?;
            (text, true)
        }
    };
    let carried = super::serve::carried(root, &text, &shown).map_err(|refusals| {
        for refusal in &refusals {
            if *refusal.code() == diagnostics::CARRIED_LIBRARY {
                refusal.say();
            } else {
                eprintln!("relmap: {}", refusal.message());
            }
        }
        format!("{shown} printed no carried library relmap accepts")
    })?;
    if carried.library.name != profile {
        return Err(format!(
            "{shown} printed a library of the profile {}, not {profile}",
            carried.library.name
        ));
    }
    if read_now {
        let staged = kept.with_extension(format!("{}.tmp", std::process::id()));
        let _ = std::fs::create_dir_all(kept.parent().unwrap_or(root))
            .and_then(|()| std::fs::write(&staged, &text))
            .and_then(|()| std::fs::rename(&staged, &kept));
    }
    let mut tools = decls(&carried.declared, root, None);
    tools.retain(|tool| run_model::namespace_of(&tool.name) == profile);
    for tool in &mut tools {
        tool.carried = Some(carried.library.clone());
        tool.narrow = declared
            .carried_pin(&tool.name)
            .map(|(pin, site)| (pin, narrowed_at(&tool.name, &site, root)));
    }
    Ok(tools)
}

/// Where a map narrows a carried tool, as a refusal names it:
/// `configure NS.TOOL in map/FILE:LINE`.
pub(crate) fn narrowed_at(tool: &str, site: &map_model::Site, root: &Path) -> String {
    let path = Path::new(site.path());
    let path = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(root.canonicalize().unwrap_or_default()))
        .unwrap_or(path);
    match site.position() {
        Some((line, _)) => format!("configure {tool} in {}:{line}", path.display()),
        None => format!("configure {tool} in {}", path.display()),
    }
}

/// The store of the repository at `root`, opened over the map's tools
/// and `extra`.
fn open_with(
    map: MapView<'_>,
    run: &run_exec::Options,
    root: &Path,
    refresh: bool,
    extra: Vec<ToolDecl>,
) -> Result<Store, StoreError> {
    let units = map.index.map(|index| Units {
        index,
        catalog: map.catalog,
    });
    let mut tools = decls(map.declared, root, units);
    tools.extend(extra);
    let mut options = options(run, root, Some(lister(map.model, root)));
    options.accepted_licences = accepted(map.declared);
    let mut building = run.clone();
    for name in tool_store::CALLERS_REPOSITORY {
        building.env.remove(name);
    }
    options.builder = Some(super::build::builder(root.to_path_buf(), building));
    options.refresh = refresh;
    Store::open(options, tools)
}

/// The lister of a store no repository stands behind: no file.
pub(crate) fn no_files() -> Lister {
    Arc::new(|_| Ok(InputFiles::default()))
}

/// Lists the files a recipe's `inputs` select among: those of the
/// repository that git's ignore rules and the map's exclusions leave in,
/// wherever the areas are, so the key covers an input outside them. Only
/// where the globs name is looked, once for the life of the store.
fn lister(model: &Model, root: &Path) -> Lister {
    let (model, root) = (model.clone(), root.to_path_buf());
    let known: Mutex<BTreeMap<Vec<String>, InputFiles>> = Mutex::default();
    Arc::new(move |globs| {
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(listing) = known.get(globs) {
            return Ok(listing.clone());
        }
        let selected = Tree::selected(&root, &model, globs)
            .map_err(|error| format!("inputs cannot be listed: {error}"))?;
        let listing = InputFiles {
            files: selected.files,
            looked: selected.looked,
        };
        known.insert(globs.to_vec(), listing.clone());
        Ok(listing)
    })
}

/// Whether every `file PATH` condition of a recipe's `when` holds in the
/// repository at `root` (`not file PATH` where nothing is there); the
/// other conditions are the host's, and hold for this purpose.
fn files_hold(when: Option<&str>, root: &Path) -> bool {
    when.into_iter()
        .flat_map(|when| when.split(" and "))
        .all(|condition| {
            let condition = condition.trim();
            let (negated, condition) = match condition.strip_prefix("not ") {
                Some(rest) => (true, rest.trim()),
                None => (false, condition),
            };
            condition
                .strip_prefix("file ")
                .is_none_or(|path| root.join(path.trim()).exists() != negated)
        })
}

/// The `inputs` globs of a tool's recipes.
fn recipe_inputs(tool: &ToolDecl) -> Vec<&String> {
    tool.provides
        .iter()
        .flat_map(|provide| match provide {
            Provide::Recipe(recipe) => recipe.inputs.iter().collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// A recipe `inputs` glob that selects no file of the repository: the
/// entry it keys would not be rebuilt when what it is built from changes.
pub(crate) fn input_findings(
    declared: &Declarations,
    model: &Model,
    index: &Index,
    catalog: &Catalog,
    root: &Path,
) -> Vec<Finding> {
    let tools = decls(declared, root, Some(Units { index, catalog }));
    let globs: Vec<String> = tools.iter().flat_map(recipe_inputs).cloned().collect();
    let files = match Tree::selected(root, model, &globs) {
        Ok(selected) => selected.files,
        // Unreadable, the index's own files are the best listing there is.
        Err(_) => index.files().map(|file| file.path.clone()).collect(),
    };
    let mut findings = Vec::new();
    for tool in &tools {
        // A recipe whose `file` condition the repository does not meet is
        // never used here, so what its inputs select is no concern of it.
        let globs: Vec<String> = tool
            .provides
            .iter()
            .flat_map(|provide| match provide {
                Provide::Recipe(recipe) if files_hold(recipe.when.as_deref(), root) => {
                    recipe.inputs.to_vec()
                }
                _ => Vec::new(),
            })
            .collect();
        let Some(site) = declared
            .tools()
            .find(|(name, _)| *name == tool.name)
            .map(|(_, declared)| declared.site.clone())
        else {
            continue;
        };
        for provide in &tool.provides {
            if let Provide::Recipe(Recipe {
                refused: Some(refused),
                ..
            }) = provide
                && let Some(rest) = refused.strip_prefix("inputs unit=\"")
                && let Some((unit, reason)) = rest.split_once("\" ")
            {
                findings.push(Finding::new(
                    &diagnostics::RECIPE_INPUT_UNIT,
                    format!(
                        "provide recipe of {} takes the inputs of unit {unit}, which {reason}",
                        tool.name
                    ),
                    site.clone(),
                ));
            }
        }
        for glob in tool_store::unmatched_inputs(&globs, &files) {
            findings.push(Finding::new(
                &diagnostics::RECIPE_INPUTS_EMPTY,
                format!(
                    "provide recipe of {} keys its entry by inputs \"{glob}\", which selects no file of the repository",
                    tool.name
                ),
                site.clone(),
            ));
        }
    }
    findings
}
