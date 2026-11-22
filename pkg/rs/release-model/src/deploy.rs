//! The deploy judgement: for each deployment (one artifact to one
//! environment of one deployment target), the version it should run,
//! what is live, and whether to deploy now, wait or stop. Pure: the
//! caller reads the tags, the release commits and the probes.

use std::collections::{BTreeMap, BTreeSet};

use changelog_model::Version;

/// What a probe answered for one deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub state: LiveState,
    pub version: Option<String>,
    pub build: Option<String>,
    /// RFC 3339, when the target can say.
    pub since: Option<String>,
    /// Whether a drift form found a drift; `None` when none ran.
    pub drift: Option<bool>,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveState {
    Live,
    Absent,
    Unknown,
}

impl LiveState {
    pub fn as_str(self) -> &'static str {
        match self {
            LiveState::Live => "live",
            LiveState::Absent => "absent",
            LiveState::Unknown => "unknown",
        }
    }

    pub fn parse(text: &str) -> Option<LiveState> {
        match text {
            "live" => Some(LiveState::Live),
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
            since: None,
            drift: None,
            detail: None,
        }
    }

    /// The build that is live, when one is.
    pub fn live_build(&self) -> Option<&str> {
        (self.state == LiveState::Live)
            .then_some(self.build.as_deref())
            .flatten()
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
    /// [`TAG_MOVED`], [`TAG_NOT_ANNOTATED`].
    Failed(&'static str),
}

pub const PUBLISHED_VERSION_CHANGED: &str = "published-version-changed";
pub const TAG_MOVED: &str = "tag-moved";
pub const TAG_NOT_ANNOTATED: &str = "tag-not-annotated";
pub const TAG_INCOMPLETE: &str = "tag-incomplete";

/// One release of the deployment's line on its channel that is sealed
/// and not yanked, a candidate to deploy.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub version: String,
    /// The identity of the build of the deployment's artifact.
    pub build: String,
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

/// `promote from=ENV soak=… approval=…`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promote {
    pub from: String,
    pub soak_secs: u64,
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
    /// Highest precedence first.
    pub candidates: Vec<Candidate>,
    /// Whether a sealed release of the line on the channel is yanked.
    pub any_yanked: bool,
    pub known: Vec<Known>,
    /// The artifact's files at each candidate version, by version; an
    /// image's `*.oci.tar` file needs an OCI digest too.
    pub file_names: BTreeMap<String, Vec<String>>,
    pub image: bool,
    /// The deployments this one directly follows in its environment.
    pub after: Vec<String>,
    /// `None`: not probed.
    pub live: Option<Live>,
}

/// What a deployment is judged to need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judged {
    pub id: String,
    /// `deploy`, `live`, `waiting`, `blocked`, `error` or `unprobed`.
    pub state: &'static str,
    /// `forward`, `back` or `reconcile`, with `deploy`.
    pub direction: Option<&'static str>,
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

/// Why `--to` names no release a deployment can take.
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
        if judged[at].state != "deploy" {
            continue;
        }
        let verdict = gates(item, &judged[at], items, &judged, to, now, evidence);
        judged[at] = verdict;
    }
    Ok(judged)
}

/// The target version and the comparison with what is live.
fn first_pass(item: &Item, to: Option<&str>) -> Result<Judged, Undeployable> {
    let mut judged = Judged {
        id: item.id.clone(),
        state: "waiting",
        direction: None,
        reason: None,
        until: None,
        code: None,
        target: None,
        pending: None,
        after: Vec::new(),
        waits_on: Vec::new(),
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
        for (at, candidate) in item.candidates.iter().enumerate() {
            match &candidate.tagged {
                Tagged::Absent => {
                    if judged.pending.is_none() {
                        judged.pending = Some(candidate.version.clone());
                    }
                }
                Tagged::Failed(reason) => {
                    judged.state = "error";
                    judged.reason = Some(reason);
                    judged.code = Some(match *reason {
                        TAG_NOT_ANNOTATED => "RELMAP-TAG002",
                        _ => "RELMAP-DEP005",
                    });
                    judged.target = Some(at);
                    return Ok(judged);
                }
                Tagged::Published { .. } => {
                    judged.target = Some(at);
                    break;
                }
            }
        }
    }
    let Some(target) = judged.target else {
        if item.candidates.is_empty() && item.any_yanked {
            judged.state = "blocked";
            judged.reason = Some(NO_RELEASE);
        } else {
            judged.reason = Some(NOT_PUBLISHED);
        }
        judged.pending = None;
        return Ok(judged);
    };
    let candidate = &item.candidates[target];
    // A tag minted without the digests this artifact needs cannot vouch
    // for what is deployed.
    if let Tagged::Published { sums, oci, .. } = &candidate.tagged {
        let files = item
            .file_names
            .get(&candidate.version)
            .cloned()
            .unwrap_or_default();
        let incomplete = files.iter().any(|file| {
            !sums.contains_key(file)
                || (item.image && file.ends_with(".oci.tar") && !oci.contains_key(file))
        }) || (item.image && oci.is_empty());
        if incomplete {
            judged.state = "error";
            judged.reason = Some(TAG_INCOMPLETE);
            judged.code = Some("RELMAP-DEP005");
            return Ok(judged);
        }
    }
    let Some(live) = &item.live else {
        judged.state = "unprobed";
        return Ok(judged);
    };
    let deploy = |judged: &mut Judged, direction: &'static str| {
        judged.state = "deploy";
        judged.direction = Some(direction);
    };
    let blocked = |judged: &mut Judged, reason: &'static str, code: Option<&'static str>| {
        judged.state = "blocked";
        judged.reason = Some(reason);
        judged.code = code;
    };
    match live.state {
        LiveState::Unknown => {
            judged.state = "error";
            judged.reason = Some(PROBE_UNKNOWN);
        }
        LiveState::Absent => deploy(&mut judged, "forward"),
        LiveState::Live => {
            let build = live.build.as_deref().unwrap_or_default();
            if build == candidate.build {
                match (live.drift, item.reconcile) {
                    (Some(true), true) => deploy(&mut judged, "reconcile"),
                    (Some(true), false) => blocked(&mut judged, DRIFT, Some("RELMAP-DEP011")),
                    _ => judged.state = "live",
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
                    deploy(&mut judged, "forward");
                } else {
                    blocked(&mut judged, LIVE_UNKNOWN, Some("RELMAP-DEP003"));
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
                deploy(&mut judged, "forward");
            } else if known.iter().all(|known| known.yanked) || to.is_some() {
                deploy(&mut judged, "back");
            } else {
                blocked(&mut judged, LIVE_AHEAD, Some("RELMAP-DEP002"));
            }
        }
    }
    Ok(judged)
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
    let target_build = own
        .target
        .map(|at| item.candidates[at].build.clone())
        .unwrap_or_default();
    let mut waiting: Vec<String> = Vec::new();
    for need in &item.after {
        let Some(at) = items.iter().position(|other| other.id == *need) else {
            continue;
        };
        match judged[at].state {
            "live" => {}
            "deploy" => verdict.after.push(need.clone()),
            _ => waiting.push(need.clone()),
        }
    }
    if !waiting.is_empty() {
        verdict.state = "waiting";
        verdict.reason = Some(AFTER);
        verdict.waits_on = waiting;
        return verdict;
    }
    let Some(promote) = &item.promote else {
        return verdict;
    };
    // A roll back and a re-apply of what is live wait for no other
    // environment; break-glass waits for nobody.
    if matches!(verdict.direction, Some("back" | "reconcile")) || to.is_some() {
        return verdict;
    }
    let source = format!("{}@{}/{}", item.artifact, item.target, promote.from);
    let probed = items
        .iter()
        .position(|other| other.id == source)
        .and_then(|at| items[at].live.as_ref());
    let live = evidence.get(&source).or(probed);
    let holds = live.is_some_and(|live| live.live_build() == Some(target_build.as_str()));
    if !holds {
        verdict.state = "waiting";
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
        verdict.state = "blocked";
        verdict.reason = Some(SINCE_UNKNOWN);
        verdict.waits_on = vec![source];
        return verdict;
    };
    let until = since + promote.soak_secs as i64;
    if until > now {
        verdict.state = "waiting";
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

/// `30m`, `2h`, `45s` in seconds; `None` for anything else.
pub fn duration_secs(text: &str) -> Option<u64> {
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    let number: u64 = number.parse().ok()?;
    match unit {
        "s" => Some(number),
        "m" => number.checked_mul(60),
        "h" => number.checked_mul(3600),
        _ => None,
    }
}

/// Seconds since the epoch of an RFC 3339 time: `YYYY-MM-DDTHH:MM:SS`,
/// optional fraction, then `Z` or an offset.
pub fn parse_time(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &fraction[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            // `+HH:MM`, or `+HHMM` as some tools print it.
            let rest = &rest[1..];
            let (hours, minutes) = match rest.len() {
                5 if rest.as_bytes()[2] == b':' => (&rest[..2], &rest[3..]),
                4 => (&rest[..2], &rest[2..]),
                _ => return None,
            };
            let hours: i64 = hours.parse().ok()?;
            let minutes: i64 = minutes.parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// An RFC 3339 time in UTC, to the second.
pub fn format_time(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
