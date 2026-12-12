//! The deploy judgement: per deployment, the version it should run,
//! what is live, and whether to deploy, wait or stop. Pure: the caller
//! reads the tags, release commits and probes.

use std::collections::{BTreeMap, BTreeSet};

use changelog_model::Version;

/// What a probe answered for one deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub state: LiveState,
    pub version: Option<String>,
    pub build: Option<String>,
    /// The built digest the deployment's stamp carries, when it does:
    /// what the artifact that is live was built from, as a line's
    /// fingerprint prints it.
    pub built: Option<String>,
    /// RFC 3339, when the target can say.
    pub since: Option<String>,
    /// Whether a drift form found a drift; `None` when none ran.
    pub drift: Option<bool>,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveState {
    Live,
    /// A build was handed over and waits on something outside the
    /// pipeline (a review, an approval, processing): neither live nor
    /// failed. `version` and `build` say what waits.
    Pending,
    Absent,
    Unknown,
}

impl LiveState {
    pub fn as_str(self) -> &'static str {
        match self {
            LiveState::Live => "live",
            LiveState::Pending => "pending",
            LiveState::Absent => "absent",
            LiveState::Unknown => "unknown",
        }
    }

    pub fn parse(text: &str) -> Option<LiveState> {
        match text {
            "live" => Some(LiveState::Live),
            "pending" => Some(LiveState::Pending),
            "absent" => Some(LiveState::Absent),
            "unknown" => Some(LiveState::Unknown),
            _ => None,
        }
    }
}

impl Live {
    pub fn absent() -> Live {
        Live {
            state: LiveState::Absent,
            version: None,
            build: None,
            built: None,
            since: None,
            drift: None,
            detail: None,
        }
    }

    /// Whether the build live is the candidate's: the same build
    /// identity, or the same built digest. A live answer whose stamp
    /// carries a digest equal to the release's is the release's code,
    /// whatever identity it was stamped with.
    pub fn runs(&self, candidate: &Candidate) -> bool {
        self.state == LiveState::Live
            && (self.build.as_deref() == Some(candidate.build.as_str())
                || self
                    .built
                    .as_deref()
                    .zip(candidate.built.as_deref())
                    .is_some_and(|(live, release)| live == release))
    }

    /// The build that is live, when one is.
    pub fn live_build(&self) -> Option<&str> {
        (self.state == LiveState::Live)
            .then_some(self.build.as_deref())
            .flatten()
    }

    /// The build the deployment holds, live or pending, with which: what
    /// the deployment has moved to, whether or not it serves yet.
    pub fn held(&self) -> Option<(LiveState, &str)> {
        matches!(self.state, LiveState::Live | LiveState::Pending)
            .then_some(self.build.as_deref())
            .flatten()
            .map(|build| (self.state, build))
    }
}

/// How a release's tag reads for a deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tagged {
    /// The remote has no such tag.
    Absent,
    /// Annotated, carrying the version file's identity, at the release
    /// commit: published.
    Published {
        commit: String,
        sums: BTreeMap<String, String>,
        oci: BTreeMap<String, String>,
    },
    /// The tag exists and fails: one of [`PUBLISHED_VERSION_CHANGED`],
    /// [`TAG_MOVED`], [`TAG_NOT_ANNOTATED`], [`RELEASE_COMMIT_UNKNOWN`].
    Failed(&'static str),
}

pub const PUBLISHED_VERSION_CHANGED: &str = "published-version-changed";
pub const TAG_MOVED: &str = "tag-moved";
pub const TAG_NOT_ANNOTATED: &str = "tag-not-annotated";
pub const TAG_INCOMPLETE: &str = "tag-incomplete";
/// The tag exists, and no commit of HEAD's history touched the release
/// record: where the release was made cannot be compared.
pub const RELEASE_COMMIT_UNKNOWN: &str = "release-commit-unknown";

/// One release of the deployment's line on its channel that is sealed
/// and not yanked, a candidate to deploy.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub version: String,
    /// The identity of the build of the deployment's artifact.
    pub build: String,
    /// The built digest the release record keeps, when its line declares
    /// a fingerprint.
    pub built: Option<String>,
    pub tag: String,
    /// The release record, from the root.
    pub release: String,
    pub tagged: Tagged,
}

/// Any release of the line, on any channel, with the build of the
/// deployment's artifact: what a live build is matched against.
#[derive(Clone, Debug)]
pub struct Known {
    pub version: String,
    pub build: String,
    pub yanked: bool,
}

/// `promote from=ENV soak=…`, as the judgement needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promote {
    pub from: String,
    pub soak_secs: u64,
}

/// Which release an environment moves to: the newest it may take, or
/// each release in turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Steps {
    /// `steps newest`, the default: converge on the highest release
    /// that is published with nothing unpublished or failed between it
    /// and what is live.
    #[default]
    Newest,
    /// `steps all`: the lowest published release above what is live,
    /// one release per apply.
    All,
}

/// What one deployment is judged on.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub artifact: String,
    pub target: String,
    pub env: String,
    pub promote: Option<Promote>,
    /// `drift reconcile`.
    pub reconcile: bool,
    pub steps: Steps,
    /// Highest precedence first.
    pub candidates: Vec<Candidate>,
    /// Whether a sealed release of the line on the channel is yanked.
    pub any_yanked: bool,
    pub known: Vec<Known>,
    /// The artifact's files at each candidate version, by version; an
    /// image needs an OCI digest of one of them too.
    pub file_names: BTreeMap<String, Vec<String>>,
    pub image: bool,
    /// The deployments this one directly follows in its environment.
    pub after: Vec<String>,
    /// `None`: not probed.
    pub live: Option<Live>,
}

/// Where a deployment stands once judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Deploy,
    Live,
    Waiting,
    Blocked,
    Error,
    Unprobed,
}

impl State {
    pub const ALL: [State; 6] = [
        State::Deploy,
        State::Live,
        State::Waiting,
        State::Blocked,
        State::Error,
        State::Unprobed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Deploy => "deploy",
            State::Live => "live",
            State::Waiting => "waiting",
            State::Blocked => "blocked",
            State::Error => "error",
            State::Unprobed => "unprobed",
        }
    }

    /// `blocked` or `error`: the run exits 1.
    pub fn is_finding(self) -> bool {
        matches!(self, State::Blocked | State::Error)
    }
}

/// Which way a `deploy` moves the deployment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Back,
    Reconcile,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Forward => "forward",
            Direction::Back => "back",
            Direction::Reconcile => "reconcile",
        }
    }
}

/// What a deployment is judged to need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judged {
    pub id: String,
    pub state: State,
    /// With `deploy`.
    pub direction: Option<Direction>,
    pub reason: Option<&'static str>,
    /// RFC 3339, with `soak`.
    pub until: Option<String>,
    pub code: Option<&'static str>,
    /// The candidate that is the target version.
    pub target: Option<usize>,
    /// A higher candidate not published yet.
    pub pending: Option<String>,
    /// The deployments this one runs after in the same apply.
    pub after: Vec<String>,
    /// The deployments it waits for.
    pub waits_on: Vec<String>,
}

pub const NOT_PUBLISHED: &str = "not-published";
pub const AFTER: &str = "after";
pub const PROMOTION: &str = "promotion";
pub const SOAK: &str = "soak";
pub const LIVE_AHEAD: &str = "live-ahead";
pub const LIVE_UNKNOWN: &str = "live-unknown";
pub const DRIFT: &str = "drift";
pub const SINCE_UNKNOWN: &str = "since-unknown";
pub const NO_RELEASE: &str = "no-release";
pub const PROBE_UNKNOWN: &str = "probe-unknown";
/// The probe answers the target build pending: handed over, waiting on
/// something outside the pipeline. Nothing is applied again.
pub const PROBE_PENDING: &str = "probe-pending";

/// The code a failed tag's reason carries.
pub fn tag_code(reason: &str) -> &'static str {
    match reason {
        TAG_NOT_ANNOTATED => "RELMAP-TAG002",
        TAG_MOVED => "RELMAP-DEP017",
        PUBLISHED_VERSION_CHANGED => "RELMAP-DEP018",
        RELEASE_COMMIT_UNKNOWN => "RELMAP-DEP019",
        _ => "RELMAP-DEP005",
    }
}

/// The deployment `--to` names no deployable release for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undeployable {
    pub id: String,
}

/// Judge every item. `to`, when given, is the version each item rolls
/// to; `evidence` holds what other environments' documents of this run
/// say is live, by deployment; `now` is in seconds since the epoch.
pub fn judge(
    items: &[Item],
    to: Option<&str>,
    now: i64,
    evidence: &BTreeMap<String, Live>,
) -> Result<Vec<Judged>, Undeployable> {
    let mut judged: Vec<Judged> = Vec::with_capacity(items.len());
    for item in items {
        judged.push(first_pass(item, to)?);
    }
    // The gates, in an order where each item's dependencies come first.
    let order = gate_order(items);
    for at in order {
        let item = &items[at];
        if judged[at].state != State::Deploy {
            continue;
        }
        let verdict = gates(item, &judged[at], items, &judged, to, now, evidence);
        judged[at] = verdict;
    }
    Ok(judged)
}

/// The version of the release whose build is live, or pending, the
/// newest when several share it: where the deployment stands in the
/// line's order. `None` when nothing is held or the build is no release
/// of the line.
fn live_version(item: &Item) -> Option<Version> {
    let (_, build) = item.live.as_ref()?.held()?;
    item.known
        .iter()
        .filter(|known| known.build == build)
        .filter_map(|known| Version::parse(&known.version))
        .max()
}

/// The digest the target's tag lacks, by kind (`sha256` or `oci`) and
/// file: an image needs an OCI digest of one of its files.
pub fn missing_digest(item: &Item, candidate: &Candidate) -> Option<(&'static str, String)> {
    let Tagged::Published { sums, oci, .. } = &candidate.tagged else {
        return None;
    };
    let files = item
        .file_names
        .get(&candidate.version)
        .cloned()
        .unwrap_or_default();
    if let Some(file) = files.iter().find(|file| !sums.contains_key(*file)) {
        return Some(("sha256", file.clone()));
    }
    if item.image && !files.iter().any(|file| oci.contains_key(file)) {
        return Some(("oci", files.first().cloned().unwrap_or_default()));
    }
    None
}

/// The target version and the comparison with what is live.
fn first_pass(item: &Item, to: Option<&str>) -> Result<Judged, Undeployable> {
    let mut judged = Judged {
        id: item.id.clone(),
        state: State::Waiting,
        direction: None,
        reason: None,
        until: None,
        code: None,
        target: None,
        pending: None,
        after: Vec::new(),
        waits_on: Vec::new(),
    };
    let failed = |judged: &mut Judged, at: usize, reason: &'static str| {
        judged.state = State::Error;
        judged.reason = Some(reason);
        judged.code = Some(tag_code(reason));
        judged.target = Some(at);
    };
    if let Some(to) = to {
        let found = item.candidates.iter().position(|candidate| {
            candidate.version == to && matches!(candidate.tagged, Tagged::Published { .. })
        });
        match found {
            Some(at) => judged.target = Some(at),
            None => {
                return Err(Undeployable {
                    id: item.id.clone(),
                });
            }
        }
    } else {
        // Order: never past a release above what is live that is not
        // published, or whose tag fails.
        let live = live_version(item);
        let above: Vec<usize> = match &live {
            Some(live) => (0..item.candidates.len())
                .rev()
                .filter(|at| {
                    Version::parse(&item.candidates[*at].version)
                        .is_some_and(|version| version > *live)
                })
                .collect(),
            None => Vec::new(),
        };
        let mut best = None;
        for at in above {
            match &item.candidates[at].tagged {
                Tagged::Absent => {
                    judged.pending = Some(item.candidates[at].version.clone());
                    break;
                }
                Tagged::Failed(reason) => {
                    failed(&mut judged, at, reason);
                    return Ok(judged);
                }
                Tagged::Published { .. } => {
                    best = Some(at);
                    if item.steps == Steps::All {
                        break;
                    }
                }
            }
        }
        if best.is_some() {
            judged.target = best;
        } else {
            // Nothing above what is live to take: the highest published
            // release at or below it, or with nothing live, the highest.
            for (at, candidate) in item.candidates.iter().enumerate() {
                if live.as_ref().is_some_and(|live| {
                    Version::parse(&candidate.version).is_some_and(|version| version > *live)
                }) {
                    continue;
                }
                match &candidate.tagged {
                    Tagged::Absent => {
                        if judged.pending.is_none() {
                            judged.pending = Some(candidate.version.clone());
                        }
                    }
                    Tagged::Failed(reason) => {
                        failed(&mut judged, at, reason);
                        return Ok(judged);
                    }
                    Tagged::Published { .. } => {
                        judged.target = Some(at);
                        break;
                    }
                }
            }
        }
    }
    // An environment that takes every release in turn lets a pending
    // release go live before it moves on: a published release pending
    // there stays the target.
    if to.is_none() && item.steps == Steps::All && judged.state == State::Waiting {
        let pending = item
            .live
            .as_ref()
            .filter(|live| live.state == LiveState::Pending)
            .and_then(|live| live.build.as_deref());
        if let Some(at) = pending.and_then(|build| {
            item.candidates.iter().position(|candidate| {
                candidate.build == build && matches!(candidate.tagged, Tagged::Published { .. })
            })
        }) {
            judged.target = Some(at);
        }
    }
    let Some(target) = judged.target else {
        if item.candidates.is_empty() && item.any_yanked {
            judged.state = State::Blocked;
            judged.reason = Some(NO_RELEASE);
            judged.code = Some("RELMAP-DEP016");
        } else {
            judged.reason = Some(NOT_PUBLISHED);
        }
        judged.pending = None;
        return Ok(judged);
    };
    let candidate = &item.candidates[target];
    // A tag minted without the digests this artifact needs cannot vouch
    // for what is deployed.
    if missing_digest(item, candidate).is_some() {
        judged.state = State::Error;
        judged.reason = Some(TAG_INCOMPLETE);
        judged.code = Some("RELMAP-DEP005");
        return Ok(judged);
    }
    let Some(live) = &item.live else {
        judged.state = State::Unprobed;
        return Ok(judged);
    };
    let deploy = |judged: &mut Judged, direction: Direction| {
        judged.state = State::Deploy;
        judged.direction = Some(direction);
    };
    let blocked = |judged: &mut Judged, reason: &'static str, code: &'static str| {
        judged.state = State::Blocked;
        judged.reason = Some(reason);
        judged.code = Some(code);
    };
    match live.state {
        LiveState::Unknown => {
            judged.state = State::Error;
            judged.reason = Some(PROBE_UNKNOWN);
            judged.code = Some("RELMAP-DEP014");
        }
        LiveState::Absent => deploy(&mut judged, Direction::Forward),
        LiveState::Live | LiveState::Pending => {
            let build = live.build.as_deref().unwrap_or_default();
            if build == candidate.build && live.state == LiveState::Pending {
                // Handed over already: waiting outside, never applied
                // again.
                judged.reason = Some(PROBE_PENDING);
                return Ok(judged);
            }
            if build == candidate.build || live.runs(candidate) {
                match (live.drift, item.reconcile) {
                    (Some(true), true) => deploy(&mut judged, Direction::Reconcile),
                    (Some(true), false) => blocked(&mut judged, DRIFT, "RELMAP-DEP011"),
                    _ => judged.state = State::Live,
                }
                return Ok(judged);
            }
            let target_version = Version::parse(&candidate.version);
            let known: Vec<&Known> = item
                .known
                .iter()
                .filter(|known| known.build == build)
                .collect();
            if known.is_empty() {
                if to.is_some() {
                    deploy(&mut judged, Direction::Forward);
                } else {
                    blocked(&mut judged, LIVE_UNKNOWN, "RELMAP-DEP003");
                }
                return Ok(judged);
            }
            let newest = known
                .iter()
                .max_by(|a, b| Version::parse(&a.version).cmp(&Version::parse(&b.version)))
                .copied();
            let Some(newest) = newest else {
                return Ok(judged);
            };
            if Version::parse(&newest.version) < target_version {
                deploy(&mut judged, Direction::Forward);
            } else if known.iter().all(|known| known.yanked) || to.is_some() {
                deploy(&mut judged, Direction::Back);
            } else {
                blocked(&mut judged, LIVE_AHEAD, "RELMAP-DEP002");
            }
        }
    }
    Ok(judged)
}

/// Whether what is live in a promotion's source environment has moved
/// past `target`: a release of the line above it that is not yanked.
fn past(item: &Item, live: &Live, target: &Candidate) -> bool {
    let Some(build) = live.live_build() else {
        return false;
    };
    let target = Version::parse(&target.version);
    item.known.iter().any(|known| {
        known.build == build && !known.yanked && Version::parse(&known.version) > target
    })
}

/// The gates on a `deploy`: what it follows in its environment, then
/// its promotion and its soak.
fn gates(
    item: &Item,
    own: &Judged,
    items: &[Item],
    judged: &[Judged],
    to: Option<&str>,
    now: i64,
    evidence: &BTreeMap<String, Live>,
) -> Judged {
    let mut verdict = own.clone();
    let target = own.target.map(|at| &item.candidates[at]);
    let target_build = target
        .map(|candidate| candidate.build.clone())
        .unwrap_or_default();
    let mut waiting: Vec<String> = Vec::new();
    for need in &item.after {
        let Some(at) = items.iter().position(|other| other.id == *need) else {
            continue;
        };
        match judged[at].state {
            State::Live => {}
            State::Deploy => verdict.after.push(need.clone()),
            _ => waiting.push(need.clone()),
        }
    }
    if !waiting.is_empty() {
        verdict.state = State::Waiting;
        verdict.reason = Some(AFTER);
        verdict.waits_on = waiting;
        return verdict;
    }
    let Some(promote) = &item.promote else {
        return verdict;
    };
    // A roll back and a re-apply of what is live wait for no other
    // environment; break-glass waits for nobody.
    if matches!(
        verdict.direction,
        Some(Direction::Back | Direction::Reconcile)
    ) || to.is_some()
    {
        return verdict;
    }
    let source = format!("{}@{}/{}", item.artifact, item.target, promote.from);
    let probed = items
        .iter()
        .position(|other| other.id == source)
        .and_then(|at| items[at].live.as_ref());
    let live = evidence.get(&source).or(probed);
    let holds = live.is_some_and(|live| {
        live.live_build() == Some(target_build.as_str()) || target.is_some_and(|at| live.runs(at))
    });
    // An environment that takes every release in turn promotes one its
    // source has already moved past: the source stepped through it.
    let passed = item.steps == Steps::All
        && !holds
        && live
            .zip(target)
            .is_some_and(|(live, target)| past(item, live, target));
    if passed {
        return verdict;
    }
    if !holds {
        verdict.state = State::Waiting;
        verdict.reason = Some(PROMOTION);
        verdict.waits_on = vec![source];
        return verdict;
    }
    if promote.soak_secs == 0 {
        return verdict;
    }
    let since = live
        .and_then(|live| live.since.as_deref())
        .and_then(parse_time);
    let Some(since) = since else {
        verdict.state = State::Blocked;
        verdict.reason = Some(SINCE_UNKNOWN);
        verdict.code = Some("RELMAP-DEP015");
        verdict.waits_on = vec![source];
        return verdict;
    };
    let until = since.saturating_add(i64::try_from(promote.soak_secs).unwrap_or(i64::MAX));
    if until > now {
        verdict.state = State::Waiting;
        verdict.reason = Some(SOAK);
        verdict.until = Some(format_time(until));
        verdict.waits_on = vec![source];
    }
    verdict
}

/// Items in an order where each comes after what it follows in its
/// environment; ties keep the given order.
fn gate_order(items: &[Item]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::new();
    let mut left: Vec<usize> = (0..items.len()).collect();
    while !left.is_empty() {
        let ready = left
            .iter()
            .position(|&at| {
                items[at]
                    .after
                    .iter()
                    .all(|need| !left.iter().any(|&other| items[other].id == *need))
            })
            .unwrap_or(0);
        order.push(left.remove(ready));
    }
    order
}

/// Every deployment's id in the order they go: environments as the
/// promotions between them order them, then within one the order
/// `after` gives; ties by id.
pub fn deploy_order(
    deployments: &[(String, String, Vec<String>)],
    env_after: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<String> {
    let mut left: Vec<&(String, String, Vec<String>)> = deployments.iter().collect();
    left.sort_by(|a, b| a.0.cmp(&b.0));
    let mut order: Vec<String> = Vec::new();
    while !left.is_empty() {
        let ready = left.iter().position(|(_, env, after)| {
            let befores = env_after.get(env);
            !left.iter().any(|(other, other_env, _)| {
                after.contains(other) || befores.is_some_and(|envs| envs.contains(other_env))
            })
        });
        let at = ready.unwrap_or(0);
        order.push(left.remove(at).0.clone());
    }
    order
}

/// The environments in the order promotions put them, ties by name.
pub fn env_order(
    envs: &BTreeSet<String>,
    env_after: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<String> {
    let mut left: Vec<&String> = envs.iter().collect();
    let mut order = Vec::new();
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|env| {
                env_after
                    .get(*env)
                    .is_none_or(|before| !left.iter().any(|other| before.contains(*other)))
            })
            .unwrap_or(0);
        order.push(left.remove(at).clone());
    }
    order
}

// The times and durations a judgement reads, as every relmap crate
// reads them.
pub use diagnostics::time::{duration_secs, format_rfc3339 as format_time, rfc3339 as parse_time};
