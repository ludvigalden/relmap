//! The map's tool declarations as the store takes them, and the store
//! opened for a repository.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use map_proc::types as read;
use run_model::Declarations;
use run_model::expand::substitute;
use tool_store::{
    Bin, CacheDecl, CacheScope, Fetch, PinSelect, PinSource, PinnedDigest, Provide, Recipe,
    Require, Run, Step, Store, StoreError, ToolDecl, Unpack, UnpackKind, VersionProbe,
};

use crate::vet;

/// The variable that names a fault for the store to inject; a way to
/// show what a damaged entry does, never set in ordinary use.
const FAULT: &str = "RELMAP_STORE_FAULT";

/// Every tool the map and its libraries declare, each with its
/// `configure` nodes laid over it. `root` is the repository root, which
/// `{repo}` in a probe or an `env` value stands for.
pub(crate) fn decls(declared: &Declarations, root: &Path) -> Vec<ToolDecl> {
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
            pins: tool.pins.iter().filter_map(pin).collect(),
            provides: tool
                .providers
                .iter()
                .map(|provider| provide(provider, own))
                .collect(),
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
            caches: tool
                .caches
                .iter()
                .map(|(name, cache)| CacheDecl {
                    name: name.as_str().to_owned(),
                    env: cache.env.as_str().to_owned(),
                    scope: match cache.scope {
                        read::CacheScope::Checkout => CacheScope::Checkout,
                        read::CacheScope::User => CacheScope::User,
                        read::CacheScope::Run => CacheScope::Run,
                    },
                })
                .collect(),
        });
    }
    tools
}

fn pin(pin: &read::Pin) -> Option<PinSource> {
    let source: Vec<&str> = pin.source.iter().map(String::as_str).collect();
    let file = |path: &str, select: PinSelect| PinSource::File {
        path: path.to_owned(),
        select,
        pattern: None,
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

fn provide(provider: &read::Provider, own: &str) -> Provide {
    match provider.method {
        read::ProvideMethod::Host => Provide::Host { names: Vec::new() },
        read::ProvideMethod::Env => Provide::Env {
            var: provider
                .var
                .as_ref()
                .map(|var| var.as_str().to_owned())
                .unwrap_or_default(),
        },
        read::ProvideMethod::Recipe => Provide::Recipe(recipe(provider, own)),
    }
}

fn recipe(provider: &read::Provider, own: &str) -> Recipe {
    let mut steps = Vec::new();
    for (at, step) in provider.steps.iter().enumerate() {
        match step {
            read::RecipeStep::Fetch(fetch) => {
                let spellings = |pairs: [(&str, &Option<String>); 2]| -> Vec<(String, String)> {
                    pairs
                        .into_iter()
                        .filter_map(|(name, value)| Some((name.to_owned(), value.clone()?)))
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
                steps.push(Step::Fetch(Fetch {
                    url: fetch.url.as_str().to_owned(),
                    os: fetch.os.as_ref().map_or_else(Vec::new, |os| {
                        spellings([("linux", &os.linux), ("macos", &os.macos)])
                    }),
                    arch: fetch.arch.as_ref().map_or_else(Vec::new, |arch| {
                        spellings([("x64", &arch.x64), ("arm64", &arch.arm64)])
                    }),
                    sha256: digests,
                    sha256_from: fetch
                        .sha256_from
                        .as_ref()
                        .map(|from| from.as_str().to_owned()),
                }));
                // A file no step unpacks is itself what the recipe puts
                // in the directory, under the name `as` gives it.
                let unpacked = matches!(
                    provider.steps.get(at + 1),
                    Some(read::RecipeStep::Unpack(_))
                );
                if !unpacked {
                    steps.push(Step::Unpack(Unpack {
                        kind: UnpackKind::None,
                        name: fetch.r#as.clone(),
                        strip: 0,
                    }));
                }
            }
            read::RecipeStep::Unpack(unpack) => steps.push(Step::Unpack(Unpack {
                kind: match unpack.format {
                    read::UnpackFormat::Gunzip => UnpackKind::Gunzip,
                    read::UnpackFormat::Tar => UnpackKind::Tar,
                    read::UnpackFormat::Unzip => UnpackKind::Zip,
                },
                name: unpack.r#as.clone(),
                strip: unpack
                    .strip
                    .and_then(|strip| u32::try_from(strip).ok())
                    .unwrap_or(0),
            })),
            read::RecipeStep::Run(command) => {
                let mut argv = vec![command.program.as_str().to_owned()];
                argv.extend(command.args.iter().map(|arg| arg.as_str().to_owned()));
                steps.push(Step::Run(Run {
                    argv,
                    env: command
                        .env
                        .iter()
                        .map(|(key, value)| (key.as_str().to_owned(), value.value.clone()))
                        .collect(),
                    ..Run::default()
                }));
            }
        }
    }
    // The tool's own executable comes first: it is what `{tool.NAME}`
    // and the version probe mean.
    let mut bins: Vec<Bin> = provider
        .bins
        .iter()
        .map(|(name, path)| Bin {
            name: name.as_str().to_owned(),
            path: path.path.as_str().to_owned(),
        })
        .collect();
    bins.sort_by_key(|bin| bin.name != own);
    Recipe {
        relocatable: provider.relocatable,
        steps,
        bins,
        inputs: provider.inputs.clone(),
        requires: provider
            .requires
            .iter()
            .map(|tool| tool.written().to_owned())
            .collect(),
        ..Recipe::default()
    }
}

/// The store options a run's options ask for, the local lock read by
/// its schema.
pub(crate) fn options(
    run: &run_exec::Options,
    root: &Path,
    files: Vec<String>,
) -> tool_store::Options {
    let mut options = run.store_options(root, Arc::new(vet::tool_lock));
    options.files = Some(files);
    options.fault = run.env.get(FAULT).cloned();
    options
}

/// The store of the repository at `root`, opened over the map's tools.
pub(crate) fn open(
    declared: &Declarations,
    run: &run_exec::Options,
    root: &Path,
    files: Vec<String>,
) -> Result<Store, StoreError> {
    Store::open(options(run, root, files), decls(declared, root))
}
