//! What CD must do per line and channel: [`plan`] finds the sealed
//! versions the remote has not tagged, the caller reads their commits
//! and tags, and [`decide`] judges each in [`line_order`].

use std::collections::{BTreeMap, BTreeSet};

use changelog_kdl::ItemKind;
use changelog_kdl::types::Release;
use changelog_model::{Family, Index, Settled};
use map_kdl::types::{Artifact, ArtifactKind, Delivery, Line, TargetKind};
use map_model::{Graph, Identities, Model, UnitIdentity};

use crate::desired::{self, environments};
pub use crate::desired::{Cycle, Environment, line_order};
use crate::{Record, ReleaseState};

/// The reason of a `none` decision on a channel no release is on.
pub const NO_RELEASE: &str = "no release on this channel";

/// The reason of a `none` decision on a tagged current release whose
/// tag object the caller did not read, so nothing can vouch for it.
pub const TAG_NOT_READ: &str = "tag object was not read";

/// The object key template of an `object-store` target without `key`.
pub const DEFAULT_OBJECT_KEY: &str = "{line}/{version}/{file}";

/// The identity dimension npm package names are read in.
const NPM_DIMENSION: &str = "node";

/// The reason of a `none` decision on a line whose changes need a
/// release no release record includes yet: there is nothing new to
/// publish until one is written.
pub const UNRELEASED_CHANGES: &str = "unreleased changes need a release record";

/// The reason of a `none` decision on a release record without `sealed`:
/// the release is open and may still collect changes.
pub const NOT_SEALED: &str = "release is not sealed";

/// The reason of a `none` decision on a sealed release the remote has
/// not tagged and its record yanks: it is never published.
pub const YANKED: &str = "release is yanked";

/// The reason of a `none` decision on a sealed release the remote has
/// not tagged whose release commit holds work its record does not
/// include, when a later release of the line and channel can be
/// published: the old release was superseded and is never published.
pub const SUPERSEDED: &str = "never tagged, superseded by a later release";

/// The reason of a `none` decision on a sealed release whose record no
/// commit of the branch's first-parent history touched: there is no
/// commit to build it at.
pub const UNCOMMITTED: &str = "release record is not committed";

/// The `error` of a decision blocked by uncovered commits.
pub const UNCOVERED_COMMITS: &str = "uncovered-commits";

/// The `error` of a release whose release commit holds work of changes
/// that need the line's release and that no release accounts for.
pub const UNRELEASED_CODE: &str = "unreleased-code";

/// The `error` of a published tag that names another commit than the
/// version's release commit.
pub const TAG_MOVED: &str = "tag-moved";

/// The `error` of a decision whose published tag carries another
/// identity.
pub const PUBLISHED_VERSION_CHANGED: &str = "published-version-changed";

/// The error of a release whose records fail `vet changelog`: it is not
/// published, so every published release was vetted when it was cut.
pub const RELEASE_RECORDS_FAIL: &str = "release-records-fail";

/// How an input that must be delivered before its consumers' code is
/// named in a release's delivery order.
pub const INPUT_PREFIX: &str = "input:";

/// What `plan` reads.
pub struct Inputs<'a> {
    pub branch: &'a str,
    pub model: &'a Model,
    pub graph: &'a Graph,
    /// Each component's public identifiers, for the packages artifacts
    /// publish as.
    pub identities: &'a Identities,
    pub config: &'a Settled,
    pub index: &'a Index,
    /// Every derived per-version record.
    pub records: &'a [Record],
    /// The uncovered commits in coverage scope at HEAD, each with the
    /// lines it reaches.
    pub uncovered: &'a [(String, Vec<String>)],
    /// Each line's changes that need its release and that the line has
    /// not released, by line.
    pub unreleased: &'a BTreeMap<String, Vec<String>>,
    /// Each line's changes that need its release, released or not.
    pub needs: &'a BTreeMap<String, Vec<String>>,
    /// The commits each change names, as resolved, by change.
    pub change_commits: &'a BTreeMap<String, Vec<String>>,
    /// Every tag the remote has, by name.
    pub published: &'a BTreeSet<String>,
}

/// One (line, channel) the branch may publish on, before the remote's
/// tag objects and the history were read.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Candidate {
    pub line: String,
    pub channel: String,
    pub state: State,
    /// How many of the line's changes need a release no release record
    /// includes.
    pub pending: usize,
    /// The uncovered commits that reach the line. They block each of its
    /// decisions but a release, which only those its release commit
    /// holds block.
    pub uncovered: Vec<String>,
}

/// Where a candidate stands before its tags and history are read.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum State {
    /// No release of the line is on the channel.
    NoRelease,
    /// The channel's current release, which the remote has tagged.
    Tagged(Box<Latest>),
    /// The channel's releases above the highest version the remote has
    /// tagged, lowest first.
    Unpublished(Vec<Unpublished>),
    /// A line that delivers nothing: only its latest version on the
    /// channel and that version's tag, which is never looked up.
    Undelivered {
        version: Option<String>,
        tag: Option<String>,
    },
}

/// One release the remote has not tagged.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Unpublished {
    /// A sealed release: ready to publish.
    Sealed(Box<Latest>),
    /// A release record without `sealed`, still open.
    Open { version: String, tag: String },
    /// A sealed release its record yanks: never published.
    Yanked { version: String, tag: String },
}

/// A version as the per-version records describe it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Latest {
    pub version: String,
    pub tag: String,
    /// The release record, from the repository root.
    pub release: String,
    /// The identity the tag annotation carries: the line's first
    /// releasable member's.
    pub identity: String,
    pub rebuilt_at: Option<String>,
    /// The members in delivery order, each with its record and what it
    /// publishes on the channel.
    pub components: Vec<Component>,
    /// Every published artifact in delivery order, after every input
    /// a member consumes that is delivered before code.
    pub order: Vec<String>,
    /// The changes the release defers, in declaration order.
    pub deferred: Vec<String>,
    /// Each change that needs the line's release and that neither this
    /// release nor one of lower precedence of the line carries, nor this
    /// one defers, with its commits.
    pub unaccounted: Vec<(String, Vec<String>)>,
    /// The commit to build: the release commit, once [`decide`] read it.
    pub build_commit: Option<String>,
    /// Whether HEAD builds what `build_commit` does: `build_commit` is
    /// an ancestor of HEAD and no path that differs between them
    /// reaches the line. `None` until the caller that reads git sets it.
    pub head_equivalent: Option<bool>,
}

/// One member a release publishes.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Component {
    pub component: String,
    /// The version file, from the repository root.
    pub record: String,
    pub identity: String,
    /// Each artifact it delivers on the channel.
    pub publish: Vec<Publish>,
}

/// One artifact a release publishes.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Publish {
    pub artifact: String,
    pub kind: String,
    /// The component's public identifier this kind publishes as: the
    /// npm package name of an `npm-tarball`, the declared id of an
    /// `oci-image`; `None` for other kinds or when nothing names it.
    pub package: Option<String>,
    pub checksum: Option<String>,
    pub version_embedded: bool,
    /// The files it is built as, one per platform.
    pub files: Vec<File>,
    /// The name of every target it is delivered to on the channel.
    pub to: Vec<String>,
    /// Each target it is delivered to on the channel, as declared.
    pub targets: Vec<To>,
    /// The deploy environments its targets bind to the channel, by
    /// target then environment name.
    pub environments: Vec<Environment>,
    /// The previous version whose artifact is the same build, when the
    /// artifact does not embed its version.
    pub reuse_from: Option<Reuse>,
}

/// One file an artifact is built as: its `name` template expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct File {
    pub platform: Option<String>,
    pub name: String,
}

/// One target a delivery goes to on a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct To {
    pub name: String,
    pub kind: String,
    pub repo: Option<String>,
    pub access: Option<String>,
    pub registry: Option<String>,
    /// The repository an OCI registry receives: the declared one, else
    /// the artifact's package.
    pub repository: Option<String>,
    pub url: Option<String>,
    pub formula: Option<String>,
    /// The registry tags the target gives the channel, as declared.
    pub channel_tags: Vec<String>,
    /// The target's deploy environments bound to the channel, by name.
    pub environments: Vec<Deploy>,
    /// For an `object-store` target, each file's object key.
    pub objects: Option<Vec<Object>>,
}

/// One file an object store receives, under its expanded key.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Object {
    pub file: String,
    pub key: String,
}

/// One deploy environment of a target.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Deploy {
    pub env: String,
    pub name: String,
    pub route: Option<String>,
    pub main: Option<String>,
}

/// The previous version an artifact may be reused from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Reuse {
    pub version: String,
    pub tag: String,
    /// The previous version's file, from the repository root.
    pub record: String,
}

/// A tag as the remote has it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Tag {
    /// The remote has no such tag.
    Absent,
    /// The tag exists; its annotation carries this identity, and it
    /// names this commit.
    Published { identity: String, commit: String },
}

/// What [`decide`] asks of the branch's history.
pub trait History {
    /// The release commit of a release record (its path from the
    /// root): the first-parent commit that wrote its seal as it stands,
    /// so a rewrite that keeps the seal does not move it. `None` when
    /// no first-parent commit touched it.
    fn release_commit(&self, release: &str) -> Option<&str>;
    /// The newest commit of HEAD's first-parent history that touched
    /// the record: a tag made there, as relmap made them before the
    /// release commit kept to the seal, still names the release.
    fn last_written(&self, _release: &str) -> Option<&str> {
        None
    }
    /// Whether `commit`, a commit HEAD reaches, is `at` or one of its
    /// ancestors.
    fn reaches(&self, at: &str, commit: &str) -> bool;
    /// Whether a tag at `tagged` names the release made at `at`:
    /// the record is the same at both, and `tagged` is an ancestor,
    /// or a descendant that brought the record in on its first-parent
    /// line (the merge of a branch that sealed it).
    fn unchanged_between(&self, _release: &str, _tagged: &str, _at: &str) -> bool {
        false
    }
}

/// One decision.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Decision {
    pub line: String,
    pub channel: String,
    pub outcome: Outcome,
}

/// What CD must do. Exhaustive on purpose: every renderer must say
/// what a new outcome means before it compiles.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// Build this version at its release commit and publish it.
    Release(Box<Latest>),
    /// The channel's current release, tagged on its release commit with
    /// its identity: each target should hold it. `build_commit` is the
    /// tagged commit; `pending` counts the changes waiting for a record.
    Published { latest: Box<Latest>, pending: usize },
    /// Nothing; `version` and `tag` when the channel has a release, and
    /// the count of changes waiting for a release record.
    None {
        version: Option<String>,
        tag: Option<String>,
        reason: &'static str,
        pending: usize,
    },
    /// Uncovered commits block the channel; for a release to publish,
    /// those its release commit holds, and then its version and tag.
    Uncovered {
        version: Option<String>,
        tag: Option<String>,
        commits: Vec<String>,
    },
    /// The release commit holds work of changes no release accounts
    /// for: each change with those of its commits the release commit
    /// holds.
    Unreleased {
        version: String,
        tag: String,
        build_commit: String,
        changes: Vec<(String, Vec<String>)>,
    },
    /// The published tag carries another identity than the version.
    Changed {
        version: String,
        tag: String,
        identity: String,
        published: String,
    },
    /// The published tag names another commit than the release commit.
    Moved {
        version: String,
        tag: String,
        expected: String,
        found: String,
    },
    /// A release to publish whose records fail `vet changelog` at the
    /// build commit: each finding's code.
    Unvetted {
        version: String,
        tag: String,
        findings: Vec<String>,
    },
}

impl Outcome {
    /// The decision word: `release`, `published`, `none`, or `error`.
    pub fn word(&self) -> &'static str {
        match self {
            Outcome::Release(_) => "release",
            Outcome::Published { .. } => "published",
            Outcome::None { .. } => "none",
            Outcome::Uncovered { .. }
            | Outcome::Unreleased { .. }
            | Outcome::Changed { .. }
            | Outcome::Moved { .. }
            | Outcome::Unvetted { .. } => "error",
        }
    }
}

/// A plan that cannot be made: a release the records do not describe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanProblem {
    pub line: String,
    pub version: String,
    pub message: String,
}

/// The channels the branch may publish on, by name: each declared
/// channel whose `branch` pattern matches it.
pub fn channels(config: &Settled, branch: &str) -> Vec<String> {
    let mut found: Vec<String> = config
        .channel_names()
        .into_iter()
        .filter(|name| {
            config
                .channel(name)
                .is_some_and(|channel| map_model::matches(&channel.branch, branch))
        })
        .map(str::to_owned)
        .collect();
    found.sort();
    found
}

/// Every candidate of the branch: for each line with a releasable
/// member, or with changes waiting for a release record, and each of
/// its channels the branch may publish on, the channel's current
/// release when the remote has tagged it, else every release above the
/// highest version the remote has tagged.
pub fn plan(inputs: &Inputs) -> Result<Vec<Candidate>, Vec<PlanProblem>> {
    let allowed = channels(inputs.config, inputs.branch);
    let records = typed_releases(inputs.index);
    let (ordered, _) = changelog_model::releases(inputs.index);
    let owned = crate::owned_by(inputs.index, inputs.config, inputs.branch);
    let state = ReleaseState::on_branch(&ordered, inputs.config, &owned);
    let mut candidates = Vec::new();
    let mut problems = Vec::new();
    for line in inputs.model.lines() {
        let name = line.name.as_str();
        let members = members_in_order(inputs, line);
        let pending = inputs.unreleased.get(name).map_or(0, Vec::len);
        if members.is_empty() && pending == 0 {
            continue;
        }
        let uncovered: BTreeSet<String> = inputs
            .uncovered
            .iter()
            .filter(|(_, lines)| lines.iter().any(|reached| reached == name))
            .map(|(commit, _)| commit.clone())
            .collect();
        for channel in line
            .channels
            .iter()
            .map(|channel| channel.as_str())
            .filter(|channel| allowed.iter().any(|allowed| allowed == channel))
        {
            let tagged = |release: &changelog_model::Release| {
                inputs.published.contains(&tag_of(line, release.version()))
            };
            let latest = |release: &changelog_model::Release| {
                latest_of(inputs, &state, line, &members, &records, release).map_err(|message| {
                    PlanProblem {
                        line: name.to_owned(),
                        version: release.version().to_owned(),
                        message,
                    }
                })
            };
            // An ephemeral channel's releases belong to the branch that
            // cut them.
            // A yanked release the remote has tagged is out of view: the
            // channel's current release is the one below it.
            let in_view: Vec<&changelog_model::Release> = state
                .in_view(name, channel)
                .into_iter()
                .filter(|release| release.yanked().is_none() || !tagged(release))
                .collect();
            let planned = match in_view.first() {
                None => Ok(State::NoRelease),
                Some(current) if members.is_empty() => Ok(State::Undelivered {
                    version: Some(current.version().to_owned()),
                    tag: Some(tag_of(line, current.version())),
                }),
                Some(current) if tagged(current) => {
                    latest(current).map(|found| State::Tagged(Box::new(found)))
                }
                Some(_) => in_view
                    .iter()
                    .take_while(|release| !tagged(release))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|release| match release.sealed() {
                        Some(_) if release.yanked().is_some() => Ok(Unpublished::Yanked {
                            version: release.version().to_owned(),
                            tag: tag_of(line, release.version()),
                        }),
                        Some(_) => {
                            latest(release).map(|found| Unpublished::Sealed(Box::new(found)))
                        }
                        None => Ok(Unpublished::Open {
                            version: release.version().to_owned(),
                            tag: tag_of(line, release.version()),
                        }),
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(State::Unpublished),
            };
            match planned {
                Ok(planned) => candidates.push(Candidate {
                    line: name.to_owned(),
                    channel: channel.to_owned(),
                    state: planned,
                    pending,
                    uncovered: uncovered.iter().cloned().collect(),
                }),
                Err(problem) => problems.push(problem),
            }
        }
    }
    if problems.is_empty() {
        Ok(candidates)
    } else {
        Err(problems)
    }
}

/// The tags whose objects [`decide`] compares: each channel's current
/// release the remote has tagged, sorted and distinct.
pub fn tags(candidates: &[Candidate]) -> Vec<String> {
    let found: BTreeSet<String> = candidates
        .iter()
        .filter_map(|candidate| match &candidate.state {
            State::Tagged(latest) => Some(latest.tag.clone()),
            _ => None,
        })
        .collect();
    found.into_iter().collect()
}

/// Every version a decision cites the version files of, by (line,
/// version): each tagged current release and each sealed one to
/// publish.
pub fn cited(candidates: &[Candidate]) -> Vec<(String, &Latest)> {
    candidates
        .iter()
        .flat_map(|candidate| match &candidate.state {
            State::Tagged(latest) => vec![(candidate.line.clone(), latest.as_ref())],
            State::Unpublished(versions) => versions
                .iter()
                .filter_map(|version| match version {
                    Unpublished::Sealed(latest) => Some((candidate.line.clone(), latest.as_ref())),
                    Unpublished::Open { .. } | Unpublished::Yanked { .. } => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// Every release record [`decide`] needs the release commit of, from
/// the repository root, sorted and distinct.
pub fn release_records(candidates: &[Candidate]) -> Vec<String> {
    let found: BTreeSet<String> = cited(candidates)
        .into_iter()
        .map(|(_, latest)| latest.release.clone())
        .collect();
    found.into_iter().collect()
}

/// Every release record of a sealed release to publish, from the
/// repository root: the ones [`History::reaches`] is asked about.
pub fn to_publish(candidates: &[Candidate]) -> Vec<String> {
    let found: BTreeSet<String> = candidates
        .iter()
        .flat_map(|candidate| match &candidate.state {
            State::Unpublished(versions) => versions
                .iter()
                .filter_map(|version| match version {
                    Unpublished::Sealed(latest) => Some(latest.release.clone()),
                    Unpublished::Open { .. } | Unpublished::Yanked { .. } => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    found.into_iter().collect()
}

/// Judge every candidate against the remote's tags and the history, in
/// delivery order: lines as `order` gives them, each line's channels as
/// the line declares them, each channel's versions lowest first. A tag
/// `remote` does not name is absent.
pub fn decide(
    candidates: Vec<Candidate>,
    remote: &BTreeMap<String, Tag>,
    history: &dyn History,
    order: &[String],
) -> Vec<Decision> {
    let mut decisions: Vec<Decision> = Vec::new();
    for candidate in candidates {
        let pending = candidate.pending;
        // Waiting changes outrank why nothing else is published.
        let reason = |otherwise| {
            if pending > 0 {
                UNRELEASED_CHANGES
            } else {
                otherwise
            }
        };
        let uncovered = candidate.uncovered;
        let blocked = || {
            (!uncovered.is_empty()).then(|| Outcome::Uncovered {
                version: None,
                tag: None,
                commits: uncovered.clone(),
            })
        };
        let outcomes: Vec<Outcome> = match candidate.state {
            State::NoRelease => vec![blocked().unwrap_or(Outcome::None {
                version: None,
                tag: None,
                reason: reason(NO_RELEASE),
                pending,
            })],
            State::Undelivered { version, tag } => vec![blocked().unwrap_or(Outcome::None {
                version,
                tag,
                reason: UNRELEASED_CHANGES,
                pending,
            })],
            State::Tagged(latest) => {
                vec![blocked().unwrap_or_else(|| tagged(*latest, remote, history, pending))]
            }
            State::Unpublished(versions) => {
                let waiting = versions
                    .iter()
                    .any(|version| matches!(version, Unpublished::Sealed(_)));
                let outcomes: Vec<Outcome> = versions
                    .into_iter()
                    .map(|version| match version {
                        // With a sealed release waiting, the open one
                        // after it is no reason to block the channel.
                        Unpublished::Yanked { version, tag } => Outcome::None {
                            version: Some(version),
                            tag: Some(tag),
                            reason: YANKED,
                            pending,
                        },
                        Unpublished::Open { version, tag } => {
                            let open = Outcome::None {
                                version: Some(version),
                                tag: Some(tag),
                                reason: NOT_SEALED,
                                pending,
                            };
                            if waiting {
                                open
                            } else {
                                blocked().unwrap_or(open)
                            }
                        }
                        Unpublished::Sealed(latest) => {
                            unpublished(*latest, &uncovered, history, pending)
                        }
                    })
                    .collect();
                supersede(outcomes, pending)
            }
        };
        decisions.extend(outcomes.into_iter().map(|outcome| Decision {
            line: candidate.line.clone(),
            channel: candidate.channel.clone(),
            outcome,
        }));
    }
    // The plan holds each line's channels in declaration order and each
    // channel's versions lowest first; the stable sort keeps both.
    let rank = |line: &str| order.iter().position(|named| named == line);
    decisions.sort_by_key(|decision| rank(&decision.line));
    decisions
}

/// A never-tagged release whose release commit holds work its record
/// leaves out is `none`, not `error`, once a later release of the line
/// and channel can be published. Without one it stays the error.
fn supersede(outcomes: Vec<Outcome>, pending: usize) -> Vec<Outcome> {
    let mut later = false;
    let mut out: Vec<Outcome> = outcomes
        .into_iter()
        .rev()
        .map(|outcome| match outcome {
            Outcome::Release(_) => {
                later = true;
                outcome
            }
            Outcome::Unreleased { version, tag, .. } if later => Outcome::None {
                version: Some(version),
                tag: Some(tag),
                reason: SUPERSEDED,
                pending,
            },
            other => other,
        })
        .collect();
    out.reverse();
    out
}

/// A current release the remote has tagged: the tag must carry its
/// identity and name its release commit, and then it is published.
fn tagged(
    mut latest: Latest,
    remote: &BTreeMap<String, Tag>,
    history: &dyn History,
    pending: usize,
) -> Outcome {
    let Some(Tag::Published { identity, commit }) = remote.get(&latest.tag) else {
        return Outcome::None {
            version: Some(latest.version),
            tag: Some(latest.tag),
            reason: TAG_NOT_READ,
            pending,
        };
    };
    if *identity != latest.identity {
        return Outcome::Changed {
            version: latest.version,
            tag: latest.tag,
            identity: latest.identity,
            published: identity.clone(),
        };
    }
    let names = |at: &str| at == commit || history.unchanged_between(&latest.release, commit, at);
    match history.release_commit(&latest.release) {
        Some(expected)
            if !names(expected) && !history.last_written(&latest.release).is_some_and(names) =>
        {
            Outcome::Moved {
                version: latest.version,
                tag: latest.tag,
                expected: expected.to_owned(),
                found: commit.clone(),
            }
        }
        _ => {
            latest.build_commit = Some(commit.clone());
            Outcome::Published {
                latest: Box::new(latest),
                pending,
            }
        }
    }
}

/// A sealed release the remote has not tagged, judged at its release
/// commit: work that landed after it never blocks it.
fn unpublished(
    mut latest: Latest,
    uncovered: &[String],
    history: &dyn History,
    pending: usize,
) -> Outcome {
    let Some(at) = history.release_commit(&latest.release).map(str::to_owned) else {
        return Outcome::None {
            version: Some(latest.version),
            tag: Some(latest.tag),
            reason: UNCOMMITTED,
            pending,
        };
    };
    let held = |commits: &[String]| -> Vec<String> {
        commits
            .iter()
            .filter(|commit| history.reaches(&at, commit))
            .cloned()
            .collect()
    };
    let commits = held(uncovered);
    if !commits.is_empty() {
        return Outcome::Uncovered {
            version: Some(latest.version),
            tag: Some(latest.tag),
            commits,
        };
    }
    let changes: Vec<(String, Vec<String>)> = latest
        .unaccounted
        .iter()
        .map(|(change, commits)| (change.clone(), held(commits)))
        .filter(|(_, commits)| !commits.is_empty())
        .collect();
    if !changes.is_empty() {
        return Outcome::Unreleased {
            version: latest.version,
            tag: latest.tag,
            build_commit: at,
            changes,
        };
    }
    latest.build_commit = Some(at);
    Outcome::Release(Box::new(latest))
}

fn typed_releases(index: &Index) -> BTreeMap<(String, String), &Release> {
    let mut found = BTreeMap::new();
    for entry in index.entries() {
        if entry.family() != Family::Releases {
            continue;
        }
        for value in entry.values() {
            if let ItemKind::Release(record) = value {
                found.insert(
                    (
                        record.line.as_str().to_owned(),
                        record.version.as_str().to_owned(),
                    ),
                    record,
                );
            }
        }
    }
    found
}

/// The line's releasable members in the order its `components` names
/// them, each pattern's matches by path.
fn members_in_order(inputs: &Inputs, line: &Line) -> Vec<String> {
    let name = line.name.as_str();
    let held: BTreeSet<&str> = inputs.graph.members(name).collect();
    let mut found: Vec<String> = Vec::new();
    for pattern in &line.components {
        for member in &held {
            if map_model::matches(pattern, member)
                && !found.iter().any(|seen| seen == member)
                && delivered(inputs.model, member)
            {
                found.push((*member).to_owned());
            }
        }
    }
    for member in held {
        if !found.iter().any(|seen| seen == member) && delivered(inputs.model, member) {
            found.push(member.to_owned());
        }
    }
    found
}

/// Whether `component` has an artifact delivered anywhere.
fn delivered(model: &Model, component: &str) -> bool {
    model.artifacts().any(|artifact| {
        artifact.component.as_deref() == Some(component) && !artifact.deliveries.is_empty()
    })
}

/// The release `ordered` of `line`, from its records.
fn latest_of(
    inputs: &Inputs,
    state: &ReleaseState<'_, '_>,
    line: &Line,
    members: &[String],
    releases: &BTreeMap<(String, String), &Release>,
    ordered: &changelog_model::Release,
) -> Result<Latest, String> {
    let name = line.name.as_str();
    let version = ordered.version();
    let release = releases
        .get(&(name.to_owned(), version.to_owned()))
        .ok_or_else(|| format!("release {name} {version} is not declared"))?;
    let records: Vec<&Record> = members
        .iter()
        .filter_map(|member| {
            inputs
                .records
                .iter()
                .find(|record| &record.path == member && record.version == version)
        })
        .collect();
    let Some(first) = records.first() else {
        return Err(format!(
            "release {name} {version} derives no version file for any releasable member"
        ));
    };
    let channel = release.channel.as_str();
    let publish_of = |record: &Record| -> Vec<Publish> {
        let previous = desired::previous_of(inputs.config, inputs.records, state, record);
        inputs
            .model
            .artifacts()
            .filter(|artifact| artifact.component.as_deref() == Some(record.path.as_str()))
            .filter_map(|artifact| {
                let delivered: Vec<&Delivery> = artifact
                    .deliveries
                    .iter()
                    .filter(|delivery| {
                        delivery
                            .channel
                            .as_ref()
                            .is_none_or(|only| only.as_str() == channel)
                    })
                    .collect();
                if delivered.is_empty() {
                    return None;
                }
                let name = artifact.name.as_str();
                let files = files(artifact, &record.path, version);
                let package = package(inputs.identities, artifact, &record.path);
                let at = At {
                    line: line.name.as_str(),
                    channel,
                    version,
                    component: &record.path,
                    files: &files,
                    package: package.as_deref(),
                };
                let targets: Vec<To> = delivered
                    .iter()
                    .filter_map(|delivery| to_target(inputs.model, delivery, &at))
                    .collect();
                // A null rebuilt_at (divergent heads) never matches.
                let reuse_from = previous
                    .filter(|earlier| {
                        !artifact.version_embedded
                            && record.rebuilt_at.is_some()
                            && earlier.rebuilt_at == record.rebuilt_at
                            && earlier.artifacts.iter().any(|built| built == name)
                    })
                    .map(|earlier| Reuse {
                        version: earlier.version.clone(),
                        tag: tag_of(line, &earlier.version),
                        record: earlier.file(),
                    });
                Some(Publish {
                    artifact: name.to_owned(),
                    kind: artifact.kind.member().to_owned(),
                    package,
                    checksum: artifact
                        .checksum
                        .map(|checksum| checksum.member().to_owned()),
                    version_embedded: artifact.version_embedded,
                    to: targets.iter().map(|target| target.name.clone()).collect(),
                    files,
                    targets,
                    environments: environments(inputs.model, &delivered, channel),
                    reuse_from,
                })
            })
            .collect()
    };
    let mut components: Vec<Component> = records
        .iter()
        .map(|record| Component {
            component: record.component.clone(),
            record: record.file(),
            identity: record.identity.clone(),
            publish: publish_of(record),
        })
        .collect();
    let order = delivery_order(inputs, &records, &components);
    let position = |artifact: &str| order.iter().position(|named| named == artifact);
    for component in &mut components {
        component
            .publish
            .sort_by_key(|publish| position(&publish.artifact));
    }
    components.sort_by_key(|component| {
        component
            .publish
            .first()
            .and_then(|publish| position(&publish.artifact))
    });
    let order = before_code(inputs.model, &records)
        .into_iter()
        .chain(order)
        .collect();
    let deferred = release
        .deferrals
        .iter()
        .flat_map(|deferral| deferral.changes.iter())
        .map(|change| change.written().to_owned())
        .collect();
    let unaccounted = unaccounted(inputs, state, ordered)?;
    Ok(Latest {
        version: version.to_owned(),
        tag: tag_of(line, version),
        release: first.release.clone(),
        identity: first.identity.clone(),
        rebuilt_at: first.rebuilt_at.clone(),
        components,
        order,
        deferred,
        unaccounted,
        build_commit: None,
        head_equivalent: None,
    })
}

/// Each change needing the line's release that `release` leaves
/// unaccounted, with its commits: no release of the line at or below
/// it carries or defers it. A stable release never blocks the next rc.
fn unaccounted(
    inputs: &Inputs,
    state: &ReleaseState<'_, '_>,
    release: &changelog_model::Release,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let line = release.line();
    let Some(needs) = inputs.needs.get(line) else {
        return Ok(Vec::new());
    };
    let mut accounted = state.carried(release)?;
    accounted.extend(release.deferred().iter().cloned());
    accounted.extend(state.unversioned(line));
    for earlier in state.below(line, release.version(), |_| true) {
        accounted.extend(state.carried(earlier)?);
    }
    Ok(needs
        .iter()
        .filter(|change| !accounted.contains(*change))
        .map(|change| {
            let commits = inputs
                .change_commits
                .get(change)
                .cloned()
                .unwrap_or_default();
            (change.clone(), commits)
        })
        .collect())
}

/// The identifier `artifact` of the component at `path` publishes as:
/// an npm tarball's is the node id, an OCI image's only a declared
/// one; a declared id wins over what a kind reads.
fn package(identities: &Identities, artifact: &Artifact, path: &str) -> Option<String> {
    let unit = identities.unit(path)?;
    match artifact.kind {
        ArtifactKind::NpmTarball => unit
            .declared
            .clone()
            .or_else(|| read_in(unit, NPM_DIMENSION)),
        ArtifactKind::OciImage => unit.declared.clone(),
        _ => None,
    }
}

/// The one identifier the unit's kinds read in `dimension`, when they
/// agree.
fn read_in(unit: &UnitIdentity, dimension: &str) -> Option<String> {
    let read: BTreeSet<&str> = unit
        .claims
        .iter()
        .filter(|claim| claim.dimension == dimension)
        .filter_map(|claim| claim.id.as_deref())
        .collect();
    match read.into_iter().collect::<Vec<_>>().as_slice() {
        [only] => Some((*only).to_owned()),
        _ => None,
    }
}

/// The last segment of a component's path, as templates name it.
fn base_of(component: &str) -> &str {
    component.rsplit('/').next().unwrap_or(component)
}

/// The files `artifact` is built as for `version`: its `name` template
/// expanded per platform, or once. `{version}`, `{triple}`, and
/// `{binary}`/`{component}` (the path's last segment) are filled; any
/// other placeholder stays as written.
fn files(artifact: &Artifact, component: &str, version: &str) -> Vec<File> {
    let Some(template) = &artifact.file_name else {
        return Vec::new();
    };
    let base = base_of(component);
    let expand = |platform: Option<&String>| {
        let mut name = template
            .as_str()
            .replace("{version}", version)
            .replace("{binary}", base)
            .replace("{component}", base);
        if let Some(platform) = platform {
            name = name.replace("{triple}", platform);
        }
        File {
            platform: platform.cloned(),
            name,
        }
    };
    if artifact.platforms.is_empty() {
        return vec![expand(None)];
    }
    artifact
        .platforms
        .iter()
        .map(|platform| expand(Some(platform)))
        .collect()
}

/// What one artifact of one release a target receives is expanded with.
struct At<'a> {
    line: &'a str,
    channel: &'a str,
    version: &'a str,
    component: &'a str,
    files: &'a [File],
    package: Option<&'a str>,
}

/// The target one delivery goes to on the channel, as the map declares
/// it; `None` for a target the map does not declare.
fn to_target(model: &Model, delivery: &Delivery, at: &At) -> Option<To> {
    let channel = at.channel;
    let name = delivery.target.written();
    let declared = model.target(name)?;
    let environments = declared
        .envs
        .iter()
        .filter(|(_, bound)| bound.channel.as_str() == channel)
        .map(|(env, bound)| Deploy {
            env: env.clone(),
            name: bound.name.as_str().to_owned(),
            route: bound.route.clone(),
            main: bound.main.clone(),
        })
        .collect();
    let oci = declared.kind == TargetKind::OciRegistry;
    let objects = (declared.kind == TargetKind::ObjectStore).then(|| {
        let template = declared
            .key
            .as_ref()
            .map_or(DEFAULT_OBJECT_KEY, |key| key.as_str());
        at.files
            .iter()
            .map(|file| Object {
                file: file.name.clone(),
                key: object_key(template, at, &file.name),
            })
            .collect()
    });
    Some(To {
        name: name.to_owned(),
        kind: declared.kind.member().to_owned(),
        repo: declared.repo.clone(),
        access: declared.access.map(|access| access.member().to_owned()),
        registry: declared.registry.clone(),
        repository: declared
            .repository
            .clone()
            .or_else(|| at.package.filter(|_| oci).map(str::to_owned)),
        url: declared.url.clone(),
        formula: delivery
            .formula
            .as_ref()
            .map(|formula| formula.as_str().to_owned()),
        channel_tags: declared
            .channel_tags
            .get(channel)
            .map(|tags| {
                tags.tags
                    .iter()
                    .map(|tag| tag.as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default(),
        environments,
        objects,
    })
}

/// One file's object key: `template` with `{line}`, `{version}`,
/// `{channel}`, `{file}` and `{component}` (the last segment of the
/// component's path) expanded; vet refuses any other placeholder.
fn object_key(template: &str, at: &At, file: &str) -> String {
    template
        .replace("{line}", at.line)
        .replace("{version}", at.version)
        .replace("{channel}", at.channel)
        .replace("{component}", base_of(at.component))
        .replace("{file}", file)
}

/// What `artifact` of the component at `component` is released as in
/// `version` of `line` on `channel`: its files, and each target it is
/// delivered to there with that target's settings.
pub fn deliverable(
    model: &Model,
    identities: &Identities,
    artifact: &Artifact,
    component: &str,
    line: &Line,
    channel: &str,
    version: &str,
) -> (Vec<File>, Vec<To>) {
    let files = files(artifact, component, version);
    let package = package(identities, artifact, component);
    let at = At {
        line: line.name.as_str(),
        channel,
        version,
        component,
        files: &files,
        package: package.as_deref(),
    };
    let targets = artifact
        .deliveries
        .iter()
        .filter(|delivery| {
            delivery
                .channel
                .as_ref()
                .is_none_or(|only| only.as_str() == channel)
        })
        .filter_map(|delivery| to_target(model, delivery, &at))
        .collect();
    (files, targets)
}

/// The tag a version of `line` is published as.
pub fn tag_name(line: &Line, version: &str) -> String {
    tag_of(line, version)
}

/// The tag a version of `line` is published as: the line's `tag`
/// template, else `<line>-v{version}`.
fn tag_of(line: &Line, version: &str) -> String {
    let name = line.name.as_str();
    let template = line.tag.as_ref().map_or_else(
        || format!("{name}-v{{version}}"),
        |tag| tag.as_str().to_owned(),
    );
    template
        .replace("{version}", version)
        .replace("{line}", name)
}

/// Every input a member of the release consumes that is delivered
/// before code, such as its migrations, by name and prefixed.
fn before_code(model: &Model, records: &[&Record]) -> Vec<String> {
    let paths: Vec<&str> = records.iter().map(|record| record.path.as_str()).collect();
    desired::before_code(model, &paths)
        .into_iter()
        .map(|name| format!("{INPUT_PREFIX}{name}"))
        .collect()
}

/// Every published artifact in delivery order: after the artifact it is
/// made `from`, and after every artifact of a component its own
/// component builds on; ties go by name.
fn delivery_order(inputs: &Inputs, records: &[&Record], components: &[Component]) -> Vec<String> {
    let published: Vec<(String, String)> = components
        .iter()
        .zip(records)
        .flat_map(|(component, record)| {
            component
                .publish
                .iter()
                .map(|publish| (publish.artifact.clone(), record.path.clone()))
        })
        .collect();
    let needs = desired::artifact_needs(inputs.model, inputs.graph, &published);
    desired::artifact_order(&needs)
}
