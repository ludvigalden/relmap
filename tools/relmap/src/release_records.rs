//! `relmap changes release` and `changes seal`: release records written
//! from what relmap computes, and sealed only when they account for every
//! change their line needs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::Exit;
use crate::affected;
use crate::git;
use crate::session::Session;
use crate::vet;

/// The JSON documents' shape version.
const SCHEMA: u32 = 1;

/// The release family's directory, from the root.
const RELEASES: &str = "changelog/releases";

/// What `changes release` was asked.
pub(crate) struct ReleaseArgs {
    pub(crate) lines: Vec<String>,
    pub(crate) channel: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) paragraph: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) write: bool,
    pub(crate) json: bool,
}

/// What `changes seal` was asked.
pub(crate) struct SealArgs {
    pub(crate) write: bool,
    pub(crate) no_commit: bool,
    pub(crate) json: bool,
}

/// One proposed release record.
struct Proposed {
    line: String,
    channel: String,
    version: String,
    bump: &'static str,
    path: String,
    includes: Vec<String>,
    /// The line's built digest, when it declares a fingerprint.
    built: Option<String>,
    text: String,
}

/// One proposed carry record: a line whose built digest equals its
/// current release's, which carries its waiting changes without a
/// version.
struct Carried {
    line: String,
    channel: String,
    /// The current release whose build the line still ships.
    version: String,
    path: String,
    /// The changes it carries, those of a record of the same path
    /// written earlier included.
    includes: Vec<String>,
    /// The changes this run adds to it.
    added: usize,
    built: String,
    text: String,
}

/// Run `relmap changes release`: for each line asked (every line by
/// default) whose changes need its release and that no release of the
/// line carries, one open record at the next version its largest bump
/// gives on the channel, including those changes. A line with an open
/// record already is named and left alone. A line that declares a
/// fingerprint has it run: when the digest equals the one its current
/// release on the channel was written with, the line's build is
/// unchanged, and a carry record takes its changes in place of a
/// release; otherwise the release records the digest as `built`.
/// Printed, or written with `--write`, which refuses a release path
/// that exists; the version files are regenerated when the records vet
/// as written.
pub(crate) fn release(session: &Session<'_>, args: &ReleaseArgs) -> Exit {
    let loaded = (|| Ok::<_, diagnostics::Failure>((session.root()?, session.mapped()?)))();
    let (root, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let known: Vec<&str> = mapped
        .model
        .lines()
        .map(|line| line.name.as_str())
        .collect();
    if let Some(unknown) = args
        .lines
        .iter()
        .find(|line| !known.contains(&line.as_str()))
    {
        eprintln!("relmap: no line {unknown} is declared by the map");
        return Exit::Usage;
    }
    let (_, unreleased) = match crate::version::needs_by_line(mapped, declared) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let date = match &args.date {
        Some(date) if valid_date(date) => date.clone(),
        Some(date) => {
            eprintln!("relmap: --date {date} is no YYYY/MM/DD date");
            return Exit::Usage;
        }
        None => today(),
    };
    let mut proposed: Vec<Proposed> = Vec::new();
    let mut carried: Vec<Carried> = Vec::new();
    let mut open: Vec<(String, String)> = Vec::new();
    let state = release_model::ReleaseState::new(&declared.records, &declared.config);
    for line in mapped.model.lines() {
        let name = line.name.as_str();
        if !args.lines.is_empty() && !args.lines.iter().any(|asked| asked == name) {
            continue;
        }
        let Some(waiting) = unreleased.get(name).filter(|ids| !ids.is_empty()) else {
            continue;
        };
        if let Some(record) = declared
            .records
            .line(name)
            .iter()
            .find(|release| release.sealed().is_none())
        {
            open.push((name.to_owned(), relative(root, record.path())));
            continue;
        }
        let channels: Vec<&str> = line
            .channels
            .iter()
            .map(|channel| channel.as_str())
            .filter(|channel| !declared.config.ephemeral(channel))
            .collect();
        let channel = match (&args.channel, channels.as_slice()) {
            (Some(asked), _) if channels.contains(&asked.as_str()) => asked.clone(),
            (Some(asked), _) => {
                eprintln!(
                    "relmap: line {name} does not release on channel {asked}; its channels are {}",
                    channels.join(" ")
                );
                return Exit::Usage;
            }
            (None, [only]) => (*only).to_owned(),
            (None, _) => {
                eprintln!(
                    "relmap: line {name} releases on {}; name one with --channel",
                    channels.join(" ")
                );
                return Exit::Usage;
            }
        };
        let built = match crate::built::action_of(mapped, name) {
            Some(action) => match crate::built::digest(mapped, root, action) {
                Ok(digest) => Some(digest),
                Err(why) => {
                    eprintln!("relmap: line {name}: {why}");
                    return Exit::Findings;
                }
            },
            None => None,
        };
        if let Some(digest) = &built
            && let Some(current) = state.current(name, &channel)
            && current.built() == Some(digest.as_str())
        {
            let version = current.version().to_owned();
            let path = format!("{RELEASES}/{date}/carries/{name}-{version}.kdl");
            let mut includes: BTreeSet<String> = declared
                .records
                .carries(name)
                .iter()
                .filter(|earlier| relative(root, earlier.path()) == path)
                .flat_map(|earlier| earlier.includes().iter().cloned())
                .collect();
            let before = includes.len();
            includes.extend(waiting.iter().cloned());
            let added = includes.len() - before;
            let includes: Vec<String> = includes.into_iter().collect();
            let text = carry_text(name, &version, &includes, digest);
            carried.push(Carried {
                line: name.to_owned(),
                channel,
                version,
                path,
                includes,
                added,
                built: digest.clone(),
                text,
            });
            continue;
        }
        let mut bump = changelog_model::Bump::Patch;
        for id in waiting {
            let Some(change) = declared.changes.get(id) else {
                continue;
            };
            let walked = match affected::walk(mapped, declared, id, change) {
                Ok(walked) => walked,
                Err(message) => {
                    eprintln!("relmap: {message}");
                    return Exit::Findings;
                }
            };
            let found = walked
                .lines
                .iter()
                .filter(|verdict| verdict.line == name)
                .filter_map(|verdict| verdict.bump)
                .filter_map(|found| changelog_model::Bump::parse(found.as_str()));
            for found in found {
                bump = larger(bump, found);
            }
        }
        let Some(version) = changelog_model::next_on(
            &declared.records,
            &declared.config,
            name,
            &channel,
            bump,
            line.initial_version.as_str(),
        ) else {
            eprintln!("relmap: line {name} has no next version on channel {channel}");
            return Exit::Findings;
        };
        let path = format!("{RELEASES}/{date}/{name}-{version}.kdl");
        let text = record_text(
            name,
            &version,
            &channel,
            args.summary.as_deref().unwrap_or(""),
            args.paragraph.as_deref().unwrap_or(""),
            waiting,
            built.as_deref(),
        );
        proposed.push(Proposed {
            line: name.to_owned(),
            channel,
            version,
            bump: bump_word(bump),
            path,
            includes: waiting.clone(),
            built,
            text,
        });
    }
    let mut written = 0usize;
    let mut mapped_again = None;
    if args.write && !carried.is_empty() {
        for record in &carried {
            let path = root.join(&record.path);
            let wrote = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, &record.text));
            if let Err(error) = wrote {
                eprintln!("relmap: cannot write {}: {error}", record.path);
                return Exit::Findings;
            }
            written += 1;
        }
        let paths: Vec<String> = carried.iter().map(|record| record.path.clone()).collect();
        crate::run::format_written(root, &paths, "changes release");
        for record in &mut carried {
            if let Ok(text) = std::fs::read_to_string(root.join(&record.path)) {
                record.text = text;
            }
        }
    }
    if args.write && !proposed.is_empty() {
        if let Some(taken) = proposed
            .iter()
            .find(|record| root.join(&record.path).exists())
        {
            eprintln!("relmap: {} exists already; nothing was written", taken.path);
            return Exit::Findings;
        }
        for record in &proposed {
            let path = root.join(&record.path);
            let wrote = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, &record.text));
            if let Err(error) = wrote {
                eprintln!("relmap: cannot write {}: {error}", record.path);
                return Exit::Findings;
            }
            written += 1;
        }
        let paths: Vec<String> = proposed.iter().map(|record| record.path.clone()).collect();
        crate::run::format_written(root, &paths, "changes release");
        for record in &mut proposed {
            if let Ok(text) = std::fs::read_to_string(root.join(&record.path)) {
                record.text = text;
            }
        }
        // A record whose summary is still to be written does not vet,
        // so the version files wait for the author.
        if args.summary.is_some() && args.paragraph.is_some() {
            mapped_again = Some(regenerate(root));
        }
    }
    if args.json {
        let rows: Vec<Value> = proposed
            .iter()
            .map(|record| {
                json!({
                    "line": record.line,
                    "channel": record.channel,
                    "version": record.version,
                    "bump": record.bump,
                    "path": record.path,
                    "includes": record.includes,
                    "built": record.built,
                    "text": record.text,
                })
            })
            .collect();
        let carries: Vec<Value> = carried
            .iter()
            .map(|record| {
                json!({
                    "line": record.line,
                    "channel": record.channel,
                    "version": record.version,
                    "path": record.path,
                    "includes": record.includes,
                    "built": record.built,
                    "text": record.text,
                })
            })
            .collect();
        let open: Vec<Value> = open
            .iter()
            .map(|(line, path)| json!({ "line": line, "path": path }))
            .collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "changes release",
            "records": rows,
            "carries": carries,
            "open": open,
            "written": args.write,
            "mapped": mapped_again,
        });
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        for (line, path) in &open {
            outln!("open {line} {path}: add its changes there, or seal it first");
        }
        for record in &proposed {
            let verb = if args.write { "wrote" } else { "release" };
            outln!(
                "{verb} {} {} {} ({}, {} change(s))",
                record.path,
                record.line,
                record.version,
                record.bump,
                record.includes.len()
            );
            if !args.write {
                out!("{}", record.text);
            }
        }
        for record in &carried {
            let verb = if args.write { "wrote" } else { "carry" };
            outln!(
                "{verb} {} {} {} built unchanged ({} change(s))",
                record.path,
                record.line,
                record.version,
                record.added
            );
            if !args.write {
                out!("{}", record.text);
            }
        }
        outln!(
            "changes release records={} carries={} written={written} open={}",
            proposed.len(),
            carried.len(),
            open.len()
        );
        if args.write && !proposed.is_empty() && mapped_again.is_none() {
            outln!(
                "next: write each summary and paragraph, run relmap map, commit changelog/, then relmap changes seal --write"
            );
        }
    }
    match mapped_again {
        Some(false) => Exit::Findings,
        _ => Exit::Clean,
    }
}

/// Run `relmap changes seal`: every open release record must be
/// committed by HEAD, with `changelog/` clean, and must leave no change
/// its line needs unaccounted (included by it or a record below it, or
/// deferred by it). Listed, or sealed with `--write`, each as
/// `sealed at="<HEAD>"` before its closing brace. A seal is no content:
/// the version files stay as they are.
pub(crate) fn seal(session: &Session<'_>, args: &SealArgs) -> Exit {
    let loaded = (|| Ok::<_, diagnostics::Failure>((session.root()?, session.mapped()?)))();
    let (root, mapped) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => return failure.into(),
    };
    let declared = match session.declared() {
        Ok(declared) => declared,
        Err(failure) => return failure.into(),
    };
    let Some(head) = git_out(root, &["rev-parse", "HEAD"]) else {
        eprintln!("relmap: git cannot name HEAD");
        return Exit::Findings;
    };
    match git_out(root, &["status", "--porcelain", "--", "changelog"]) {
        // A bare seal names no commit, so the record need not be
        // committed yet.
        _ if args.no_commit => {}
        Some(dirty) if dirty.is_empty() => {}
        Some(_) => {
            eprintln!(
                "relmap: changelog/ has changes that are not committed: commit the release records first"
            );
            return Exit::Findings;
        }
        None => {
            eprintln!("relmap: git cannot read the status of changelog/");
            return Exit::Findings;
        }
    }
    let (needs, _) = match crate::version::needs_by_line(mapped, declared) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("relmap: {message}");
            return Exit::Findings;
        }
    };
    let state = release_model::ReleaseState::new(&declared.records, &declared.config);
    let mut sealing: Vec<(String, String, String)> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    for (line, records) in declared.records.lines() {
        for record in records {
            if record.sealed().is_some() {
                continue;
            }
            let path = relative(root, record.path());
            let wrote = git_out(root, &["log", "-1", "--format=%H", "--", &path]);
            if !args.no_commit && wrote.as_deref() != Some(head.as_str()) {
                refused.push(format!(
                    "{path} is open and HEAD did not commit it: commit it, then seal"
                ));
                continue;
            }
            let mut accounted: BTreeSet<String> = record.deferred().iter().cloned().collect();
            // Changes the line carries without a version need no release.
            accounted.extend(state.unversioned(line));
            // The records decide counts: this one and those below it.
            let below = state.below(line, record.version(), |_| true);
            for counted in std::iter::once(record).chain(below) {
                match state.carried(counted) {
                    Ok(carried) => accounted.extend(carried),
                    Err(message) => {
                        eprintln!("relmap: {message}");
                        return Exit::Findings;
                    }
                }
            }
            let missing: Vec<&String> = needs
                .get(line)
                .into_iter()
                .flatten()
                .filter(|id| !accounted.contains(*id))
                .collect();
            if !missing.is_empty() {
                refused.push(format!(
                    "{path} leaves {} change(s) its line needs unaccounted: {}; include or defer them (relmap changes release writes the includes)",
                    missing.len(),
                    missing.iter().map(|id| id.as_str()).collect::<Vec<_>>().join(" ")
                ));
                continue;
            }
            sealing.push((line.to_owned(), record.version().to_owned(), path));
        }
    }
    if !refused.is_empty() {
        for why in &refused {
            eprintln!("relmap: {why}");
        }
        eprintln!("relmap: nothing was sealed");
        return Exit::Findings;
    }
    if args.write {
        for (_, _, path) in &sealing {
            let file = root.join(path);
            let sealed = std::fs::read_to_string(&file)
                .map_err(|error| error.to_string())
                .and_then(|text| {
                    let at = (!args.no_commit).then_some(head.as_str());
                    sealed_text(&text, at).ok_or_else(|| "no closing brace".into())
                })
                .and_then(|text| std::fs::write(&file, text).map_err(|error| error.to_string()));
            if let Err(error) = sealed {
                eprintln!("relmap: cannot seal {path}: {error}");
                return Exit::Findings;
            }
        }
    }
    if args.json {
        let rows: Vec<Value> = sealing
            .iter()
            .map(|(line, version, path)| json!({ "line": line, "version": version, "path": path }))
            .collect();
        let document = json!({
            "schema": SCHEMA,
            "query": "changes seal",
            "head": head,
            "records": rows,
            "bare": args.no_commit,
            "written": args.write,
        });
        if let Err(exit) = vet::print_json(document, Some(mapped)) {
            return exit;
        }
    } else {
        let verb = if args.write { "sealed" } else { "seal" };
        for (line, version, path) in &sealing {
            if args.no_commit {
                outln!("{verb} {path} {line} {version} bare");
            } else {
                outln!("{verb} {path} {line} {version} at {head}");
            }
        }
        outln!("changes seal head={head} records={}", sealing.len());
    }
    Exit::Clean
}

/// The record's text as `relmap fix` lays it out.
fn record_text(
    line: &str,
    version: &str,
    channel: &str,
    summary: &str,
    paragraph: &str,
    includes: &[String],
    built: Option<&str>,
) -> String {
    let mut text = format!(
        "release {line} version={} channel={channel} {{\n",
        kdl_string(version)
    );
    text.push_str(&format!("    summary {}\n", kdl_string(summary)));
    text.push_str(&format!("    paragraph {}\n", kdl_string(paragraph)));
    text.push_str("    includes");
    for id in includes {
        text.push(' ');
        text.push_str(id);
    }
    text.push('\n');
    if let Some(digest) = built {
        text.push_str(&format!("    built digest={}\n", kdl_string(digest)));
    }
    text.push_str("}\n");
    text
}

/// The carry record's text as `relmap fix` lays it out.
fn carry_text(line: &str, version: &str, includes: &[String], built: &str) -> String {
    let mut text = format!("carry {line} version={} {{\n", kdl_string(version));
    text.push_str("    includes");
    for id in includes {
        text.push(' ');
        text.push_str(id);
    }
    text.push('\n');
    text.push_str(&format!("    built digest={}\n", kdl_string(built)));
    text.push_str("}\n");
    text
}

/// `text` with `sealed at=HEAD`, or a bare `sealed` without `head`,
/// before the release node's closing brace: the last line that is a
/// bare `}`.
fn sealed_text(text: &str, head: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let close = lines.iter().rposition(|line| line.trim_end() == "}")?;
    let mut out = String::new();
    for line in &lines[..close] {
        out.push_str(line);
        out.push('\n');
    }
    match head {
        Some(head) => out.push_str(&format!("    sealed at={}\n", kdl_string(head))),
        None => out.push_str("    sealed\n"),
    }
    for line in &lines[close..] {
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

fn kdl_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn larger(a: changelog_model::Bump, b: changelog_model::Bump) -> changelog_model::Bump {
    use changelog_model::Bump::{Major, Minor, Patch};
    match (a, b) {
        (Major, _) | (_, Major) => Major,
        (Minor, _) | (_, Minor) => Minor,
        (Patch, Patch) => Patch,
    }
}

fn bump_word(bump: changelog_model::Bump) -> &'static str {
    match bump {
        changelog_model::Bump::Major => "major",
        changelog_model::Bump::Minor => "minor",
        changelog_model::Bump::Patch => "patch",
    }
}

/// Regenerates the version files with this relmap's own `map`, in a
/// process of its own so it reads the records as written; whether it
/// passed.
fn regenerate(root: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("relmap: cannot name this relmap to run relmap map");
        return false;
    };
    let ran = std::process::Command::new(exe)
        .arg("map")
        .arg("--root")
        .arg(root)
        .stdout(std::process::Stdio::null())
        .status();
    match ran {
        Ok(status) if status.success() => true,
        _ => {
            eprintln!("relmap: relmap map did not regenerate the version files; run it to see why");
            false
        }
    }
}

fn relative(root: &Path, path: &Path) -> String {
    let path: PathBuf = path
        .strip_prefix(root)
        .map_or_else(|_| path.to_path_buf(), Path::to_path_buf);
    path.to_string_lossy().replace('\\', "/")
}

fn git_out(root: &Path, args: &[&str]) -> Option<String> {
    let out = git::command(root).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn valid_date(date: &str) -> bool {
    let parts: Vec<&str> = date.split('/').collect();
    matches!(parts.as_slice(), [y, m, d]
        if y.len() == 4 && m.len() == 2 && d.len() == 2
            && [y, m, d].iter().all(|part| part.bytes().all(|b| b.is_ascii_digit())))
}

/// Today's UTC date as `YYYY/MM/DD`.
fn today() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    // Days to a civil date in the proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}/{month:02}/{day:02}")
}
