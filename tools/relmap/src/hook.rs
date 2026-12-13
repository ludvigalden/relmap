//! `relmap hook run|install`: the git hooks, each an ordered list of
//! duties from one registry. A hook writes only changelog records,
//! generated files and existing locks, runs only git (git-lfs through
//! it), and reads the index for hygiene.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use changelog_kdl::ItemKind;
use changelog_model::{
    Families, Family, GitError, Index, Probe, Rewrites, Settled, Staged, Verdict,
};
use diagnostics::{Code, Level};

use crate::coverage;
use crate::lock;
use crate::map;
use crate::paths;
use crate::session::Session;
use crate::vet::{self, Mapped};
use crate::{Exit, Indexing};

/// The hooks relmap provides, as git names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, clap::ValueEnum)]
pub(crate) enum Which {
    PreCommit,
    CommitMsg,
    PostRewrite,
    PostMerge,
    PrePush,
}

impl Which {
    const ALL: [Which; 5] = [
        Which::PreCommit,
        Which::CommitMsg,
        Which::PostRewrite,
        Which::PostMerge,
        Which::PrePush,
    ];

    fn name(self) -> &'static str {
        match self {
            Which::PreCommit => "pre-commit",
            Which::CommitMsg => "commit-msg",
            Which::PostRewrite => "post-rewrite",
            Which::PostMerge => "post-merge",
            Which::PrePush => "pre-push",
        }
    }

    /// The duties the hook runs, in order.
    fn duties(self) -> &'static [Duty] {
        match self {
            Which::PreCommit => PRE_COMMIT,
            Which::CommitMsg => COMMIT_MSG,
            Which::PostRewrite => POST_REWRITE,
            Which::PostMerge => POST_MERGE,
            Which::PrePush => PRE_PUSH,
        }
    }
}

/// One duty of a hook: a name for the trace, the step it runs, and
/// whether it reads the changelog family, without which it has nothing
/// to do.
struct Duty {
    name: &'static str,
    run: fn(&mut Run) -> Step,
    changelog: bool,
}

/// Whether the hook goes on after a duty.
enum Step {
    Next,
    Stop(Exit),
}

const PRE_COMMIT: &[Duty] = &[
    Duty {
        name: "validate",
        run: validate,
        changelog: false,
    },
    Duty {
        name: "local-paths",
        run: local_paths,
        changelog: false,
    },
    Duty {
        name: "author",
        run: author,
        changelog: false,
    },
    Duty {
        name: "staged-refs",
        run: staged_refs,
        changelog: true,
    },
    Duty {
        name: "same-commit-code",
        run: same_commit_code,
        changelog: true,
    },
    Duty {
        name: "coverage",
        run: staged_coverage,
        changelog: true,
    },
    Duty {
        name: "refuse",
        run: refuse,
        changelog: false,
    },
    Duty {
        name: "checks",
        run: checks,
        changelog: false,
    },
    Duty {
        name: "locks",
        run: locks,
        changelog: true,
    },
    Duty {
        name: "regenerate",
        run: regenerate,
        changelog: true,
    },
    Duty {
        name: "markdown",
        run: markdown,
        changelog: true,
    },
    Duty {
        name: "stage",
        run: stage,
        changelog: false,
    },
];

const COMMIT_MSG: &[Duty] = &[Duty {
    name: "commit-checks",
    run: commit_checks,
    changelog: false,
}];

const POST_REWRITE: &[Duty] = &[
    Duty {
        name: "record-rewrites",
        run: record_rewrites,
        changelog: true,
    },
    Duty {
        name: "locks",
        run: locks,
        changelog: true,
    },
    Duty {
        name: "regenerate",
        run: regenerate,
        changelog: true,
    },
    Duty {
        name: "markdown",
        run: markdown,
        changelog: true,
    },
    Duty {
        name: "stage",
        run: stage,
        changelog: false,
    },
];

const POST_MERGE: &[Duty] = &[
    Duty {
        name: "locks",
        run: locks,
        changelog: true,
    },
    Duty {
        name: "regenerate",
        run: regenerate,
        changelog: true,
    },
    Duty {
        name: "markdown",
        run: markdown,
        changelog: true,
    },
];

const PRE_PUSH: &[Duty] = &[
    Duty {
        name: "identities",
        run: pushed_identities,
        changelog: false,
    },
    Duty {
        name: "git-lfs",
        run: lfs_objects,
        changelog: false,
    },
];

/// The root attributes file, where a repository says which files git
/// sends through git-lfs.
const ATTRIBUTES: &str = ".gitattributes";
/// The attribute that sends a file through git-lfs's filters.
const LFS_FILTER: &str = "filter=lfs";

/// The prefix of a staged change record's path.
const CHANGES: &str = "changelog/changes/";
/// The prefix of a staged rewrite record's path.
const REWRITES: &str = "changelog/rewrites/";
/// The prefix of a staged release record's path.
const RELEASES: &str = "changelog/releases/";

/// What one hook run holds between its duties.
struct Run<'a> {
    which: Which,
    root: PathBuf,
    indexing: &'a Indexing,
    /// The arguments git passed the hook.
    args: Vec<String>,
    /// Whether pre-commit also runs the checks related to the staged
    /// paths, and the tests where the map's policy has the hook run
    /// them.
    checks: bool,
    /// Whether the repository keeps a changelog family; one that keeps
    /// only a map has its map vetted and its checks run, nothing else.
    changelog: bool,
    /// The staged paths, read once for hygiene.
    staged: Option<Vec<Staged>>,
    /// The repository's declarations, each read once for every duty: the
    /// map and changelog `validate` vetted are the ones the later duties
    /// read.
    session: Session<'a>,
    /// Coverage at HEAD, assessed once over the session's changelog.
    coverage: Option<(changelog_model::Report, coverage::HistoryRead)>,
    /// Hygiene findings so far; any one refuses the commit.
    refusals: usize,
    /// The files written or deleted, from the root, to stage.
    touched: Vec<String>,
    /// The pushed refs git wrote to the pre-push hook's standard input,
    /// read once, as git wrote them.
    pushed: Option<Vec<u8>>,
    /// The regeneration plan, kept for the markdown duty after it.
    plan: Option<map::Plan>,
}

/// The parts of the session's declarations the hygiene duties read.
struct Loaded<'s> {
    index: &'s Index,
    rewrites: &'s Rewrites,
    settled: &'s Settled,
    mapped: &'s Mapped,
}

/// Run hook `which` in the repository at `root`.
pub(crate) fn run(
    which: Which,
    root: Option<PathBuf>,
    args: Vec<String>,
    checks: bool,
    indexing: &Indexing,
) -> Exit {
    let root = match paths::open_root(root.as_deref()) {
        Ok(root) => root,
        Err(exit) => return exit,
    };
    match changelog_model::repository(&root) {
        Ok((_, probe)) => trace_git(indexing, which, &probe, "the repository exists"),
        Err(error) => return git_failed(which, &error),
    }
    let changelog = root.join("changelog").is_dir();
    let session = Session::new(Some(root.clone()), indexing, Families::All);
    let mut run = Run {
        which,
        root,
        indexing,
        args,
        checks,
        changelog,
        staged: None,
        session,
        coverage: None,
        refusals: 0,
        touched: Vec::new(),
        pushed: None,
        plan: None,
    };
    for duty in which.duties() {
        if duty.changelog && !run.changelog {
            if indexing.trace {
                eprintln!(
                    "trace: hook {} duty {} skipped: no changelog/",
                    which.name(),
                    duty.name
                );
            }
            continue;
        }
        if indexing.trace {
            eprintln!("trace: hook {} duty {}", which.name(), duty.name);
        }
        if let Step::Stop(exit) = (duty.run)(&mut run) {
            outln!("hook {}: refused", which.name());
            return exit;
        }
    }
    outln!("hook {}: ok touched={}", which.name(), run.touched.len());
    Exit::Clean
}

impl Run<'_> {
    /// The repository's declarations, read and vetted on first use.
    fn loaded(&self) -> Result<Loaded<'_>, Exit> {
        let changelog = self.session.changelog()?;
        Ok(Loaded {
            index: &changelog.index,
            rewrites: &changelog.rewrites,
            settled: self.session.settled()?,
            mapped: self.session.mapped()?,
        })
    }

    /// Read the declarations again on the next ask, after a duty wrote
    /// a record that changes what they say.
    fn reload(&mut self) {
        self.session = Session::new(Some(self.root.clone()), self.indexing, Families::All);
        self.coverage = None;
    }

    /// The staged paths, read once. The index is asked only here, and
    /// only for the hygiene checks.
    fn staged(&mut self) -> Result<&[Staged], Exit> {
        if self.staged.is_none() {
            match changelog_model::staged(&self.root) {
                Ok((staged, probe)) => {
                    trace_git(
                        self.indexing,
                        self.which,
                        &probe,
                        "index read for hygiene: staged records and same-commit-code",
                    );
                    self.staged = Some(staged);
                }
                Err(error) => return Err(git_failed(self.which, &error)),
            }
        }
        Ok(self.staged.as_deref().unwrap_or_default())
    }

    /// The staged, not deleted, `.kdl` records under `prefix`.
    fn staged_records(&mut self, prefix: &str) -> Result<Vec<String>, Exit> {
        Ok(self
            .staged()?
            .iter()
            .filter(|staged| {
                !staged.deleted && staged.path.starts_with(prefix) && staged.path.ends_with(".kdl")
            })
            .map(|staged| staged.path.clone())
            .collect())
    }

    /// Coverage at HEAD, assessed once.
    fn coverage(&mut self) -> Result<&(changelog_model::Report, coverage::HistoryRead), Exit> {
        if self.coverage.is_none() {
            let loaded = self.loaded()?;
            let assessed = coverage::assess(
                &self.root,
                loaded.index,
                loaded.rewrites,
                loaded.settled,
                loaded.mapped,
                &[],
            )?;
            for probe in &assessed.1.probes {
                trace_git(
                    self.indexing,
                    self.which,
                    probe,
                    "history read for refs and coverage",
                );
            }
            self.coverage = Some(assessed);
        }
        Ok(self.coverage.as_ref().expect("assessed just above"))
    }

    /// The pushed refs git wrote to standard input, read once and kept
    /// as git wrote them: every duty of pre-push that reads them reads
    /// the same bytes.
    fn pushed(&mut self) -> Result<&[u8], Exit> {
        if self.pushed.is_none() {
            let mut input = Vec::new();
            if let Err(error) = std::io::stdin().read_to_end(&mut input) {
                eprintln!("relmap: cannot read the pushed refs from stdin: {error}");
                return Err(Exit::Findings);
            }
            self.pushed = Some(input);
        }
        Ok(self.pushed.as_deref().unwrap_or_default())
    }

    fn refuse(&mut self, code: &Code, message: &str, at: &str) {
        eprintln!(
            "{}",
            diagnostics::render(Level::Error, code, message, at, None)
        );
        self.refusals += 1;
    }
}

/// Step 1: both families vetted whole, as `vet map` and `vet
/// changelog` vet them; the work tree's documents are read. A
/// repository without a changelog has its map vetted alone.
fn validate(run: &mut Run) -> Step {
    let families: &[vet::Family] = if run.changelog {
        &[vet::Family::Map, vet::Family::Changelog]
    } else {
        &[vet::Family::Map]
    };
    for &family in families {
        let exit = vet::run(&run.session, family, &[]);
        if exit != Exit::Clean {
            return Step::Stop(exit);
        }
    }
    Step::Next
}

/// A staged path under `map.local/` is refused, whatever else is
/// staged and whether or not the checks run: what one machine keeps
/// there is never committed. Taking one out of the index stays free.
fn local_paths(run: &mut Run) -> Step {
    let staged: Vec<String> = match run.staged() {
        Ok(staged) => staged
            .iter()
            .filter(|staged| !staged.deleted && staged.path.starts_with("map.local/"))
            .map(|staged| staged.path.clone())
            .collect(),
        Err(exit) => return Step::Stop(exit),
    };
    for path in &staged {
        run.refuse(
            &diagnostics::STAGED_LOCAL_PATH,
            &format!(
                "{path} lies under map.local/, which belongs to one machine and is never committed; unstage it (git restore --staged {path})"
            ),
            path,
        );
    }
    Step::Next
}

/// The commit is authored and committed as identities the map names,
/// where it names any: `git var GIT_AUTHOR_IDENT` and
/// `GIT_COMMITTER_IDENT` against every list in effect, the committed
/// map's and this machine's (`map.local/`).
fn author(run: &mut Run) -> Step {
    let Some(declared) = vet::declarations(&run.root) else {
        return Step::Next;
    };
    for role in [
        run_model::commits::Role::Author,
        run_model::commits::Role::Committer,
    ] {
        let listed =
            run_model::commits::identities(&declared, role, run_model::commits::Reach::Commit);
        if listed.is_empty() {
            continue;
        }
        let ident = crate::run::pending_ident(&run.root, role);
        for (local, problem) in crate::run::identity_problems(&declared, role, &ident) {
            let at = if local { "map.local" } else { "map" };
            run.refuse(problem.code, &problem.message, at);
        }
    }
    Step::Next
}

/// The pre-push duty: each commit the pushed refs reach that the remote
/// does not hold, merges included, judged against the committed
/// identity lists. A map, history or bound that does not read refuses
/// the push.
fn pushed_identities(run: &mut Run) -> Step {
    use run_model::commits::{Reach, Role};
    if !run.root.join("map").is_dir() {
        return Step::Next;
    }
    let Some(declared) = vet::declarations(&run.root) else {
        eprintln!(
            "relmap: hook pre-push cannot read the map, so the pushed commits' identities cannot be judged"
        );
        return Step::Stop(Exit::Findings);
    };
    let authors = run_model::commits::identities(&declared, Role::Author, Reach::History);
    let committers = run_model::commits::identities(&declared, Role::Committer, Reach::History);
    if authors.is_empty() && committers.is_empty() {
        return Step::Next;
    }
    let remote = run.args.first().cloned().unwrap_or_default();
    let pushed = match run.pushed() {
        Ok(pushed) => String::from_utf8_lossy(pushed).into_owned(),
        Err(exit) => return Step::Stop(exit),
    };
    let input = pushed.as_str();
    let zero = |sha: &str| !sha.is_empty() && sha.bytes().all(|byte| byte == b'0');
    let mut revisions: Vec<String> = Vec::new();
    let mut refs: Vec<String> = Vec::new();
    for line in input.lines().filter(|line| !line.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [local_ref, local_sha, _remote_ref, remote_sha] = words[..] else {
            eprintln!("relmap: hook pre-push cannot read the pushed ref line `{line}`");
            return Step::Stop(Exit::Findings);
        };
        if zero(local_sha) {
            continue;
        }
        revisions.push(local_sha.to_owned());
        refs.push(local_ref.to_owned());
        if !zero(remote_sha)
            && crate::run::git_ok(
                &run.root,
                &["cat-file", "-e", &format!("{remote_sha}^{{commit}}")],
            )
        {
            revisions.push(format!("^{remote_sha}"));
        }
    }
    if refs.is_empty() {
        return Step::Next;
    }
    let held = format!("--remotes={remote}");
    if !remote.is_empty() {
        revisions.push("--not".to_owned());
        revisions.push(held);
    }
    let arguments: Vec<&str> = revisions.iter().map(String::as_str).collect();
    let Some(read) = crate::run::window_of(&run.root, &arguments) else {
        eprintln!(
            "relmap: hook pre-push: git cannot list the commits of {} that {} does not hold",
            refs.join(", "),
            if remote.is_empty() {
                "the remote"
            } else {
                &remote
            }
        );
        return Step::Stop(Exit::Findings);
    };
    let (bounds, broken) = crate::run::Bounds::read(
        &run.root,
        &[
            (Role::Author, authors.as_slice()),
            (Role::Committer, committers.as_slice()),
        ],
    );
    for problem in broken {
        run.refuse(problem.code, &problem.message, "map");
    }
    let mut bounded = 0;
    for commit in &read {
        let short = &commit.sha[..commit.sha.len().min(12)];
        let (problems, by_bound) =
            crate::run::judged(&authors, &committers, &bounds, commit, short);
        for problem in problems {
            run.refuse(problem.code, &problem.message, "map");
        }
        if by_bound {
            bounded += 1;
        }
    }
    eprintln!(
        "hook pre-push: {} commit(s) of {} that {} does not hold, each author and committer judged{}",
        read.len(),
        refs.join(", "),
        if remote.is_empty() {
            "the remote"
        } else {
            &remote
        },
        if bounded > 0 {
            format!(", {bounded} named by an identity bounded by until")
        } else {
            String::new()
        }
    );
    if run.refusals > 0 {
        return Step::Stop(Exit::Findings);
    }
    Step::Next
}

/// Where the root `.gitattributes` names `filter=lfs`, hands the push to
/// `git lfs pre-push` with git's arguments and the push lines as git
/// wrote them; its failure, or no git-lfs on PATH, refuses the push.
fn lfs_objects(run: &mut Run) -> Step {
    let attributes = match std::fs::read_to_string(run.root.join(ATTRIBUTES)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if run.indexing.trace {
                eprintln!("trace: hook pre-push duty git-lfs skipped: no {ATTRIBUTES}");
            }
            return Step::Next;
        }
        Err(error) => {
            eprintln!(
                "relmap: hook pre-push cannot read {ATTRIBUTES}, so it cannot say whether git-lfs has objects to upload: {error}"
            );
            return Step::Stop(Exit::Findings);
        }
    };
    if !attributes
        .lines()
        .any(|line| line.split_whitespace().any(|word| word == LFS_FILTER))
    {
        if run.indexing.trace {
            eprintln!(
                "trace: hook pre-push duty git-lfs skipped: {ATTRIBUTES} names no {LFS_FILTER}"
            );
        }
        return Step::Next;
    }
    if !crate::run::git_ok(&run.root, &["lfs", "version"]) {
        eprintln!(
            "hook pre-push: git-lfs is not on PATH, so the files {ATTRIBUTES} sends through it cannot be uploaded, and the push is refused"
        );
        return Step::Stop(Exit::Findings);
    }
    let pushed = match run.pushed() {
        Ok(pushed) => pushed.to_vec(),
        Err(exit) => return Step::Stop(exit),
    };
    let mut command = crate::git::command(&run.root);
    command.arg("lfs").arg("pre-push").args(&run.args);
    command.stdin(std::process::Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("hook pre-push: cannot start git lfs pre-push: {error}");
            return Step::Stop(Exit::Findings);
        }
    };
    // Its output is git's: the progress git-lfs prints goes where the
    // push's own messages do.
    if let Some(mut stdin) = child.stdin.take()
        && let Err(error) = std::io::Write::write_all(&mut stdin, &pushed)
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        eprintln!("hook pre-push: cannot give git lfs pre-push the pushed refs: {error}");
        let _ = child.wait();
        return Step::Stop(Exit::Findings);
    }
    match child.wait() {
        Ok(status) if status.success() => {
            let lines = pushed
                .split(|byte| *byte == b'\n')
                .filter(|line| !line.is_empty())
                .count();
            eprintln!("hook pre-push: git lfs pre-push ran over {lines} pushed ref line(s)");
            Step::Next
        }
        Ok(status) => {
            eprintln!(
                "hook pre-push: git lfs pre-push exited with {status}, so the push is refused"
            );
            Step::Stop(Exit::Findings)
        }
        Err(error) => {
            eprintln!("hook pre-push: cannot wait for git lfs pre-push: {error}");
            Step::Stop(Exit::Findings)
        }
    }
}

/// The checks duty (off with `--no-checks`): checks of the staged paths on
/// the work tree, plus tests under `hook-tests staged`; nothing is fixed.
/// Mid merge or rebase, conflict markers refuse the commit.
fn checks(run: &mut Run) -> Step {
    if !run.checks {
        return Step::Next;
    }
    let staged: Vec<Staged> = match run.staged() {
        Ok(staged) => staged.to_vec(),
        Err(exit) => return Step::Stop(exit),
    };
    if staged.is_empty() {
        return Step::Next;
    }
    let operation = match changelog_model::repository(&run.root) {
        Ok((git_dir, _)) => OPERATIONS
            .iter()
            .find(|(marker, _)| git_dir.join(marker).exists())
            .map(|(_, name)| *name),
        Err(error) => return Step::Stop(git_failed(run.which, &error)),
    };
    let mut conflicted: BTreeSet<String> = BTreeSet::new();
    if let Some(operation) = operation {
        for path in staged.iter().filter(|staged| !staged.deleted) {
            if holds_conflict_markers(&run.root.join(&path.path)) {
                eprintln!(
                    "note: {} holds conflict markers of the {operation} in progress; no file-level action is given it",
                    path.path
                );
                run.refuse(
                    &diagnostics::STAGED_CONFLICT_MARKERS,
                    &format!(
                        "{} is staged with the conflict markers of the {operation} in progress; resolve them and stage it again",
                        path.path
                    ),
                    &path.path,
                );
                conflicted.insert(path.path.clone());
            }
        }
    }
    let paths: Vec<String> = staged.iter().map(|staged| staged.path.clone()).collect();
    // The checks plan over the map validate classified, handed back to
    // the session for the duties after them.
    let mapped = run.session.take_mapped();
    let world = match crate::run::World::over(Some(run.root.clone()), false, mapped) {
        Ok(world) => world,
        Err(exit) => return Step::Stop(exit),
    };
    let exit = crate::run::staged(&world, &paths, &conflicted);
    run.session.seed_mapped(world.mapped);
    match exit {
        Exit::Clean if conflicted.is_empty() => Step::Next,
        Exit::Clean => Step::Stop(Exit::Findings),
        exit => Step::Stop(exit),
    }
}

/// The commit-msg duty: the repository's actions on commits, given the
/// message git is about to commit (the file git names).
fn commit_checks(run: &mut Run) -> Step {
    let Some(file) = run.args.first() else {
        eprintln!("relmap: hook commit-msg takes the file git writes the message to");
        return Step::Stop(Exit::Usage);
    };
    let message = Path::new(file);
    let message = if message.is_absolute() {
        message.to_path_buf()
    } else {
        // git runs its hooks at the top of the work tree.
        std::env::current_dir()
            .map(|here| here.join(message))
            .unwrap_or_else(|_| message.to_path_buf())
    };
    match crate::run::commit_message(&run.root, &message) {
        Exit::Clean => Step::Next,
        exit => Step::Stop(exit),
    }
}

/// What git leaves in its directory while an operation is in progress,
/// with the operation's name.
const OPERATIONS: &[(&str, &str)] = &[
    ("MERGE_HEAD", "merge"),
    ("rebase-merge", "rebase"),
    ("rebase-apply", "rebase"),
    ("CHERRY_PICK_HEAD", "cherry-pick"),
    ("REVERT_HEAD", "revert"),
];

/// Whether the file at `path` holds the three marker lines git writes
/// around a conflict.
fn holds_conflict_markers(path: &Path) -> bool {
    let Ok(text) = std::fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&text);
    let starts = |marker: &str| text.lines().any(|line| line.starts_with(marker));
    starts("<<<<<<< ") && starts(">>>>>>> ") && text.lines().any(|line| line == "=======")
}

/// Step 3: every ref a staged change or rewrite record writes resolves,
/// through the rewrites, to an ancestor of HEAD, and every staged change
/// record is filed under its newest commit's UTC day (`RELMAP-PATH005`).
fn staged_refs(run: &mut Run) -> Step {
    let changes = match run.staged_records(CHANGES) {
        Ok(found) => found,
        Err(exit) => return Step::Stop(exit),
    };
    let rewrites = match run.staged_records(REWRITES) {
        Ok(found) => found,
        Err(exit) => return Step::Stop(exit),
    };
    if changes.is_empty() && rewrites.is_empty() {
        return Step::Next;
    }
    let root = run.root.clone();
    let mut found: Vec<(String, String, String)> = Vec::new();
    let mut misfiled: Vec<(String, String)> = Vec::new();
    let shallow;
    {
        let (slugs, pairs) = match run.loaded() {
            Ok(loaded) => (
                rewrite_slugs(&root, loaded.index, &rewrites),
                replace_targets(&root, loaded.rewrites, &rewrites),
            ),
            Err(exit) => return Step::Stop(exit),
        };
        if let Err(exit) = run.coverage() {
            return Step::Stop(exit);
        }
        // Assessed just above; read beside the index it was read from.
        let Ok(loaded) = run.loaded() else {
            return Step::Next;
        };
        let Some((_, read)) = run.coverage.as_ref() else {
            return Step::Next;
        };
        let resolution = &read.resolution;
        shallow = crate::refs::cut(&root, resolution);
        for filed in changelog_model::misfiled(loaded.index, loaded.rewrites, resolution) {
            let at = paths::shown(&root, filed.path());
            if changes.contains(&at) {
                misfiled.push((at, crate::refs::misfiled_message(&root, &filed)));
            }
        }
        for written in resolution.refs() {
            let at = paths::shown(&root, written.path());
            let through_staged = match written.outcome() {
                Ok((_, changelog_model::Via::Replace(records))) => {
                    records.iter().any(|record| slugs.contains(record))
                }
                Ok((_, changelog_model::Via::Fallback { replaced, record })) => {
                    slugs.contains(record) || replaced.iter().any(|r| slugs.contains(r))
                }
                _ => false,
            };
            if !changes.contains(&at) && !through_staged {
                continue;
            }
            if let Err(why) = written.outcome() {
                found.push((
                    at,
                    written.raw().to_owned(),
                    crate::git::reason(why, shallow.as_ref()).to_owned(),
                ));
            }
        }
        for (record, target, why) in resolution.unresolved_targets() {
            if slugs.contains(record) {
                found.push((
                    record.clone(),
                    target.clone(),
                    crate::git::reason(*why, shallow.as_ref()).to_owned(),
                ));
            }
        }
        let behind = ancestors(&read.commits, resolution.head());
        for (at, target) in pairs {
            if !behind.contains(&target) {
                found.push((at, target, NOT_ANCESTOR.to_owned()));
            }
        }
    }
    found.sort();
    found.dedup();
    // Mid merge, the commit being made has the merged heads as parents
    // too: a commit one of them reaches is its ancestor.
    let merged = merge_heads(&root);
    if !merged.is_empty() {
        found.retain(|(_, commit, why)| {
            why != NOT_ANCESTOR || !merged.iter().any(|head| is_ancestor(&root, commit, head))
        });
    }
    let cut_short = found.iter().any(|(_, _, why)| {
        why == crate::git::NOT_IN_SHALLOW || why == crate::git::NO_ANCESTRY_IN_SHALLOW
    });
    for (at, commit, why) in found {
        run.refuse(
            &diagnostics::STAGED_REF_NOT_ANCESTOR,
            &format!(
                "staged {at} names commit {commit}, which does not resolve to an ancestor of HEAD: {why}"
            ),
            &at,
        );
    }
    for (at, message) in misfiled {
        run.refuse(&diagnostics::CHANGE_MISFILED, &message, &at);
    }
    if let (true, Some(shallow)) = (cut_short, &shallow) {
        shallow.say();
    }
    Step::Next
}

/// The reason a staged ref names a commit HEAD does not reach.
const NOT_ANCESTOR: &str = "not an ancestor of HEAD";

/// The commits `MERGE_HEAD` names while a merge is in progress, none
/// otherwise.
fn merge_heads(root: &Path) -> Vec<String> {
    let Ok((git_dir, _)) = changelog_model::repository(root) else {
        return Vec::new();
    };
    std::fs::read_to_string(git_dir.join("MERGE_HEAD"))
        .map(|text| text.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Whether `head` reaches `commit`.
fn is_ancestor(root: &Path, commit: &str, head: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", commit, head])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The slugs of the rewrite records at `staged`.
fn rewrite_slugs(root: &Path, index: &Index, staged: &[String]) -> BTreeSet<String> {
    index
        .family(Family::Rewrites)
        .filter(|entry| staged.contains(&paths::shown(root, entry.path())))
        .flat_map(|entry| entry.values().iter())
        .filter_map(|value| match value {
            ItemKind::Rewrite(rewrite) => Some(rewrite.slug.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

/// Every replacement target a staged rewrite record names, with the
/// record's path.
fn replace_targets(root: &Path, rewrites: &Rewrites, staged: &[String]) -> Vec<(String, String)> {
    rewrites
        .replacements()
        .map(|pair| (paths::shown(root, pair.path()), pair.to().to_owned()))
        .filter(|(at, _)| staged.contains(at))
        .collect()
}

/// Every commit of the walked history behind `head`, `head` included.
fn ancestors(commits: &[changelog_model::Commit], head: &str) -> BTreeSet<String> {
    let parents: BTreeMap<&str, &[String]> = commits
        .iter()
        .map(|commit| (commit.hash.as_str(), commit.parents.as_slice()))
        .collect();
    let mut found = BTreeSet::new();
    let mut queue = vec![head.to_owned()];
    while let Some(hash) = queue.pop() {
        if let Some(next) = parents.get(hash.as_str()) {
            queue.extend(next.iter().filter(|p| !found.contains(*p)).cloned());
        }
        found.insert(hash);
    }
    found
}

/// Step 4: a change record staged together with a path it touches is
/// refused under `same-commit-code error`, reported under `warn`.
fn same_commit_code(run: &mut Run) -> Step {
    let staged: Vec<String> = match run.staged() {
        Ok(staged) => staged
            .iter()
            .filter(|staged| !staged.deleted)
            .map(|staged| staged.path.clone())
            .collect(),
        Err(exit) => return Step::Stop(exit),
    };
    let root = run.root.clone();
    let found = match run.loaded() {
        Ok(loaded) => {
            changelog_model::same_commit_staged(&staged, &root, loaded.index, loaded.settled)
        }
        Err(exit) => return Step::Stop(exit),
    };
    for row in found {
        let message = format!(
            "change {} is staged together with {}, which it touches; commit the code first",
            row.change, row.path
        );
        if row.level == Level::Error {
            run.refuse(&diagnostics::STAGED_SAME_COMMIT_CODE, &message, &row.record);
        } else {
            eprintln!(
                "{}",
                diagnostics::render(
                    row.level,
                    &diagnostics::STAGED_SAME_COMMIT_CODE,
                    &message,
                    &row.record,
                    None
                )
            );
        }
    }
    Step::Next
}

/// Step 5: coverage at HEAD. Uncovered commits are warnings, since code
/// commits come before their changelog commit; a staged release record
/// whose line holds an uncovered commit is refused.
fn staged_coverage(run: &mut Run) -> Step {
    // Before the first commit there is no history for a change to cover.
    if !crate::git::head_is_born(&run.root) {
        return Step::Next;
    }
    let releases = match run.staged_records(RELEASES) {
        Ok(found) => found,
        Err(exit) => return Step::Stop(exit),
    };
    let root = run.root.clone();
    let staged_lines: Vec<(String, String)> = match run.loaded() {
        Ok(loaded) => loaded
            .index
            .family(Family::Releases)
            .filter_map(|entry| {
                let at = paths::shown(&root, entry.path());
                releases.contains(&at).then_some((at, entry))
            })
            .flat_map(|(at, entry)| {
                entry.values().iter().filter_map(move |value| match value {
                    ItemKind::Release(release) => {
                        Some((at.clone(), release.line.as_str().to_owned()))
                    }
                    _ => None,
                })
            })
            .collect(),
        Err(exit) => return Step::Stop(exit),
    };
    let (report, _) = match run.coverage() {
        Ok(assessed) => assessed,
        Err(exit) => return Step::Stop(exit),
    };
    let uncovered: Vec<(String, String, Vec<String>)> = report
        .in_scope
        .iter()
        .filter(|row| row.verdict == Verdict::Uncovered)
        .map(|row| (row.commit.clone(), row.subject.clone(), row.lines.clone()))
        .collect();
    if report.policy != "ignore" {
        for (commit, subject, lines) in &uncovered {
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Warning,
                    &diagnostics::UNCOVERED_COMMIT,
                    &format!(
                        "commit {commit} ({subject}) reaches {} but no change references it and no exemption covers it",
                        lines.join(" ")
                    ),
                    CHANGES.trim_end_matches('/'),
                    None,
                )
            );
        }
    }
    for (at, line) in staged_lines {
        for (commit, _, lines) in &uncovered {
            if lines.contains(&line) {
                run.refuse(
                    &diagnostics::STAGED_RELEASE_UNCOVERED,
                    &format!(
                        "staged release {at} of line {line} cannot be committed: commit {commit} of that line is uncovered"
                    ),
                    &at,
                );
            }
        }
    }
    Step::Next
}

/// Stop before anything is written when a hygiene check refused.
fn refuse(run: &mut Run) -> Step {
    if run.refusals > 0 {
        Step::Stop(Exit::Findings)
    } else {
        Step::Next
    }
}

/// Step 6: every standing lock whose sources moved is re-created, and
/// one over an emptied period deleted; no lock is created. The sources
/// are re-hashed to decide, never the index.
fn locks(run: &mut Run) -> Step {
    match lock::refresh(&run.root) {
        Ok(touched) => {
            run.touched.extend(touched);
            Step::Next
        }
        Err(exit) => Step::Stop(exit),
    }
}

/// Step 7: every per-version file derived in memory; only the files
/// whose bytes differ are written, and orphans are deleted.
fn regenerate(run: &mut Run) -> Step {
    // Release state is read from history, and before the first commit
    // there is none: the files it makes are made at the next commit.
    if !crate::git::head_is_born(&run.root) {
        return Step::Next;
    }
    let plan = match map::plan(&run.session) {
        Ok(plan) => plan,
        Err(exit) => return Step::Stop(exit),
    };
    if !plan.current() {
        match plan.apply() {
            Ok(touched) => run.touched.extend(touched),
            Err(exit) => return Step::Stop(exit),
        }
    }
    run.plan = Some(plan);
    Step::Next
}

/// Step 8: the configured markdown changelog rendered in memory, with
/// no branch and no filter, and written only when its bytes differ. A
/// repository that configures none has nothing to do here.
fn markdown(run: &mut Run) -> Step {
    let Some(plan) = &run.plan else {
        return Step::Next;
    };
    let found = match plan.markdown(&run.session) {
        Ok(Some(found)) => found,
        Ok(None) => return Step::Next,
        Err(exit) => return Step::Stop(exit),
    };
    match found.apply() {
        Ok(touched) => {
            run.touched.extend(touched);
            Step::Next
        }
        Err(exit) => Step::Stop(exit),
    }
}

/// Step 9: stage exactly the files this run wrote or deleted.
fn stage(run: &mut Run) -> Step {
    match changelog_model::stage(&run.root, &run.touched) {
        Ok(probe) => {
            if let Some(probe) = probe {
                trace_git(
                    run.indexing,
                    run.which,
                    &probe,
                    "index write: the files this run wrote",
                );
            }
            Step::Next
        }
        Err(error) => Step::Stop(git_failed(run.which, &error)),
    }
}

/// Post-rewrite: git's `<old> <new>` pairs, read from stdin, filtered
/// to the old commits a change or release names (through the rewrites
/// already recorded), written as one hook-mode rewrite record dated by
/// its newest target.
fn record_rewrites(run: &mut Run) -> Step {
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("relmap: cannot read the rewritten commits from stdin: {error}");
        return Step::Stop(Exit::Findings);
    }
    let kind = run
        .args
        .first()
        .map_or("rewrite", String::as_str)
        .to_owned();
    let mut pairs: BTreeMap<String, String> = BTreeMap::new();
    for line in input.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
            eprintln!("relmap: post-rewrite read an unreadable line {line:?}");
            return Step::Stop(Exit::Findings);
        };
        if old != new {
            pairs.insert(old.to_owned(), new.to_owned());
        }
    }
    let named = match run.loaded() {
        Ok(loaded) => named_commits(loaded.index, loaded.rewrites),
        Err(exit) => return Step::Stop(exit),
    };
    pairs.retain(|old, _| named.contains(old));
    if pairs.is_empty() {
        return Step::Next;
    }
    let mut asked: Vec<String> = pairs.keys().chain(pairs.values()).cloned().collect();
    asked.sort();
    asked.dedup();
    let dates = match changelog_model::committer_dates(&run.root, &asked) {
        Ok((dates, probe)) => {
            if let Some(probe) = probe {
                trace_git(
                    run.indexing,
                    run.which,
                    &probe,
                    "committer dates of the rewritten commits",
                );
            }
            dates
        }
        Err(error) => return Step::Stop(git_failed(run.which, &error)),
    };
    let Some(newest) = pairs.values().filter_map(|new| dates.get(new)).max() else {
        eprintln!("relmap: post-rewrite cannot read the new commits' dates");
        return Step::Stop(Exit::Findings);
    };
    let mut text = String::new();
    let first = pairs.values().next().map_or("", String::as_str);
    let slug = format!("{kind}-{}", &first[..first.len().min(12)]);
    let reason = match kind.as_str() {
        "amend" => "rewritten by git commit --amend",
        "rebase" => "rewritten by git rebase",
        _ => "rewritten by git",
    };
    text.push_str(&format!(
        "rewrite {slug} mode=hook {{\n    reason \"{reason}\"\n"
    ));
    for (old, new) in &pairs {
        let Some(committed) = dates.get(old) else {
            eprintln!("relmap: post-rewrite cannot read the committer date of {old}");
            return Step::Stop(Exit::Findings);
        };
        text.push_str(&format!(
            "    replace from=\"{old}\" to=\"{new}\" committed=\"{committed}\"\n"
        ));
    }
    text.push_str("}\n");
    let file = format!(
        "{REWRITES}{}/{}/{}/{slug}.kdl",
        &newest[0..4],
        &newest[5..7],
        &newest[8..10]
    );
    let path = run.root.join(&file);
    if path.exists() {
        eprintln!("relmap: {file} exists already; record the rewrite by hand");
        return Step::Stop(Exit::Findings);
    }
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    if let Err(error) = written {
        eprintln!("relmap: cannot write {file}: {error}");
        return Step::Stop(Exit::Findings);
    }
    // Laid out by the formatter the pre-commit check holds it to, so
    // the record commits as written.
    crate::run::format_written(&run.root, std::slice::from_ref(&file), "hook post-rewrite");
    outln!("wrote {file} pairs={}", pairs.len());
    run.touched.push(file);
    // The new record changes what the changelog resolves to.
    run.reload();
    Step::Next
}

/// Every commit a change or release ref names, as written and as
/// followed through the recorded rewrites.
fn named_commits(index: &Index, rewrites: &Rewrites) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    for entry in index.entries() {
        for value in entry.values() {
            let raws: Vec<&str> = match value {
                ItemKind::Change(change) => change.commits.iter().map(|c| c.as_str()).collect(),
                ItemKind::Release(release) => release
                    .sealed
                    .iter()
                    .filter_map(|seal| seal.at.as_ref())
                    .map(|at| at.as_str())
                    .collect(),
                _ => Vec::new(),
            };
            for raw in raws {
                named.insert(raw.to_owned());
                named.insert(rewrites.follow(raw).0.to_owned());
            }
        }
    }
    named
}

/// The scripts `hook install` writes, by hook. Each only hands over to
/// `relmap hook run`, with git's arguments and stdin.
const MARKER: &str = "# relmap hook: written by relmap hook install";

/// What an installed pre-commit script says about the checks duty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChecksDuty {
    /// Nothing: the duty runs, as it does by default.
    Default,
    /// `--checks`: the duty runs, said explicitly.
    Asked,
    /// `--no-checks`: the duty is left out.
    Off,
}

fn script(which: Which, duty: ChecksDuty) -> String {
    let args = match which {
        Which::PreCommit => "",
        Which::CommitMsg | Which::PostRewrite | Which::PostMerge | Which::PrePush => " \"$@\"",
    };
    let duty = match (which, duty) {
        (Which::PreCommit, ChecksDuty::Asked) => "--checks ",
        (Which::PreCommit, ChecksDuty::Off) => "--no-checks ",
        _ => "",
    };
    format!(
        "#!/bin/sh\n{MARKER}\nexec relmap hook run {duty}{}{args}\n",
        which.name()
    )
}

/// What the pre-commit hook being installed runs of the checks and the
/// tests, and why: the map's `hook-tests` policy as it stands, which
/// the hook reads again each time it runs.
fn mode_statement(root: &Path, duty: ChecksDuty) -> String {
    if duty == ChecksDuty::Off {
        return "hook install: pre-commit runs no check and no test of the staged paths (--no-checks)"
            .to_owned();
    }
    // A declaration's place is shown from the root, as a diagnostic's.
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let root = root.as_path();
    let stated = vet::declarations(root)
        .map(|declared| run_model::policy::hook_tests(&declared))
        .unwrap_or(run_model::policy::Stated {
            value: run_model::policy::HookTests::Never,
            site: None,
        });
    let why = match &stated.site {
        Some(site) => format!("{} says so", paths::shown(root, Path::new(site.path()))),
        None => "the map's policy has no hook-tests line, and never is the default".to_owned(),
    };
    match stated.value {
        run_model::policy::HookTests::Never => format!(
            "hook install: hook-tests never: pre-commit runs the checks of the staged paths and no test ({why}); relmap test runs tests, and policy {{ hook-tests staged }} in the map has the hook run them"
        ),
        run_model::policy::HookTests::Staged => format!(
            "hook install: hook-tests staged: pre-commit runs the checks of the staged paths and the tests they select ({why})"
        ),
    }
}

/// A `core.hooksPath` of the global or system git configuration (or
/// git's command line): hooks every repository shares, which run in
/// place of the repository's own.
struct Foreign {
    /// The directory, as git resolves it for this repository.
    dir: PathBuf,
    /// Where the setting comes from: `global`, `system` or `command`.
    scope: String,
}

/// The standard output of `git ARGS` in `root`, trimmed, when it
/// succeeds.
fn git_text(root: &Path, args: &[&str]) -> Option<String> {
    let output = crate::git::command(root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The `core.hooksPath` in effect when it is not the repository's own
/// (see [`Foreign`]).
fn foreign_hooks(root: &Path, resolved: &Path) -> Option<Foreign> {
    let shown = git_text(root, &["config", "--show-scope", "--get", "core.hooksPath"])?;
    let (scope, value) = shown.split_once('\t')?;
    (matches!(scope, "global" | "system" | "command") && !value.trim().is_empty()).then(|| {
        Foreign {
            dir: resolved.to_path_buf(),
            scope: scope.to_owned(),
        }
    })
}

/// The repository's own hooks directory, `hooks/` of its common git
/// directory, which every work tree of it shares.
fn own_hooks(root: &Path) -> Option<PathBuf> {
    let common = PathBuf::from(git_text(root, &["rev-parse", "--git-common-dir"])?);
    let common = if common.is_absolute() {
        common
    } else {
        root.join(common)
    };
    Some(common.join("hooks"))
}

/// Under a foreign `core.hooksPath`, what git will run of relmap's
/// hooks: a hook of the shared directory reaches relmap's of its name
/// only by running it, and a name the directory has no hook of is run
/// by nothing (`RELMAP-HOOK008`).
fn say_reach(foreign: &Foreign, dir: &Path) {
    let mut held = Vec::new();
    for which in Which::ALL {
        let theirs = foreign.dir.join(which.name());
        let ours = dir.join(which.name());
        if theirs.is_file() {
            held.push(which.name());
            continue;
        }
        eprintln!(
            "{}",
            diagnostics::render(
                Level::Warning,
                &diagnostics::HOOK_NOT_REACHED,
                &format!(
                    "core.hooksPath {} has no {name}: git runs no {name} hook in this repository, so relmap's {} never runs; add a {name} there that runs the repository's own hook of its name, or relmap hook run {name}",
                    foreign.dir.display(),
                    ours.display(),
                    name = which.name()
                ),
                &theirs.display().to_string(),
                None
            )
        );
    }
    if !held.is_empty() {
        eprintln!(
            "note: git runs {} of {} in place of the repository's; each reaches relmap's hook of its name only if it runs it",
            held.join(", "),
            foreign.dir.display()
        );
    }
}

/// `relmap hook install`: the five scripts written into git's hooks
/// directory, `core.hooksPath` respected where the repository sets it;
/// one the global or system configuration sets names hooks shared by
/// every repository, so the scripts go into the repository's own
/// `hooks/` instead, for those to run, and what git will not reach is
/// said. A hook relmap did not write refuses the whole install. With
/// `print`, the scripts are written to stdout and nothing else is
/// touched. `duty` says whether the pre-commit script names the checks
/// duty (it runs unless left out). What pre-commit will run of the
/// tests is said first, on stderr.
pub(crate) fn install(root: Option<PathBuf>, print: bool, duty: ChecksDuty) -> Exit {
    let stated_root = root.clone().unwrap_or_else(|| PathBuf::from("."));
    eprintln!("{}", mode_statement(&stated_root, duty));
    if print {
        for which in Which::ALL {
            outln!("# {}", which.name());
            out!("{}", script(which, duty));
        }
        return Exit::Clean;
    }
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    let dir = match changelog_model::hooks_dir(&root) {
        Ok(dir) => dir,
        Err(error) => {
            match error {
                GitError::Spawn(error) => {
                    eprintln!("relmap: git cannot be run ({error}); hook install needs git");
                }
                GitError::Failed { command, stderr } => {
                    eprintln!("relmap: {command} failed: {stderr}; hook install needs git");
                }
                _ => eprintln!("relmap: git could not be read; hook install needs git"),
            }
            return Exit::Findings;
        }
    };
    let foreign = foreign_hooks(&root, &dir);
    let dir = match &foreign {
        None => dir,
        Some(foreign) => {
            let Some(own) = own_hooks(&root) else {
                eprintln!(
                    "relmap: git cannot name the repository's git directory; hook install needs git"
                );
                return Exit::Findings;
            };
            eprintln!(
                "hook install: core.hooksPath is {} ({} git configuration), whose hooks git runs in place of the repository's; relmap installs into {}, which they run",
                foreign.dir.display(),
                foreign.scope,
                own.display()
            );
            own
        }
    };
    let mut foreign_hook = false;
    for which in Which::ALL {
        let path = dir.join(which.name());
        if let Ok(text) = std::fs::read_to_string(&path)
            && !text.lines().any(|line| line == MARKER)
        {
            let shown = path.display().to_string();
            eprintln!(
                "{}",
                diagnostics::render(
                    Level::Error,
                    &diagnostics::FOREIGN_HOOK,
                    &format!(
                        "hook {shown} was not written by relmap; remove it, or call relmap hook run {} from it",
                        which.name()
                    ),
                    &shown,
                    None
                )
            );
            foreign_hook = true;
        } else if path.exists() && std::fs::read_to_string(&path).is_err() {
            eprintln!("relmap: cannot read {}", path.display());
            foreign_hook = true;
        }
    }
    if foreign_hook {
        return Exit::Findings;
    }
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("relmap: cannot create {}: {error}", dir.display());
        return Exit::Findings;
    }
    for which in Which::ALL {
        let path = dir.join(which.name());
        if let Err(error) = write_executable(&path, &script(which, duty)) {
            eprintln!("relmap: cannot write {}: {error}", path.display());
            return Exit::Findings;
        }
        outln!("installed {}", path.display());
    }
    if let Some(foreign) = &foreign {
        say_reach(foreign, &dir);
    }
    Exit::Clean
}

fn write_executable(path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, text)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

fn trace_git(indexing: &Indexing, which: Which, probe: &Probe, purpose: &str) {
    if indexing.trace {
        eprintln!(
            "trace: hook {} git {} purpose={purpose}",
            which.name(),
            probe.command()
        );
    }
}

/// Write why git could not be asked; it always names git.
fn git_failed(which: Which, error: &GitError) -> Exit {
    match error {
        GitError::Spawn(error) => {
            eprintln!(
                "relmap: git cannot be run ({error}); hook {} needs git",
                which.name()
            );
        }
        GitError::Failed { command, stderr } => {
            eprintln!(
                "relmap: {command} failed: {stderr}; hook {} needs git",
                which.name()
            );
        }
        GitError::Output { command, detail } => {
            eprintln!("relmap: git {command} answered unreadably: {detail}");
        }
        _ => eprintln!(
            "relmap: git could not be read; hook {} needs git",
            which.name()
        ),
    }
    Exit::Findings
}
