//! `relmap deploy`: `plan` judges what each deployment should run,
//! `probe` asks one environment what is live, `apply` deploys what it
//! may. Tags are read through git, never fetched.

mod apply;
mod form;
pub(crate) mod vet;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use changelog_model::TagObject;
use diagnostics::Level;
use map_kdl::types::{ArtifactKind, DriftPolicy, Steps as StepsPolicy, TargetKind};
use release_model::DesiredInputs;
use release_model::deploy::{
    self as judge, Candidate, Item, Judged, Known, Live, LiveState, State, Steps, Tagged,
};
use serde_json::{Map, Value, json};

use crate::Exit;
use crate::session::Session;
use crate::vet::Mapped;

pub(crate) const PLAN_SCHEMA: &str = "relmap.deploy-plan/1.1";
pub(crate) const PROBE_SCHEMA: &str = "relmap.deploy-probe/1.0";
pub(crate) const INPUT_SCHEMA: &str = "relmap.deploy-input/1.1";
pub(crate) const RESULT_SCHEMA: &str = "relmap.deploy-result/1.2";
pub(crate) const LIVE_SCHEMA: &str = "relmap.deploy-live/1.1";

/// `relmap deploy` and its verbs.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// Judge every deployment the branch may deploy: deploy, live,
    /// waiting, blocked or error; probes every environment unless
    /// --live or --no-probe says otherwise
    Plan(PlanArgs),
    /// Ask one environment what is live, and with --prepare run the plan
    /// form of every deployment whose live build is not its target
    Probe(ProbeArgs),
    /// Deploy what one environment of a plan may deploy now: re-probe,
    /// re-judge, apply, probe again
    Apply(ApplyArgs),
}

/// What every deploy verb shares.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Common {
    /// The repository root holding map/ and changelog/ (default: the
    /// current directory)
    #[arg(long, value_name = "DIR")]
    pub(crate) root: Option<PathBuf>,
    /// Write the JSON document instead of one line per deployment
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct PlanArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// The branch deployed from; it selects the channels by their branch
    /// (default: the branch HEAD names)
    #[arg(long, value_name = "BRANCH")]
    pub(crate) branch: Option<String>,
    /// The remote whose tags say what is published
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    pub(crate) remote: String,
    /// Only this environment; repeatable
    #[arg(long = "env", value_name = "ENV")]
    pub(crate) envs: Vec<String>,
    /// Read each environment's live-ENV.json probe document from DIR
    /// instead of probing
    #[arg(long, value_name = "DIR", conflicts_with = "no_probe")]
    pub(crate) live: Option<PathBuf>,
    /// Probe nothing: each deployment is unprobed
    #[arg(long)]
    pub(crate) no_probe: bool,
    /// Roll the one --env given to this published version (break-glass)
    #[arg(long, value_name = "VERSION")]
    pub(crate) to: Option<String>,
    /// Run this optional follow-up action once its environment is
    /// delivered (NS.ACTION or ACTION); repeatable
    #[arg(long = "with", value_name = "ACTION")]
    pub(crate) with: Vec<String>,
    /// The time soaks are judged at (default: now), RFC 3339
    #[arg(long, value_name = "RFC3339")]
    pub(crate) now: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ProbeArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// The environment to probe
    #[arg(long = "env", value_name = "ENV")]
    pub(crate) env: String,
    /// The branch deployed from (default: the branch HEAD names)
    #[arg(long, value_name = "BRANCH")]
    pub(crate) branch: Option<String>,
    /// The remote whose tags say what is published
    #[arg(long, value_name = "REMOTE", default_value = "origin")]
    pub(crate) remote: String,
    /// Also run the plan form of each deployment whose live build is not
    /// its target, into DIR/<deployment>/
    #[arg(long, value_name = "DIR")]
    pub(crate) prepare: Option<PathBuf>,
    /// Also run the drift form of each deployment that is live
    #[arg(long)]
    pub(crate) drift: bool,
    /// Probe and prepare for this published version, as a plan with --to
    /// judges it (break-glass)
    #[arg(long, value_name = "VERSION")]
    pub(crate) to: Option<String>,
    /// The time the probe is stamped with (default: now), RFC 3339
    #[arg(long, value_name = "RFC3339")]
    pub(crate) now: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ApplyArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// The plan document deploy plan --json wrote
    #[arg(long, value_name = "FILE")]
    pub(crate) plan: PathBuf,
    /// The environment to deploy
    #[arg(long = "env", value_name = "ENV")]
    pub(crate) env: String,
    /// The directory deploy probe --prepare filled
    #[arg(long, value_name = "DIR")]
    pub(crate) prepared: Option<PathBuf>,
    /// A directory of this run's probe and result documents of other
    /// environments; repeatable
    #[arg(long, value_name = "DIR")]
    pub(crate) evidence: Vec<PathBuf>,
    /// A directory holding the artifacts' files, each checked against
    /// the tag's digest before any form runs
    #[arg(long, value_name = "DIR")]
    pub(crate) files: Option<PathBuf>,
    /// Apply a plan made at a commit the branch on the remote has moved
    /// past, as a deliberate re-run does; by default it is refused
    #[arg(long)]
    pub(crate) allow_behind: bool,
    /// Also run this optional follow-up action of the environment, as
    /// a plan with --with does (NS.ACTION or ACTION); repeatable
    #[arg(long = "with", value_name = "ACTION")]
    pub(crate) with: Vec<String>,
    /// The time soaks are judged at (default: now), RFC 3339
    #[arg(long, value_name = "RFC3339")]
    pub(crate) now: Option<String>,
}

/// Run one deploy verb.
pub(crate) fn run(session: &Session<'_>, command: Command) -> Exit {
    let exit = match command {
        Command::Plan(args) => plan(session, &args),
        Command::Probe(args) => probe(session, &args),
        Command::Apply(args) => apply::run(session, &args),
    };
    // What the forms' secret sources cost, every form of the command
    // together: they share what any of them read.
    let spending = run_exec::spending();
    if let Some(note) = spending.note {
        eprintln!("note: {note}");
    }
    if let Some(warning) = spending.warning {
        eprintln!("{warning}");
    }
    exit
}

/// One deployment as the map declares it, with its candidates read.
#[derive(Clone, Debug)]
pub(crate) struct Deployment {
    pub(crate) id: String,
    pub(crate) artifact: String,
    pub(crate) artifact_kind: ArtifactKind,
    pub(crate) target: String,
    pub(crate) target_kind: TargetKind,
    pub(crate) action: String,
    pub(crate) env: String,
    pub(crate) name: String,
    pub(crate) line: String,
    pub(crate) component: String,
    pub(crate) channel: String,
    pub(crate) settings: BTreeMap<String, String>,
    pub(crate) promote: Option<Promotion>,
    pub(crate) reconcile: bool,
    pub(crate) steps: Steps,
    pub(crate) after: Vec<String>,
    pub(crate) before_code: Value,
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) any_yanked: bool,
    pub(crate) known: Vec<Known>,
    /// The artifact's files and sources at each candidate version.
    pub(crate) shipped: BTreeMap<String, Shipped>,
    /// The release notes of each candidate version, as the input
    /// document carries them.
    pub(crate) notes: BTreeMap<String, Value>,
}

#[derive(Clone, Debug)]
pub(crate) struct Promotion {
    pub(crate) from: String,
    pub(crate) soak: Option<String>,
    pub(crate) soak_secs: u64,
    pub(crate) approval: &'static str,
}

/// What the artifact is released as at one version.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shipped {
    /// Each file, with its platform.
    pub(crate) files: Vec<(String, Option<String>)>,
    /// The registry and repository of an image.
    pub(crate) image: Option<(String, String)>,
    pub(crate) sources: Vec<Value>,
}

impl Deployment {
    /// The approval a promotion into this deployment's environment
    /// takes; `none` for an environment without `promote`.
    pub(crate) fn approval(&self) -> &'static str {
        self.promote
            .as_ref()
            .map_or("none", |promote| promote.approval)
    }

    pub(crate) fn item(&self, live: Option<Live>) -> Item {
        Item {
            id: self.id.clone(),
            artifact: self.artifact.clone(),
            target: self.target.clone(),
            env: self.env.clone(),
            promote: self.promote.as_ref().map(|promote| judge::Promote {
                from: promote.from.clone(),
                soak_secs: promote.soak_secs,
            }),
            reconcile: self.reconcile,
            steps: self.steps,
            candidates: self.candidates.clone(),
            any_yanked: self.any_yanked,
            known: self.known.clone(),
            file_names: self
                .shipped
                .iter()
                .map(|(version, shipped)| {
                    (
                        version.clone(),
                        shipped.files.iter().map(|(name, _)| name.clone()).collect(),
                    )
                })
                .collect(),
            image: self.artifact_kind == ArtifactKind::OciImage,
            after: self.after.clone(),
            live,
        }
    }
}

/// Everything one deploy run read: the repository's deployments in
/// order, HEAD, and what the environments promote from.
pub(crate) struct World<'s> {
    pub(crate) root: &'s PathBuf,
    pub(crate) mapped: &'s Mapped,
    pub(crate) head: String,
    pub(crate) branch: String,
    pub(crate) remote: String,
    pub(crate) deployments: Vec<Deployment>,
    pub(crate) order: Vec<String>,
    /// Each environment with the environments it is promoted from.
    pub(crate) env_after: BTreeMap<String, BTreeSet<String>>,
    /// Each environment's follow-up actions, in target then map order.
    pub(crate) follow_ups: BTreeMap<String, Vec<FollowUp>>,
    /// The declarations the deploy forms run under.
    pub(crate) decls: run_model::model::Decls,
    pub(crate) options: run_exec::Options,
    store: std::cell::OnceCell<Result<tool_store::Store, String>>,
    /// Whether what each form prints is kept in the store.
    pub(crate) keep_output: bool,
    outputs: std::cell::OnceCell<run_exec::outputs::Outputs>,
    /// The output of a form could not be kept.
    output_lost: std::cell::Cell<bool>,
}

impl World<'_> {
    /// The store over the map's tools, opened on first use.
    pub(crate) fn store(&self) -> Result<&tool_store::Store, String> {
        self.store
            .get_or_init(|| {
                crate::run::store_of(self.mapped, &self.decls, &self.options, self.root)
                    .map_err(|_| "the tool store cannot be opened".to_owned())
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Keep what a form of `deployment` printed as `name`, in this run's
    /// directory of the store's log, as a run's tasks are kept; whether
    /// it could be.
    fn keep(
        &self,
        store: &tool_store::Store,
        deployment: &Deployment,
        name: &str,
        stdout: &[u8],
        stderr: &[u8],
    ) -> bool {
        let outputs = self.outputs.get_or_init(|| {
            let head = [
                ("verb", "deploy".to_owned()),
                ("repository", self.root.to_string_lossy().into_owned()),
                ("relmap", env!("CARGO_PKG_VERSION").to_owned()),
            ];
            run_exec::outputs::Outputs::new(
                run_exec::outputs::parent(store.root()),
                head.into_iter()
                    .map(|(name, value)| (name.to_owned(), value.into()))
                    .collect(),
            )
        });
        let kept = outputs.keep(&deployment.id, name, stdout, stderr);
        if let Err(error) = &kept {
            self.output_lost.set(true);
            eprintln!(
                "note: {}: the output of its {name} form could not be kept in {}: {error}",
                deployment.id,
                outputs.root().display()
            );
        }
        kept.is_ok()
    }

    /// Where the output kept as `name` of `deployment` is: the run's id
    /// and both files; null when none was kept.
    fn log_of(&self, deployment: &Deployment, name: &str) -> Value {
        let Some(outputs) = self.outputs.get() else {
            return Value::Null;
        };
        let dir = outputs
            .root()
            .join(run_exec::outputs::task_dir(&deployment.id));
        let [stdout, stderr] =
            ["stdout", "stderr"].map(|stream| dir.join(format!("{name}.{stream}")));
        if !stdout.is_file() || !stderr.is_file() {
            return Value::Null;
        }
        json!({ "run_id": outputs.id(), "stdout": stdout, "stderr": stderr })
    }

    /// End the kept run with `exit` and say where it is, if any form's
    /// output was kept.
    fn output_kept(&self, exit: Exit) {
        let Some(outputs) = self.outputs.get().filter(|outputs| outputs.kept()) else {
            return;
        };
        outputs.finish(&json!({ "exit": exit.code() }).to_string(), &[]);
        eprintln!(
            "note: {} output is kept in {}; `relmap store log {}` lists it",
            if self.output_lost.get() {
                "the other forms'"
            } else {
                "each form's"
            },
            outputs.root().display(),
            outputs.id()
        );
    }

    pub(crate) fn deployment(&self, id: &str) -> Option<&Deployment> {
        self.deployments
            .iter()
            .find(|deployment| deployment.id == id)
    }

    /// The deployments of `env`, in order.
    pub(crate) fn of_env(&self, env: &str) -> Vec<&Deployment> {
        self.order
            .iter()
            .filter_map(|id| self.deployment(id))
            .filter(|deployment| deployment.env == env)
            .collect()
    }
}

/// A `kind=run` action an environment runs once it is delivered.
#[derive(Debug, Clone)]
pub(crate) struct FollowUp {
    pub(crate) action: String,
    pub(crate) target: String,
    pub(crate) optional: bool,
}

impl FollowUp {
    /// Whether `asked`, as `--with` spells it, names this follow-up: its
    /// qualified name, or the name after the namespace.
    pub(crate) fn named(&self, asked: &str) -> bool {
        self.action == asked
            || self
                .action
                .split_once('.')
                .is_some_and(|(_, name)| name == asked)
    }
}

impl World<'_> {
    /// Refuse each `asked` that names no optional follow-up of any
    /// environment: one a plan leaves out may still be asked for.
    pub(crate) fn check_with(&self, asked: &[String]) -> Result<(), Exit> {
        for name in asked {
            let found = self
                .follow_ups
                .values()
                .flatten()
                .any(|follow_up| follow_up.optional && follow_up.named(name));
            if !found {
                eprintln!(
                    "relmap: --with {name} names no optional follow-up (after ACTION optional=#true) of an environment the branch {} deploys to",
                    self.branch
                );
                return Err(Exit::Usage);
            }
        }
        Ok(())
    }
}

/// Read the map, the changelog, the version files and the remote's
/// tags, and every deployment the branch may deploy. A failure is on
/// stderr and exits 3, or 2 for a usage error.
pub(crate) fn world<'s>(
    session: &'s Session<'_>,
    branch: Option<&str>,
    remote: &str,
) -> Result<World<'s>, Exit> {
    if remote.is_empty() || remote.starts_with('-') || remote.contains(char::is_whitespace) {
        eprintln!("relmap: --remote names a remote or a URL, not {remote:?}");
        return Err(Exit::Usage);
    }
    if !crate::vet::passes(session, crate::vet::Family::Map)
        || !crate::vet::passes(session, crate::vet::Family::Changelog)
    {
        return Err(Exit::Withheld);
    }
    let withheld = |_| Exit::Withheld;
    let root = session.root().map_err(withheld)?;
    let mapped = session.mapped().map_err(withheld)?;
    let changelog = session.changelog().map_err(withheld)?;
    let settled = session.settled().map_err(withheld)?;
    let head = match changelog_model::commit_named(root, "HEAD") {
        Ok((Some(head), _)) => head,
        _ => {
            eprintln!("relmap: HEAD names no commit; deploy reads the release commits through git");
            return Err(Exit::Withheld);
        }
    };
    let branch = match branch {
        Some(branch) => branch.to_owned(),
        None => match head_branch(root) {
            Some(branch) => branch,
            None => {
                eprintln!("relmap: HEAD is detached; name the branch deployed from with --branch");
                return Err(Exit::Usage);
            }
        },
    };
    let Some(records) = crate::export::delivery_records(
        root,
        mapped,
        &changelog.index,
        &changelog.rewrites,
        settled,
    ) else {
        return Err(Exit::Withheld);
    };
    let inputs = DesiredInputs {
        model: &mapped.model,
        graph: &mapped.graph,
        config: settled,
        index: &changelog.index,
        records: &records,
    };
    let desired = match release_model::desired_with_yanked(&inputs) {
        Ok(desired) => desired,
        Err(cycle) => {
            report(
                &diagnostics::DELIVERY_CYCLE,
                &format!(
                    "the lines cannot be delivered in order: {}",
                    cycle.describe()
                ),
                "map",
            );
            return Err(Exit::Withheld);
        }
    };
    let channels = release_model::decide::channels(settled, &branch);
    let state = release_model::ReleaseState::new(&changelog.releases, settled);
    let mut deployments = Vec::new();
    for delivery in &desired.deliveries {
        let Some(environment) = &delivery.environment else {
            continue;
        };
        let Some(target) = mapped.model.target(&delivery.target) else {
            continue;
        };
        if !map_model::target::deploys(target.kind) || !channels.contains(&delivery.channel) {
            continue;
        }
        let Some(bound) = target.envs.get(&environment.env) else {
            continue;
        };
        let Some(artifact) = mapped
            .model
            .artifacts()
            .find(|artifact| artifact.name.as_str() == delivery.artifact)
        else {
            continue;
        };
        let Some(line) = mapped
            .model
            .lines()
            .find(|line| line.name.as_str() == delivery.line)
        else {
            continue;
        };
        let action = target
            .deploy
            .as_ref()
            .map(|action| action.as_str().to_owned())
            .or_else(|| map_model::target::preset_action(target.kind).map(str::to_owned))
            .unwrap_or_default();
        let mut settings: BTreeMap<String, String> = target
            .settings
            .iter()
            .map(|(name, setting)| (name.clone(), setting.value.clone()))
            .collect();
        for (name, setting) in &bound.settings {
            settings.insert(name.clone(), setting.value.clone());
        }
        for (name, value) in [("route", &bound.route), ("main", &bound.main)] {
            if let Some(value) = value {
                settings.insert(name.to_owned(), value.clone());
            }
        }
        let promote = match &bound.promote {
            None => None,
            Some(promote) => {
                let soak = promote.soak.as_ref().map(|soak| soak.as_str().to_owned());
                let soak_secs = match soak.as_deref() {
                    None => 0,
                    Some(text) => match judge::duration_secs(text) {
                        Some(secs) => secs,
                        None => {
                            // A soak too long to count is never no soak.
                            eprintln!(
                                "relmap: target {} env {} has soak {text:?}, which is no duration relmap can count",
                                delivery.target, environment.env
                            );
                            return Err(Exit::Withheld);
                        }
                    },
                };
                Some(Promotion {
                    from: promote.from.as_str().to_owned(),
                    soak_secs,
                    soak,
                    approval: promote.approval.member(),
                })
            }
        };
        let mut candidates = Vec::new();
        let mut known = Vec::new();
        let mut shipped = BTreeMap::new();
        let mut any_yanked = false;
        let build = |version: &str| {
            release_model::artifact_build(&inputs, &delivery.component, version, &delivery.artifact)
        };
        for release in state.on_channels(&delivery.line, |_| true) {
            let Some(found) = build(release.version()) else {
                continue;
            };
            known.push(Known {
                version: release.version().to_owned(),
                build: found.clone(),
                yanked: release.yanked().is_some(),
            });
            if release.channel() != delivery.channel || release.sealed().is_none() {
                continue;
            }
            if release.yanked().is_some() {
                any_yanked = true;
                continue;
            }
            let (files, targets) = release_model::decide::deliverable(
                &mapped.model,
                &mapped.identities,
                artifact,
                &delivery.component,
                line,
                &delivery.channel,
                release.version(),
            );
            let tag = release_model::decide::tag_name(line, release.version());
            shipped.insert(
                release.version().to_owned(),
                shipped_of(artifact.kind, &files, &targets, &tag, release.version()),
            );
            candidates.push(Candidate {
                version: release.version().to_owned(),
                build: found,
                built: release.built().map(str::to_owned),
                tag,
                release: shown(root, release.path()),
                tagged: Tagged::Absent,
            });
        }
        deployments.push(Deployment {
            id: delivery.id.clone(),
            artifact: delivery.artifact.clone(),
            artifact_kind: artifact.kind,
            target: delivery.target.clone(),
            target_kind: target.kind,
            action,
            env: environment.env.clone(),
            name: environment.name.clone(),
            line: delivery.line.clone(),
            component: delivery.component.clone(),
            channel: delivery.channel.clone(),
            settings,
            promote,
            reconcile: bound.drift == Some(DriftPolicy::Reconcile),
            steps: match bound.steps {
                Some(StepsPolicy::All) => Steps::All,
                _ => Steps::Newest,
            },
            after: delivery.after.clone(),
            before_code: before_code(root, mapped, &delivery.before_code),
            candidates,
            any_yanked,
            known,
            shipped,
            notes: BTreeMap::new(),
        });
    }
    // The notes of every release a form may be handed.
    let wanted: BTreeSet<(String, String)> = deployments
        .iter()
        .flat_map(|deployment| {
            deployment
                .candidates
                .iter()
                .map(|candidate| (deployment.line.clone(), candidate.version.clone()))
        })
        .collect();
    let notes =
        crate::export::release_notes(session, &branch, &wanted).map_err(|_| Exit::Withheld)?;
    for deployment in &mut deployments {
        for candidate in &deployment.candidates {
            if let Some(found) = notes.get(&(deployment.line.clone(), candidate.version.clone())) {
                deployment
                    .notes
                    .insert(candidate.version.clone(), found.clone());
            }
        }
    }
    let decls = crate::run::decls_of(mapped, root);
    let mut unresolved = false;
    for deployment in &deployments {
        if decls.action(&deployment.action).is_none() {
            report(
                &diagnostics::DEPLOY_ACTION_MISSING,
                &if deployment.action.is_empty() {
                    format!("target {} names no deploy action", deployment.target)
                } else {
                    format!(
                        "target {} deploys through {}, which the map does not declare",
                        deployment.target, deployment.action
                    )
                },
                &deployment.id,
            );
            unresolved = true;
        }
    }
    if unresolved {
        return Err(Exit::Withheld);
    }
    tags(root, remote, &records, &mut deployments)?;
    let mut env_after: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for deployment in &deployments {
        env_after.entry(deployment.env.clone()).or_default();
        if let Some(promote) = &deployment.promote {
            env_after
                .entry(deployment.env.clone())
                .or_default()
                .insert(promote.from.clone());
        }
    }
    let triples: Vec<(String, String, Vec<String>)> = deployments
        .iter()
        .map(|deployment| {
            (
                deployment.id.clone(),
                deployment.env.clone(),
                deployment.after.clone(),
            )
        })
        .collect();
    let order = judge::deploy_order(&triples, &env_after);
    let mut follow_ups: BTreeMap<String, Vec<FollowUp>> = BTreeMap::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for deployment in &deployments {
        if !seen.insert((deployment.target.clone(), deployment.env.clone())) {
            continue;
        }
        let Some(bound) = mapped
            .model
            .target(&deployment.target)
            .and_then(|target| target.envs.get(&deployment.env))
        else {
            continue;
        };
        for follow_up in &bound.follow_ups {
            follow_ups
                .entry(deployment.env.clone())
                .or_default()
                .push(FollowUp {
                    action: follow_up.action.as_str().to_owned(),
                    target: deployment.target.clone(),
                    optional: follow_up.optional,
                });
        }
    }
    Ok(World {
        root,
        mapped,
        head,
        branch,
        remote: remote.to_owned(),
        deployments,
        order,
        env_after,
        follow_ups,
        decls,
        options: run_exec::Options::default(),
        store: std::cell::OnceCell::new(),
        keep_output: false,
        outputs: std::cell::OnceCell::new(),
        output_lost: std::cell::Cell::new(false),
    })
}

/// What a deployment's artifact is released as: its files, the image
/// a registry holds, and each place a deploy can fetch it from.
fn shipped_of(
    kind: ArtifactKind,
    files: &[release_model::decide::File],
    targets: &[release_model::decide::To],
    tag: &str,
    version: &str,
) -> Shipped {
    let mut shipped = Shipped {
        files: files
            .iter()
            .map(|file| (file.name.clone(), file.platform.clone()))
            .collect(),
        ..Shipped::default()
    };
    for target in targets {
        match target.kind.as_str() {
            "oci-registry" if kind == ArtifactKind::OciImage => {
                let registry = target.registry.clone().unwrap_or_default();
                let repository = target.repository.clone().unwrap_or_default();
                shipped.sources.push(json!({
                    "target": target.name,
                    "kind": target.kind,
                    "ref": format!("{registry}/{repository}:{version}"),
                }));
                shipped.image.get_or_insert((registry, repository));
            }
            "github-release" => {
                let repo = target.repo.clone().unwrap_or_default();
                for file in files {
                    shipped.sources.push(json!({
                        "target": target.name,
                        "kind": target.kind,
                        "url": format!("https://github.com/{repo}/releases/download/{tag}/{}", file.name),
                    }));
                }
            }
            "object-store" => {
                let url = target.url.clone().unwrap_or_default();
                for object in target.objects.iter().flatten() {
                    shipped.sources.push(json!({
                        "target": target.name,
                        "kind": target.kind,
                        "url": format!("{}/{}", url.trim_end_matches('/'), object.key),
                    }));
                }
            }
            _ => {}
        }
    }
    shipped
}

/// Each input delivered before the code, with the hash of each file.
fn before_code(root: &Path, mapped: &Mapped, inputs: &[String]) -> Value {
    Value::Array(
        inputs
            .iter()
            .map(|input| {
                let files: Vec<Value> = mapped
                    .index
                    .input(input)
                    .map(|held| {
                        held.files
                            .iter()
                            .filter_map(|path| {
                                let bytes = std::fs::read(root.join(path)).ok()?;
                                Some(json!({
                                    "path": path,
                                    "hash": format!("blake3:{}", blake3::hash(&bytes).to_hex()),
                                }))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                json!({ "input": input, "files": files })
            })
            .collect(),
    )
}

/// Read each candidate's tag on the remote: published, absent, or a tag
/// that exists and fails decide's rule.
fn tags(
    root: &Path,
    remote: &str,
    records: &[release_model::Record],
    deployments: &mut [Deployment],
) -> Result<(), Exit> {
    let (listed, _) = match changelog_model::remote_tags(root, remote) {
        Ok(found) => found,
        Err(error) => {
            eprintln!(
                "relmap: cannot read the tags of remote {remote}: {error:?}; deploy reads tags through git and never fetches"
            );
            return Err(Exit::Withheld);
        }
    };
    let wanted: BTreeSet<&str> = deployments
        .iter()
        .flat_map(|deployment| &deployment.candidates)
        .map(|candidate| candidate.tag.as_str())
        .collect();
    let objects: Vec<String> = wanted
        .iter()
        .filter_map(|tag| listed.get(*tag))
        .filter(|found| found.peeled.is_some())
        .map(|found| found.object.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let (messages, _) = match changelog_model::tag_objects(root, &objects) {
        Ok(found) => found,
        Err(error) => {
            eprintln!("relmap: the tag objects of remote {remote} cannot be read: {error:?}");
            return Err(Exit::Withheld);
        }
    };
    let releases: Vec<String> = deployments
        .iter()
        .flat_map(|deployment| &deployment.candidates)
        .filter(|candidate| listed.contains_key(&candidate.tag))
        .map(|candidate| crate::decide::written(&candidate.release))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let (touched, _) = match changelog_model::release_commits(root, &releases) {
        Ok(found) => found,
        Err(error) => {
            eprintln!("relmap: the release commits cannot be read: {error:?}");
            return Err(Exit::Withheld);
        }
    };
    for deployment in deployments.iter_mut() {
        for candidate in &mut deployment.candidates {
            let Some(found) = listed.get(&candidate.tag) else {
                continue;
            };
            let Some(peeled) = &found.peeled else {
                candidate.tagged = Tagged::Failed(judge::TAG_NOT_ANNOTATED);
                continue;
            };
            let message = match messages.get(&found.object) {
                Some(TagObject::Annotated { message }) => message,
                Some(TagObject::Other) => {
                    candidate.tagged = Tagged::Failed(judge::TAG_NOT_ANNOTATED);
                    continue;
                }
                Some(TagObject::Missing) | None => {
                    eprintln!(
                        "{}",
                        diagnostics::render(
                            Level::Error,
                            &diagnostics::TAG_OBJECT_MISSING,
                            &format!(
                                "the repository does not hold the object of tag {} ({}); run git fetch --tags {remote} first: relmap reads tags and never fetches",
                                candidate.tag, found.object
                            ),
                            &candidate.tag,
                            None,
                        )
                    );
                    return Err(Exit::Withheld);
                }
            };
            let read = release_model::commitment::read(message);
            let identity = records
                .iter()
                .find(|record| {
                    record.path == deployment.component && record.version == candidate.version
                })
                .map(|record| record.identity.as_str());
            if identity != Some(read.identity.as_str()) {
                candidate.tagged = Tagged::Failed(judge::PUBLISHED_VERSION_CHANGED);
                continue;
            }
            let names = |at: &String| {
                at == peeled
                    || crate::decide::unchanged_between(root, &candidate.release, peeled, at)
            };
            match touched.get(&crate::decide::written(&candidate.release)) {
                Some(expected) if !names(&expected.at) && !names(&expected.last) => {
                    candidate.tagged = Tagged::Failed(judge::TAG_MOVED);
                }
                // Where the release was made cannot be read: the tag
                // vouches for nothing.
                None => {
                    candidate.tagged = Tagged::Failed(judge::RELEASE_COMMIT_UNKNOWN);
                }
                Some(_) => {
                    candidate.tagged = Tagged::Published {
                        commit: peeled.clone(),
                        sums: read.sums,
                        oci: read.oci,
                    };
                }
            }
        }
    }
    Ok(())
}

/// `path` from the root, as relmap shows paths.
fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// The branch HEAD names, when it is on one.
fn head_branch(root: &Path) -> Option<String> {
    let output = crate::git::command(root)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|branch| !branch.is_empty())
}

pub(crate) fn report(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Error, code, message, at, None)
    );
}

pub(crate) fn warn(code: &diagnostics::Code, message: &str, at: &str) {
    eprintln!(
        "{}",
        diagnostics::render(Level::Warning, code, message, at, None)
    );
}

/// The time `--now` names, or the clock's.
pub(crate) fn now_of(now: Option<&str>) -> Result<i64, Exit> {
    match now {
        Some(text) => judge::parse_time(text).ok_or_else(|| {
            eprintln!(
                "relmap: --now takes an RFC 3339 time, such as 2026-11-22T12:00:00Z, not {text:?}"
            );
            Exit::Usage
        }),
        None => Ok(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))),
    }
}

/// `value` with the keys of every object in byte order.
pub(crate) fn sorted(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut entries: Vec<(String, Value)> = fields.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, sorted(value)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Print `document` with its keys sorted.
pub(crate) fn print(mut document: Value) -> Result<(), Exit> {
    // What the forms' secret sources cost so far, when any ran.
    if let Some(spent) = run_exec::spending()
        .json
        .and_then(|json| serde_json::from_str::<Value>(&json).ok())
        && let Some(object) = document.as_object_mut()
    {
        object.insert("secret_sources".into(), spent);
    }
    crate::vet::print_document(&sorted(document))
}

/// A live answer as the documents carry it.
pub(crate) fn live_json(live: &Live) -> Value {
    let mut value = json!({
        "state": live.state.as_str(),
        "version": live.version,
        "build": live.build,
        "since": live.since,
        "drift": live.drift,
        "detail": live.detail,
    });
    // Only a stamp that carries one: a deployment of a line with no
    // fingerprint answers as it always did.
    if let Some(built) = &live.built {
        value["built"] = json!(built);
    }
    value
}

/// A live answer read back from a document of this run.
pub(crate) fn live_of(value: &Value) -> Option<Live> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    Some(Live {
        state: LiveState::parse(value["state"].as_str()?)?,
        version: text("version"),
        build: text("build"),
        built: text("built"),
        since: text("since"),
        drift: value["drift"].as_bool(),
        detail: text("detail"),
    })
}

/// The artifact as a document carries it, at the target version; with
/// `paths`, each file's local path under `--files`.
pub(crate) fn artifact_json(
    deployment: &Deployment,
    candidate: &Candidate,
    paths: Option<&BTreeMap<String, String>>,
) -> Value {
    let shipped = deployment
        .shipped
        .get(&candidate.version)
        .cloned()
        .unwrap_or_default();
    let (sums, oci) = match &candidate.tagged {
        Tagged::Published { sums, oci, .. } => (sums.clone(), oci.clone()),
        _ => (BTreeMap::new(), BTreeMap::new()),
    };
    let files: Vec<Value> = shipped
        .files
        .iter()
        .map(|(name, platform)| {
            let mut file = Map::new();
            file.insert("name".into(), json!(name));
            file.insert("platform".into(), json!(platform));
            file.insert("sha256".into(), json!(sums.get(name)));
            if let Some(paths) = paths {
                file.insert("path".into(), json!(paths.get(name)));
            }
            Value::Object(file)
        })
        .collect();
    let image = match (&shipped.image, deployment.artifact_kind) {
        (Some((registry, repository)), ArtifactKind::OciImage) => {
            // Only a digest the tag lists for one of this artifact's
            // files: another image of the release is not this one.
            let digest = shipped.files.iter().find_map(|(name, _)| oci.get(name));
            json!({
                "registry": registry,
                "repository": repository,
                "digest": digest,
                "ref": digest.map(|digest| format!("{registry}/{repository}@{digest}")),
            })
        }
        _ => Value::Null,
    };
    json!({
        "name": deployment.artifact,
        "kind": deployment.artifact_kind.member(),
        "files": files,
        "image": image,
        "sources": shipped.sources,
    })
}

/// The environment as a plan carries it.
fn environment_json(deployment: &Deployment) -> Value {
    json!({
        "name": deployment.env,
        "deployment": deployment.name,
        "channel": deployment.channel,
        "settings": deployment.settings,
        "promote": deployment.promote.as_ref().map(|promote| json!({
            "from": promote.from,
            "soak": promote.soak.clone().unwrap_or_else(|| "0s".to_owned()),
            "approval": promote.approval,
        })),
        "drift": if deployment.reconcile { "reconcile" } else { "report" },
    })
}

/// Every `<prefix>*.json` file directly under `dirs`, in name order,
/// parsed.
pub(crate) fn read_documents(
    dirs: &[PathBuf],
    prefix: &str,
) -> Result<Vec<(PathBuf, Value)>, Exit> {
    let mut found = Vec::new();
    for dir in dirs {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("relmap: cannot read {}: {error}", dir.display());
                return Err(Exit::Withheld);
            }
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".json"))
            })
            .collect();
        paths.sort();
        for path in paths {
            let value = std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            match value {
                Some(value) => found.push((path, value)),
                None => {
                    eprintln!("relmap: {} is no JSON document", path.display());
                    return Err(Exit::Withheld);
                }
            }
        }
    }
    Ok(found)
}

/// Whether a document's schema is `expected` at major 1.
pub(crate) fn schema_is(value: &Value, expected: &str) -> bool {
    let Some(schema) = value["schema"].as_str() else {
        return false;
    };
    let (name, version) = expected.split_once('/').unwrap_or((expected, ""));
    let major = version.split('.').next().unwrap_or("");
    schema
        .split_once('/')
        .is_some_and(|(found, at)| found == name && at.split('.').next() == Some(major))
}

// ---- plan --------------------------------------------------------------

/// What a probe of this run said is live for a deployment: the answer,
/// when it was probed, and the prepared plan's path.
type Probed = BTreeMap<String, (Live, String, Option<String>)>;

/// `envs` and every environment they are promoted from, transitively,
/// in the order of `all`.
fn with_sources(world: &World<'_>, envs: &[String], all: &[String]) -> Vec<String> {
    let mut wanted: BTreeSet<String> = envs.iter().cloned().collect();
    let mut left: Vec<String> = envs.to_vec();
    while let Some(env) = left.pop() {
        for source in world.env_after.get(&env).into_iter().flatten() {
            if wanted.insert(source.clone()) {
                left.push(source.clone());
            }
        }
    }
    all.iter()
        .filter(|env| wanted.contains(*env))
        .cloned()
        .collect()
}

/// The `--to` refusal: no published, unyanked release of the line.
fn undeployable(world: &World<'_>, to: &str, undeployable: &judge::Undeployable) -> Exit {
    let deployment = world.deployment(&undeployable.id);
    report(
        &diagnostics::UNDEPLOYABLE_VERSION,
        &format!(
            "--to {to} names no published, unyanked release of line {} on channel {}",
            deployment.map_or("", |deployment| deployment.line.as_str()),
            deployment.map_or("", |deployment| deployment.channel.as_str()),
        ),
        &undeployable.id,
    );
    Exit::Findings
}

/// The live answers of every `live-<env>.json` under `dir` for `read`:
/// each made at HEAD, each environment's present, each holding every
/// deployment of its environment; an entry for a deployment of another
/// environment is skipped.
fn read_live(world: &World<'_>, dir: &Path, read: &[String]) -> Result<Probed, Exit> {
    let mut probed = Probed::new();
    let documents = read_documents(&[dir.to_path_buf()], "live-")?;
    let mut seen: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (path, document) in &documents {
        if !schema_is(document, PROBE_SCHEMA) {
            eprintln!("relmap: {} is no {PROBE_SCHEMA} document", path.display());
            return Err(Exit::Withheld);
        }
        let env = document["environment"].as_str().unwrap_or_default();
        if !read.iter().any(|wanted| wanted == env) {
            continue;
        }
        if document["head"].as_str() != Some(world.head.as_str()) {
            report(
                &diagnostics::DOCUMENT_ELSEWHERE,
                &format!(
                    "{} was probed at {}, not at HEAD {}",
                    path.display(),
                    document["head"].as_str().unwrap_or("no commit"),
                    world.head
                ),
                &path.to_string_lossy(),
            );
            return Err(Exit::Withheld);
        }
        seen.insert(env.to_owned(), path.clone());
        let at = document["probed_at"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        for entry in document["deployments"].as_array().into_iter().flatten() {
            let (Some(id), Some(live)) = (entry["id"].as_str(), live_of(&entry["live"])) else {
                continue;
            };
            if world
                .deployment(id)
                .is_none_or(|deployment| deployment.env != env)
            {
                eprintln!(
                    "note: {} holds {id}, which is no deployment of {env}; it is skipped",
                    path.display()
                );
                continue;
            }
            let prepared = entry["prepared"]["path"].as_str().map(str::to_owned);
            probed.insert(id.to_owned(), (live, at.clone(), prepared));
        }
    }
    for env in read {
        let Some(path) = seen.get(env) else {
            eprintln!(
                "relmap: {} holds no live-{env}.json; probe {env} first",
                dir.display()
            );
            return Err(Exit::Withheld);
        };
        for deployment in world.of_env(env) {
            if !probed.contains_key(&deployment.id) {
                eprintln!(
                    "relmap: {} holds no answer for {}; probe {env} again",
                    path.display(),
                    deployment.id
                );
                return Err(Exit::Withheld);
            }
        }
    }
    Ok(probed)
}

fn plan(session: &Session<'_>, args: &PlanArgs) -> Exit {
    if args.to.is_some() && args.envs.len() != 1 {
        eprintln!("relmap: --to rolls one environment; name exactly one --env");
        return Exit::Usage;
    }
    let now = match now_of(args.now.as_deref()) {
        Ok(now) => now,
        Err(exit) => return exit,
    };
    let world = match world(session, args.branch.as_deref(), &args.remote) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let all: Vec<String> = judge::env_order(
        &world
            .deployments
            .iter()
            .map(|deployment| deployment.env.clone())
            .collect(),
        &world.env_after,
    );
    let mut envs = all.clone();
    if !args.envs.is_empty() {
        for env in &args.envs {
            if !envs.contains(env) {
                eprintln!(
                    "relmap: --env {env} names no environment the branch {} deploys to",
                    world.branch
                );
                return Exit::Usage;
            }
        }
        envs.retain(|env| args.envs.contains(env));
    }
    if let Err(exit) = world.check_with(&args.with) {
        return exit;
    }
    // --env limits what is reported, not what is read: a promotion is
    // judged on its source environment. Break-glass waits for none.
    let read = if args.to.is_some() {
        envs.clone()
    } else {
        with_sources(&world, &envs, &all)
    };
    // What each environment's probe says is live.
    let mut probed = Probed::new();
    let mut probe_failed = false;
    if let Some(dir) = &args.live {
        probed = match read_live(&world, dir, &read) {
            Ok(probed) => probed,
            Err(exit) => return exit,
        };
    } else if !args.no_probe {
        let stamp = judge::format_time(now);
        for env in &read {
            let deployments = world.of_env(env);
            // A probe is handed the target version, so it can compare.
            let blind: Vec<Item> = deployments
                .iter()
                .map(|deployment| deployment.item(None))
                .collect();
            let targets = match judge::judge(&blind, args.to.as_deref(), now, &BTreeMap::new()) {
                Ok(targets) => targets,
                Err(refused) => {
                    return undeployable(&world, args.to.as_deref().unwrap_or_default(), &refused);
                }
            };
            for (at, deployment) in deployments.into_iter().enumerate() {
                let candidate = targets
                    .get(at)
                    .and_then(|verdict| verdict.target)
                    .map(|target| &deployment.candidates[target]);
                match form::probe_one(&world, deployment, candidate, form::PROBE) {
                    Ok((live, _)) => {
                        probed.insert(deployment.id.clone(), (live, stamp.clone(), None));
                    }
                    Err(()) => probe_failed = true,
                }
            }
        }
    }
    if probe_failed {
        return Exit::Withheld;
    }
    let ids: Vec<&Deployment> = world
        .order
        .iter()
        .filter_map(|id| world.deployment(id))
        .filter(|deployment| read.contains(&deployment.env))
        .collect();
    let items: Vec<Item> = ids
        .iter()
        .map(|deployment| {
            let live = if args.no_probe {
                None
            } else {
                probed.get(&deployment.id).map(|(live, _, _)| live.clone())
            };
            deployment.item(live)
        })
        .collect();
    let judged = match judge::judge(&items, args.to.as_deref(), now, &BTreeMap::new()) {
        Ok(judged) => judged,
        Err(refused) => {
            return undeployable(&world, args.to.as_deref().unwrap_or_default(), &refused);
        }
    };
    // Only the environments asked for are reported.
    let mut shown: Vec<&Deployment> = Vec::new();
    let mut shown_items: Vec<Item> = Vec::new();
    let mut shown_judged: Vec<Judged> = Vec::new();
    for ((deployment, item), verdict) in ids.iter().zip(&items).zip(&judged) {
        if envs.contains(&deployment.env) {
            shown.push(deployment);
            shown_items.push(item.clone());
            shown_judged.push(verdict.clone());
        }
    }
    for (deployment, verdict) in shown.iter().zip(&shown_judged) {
        say(deployment, verdict, &shown_items);
    }
    let document = plan_document(
        &world,
        &Shown {
            ids: &shown,
            items: &shown_items,
            judged: &shown_judged,
        },
        &probed,
        args,
        now,
        &Envs {
            shown: &envs,
            read: &read,
        },
    );
    if args.common.json {
        if let Err(exit) = print(document) {
            return exit;
        }
    } else {
        print_plan(&world, &shown, &shown_judged, &document);
    }
    if shown_judged
        .iter()
        .any(|verdict| verdict.state.is_finding())
    {
        Exit::Findings
    } else {
        Exit::Clean
    }
}

/// The diagnostic a blocked or failed deployment says on stderr.
pub(crate) fn say(deployment: &Deployment, verdict: &Judged, items: &[Item]) {
    let candidate = verdict.target.map(|at| &deployment.candidates[at]);
    let target = candidate.map_or("", |candidate| candidate.version.as_str());
    let tag = candidate.map_or("", |candidate| candidate.tag.as_str());
    let item = items.iter().find(|item| item.id == deployment.id);
    let live = item.and_then(|item| item.live.as_ref());
    let live_version = live
        .and_then(|live| live.version.clone())
        .unwrap_or_default();
    let id = deployment.id.as_str();
    let source = || verdict.waits_on.join(" ");
    // What the deployment holds is live, or handed over and pending.
    let held = live.map_or("live", |live| match live.state {
        LiveState::Pending => "pending",
        _ => "live",
    });
    match (verdict.state, verdict.reason) {
        (State::Blocked, Some(judge::LIVE_AHEAD)) => report(
            &diagnostics::LIVE_AHEAD,
            &format!(
                "{id}: {live_version} is {held}, newer than the target {target}; yank it or roll back with --to"
            ),
            id,
        ),
        (State::Blocked, Some(judge::LIVE_UNKNOWN)) => report(
            &diagnostics::LIVE_UNKNOWN,
            &format!(
                "{id}: the {held} build {} is no release of line {}",
                live.and_then(|live| live.build.clone()).unwrap_or_default(),
                deployment.line
            ),
            id,
        ),
        (State::Blocked, Some(judge::DRIFT)) => warn(
            &diagnostics::DEPLOY_DRIFT,
            &format!("{id}: the live {live_version} drifted from what was applied"),
            id,
        ),
        (State::Blocked, Some(judge::SINCE_UNKNOWN)) => report(
            &diagnostics::SINCE_UNKNOWN,
            &format!(
                "{id}: {} is live with no since, so its soak of {} cannot be judged",
                source(),
                deployment
                    .promote
                    .as_ref()
                    .and_then(|promote| promote.soak.as_deref())
                    .unwrap_or("0s")
            ),
            id,
        ),
        (State::Blocked, Some(judge::NO_RELEASE)) => report(
            &diagnostics::NO_RELEASE,
            &format!(
                "{id}: every release of line {} on {} is yanked",
                deployment.line, deployment.channel
            ),
            id,
        ),
        (State::Error, Some(judge::PROBE_UNKNOWN)) => report(
            &diagnostics::PROBE_UNKNOWN,
            &format!(
                "{id}: the probe cannot say what is live: {}",
                live.and_then(|live| live.detail.as_deref())
                    .unwrap_or("it gave no detail")
            ),
            id,
        ),
        (State::Error, Some(judge::TAG_INCOMPLETE)) => {
            let missing = item
                .zip(candidate)
                .and_then(|(item, candidate)| judge::missing_digest(item, candidate));
            let (kind, file) = missing.unwrap_or(("sha256", String::new()));
            report(
                &diagnostics::TAG_INCOMPLETE,
                &format!("{id}: tag {tag} lists no {kind} digest of {file}"),
                id,
            );
        }
        (State::Error, Some(judge::TAG_NOT_ANNOTATED)) => report(
            &diagnostics::TAG_NOT_ANNOTATED,
            &format!("{id}: tag {tag} carries no identity to compare"),
            id,
        ),
        (State::Error, Some(judge::TAG_MOVED)) => report(
            &diagnostics::TAG_MOVED,
            &format!(
                "{id}: tag {tag} names another commit than the release commit of {}",
                candidate.map_or("", |candidate| candidate.release.as_str())
            ),
            id,
        ),
        (State::Error, Some(judge::PUBLISHED_VERSION_CHANGED)) => report(
            &diagnostics::PUBLISHED_VERSION_CHANGED,
            &format!(
                "{id}: tag {tag} carries another identity than the version file of {target}: the published release changed"
            ),
            id,
        ),
        (State::Error, Some(judge::RELEASE_COMMIT_UNKNOWN)) => report(
            &diagnostics::RELEASE_COMMIT_UNKNOWN,
            &format!(
                "{id}: no commit of HEAD's history touched {}, so tag {tag} cannot be checked against its release commit; in a shallow checkout run git fetch --unshallow",
                candidate.map_or("", |candidate| candidate.release.as_str())
            ),
            id,
        ),
        _ => {}
    }
}

/// The environments a plan reports, and those it read: a reported
/// environment's promotion sources, listed with `apply: false`.
struct Envs<'a> {
    shown: &'a [String],
    read: &'a [String],
}

/// The deployments a plan reports, with their items and verdicts.
struct Shown<'a, 'd> {
    ids: &'a [&'d Deployment],
    items: &'a [Item],
    judged: &'a [Judged],
}

fn plan_document(
    world: &World<'_>,
    shown: &Shown<'_, '_>,
    probed: &Probed,
    args: &PlanArgs,
    now: i64,
    envs: &Envs<'_>,
) -> Value {
    let Shown { ids, items, judged } = *shown;
    let mut counts: BTreeMap<&str, usize> = State::ALL
        .into_iter()
        .map(|state| (state.as_str(), 0))
        .collect();
    for verdict in judged {
        *counts.entry(verdict.state.as_str()).or_default() += 1;
    }
    let deployments: Vec<Value> = ids
        .iter()
        .zip(items.iter().zip(judged))
        .map(|(deployment, (item, verdict))| {
            plan_item(deployment, item, verdict, probed.get(&deployment.id))
        })
        .collect();
    let environments: Vec<Value> = envs
        .read
        .iter()
        .map(|env| {
            if !envs.shown.contains(env) {
                // Read for the promotions it sources, never applied by
                // this plan.
                let members = world.of_env(env);
                let approval = if members
                    .iter()
                    .any(|deployment| deployment.approval() == "environment")
                {
                    "environment"
                } else {
                    "none"
                };
                let after: Vec<&String> = world
                    .env_after
                    .get(env)
                    .into_iter()
                    .flatten()
                    .filter(|before| envs.read.contains(before))
                    .collect();
                return json!({
                    "name": env,
                    "after": after,
                    "approval": approval,
                    "apply": false,
                    "deployments": members.iter().map(|deployment| deployment.id.clone()).collect::<Vec<_>>(),
                    "follow_ups": follow_ups_json(world, env, &[]),
                });
            }
            let members: Vec<(&&Deployment, &Judged)> = ids
                .iter()
                .zip(judged)
                .filter(|(deployment, _)| deployment.env == *env)
                .collect();
            let approval = if members
                .iter()
                .any(|(deployment, _)| deployment.approval() == "environment")
            {
                "environment"
            } else {
                "none"
            };
            let apply = members.iter().any(|(deployment, verdict)| {
                verdict.state == State::Deploy
                    || (verdict.reason == Some(judge::PROMOTION)
                        && deployment
                            .promote
                            .as_ref()
                            .is_some_and(|promote| promote.soak_secs == 0)
                        && verdict.waits_on.iter().all(|source| {
                            ids.iter().zip(judged).any(|(other, other_verdict)| {
                                other.id == *source
                                    && other_verdict.state == State::Deploy
                                    && other_verdict.target.map(|at| &other.candidates[at].build)
                                        == verdict.target.map(|at| &deployment.candidates[at].build)
                            })
                        }))
            });
            let after: Vec<&String> = world
                .env_after
                .get(env)
                .into_iter()
                .flatten()
                .filter(|before| envs.read.contains(before))
                .collect();
            let follow_ups = follow_ups_json(world, env, &args.with);
            // An asked follow-up is applied even where every delivery is
            // live: the environment's apply job runs it.
            let asked = follow_ups
                .iter()
                .any(|follow_up| follow_up["optional"] == true && follow_up["with"] == true);
            json!({
                "name": env,
                "after": after,
                "approval": approval,
                "apply": apply || asked,
                "deployments": members.iter().map(|(deployment, _)| deployment.id.clone()).collect::<Vec<_>>(),
                "follow_ups": follow_ups,
            })
        })
        .collect();
    json!({
        "schema": PLAN_SCHEMA,
        "head": world.head,
        "branch": world.branch,
        "remote": world.remote,
        "now": judge::format_time(now),
        "probed": !args.no_probe,
        "to": args.to,
        "environments": environments,
        "order": ids.iter().map(|deployment| deployment.id.clone()).collect::<Vec<_>>(),
        "counts": counts,
        "deployments": deployments,
    })
}

/// An environment's follow-ups as a plan carries them: `with` is
/// whether it runs once the environment is delivered, as an optional
/// one does only when asked.
fn follow_ups_json(world: &World<'_>, env: &str, asked: &[String]) -> Vec<Value> {
    world
        .follow_ups
        .get(env)
        .into_iter()
        .flatten()
        .map(|follow_up| {
            let with = !follow_up.optional || asked.iter().any(|name| follow_up.named(name));
            json!({
                "action": follow_up.action,
                "target": follow_up.target,
                "optional": follow_up.optional,
                "with": with,
            })
        })
        .collect()
}

/// One deployment of a plan.
pub(crate) fn plan_item(
    deployment: &Deployment,
    item: &Item,
    verdict: &Judged,
    probed: Option<&(Live, String, Option<String>)>,
) -> Value {
    let candidate = verdict.target.map(|at| &deployment.candidates[at]);
    let build_commit = candidate.and_then(|candidate| match &candidate.tagged {
        Tagged::Published { commit, .. } => Some(commit.clone()),
        _ => None,
    });
    let live = item.live.as_ref().map(|live| {
        let mut value = live_json(live);
        if let Some((_, at, _)) = probed {
            value["probed_at"] = json!(at);
        }
        value
    });
    let mut value = Map::new();
    value.insert("id".into(), json!(deployment.id));
    value.insert(
        "target".into(),
        json!({
            "name": deployment.target,
            "kind": deployment.target_kind.member(),
            "action": deployment.action,
        }),
    );
    value.insert("environment".into(), environment_json(deployment));
    value.insert("line".into(), json!(deployment.line));
    value.insert("component".into(), json!(deployment.component));
    value.insert("channel".into(), json!(deployment.channel));
    value.insert("version".into(), json!(candidate.map(|c| &c.version)));
    value.insert("build".into(), json!(candidate.map(|c| &c.build)));
    if let Some(built) = candidate.and_then(|c| c.built.as_ref()) {
        value.insert("built".into(), json!(built));
    }
    value.insert("tag".into(), json!(candidate.map(|c| &c.tag)));
    value.insert("build_commit".into(), json!(build_commit));
    value.insert("release".into(), json!(candidate.map(|c| &c.release)));
    value.insert(
        "pending".into(),
        match &verdict.pending {
            Some(version) => json!({ "version": version, "reason": judge::NOT_PUBLISHED }),
            None => Value::Null,
        },
    );
    value.insert(
        "artifact".into(),
        candidate.map_or(Value::Null, |candidate| {
            artifact_json(deployment, candidate, None)
        }),
    );
    value.insert("before_code".into(), deployment.before_code.clone());
    value.insert("live".into(), json!(live));
    value.insert("state".into(), json!(verdict.state.as_str()));
    value.insert(
        "direction".into(),
        json!(verdict.direction.map(judge::Direction::as_str)),
    );
    value.insert("reason".into(), json!(verdict.reason));
    value.insert("until".into(), json!(verdict.until));
    value.insert("after".into(), json!(verdict.after));
    value.insert("waits_on".into(), json!(verdict.waits_on));
    value.insert("approval".into(), json!(deployment.approval()));
    value.insert(
        "prepared".into(),
        json!(probed.and_then(|(_, _, prepared)| prepared.clone())),
    );
    value.insert("code".into(), json!(verdict.code));
    Value::Object(value)
}

/// The live answer the plan document holds for one deployment.
fn plan_live<'a>(document: &'a Value, id: &str) -> Option<&'a Value> {
    document["deployments"]
        .as_array()?
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .map(|entry| &entry["live"])
        .filter(|live| live.is_object())
}

/// The text form: one line per deployment, then a summary.
fn print_plan(world: &World<'_>, ids: &[&Deployment], judged: &[Judged], document: &Value) {
    for (deployment, verdict) in ids.iter().zip(judged) {
        let version = verdict
            .target
            .map(|at| deployment.candidates[at].version.as_str())
            .unwrap_or("null");
        let mut line = format!(
            "deployment {} {} version {version}",
            deployment.id,
            verdict.state.as_str()
        );
        if let Some(direction) = verdict.direction {
            line.push_str(&format!(" direction {}", direction.as_str()));
        }
        if let Some(reason) = verdict.reason {
            line.push_str(&format!(" reason {reason}"));
        }
        if let Some(until) = &verdict.until {
            line.push_str(&format!(" until {until}"));
        }
        if !verdict.waits_on.is_empty() {
            line.push_str(&format!(" waits-on [{}]", verdict.waits_on.join(" ")));
        }
        // Last, so the fields before it keep their places: the version
        // live, else the probe's state. A pending answer's version is the
        // build that waits, not what runs, so it is not shown as one.
        if let Some(live) = plan_live(document, &deployment.id) {
            let state = live["state"].as_str();
            match (state, live["version"].as_str()) {
                (Some("live"), Some(version)) => line.push_str(&format!(" from {version}")),
                (Some(state), _) => line.push_str(&format!(" from {state}")),
                (None, _) => {}
            }
        }
        outln!("{line}");
    }
    for env in document["environments"].as_array().into_iter().flatten() {
        if env["apply"] == false
            && !ids
                .iter()
                .any(|deployment| env["name"] == deployment.env.as_str())
        {
            continue;
        }
        for follow_up in env["follow_ups"].as_array().into_iter().flatten() {
            let runs = match (follow_up["optional"] == true, follow_up["with"] == true) {
                (false, _) => "always",
                (true, true) => "asked",
                (true, false) => "not-asked",
            };
            outln!(
                "follow-up {} {} {runs}",
                env["name"].as_str().unwrap_or_default(),
                follow_up["action"].as_str().unwrap_or_default()
            );
        }
    }
    let counts = &document["counts"];
    outln!(
        "deploy plan branch={} head={} deployments={} deploy={} live={} waiting={} blocked={} error={} unprobed={}",
        world.branch,
        world.head,
        ids.len(),
        counts["deploy"],
        counts["live"],
        counts["waiting"],
        counts["blocked"],
        counts["error"],
        counts["unprobed"]
    );
}

// ---- probe -------------------------------------------------------------

fn probe(session: &Session<'_>, args: &ProbeArgs) -> Exit {
    let now = match now_of(args.now.as_deref()) {
        Ok(now) => now,
        Err(exit) => return exit,
    };
    let world = match world(session, args.branch.as_deref(), &args.remote) {
        Ok(world) => world,
        Err(exit) => return exit,
    };
    let deployments = world.of_env(&args.env);
    if deployments.is_empty() {
        eprintln!(
            "relmap: --env {} names no environment the branch {} deploys to",
            args.env, world.branch
        );
        return Exit::Usage;
    }
    let to = args.to.as_deref();
    let items: Vec<Item> = deployments
        .iter()
        .map(|deployment| deployment.item(None))
        .collect();
    let targets = match judge::judge(&items, to, now, &BTreeMap::new()) {
        Ok(judged) => judged,
        Err(refused) => return undeployable(&world, to.unwrap_or_default(), &refused),
    };
    let mut lives: Vec<(Live, (Option<i32>, u64))> = Vec::new();
    let mut failed = false;
    for (deployment, verdict) in deployments.iter().zip(&targets) {
        let candidate = verdict.target.map(|at| &deployment.candidates[at]);
        let (mut live, task) = match form::probe_one(&world, deployment, candidate, form::PROBE) {
            Ok(found) => found,
            Err(()) => {
                failed = true;
                continue;
            }
        };
        if args.drift && live.state == LiveState::Live {
            match form::drift(&world, deployment, candidate, &live) {
                Ok(Some((drifted, _))) => live.drift = Some(drifted),
                Ok(None) => {}
                Err(()) => {
                    failed = true;
                    continue;
                }
            }
        }
        lives.push((live, task));
    }
    if failed {
        return Exit::Withheld;
    }
    // Judged again on what is live: the target and its direction are
    // what an apply would deploy, so a prepared plan is made for them.
    let items: Vec<Item> = deployments
        .iter()
        .zip(&lives)
        .map(|(deployment, (live, _))| deployment.item(Some(live.clone())))
        .collect();
    let judged = match judge::judge(&items, to, now, &BTreeMap::new()) {
        Ok(judged) => judged,
        Err(refused) => return undeployable(&world, to.unwrap_or_default(), &refused),
    };
    let mut entries: Vec<Value> = Vec::new();
    for ((deployment, verdict), (live, task)) in deployments.iter().zip(&judged).zip(&lives) {
        let candidate = verdict.target.map(|at| &deployment.candidates[at]);
        let mut prepared = Value::Null;
        if let (Some(dir), Some(candidate)) = (&args.prepare, candidate)
            && matches!(verdict.state, State::Deploy | State::Waiting)
            && verdict.reason != Some(judge::PROBE_PENDING)
            && form::has_plan(&world, deployment)
        {
            match form::prepare(&world, deployment, candidate, live, verdict.direction, dir) {
                Ok(found) => {
                    prepared = found;
                }
                Err(()) => {
                    failed = true;
                    continue;
                }
            }
        }
        let task = json!({ "exit": task.0, "seconds": task.1 });
        entries.push(json!({
            "id": deployment.id,
            "version": candidate.map(|candidate| &candidate.version),
            "build": candidate.map(|candidate| &candidate.build),
            "live": live_json(live),
            "prepared": prepared,
            "task": task,
        }));
    }
    if failed {
        return Exit::Withheld;
    }
    let document = json!({
        "schema": PROBE_SCHEMA,
        "head": world.head,
        "environment": args.env,
        "probed_at": judge::format_time(now),
        "drift": args.drift,
        "deployments": entries,
    });
    if args.common.json {
        if let Err(exit) = print(document) {
            return exit;
        }
    } else {
        for entry in document["deployments"].as_array().into_iter().flatten() {
            outln!(
                "probe {} {} version {} build {}",
                entry["id"].as_str().unwrap_or_default(),
                entry["live"]["state"].as_str().unwrap_or_default(),
                entry["live"]["version"].as_str().unwrap_or("null"),
                entry["live"]["build"].as_str().unwrap_or("null"),
            );
        }
        outln!(
            "deploy probe environment={} head={} deployments={}",
            args.env,
            world.head,
            document["deployments"].as_array().map_or(0, Vec::len)
        );
    }
    Exit::Clean
}
