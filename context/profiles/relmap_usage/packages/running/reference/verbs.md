# Verbs

The verb set, with each verb's own flags (`--root` is accepted by every
verb but `store`, and more than once by the verbs under Several roots; `--jobs` and `--trace` are written before a verb that
can run the changelog index, `reference/invocation.md`; none is repeated). Verbs marked _reads git_ fail closed without a usable
repository; `reference/presented_version.md` covers the one
degradation.

## Census

| Verb                                                                                                                                          | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| --------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vet map [--probe]` / `vet changelog`                                                                                                         | validate every document of a family against the embedded schema; optional positional files narrow the report, the whole family is still read; `--probe` also runs each claim probe                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `list parts` … `list refs`                                                                                                                    | report what the map and changelog hold (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `refs check`                                                                                                                                  | resolve every commit ref through the rewrites and the history, each unresolved one with the `rewrites add` command that corrects it, and name every change record filed under another directory than its commits date it (`RELMAP-PATH005`); exits 3 where a shallow checkout is all that keeps it from judging; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `changes draft --base <REF> [--write] [--no-commits] --json`                                                                                  | propose one change record per distinct set of units the uncovered commits of `REF..HEAD` change, each with its commits, touches and date directory and an empty `summary` to write; `--write` writes them and refuses a path that exists; `--no-commits` names no commit, so each record takes the commits of the pull request that adds it; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `changes place [--write] --json`                                                                                                              | list every change record filed under another directory than its date; `--write` moves each, removes a date directory it emptied and re-creates the standing locks whose sources moved; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `changes derive [PATH]... [--write] [--branch B] [--remote R] --json`                                                                         | list each change record whose `commit` lines its pull request already accounts for, and each that keeps them with why; `--write` drops the lines and regenerates the version files, and puts everything back unless coverage, every version file's identity and `decide` are unchanged; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `changes release [--line L]... [--channel C] [--summary T --paragraph T] [--date D] [--write] --json`                                         | write the next open release record of each line whose changes need its release and no release carries: the version the largest bump gives, `includes` naming every such change, summary and paragraph empty unless given; a line with an open record is named and left alone; a line that declares a `fingerprint` has it run, and when its digest equals its current release's `built digest`, a carry record (`carry PATH LINE VERSION built unchanged`) takes its changes in place of a release, while a release it does write keeps the digest as `built`; `--write` refuses a path that exists, and with both texts regenerates the version files                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `changes seal [--write] [--no-commit] --json`                                                                                                 | seal each open release record at HEAD (`sealed at="<HEAD>"`); refuses a dirty `changelog/`, a record HEAD did not commit, and one that leaves a change its line needs neither included by it or a record below it nor deferred by it, which `decide` would refuse as `unreleased-code`; with `--no-commit` it writes a bare `sealed`, which names no commit, so the record may be sealed before it is committed and neither a dirty `changelog/` nor an uncommitted record is refused; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `rewrites add <NAME> (--replace <OLD=NEW>... \| --fallback <NEW> --changes <PATTERN>...) [--committed <HASH=TIMESTAMP>...] [--reason <TEXT>]` | write the rewrite record `refs check` suggests, each replaced commit with the committer timestamp git reports for it; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `classify [PATH]...`                                                                                                                          | where each named path sits in the map: class, part, components, workspaces, inputs, the nearest unit of each kind, tags; every file when none is named                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `identity [PATH]... --json`                                                                                                                   | the public identifiers of each component and part, by dimension, with the source of the one in effect                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `reach <PATH>... --impact <IMPACT> --json`                                                                                                    | every unit a change to the paths reaches, with its effective impact, line, the path that brought it, and the edges it stopped at                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `affected [CHANGE] / --path <PATH>...`                                                                                                        | what one change means for every unit (outcome, impact, bump, next version, why), the lines' verdicts, the release set, the stale artifacts; always one JSON document                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `fingerprint <COMPONENT> --json`                                                                                                              | the component's buildprint: a blake3 hash over the declared changes that reach it, the edges its build reads, and its identifiers                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `built [LINE]... [--channel C] [--no-reach] --json`                                                                                           | run each line's fingerprint (every line that declares one by default) in the working tree and print `built LINE DIGEST release VERSION VERDICT`: the verdict is `unchanged` or `changed` against the `built` digest of the line's current release (on `--channel`, else over every channel), `unrecorded` when that release keeps none, `unreleased` when the line has none; a line that declares no fingerprint is a usage error, a `changed` line that no pending change reaches is an unreleased build (`RELMAP-REL007`, exit 1) unless `--no-reach`, and a fingerprint that fails exits 1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `config --json`                                                                                                                               | the changelog configuration in effect, merged over the built-in core layer, with the layer each value was taken from                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `latest [LINE] --channel <CHANNEL> --json`                                                                                                    | each line's current release per channel (its release of highest precedence there) and the coverage boundary, from the release records alone                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `pending --line <LINE> --channel <CHANNEL> --json`                                                                                            | the changes not released: by default on any channel that is not ephemeral, with `--channel` on that channel, with `--line` by a release of that line among the changes that reach it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `versions [--write] [--plan LINE=VERSION]...`                                                                                                 | every version file a line declares against the changelog's latest release of that line, and the `Cargo.lock` entries of the packages a Cargo manifest's version governs; `--write` writes the release's version into each that disagrees, its formatting kept (a YAML file is reported, not written), and `--plan` shows what `--write` would write were VERSION the line's latest release                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `version <COMPONENT> --channel --json --force`                                                                                                | the version a build presents; degrades without git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `coverage [--base <REF>] --json`                                                                                                              | every commit since each line's last sealed release no change accounts for, or with `--base` every such commit of `REF..HEAD`; fails under the error policy; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `map [--check]`                                                                                                                               | regenerate the per-version files under `changelog/versions/` (moving any still under `.config/generated/releases/`, which is read for one more minor version) and the configured markdown changelog; `--check` writes nothing; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `files [PATH \| NS.NAME]... [--check] [--diff] [--force] [--prune]`                                                                           | write the owned files in effect (configuration files, `.editorconfig`) that are missing, not committed, or adopted and not current: JSON(C) and TOML edited in place, others rendered and then formatted by the format action that formats them; a file that exists, differs and is not adopted is left alone (`RELMAP-FILE004`); `--check` writes nothing and exits 1 when one is missing or not current; `--diff` prints what would change as a unified diff and, like `--check`, writes nothing and exits 1 when a file differs; `--force` writes over such a file and over one git shows modified and unstaged; `--prune` removes a per-unit file whose unit is gone where git tracks it unmodified                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `files adopt <PATH> [--write FILE]` / `files explain <PATH>`                                                                                  | the `adopt` line and `configure` block that make the map render an existing file as it is (added to a map document with `--write`); where an owned file comes from: each layer's operations, the placeholders' values, the action it configures, how it stands                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `decide --branch <BRANCH> [--remote] [--assume-covered] [--as-if-merged REF] [--explain] [--green COMMIT] --json`                             | for each line and channel the branch may publish on: release, published, none, or error; reads git and the remote's tags                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `publish [--branch] [--remote] [--allow-skip] [--with] [--dry-run] [--json]`                                                                  | publish what the branch releases as the release workflow does for source tags, in a session: refuses a working tree that differs from HEAD (`RELMAP-PUB001`), a shallow checkout or a HEAD that is not the remote branch's tip (`PUB002`) and an error decision (`PUB003`); with releases to make, gates HEAD with `install`, `check` and `test`, each `--with` label passed to both (a map that plans no test passes, as in the workflow; `PUB004`), refuses a release that ships files, which stays the workflow's (`PUB005`), and one whose record keeps a `built` digest its line's fingerprint does not print again at its build commit, run by `relmap built` in that commit's tree (a worktree made for it when it is not HEAD; `PUB007`), then mints each release's annotated tag at its build commit with the message `release-mint` writes and pushes it without force (`PUB006`); a branch that releases nothing exits 0 ungated                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `deploy plan\|probe\|apply`                                                                                                                   | judge, probe and apply deployments: for each artifact delivered to an environment of a deployment target, the published release it should run, what is live, and whether to deploy now; reads git and the remote's tags and runs the map's deploy actions ("Deployments" below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `explain <LINE \| COMPONENT> [VERSION] --branch --channel --json`                                                                             | what is behind each decision, or behind one version file                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `check [PATH]...`                                                                                                                             | type-check, lint, check the formatting and the generated files of the paths (default: everything under the current directory); with no `--only` or `--kind`, or with `--only files`, the `files` task first checks the owned files in effect under the paths (`RELMAP-FILE001` not current, `FILE002` missing, `FILE004` not adopted, `FILE011` a tracked file the generated `.gitignore` would hide, `FILE023` a tracked file an `lfs` rule sends through git-lfs held as a plain blob); where the map declares a `commits` block (and with no `--only`, or `--kind lint`), the `commits` task checks each commit since the base, and who made it, against the map (`RELMAP-COMMIT001`…`009`; `no-base` without a base); in a git work tree (and with no `--only`, or `--kind lint`), the `committed-tests` task refuses the test code the change being checked adds to tracked files (`RELMAP-POL001`; the map's `committed-tests` policy and its `tests allow` lines decide, see the authoring reference on committed tests) and the tracked files git's own ignore rules ignore (`RELMAP-POL003`), and ends the run with its summary notes; where the map declares a `scan` block (and with no `--only`, or `--kind lint`), the `scan` task reads every tracked file's lines (each pattern in its scope) and path and the commits of the window for the patterns in effect (`RELMAP-POL004`, the disables, acceptances and markers said as `POL005`, one line for each target and reason, a stale acceptance `POL006`; a window it cannot read withholds the verdict, exit 3; see the authoring reference on pattern scans); where the map declares a `comments` block (and with no `--only`, or `--kind lint`), the `comments` task reads the comment blocks of the mapped files under the paths against the limits of their kinds (`RELMAP-POL008`, each disable said as `POL009`; see the authoring reference on comment limits); `--strict-tests` also reports, as warnings that leave the exit unchanged, the committed test code the policy leaves alone because it was there before; writes nothing tracked; the run flags below |
| `fix [PATH]... [--widen]`                                                                                                                     | the owned files relmap may write under the paths written first (with no `--only` or `--kind`), then `check` over the paths, then the writing forms of the generators, linters and formatters whose check found something to fix, each planned over the tree as the ones before it left it (and over what they wrote, a fixer whose check found nothing), then `check` again over what their writes can have changed, planned over the tree as they left it: that second check is the verdict (`reference/run_verdicts.md`, Fixing)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `test [PATH]...`                                                                                                                              | the test actions of the paths, and those attached to the units the paths are part of; work tests are never among them                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `test --work <DIR \| REF>...`                                                                                                                 | the work tests of the work-test directories named: each argument an absolute path to a directory whose paths mirror the repository, or a work reference the map's resolver turns into such directories; each work test placed where its action's tool runs it, the work cases among their files run by the suites that take them, and nothing else; a `work-dir` record per directory, a `work` record per work file and a `case` record per work case (authoring `reference/work_tests.md`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `install [PATH]...`                                                                                                                           | the `install` actions of the paths, each only where its probe says it is needed; tools are not installed here, every verb provisions the tools it uses                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `run <NS.NAME> [-- ARGS]`                                                                                                                     | one declared action, whatever its kind, the arguments appended; a tool's name stands for its one `run` action (a tool several `run` actions run is `RELMAP-REQ007`, naming them), whose output is shown as it comes (on stderr under `--json`) and which reads the caller's input where that is piped or redirected (a terminal is an interactive action's alone; others read end of input)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `plan <VERB> [PATH]... [--batch N] [--widen] [--explain] [--work …] [-- ARGS]`                                                                | the tasks `check`, `fix`, `test`, `install` or `run` would run over the paths (for `run`, the action's name, and after `--` the arguments `run` appends to its command line, shown in its command), and why; the actions it would skip, and why; how many files in scope no action selects; the owned files git does not keep that the run would write before it plans, each a `files` task of form `write`, phase 0, with the lines its write removes and adds (`writes=N` on the closing line); with `test --work <DIR \| REF>...`, the work tests each task places; runs no action                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `env [--root DIR]... [--roots PATTERN]... [--resolve] [--json]`                                                                               | what a repository offers whoever works in it, read without running anything: which repository each root is a checkout of, its map's fingerprint and its lock's digest, what `check`, `fix`, `test` and `install` plan, the actions run by name or behind a label, the labels, the tools in use and the repositories the map needs; `--resolve` adds what `tools doctor` says of each tool; `--json` writes the `relmap-env/1` stream (Environment, below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `tools list / install [NS.TOOL]... / doctor [NS.TOOL]... / versions NS.TOOL / outdated`                                                       | the tools the map declares: pins and what the local lock records (with sizes), installing the named tools or every tool in use: what a whole-repository `check`, `fix`, `test` or `install` would run, and what the map declares `outside-runs` (a tool only a `run` action or an action that selects nothing here uses is installed when named or first used; `--offline`, `--frozen`, `--refresh` resolves `latest`, aliases and ranges again), whether each of the named tools or of every tool in use can be had and why not (installing nothing), the versions a tool lists (`--pre`), and the lock against the newest version each pin allows (exit 1 when one is behind; with `require-asset`, a version counts only once its download exists); `--json` on `list`, `install` and `doctor` writes the `relmap-tools/1` stream; `reference/tools_and_store.md`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `tools path [NS.TOOL\|EXE]... / exec [--plain] EXE [--] ARGS... / shims --out DIR [--root DIR]...`                                            | the resolved tools outside a run: where each executable of the named tools, or of every tool in use (as `tools install` takes them), is (resolving as a run does; `--no-install`), or, with `--library FILE\|-`, each `NS.TOOL@RANGE` a carried library a program passes declares, served from the store from any directory, all or nothing (exit 0, 2 or 3); the executable the nearest root's map resolves for a name, run in place of relmap with the environment a task of its tool gets (`--plain`: `PATH` only), relmap's own failures exit 3; a directory of shims, one per executable name the roots' tools provide, that run `tools exec --shim NAME` and fall through to the next executable on `PATH` where no map provides the name; `reference/tools_and_store.md`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `store path / ls / gc / verify`                                                                                                               | the shared tool store; `gc --older-than DAYS --keep-built N --max-size SIZE [--dry-run]` removes entries and tool caches (`cache … scope=checkout\|repository\|user`) not used for DAYS (default 30), the caches of checkouts and repositories that are gone and the slots past a pool's size, all but the newest N entries built from a repository's own files (default 3), then the least recently used above the size, never an entry the local lock of the repository it runs in records and never a cache a running task holds (`busy cache …`); `verify` hashes every installed executable again and exits 1 on one that changed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `sources place [LOCK]... [--store DIR] [--offline] [--frozen] [--repair] [--json]`                                                            | place the trees each `kdlith.lock` pins in kdlith's store, fetched from git at each `rev` and renamed into place only when the tree's canonical digest is its pin: a mismatch is `RELMAP-SRC002`, exit 1, and places nothing; a target already in the store that is not its pin is `RELMAP-SRC007`, exit 1, left as it is unless `--repair`; a fetch that cannot be had is exit 3. Writes nothing but the store, never the lock; reads git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `sources verify [LOCK]... [--store DIR] [--frozen] [--json]`                                                                                  | re-digest each tree kdlith's store holds for a `kdlith.lock` against its pin; reads only, exit 1 when a tree is absent or not what its pin names (`RELMAP-SRC007`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `sources path [--store DIR]`                                                                                                                  | print the directory kdlith's store is read from (`map.local/kdlith-store`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `hook run <HOOK> [--checks \| --no-checks] / hook install [--print] [--checks \| --no-checks]`                                                | the five git hooks; `reference/hooks_and_locks.md`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `commit check [--message FILE] [--author ID] [--committer ID] [--json] / commit policy [--json]`                                              | judge a message and the identities a commit would be made as, before anything is staged, as the hooks would; state the commit policy in effect; below                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `export --out <DIR> [--target] ...`                                                                                                           | changelog data for pipelines, and the map's graph and desired-state (delivery) documents; `reference/exports.md`; reads no git                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `lock --check / lock regenerate / lock suggest`                                                                                               | the changelog period locks; `reference/hooks_and_locks.md`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `map suggest [--check]`                                                                                                                       | draft the map's `area` lines, fixture areas, library imports and opt-in enables from one walk of the whole repository (a whole `repo` document where there is no map yet); `--check` writes nothing and fails when a classified file or a marker lies outside every area                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `library check <DIR>`                                                                                                                         | compare the built-in schema and profile library with a source directory; any difference fails                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |

`list` subcommands: `parts`, `components`, `profiles`, `selectors`,
`edges`, `areas`, `units`, `actions`, `tools`, `targets <PATH>...`,
`changelog`, `releases`, `refs` (the last reads git).

Every verb that reads the map reads the files of its areas and nothing
else, and fails with `RELMAP-AREA001` on a map that declares none.
Only `vet map` reports a file no class claims; the others read past
it. `vet map` also evaluates the map's dependency rules and its
`check cycles` and `check undeclared-import` (the `RELMAP-RULE*` codes) and checks the run
declarations (the `RELMAP-RUN*` codes), tool choice over the whole tree
among them; `vet map --probe`
then runs each action's claim probe, which asks the tool what it would
touch, and warns where that differs from what the declared claims keep
(`RELMAP-RUN044`). When `map.local/` holds documents, each such verb says so on
stderr (`relmap: note: map.local/ applies: map.local/local.kdl`) and
every JSON document carries their paths as `map_local`, which is
`null` otherwise (`[]` in the summary and `plan` records of the run
verbs, whose list is always a list).

A verb's `--json` document is written in the encoding of the
pretty-printed exports (`reference/exports.md`): object keys sorted by
their UTF-8 bytes at every level, two-space indentation, integers
only, and one LF at the end. A reader must not depend on key order
beyond that. The run verbs' records keep their own form.

## Several roots

`install`, `check`, `test`, `coverage`, `tools install`, `tools
doctor`, `tools list`, `vet map`, `vet changelog`, `refs check` and
`list repositories` take `--root DIR` more than once, `--roots
PATTERN` (an absolute path with one `*`, matched within one path
segment; repeatable) and `--max-roots N`. Named one root, by any of
them, each is the verb described here. Named two or more, it runs
once per root, each in a process of its own, takes no positional path,
writes each root's output under a `root <DIR>` line on stderr and a
closing `roots total=… clean=… findings=… withheld=… unopened=…` line,
and under `--json` adds `"root"` to every record and ends with a
`{"type":"roots",…}` record. `reference/invocation.md`, Several roots,
has the patterns, the output and the exit rule. `fix`, `run`, `hook`
and `store` refuse several roots.

## Environment

`relmap env` says what a repository offers whoever works in it (an
agent's session, an editor, a setup script), in one call that reads
the map and the files git keeps and runs nothing: no task, no source of
a secret, no tool's version probe, no git command and no network. The
lock is read, never written. It takes the roots as `--root DIR`
(repeatable) and `--roots PATTERN` (as under Several roots), or the
nearest directory at or above the current one that holds `map/`, and
reads them side by side in one process. `--resolve` also resolves each
tool in use as `tools doctor` does, the tools of the libraries a
program carries included: it probes versions and installs nothing.
Without `--resolve`, no carried program is run, so a carried library's
tools are not among those in use.

Under `--json` the stream opens with a header,

    {"type":"header","schema":"relmap-env/1","query":"env","relmap":"0.17.0","resolve":false,"platform":"linux-x64-gnu","store":"/home/me/.cache/relmap/store/v1"}

then one record per root, in root order:

| Field          | Type            | Meaning                                                                                                                                                                                                                             |
| -------------- | --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`         | `"env"`         |                                                                                                                                                                                                                                     |
| `root`         | string          | the root                                                                                                                                                                                                                            |
| `repository`   | string or null  | the git common directory of the checkout the root lies in: the same for every work tree of one repository; null outside git                                                                                                         |
| `origin`       | string or null  | the URL of its `origin` remote, as its git config writes it but with any user name or token taken out of it                                                                                                                         |
| `relmap`       | string          | the version of relmap that read it                                                                                                                                                                                                  |
| `state`        | string          | `ok`, or `map-invalid` when the map does not read (its findings go to stderr; every member below is then null or empty, but `lock`)                                                                                                 |
| `map`          | object or null  | `{"fingerprint","documents","map_local"}`: `blake3:HEX` over the path and bytes of every document under `map/` and of the `map.local/` documents that applied, how many there are, and those local documents                        |
| `lock`         | object          | `{"path","digest"}`: `map.local/tools.lock.kdl` and `blake3:HEX` of its bytes, null when there is none                                                                                                                              |
| `verbs`        | array           | `{"verb","tasks","plans"}` for `check`, `fix`, `test` and `install` as typed with no label: how many actions each runs of its own accord over the whole repository (a suite's action counts once), and whether that is any          |
| `actions`      | array           | the entry actions (below)                                                                                                                                                                                                           |
| `labels`       | array of string | the labels of the actions in effect: what `--with` may name                                                                                                                                                                         |
| `tools`        | object or null  | `{"resolved","in_use","counts","records"}`: whether `--resolve` resolved them, how many tools are in use, how many are in each state, and the `relmap-tools/1` record of each tool whose state is neither `ok` nor `recorded`       |
| `repositories` | array           | `{"name","origin","checkout","reason","optional","state","at","repository","remote"}` per repository the map declares: `state` `present`, `other` (a checkout of another origin), `absent`, or `unchecked` (no `checkout` declared) |

An **entry action** is one a person or an agent asks for by name: an
action in effect that the map declares itself, or a library's that it
`enables` by name, and that no verb runs of its own accord or that
waits for a label. Each is
`{"name","kind","about","labels","verbs","options","network","interactive","secrets"}`:
`verbs` are the verbs that run it once `--with` names one of its
labels (an action with none is run by name, with `relmap run` or
`relmap deploy`), `options` are `{"name","about","value","fixed"}`,
`network` says whether it or any of its forms needs the network, and
`secrets` are `{"name","optional"}`: the names of the secrets it
receives, never where a value comes from or a value.

Without `--resolve`, a tool's state is `recorded` when the lock holds
it and `unrecorded` when it does not; with it, the states are those of
`tools doctor`. Within `relmap-env/1`, as within `relmap-tools/1`,
fields are only added and no field's type or meaning changes. Without
`--json`, `env` prints a summary per root:

    $ relmap env
    root /home/me/demo
    repository /home/me/demo/.git origin https://github.com/example/demo
    relmap 0.17.0 map blake3:4c1e… lock blake3:9f0a…
    verbs check (12 tasks), fix (5 tasks), test (2 tasks), install (nothing)
    action demo.deploy run with remote network secrets DEMO_API_TOKEN: Deploys the site
    labels remote
    tools 9 in use: 9 recorded
    repository support-go present

The `origin` of each repository the map declares is shown the same way,
without a user name or token. It exits 0, 2 when no root is found or a
named root does not exist or holds no `map/`, and 3 when a root's map
does not read (that root's record says `map-invalid`; the others are read all
the same).

## Shapes

Each shape below is the observed output on a repository with a Rust
workspace, a pnpm workspace and a Go module.

    $ relmap vet map
    ok: vet map documents=7 files=122 components=15 parts=17 edges=21
    $ relmap vet changelog
    ok: vet changelog documents=35

A finding replaces `ok:` with `failed:` and exits 1.

    $ relmap list parts
    part pkg/go/internal/wire components [. tools/syncd]
    $ relmap list components
    component apps/console kinds [node-package]
    $ relmap list profiles
    profile rust on [import marker Cargo.toml]
    $ relmap list selectors
    selector glob pkg/rs/* components [pkg/rs/ledger pkg/rs/report]
    $ relmap list edges
    edge apps/console pkg/es/client kind build from [manifest:node-package]
    $ relmap list areas
    area pkg role - files 6
    area examples role fixture files 2
    $ relmap list units
    unit pkg/rs/ledger kinds [rust-crate] id tern-ledger workspaces [node-workspace:. rust-workspace:.] tags [library rust]
    $ relmap list actions
    action rust.rustfmt kind format state on tool rust.cargo on files forms [check fix] except [vendor/**] timeout 5m configured [repo] labels [] options []
    $ relmap list tools
    tool rust.cargo provide [host] prune [target] configured [] hints 1
    $ relmap list repositories
    repository kdlith origin https://github.com/ludvigalden/kdlith checkout - state unchecked
    repository support-go origin https://github.com/example/support-go checkout ../support-go state present at /home/me/support-go
    $ relmap list secrets
    secret DEMO_API_TOKEN from [env security.op] actions [demo.deploy demo.smoke?]
    $ relmap list suites
    suite demo.scenarios action demo.scenarios discover static:files select case protocol - roots [tests/scenarios] requires [demo.stack] tags [sign-in] labels [] excludes 0 whole deny
    $ relmap list providers
    provider demo.stack kind environment needs [] platforms [] checks [clean] claims [memory:2GiB lock:stack-ports:host] states [values:same clock:solo] inputs [infra/stack/**]
    $ relmap list cases demo.scenarios
    case demo.scenarios::account/sign-in.yaml at tests/scenarios/account/sign-in.yaml source static exercises [services/access] uses [tests/worlds/**] tags [sign-in]
    $ relmap list targets pkg/rs/ledger
    target pkg/rs/ledger files 7 dirs [pkg/rs/ledger pkg/rs/ledger/src pkg/rs/ledger/src/v2] units [. pkg/rs/ledger] workspaces [node-workspace:. rust-workspace:.] inputs []
    $ relmap list changelog
    document changes 2026/09/28 report-pdf-export changelog/changes/2026/09/28/report-pdf-export.kdl
    $ relmap list releases
    line tern releases [0.4.0-rc.2 0.4.0-pre.ledger-v2.1 0.4.0-rc.1 0.3.0]
    $ relmap list refs
    ref changelog/changes/2026/10/13/ledger-internal-cache.kdl commit dc9081… -> c2c1cf7… via replace:rc1-amend

`list targets` resolves each path as a request for it would be: a
file selects itself, a directory every file at or below it, and the
files select the directories holding them, the nearest unit of each
kind at or above them, their workspaces, and the inputs they are part
of. A path that does not exist, that leaves the repository, or that
holds no file of an area is a usage error (exit 2).

`list actions` shows each action as it stands once every `configure`
is laid over it: `state` is `on`, `disabled` (the map disables it) or
`opt-in` (declared `default=off` and not enabled), and `configured`
lists the layer of each configure applied, lowest first; `labels` the
labels that hold it back until asked for, `options` the options of the
request it takes (`NAME=VALUE` one that carries a value) and those it
fixes for its own tasks (`NAME=` the fixed value), and `scoped`
closes the line of one that runs only on a request naming its paths. A file in an
area declared `role=fixture` ends its `classify` line with `role
fixture`; one in an area that the walk left out (ignored, excluded,
pruned, a symbolic link) is `absent`.

`list repositories [--json]` prints every `repository` the map declares
(`reference/map_tree.md` of the authoring profile), by name, with what
is at its `checkout` path on this machine. `state` is:

| State       | When                                                                                                                         |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `present`   | the path is the root of a git work tree whose `origin` remote names the same host and path as the declared origin            |
| `other`     | it is the root of a git work tree with another `origin`, or none; the line ends `remote URL`, or `remote -`                  |
| `absent`    | nothing is there, or no git work tree has its root there                                                                     |
| `unchecked` | the declaration has no `checkout`: the repository must only be reachable, and relmap never fetches, so it does not test that |

Two remotes are compared without the scheme, a user (`git@`), a port,
a trailing `/` or `.git`, and letter case, so an SSH and an HTTPS
remote of one repository agree. The path is followed through symbolic
links, and `at` says where it lands. A line of an optional declaration
ends with `optional`. The verb exits 1 when a declaration that is not
optional is `absent` or `other`, and 0 otherwise; it reads the origin
of a work tree with git, and needs none where nothing lies at a path.
With `--json` it writes one document:

```json
{
  "map_local": null,
  "query": "list repositories",
  "repositories": [
    {
      "at": "/home/me/support-go",
      "checkout": "../support-go",
      "name": "support-go",
      "optional": false,
      "origin": "https://github.com/example/support-go",
      "reason": "go.mod replaces the module with this path",
      "remote": "git@github.com:example/support-go.git",
      "state": "present"
    }
  ],
  "schema": 1
}
```

Every member is always there: `checkout` is `null` for a declaration
without one, `at` unless a work tree was found, and `remote` (the URL
of the work tree's `origin`) unless it has one.

`list secrets [--json]` prints every secret name the map binds
(`secret NAME { from … }`) or an action receives, sorted, with the
sources it is looked for in, in order (`env`, a declared source such as
`security.op`, `dotenv`, `helper`; a name no binding names is looked
for in the environment alone), and the actions that receive it: `?`
marks one that receives it as optional, `!` one the map disables. A
name with `*` is a pattern, taken from the environment alone, and its
line ends `pattern`. The verb reads the map's documents and nothing
else: it runs no source, reads no value, classifies no file and needs
no git, so it reads a `map/` copied out of its repository as well. With
`--json` it writes one document whose sources carry their arguments as
the binding writes them, which is where a tool that copies values into
another store (a CI system's secrets) finds each name's reference:

```json
{
  "map_local": null,
  "query": "list secrets",
  "schema": 1,
  "secrets": [
    {
      "actions": [
        { "enabled": true, "name": "demo.deploy", "optional": false }
      ],
      "from": [
        { "kind": "env" },
        {
          "args": { "ref": "op://Demo/Deploy/credential" },
          "kind": "source",
          "source": "security.op"
        }
      ],
      "name": "DEMO_API_TOKEN",
      "pattern": false
    }
  ]
}
```

A source is `{"kind":"env"}`, `{"kind":"dotenv","path"}`,
`{"kind":"helper","argv"}` or `{"kind":"source","source","args"}`. The
references are what the map already commits; no value is ever printed.

`list suites` and `list providers` show the test layer as declared:
a suite's `discover` is `none`, `engine`, `static:<enumerator>` or
`hybrid:<enumerator>`, its `select` the unit with `:<max>` where one is
set, and `excludes` the number of standing exclusions; a provider's
`checks` are those of `probe`, `precondition` and `clean` it declares.
Neither runs anything.

`list cases [NS.SUITE]…` prints every case relmap knows without running
anything, sorted by suite and id: the cases a suite's static enumerator
finds in the walked tree, or the listing of its engine where one is
cached for the inputs as they are, each with where it is defined and
the relations discovery and the map give it; `binds [...]` follows
`uses` where a case is bound to something. `source` is `static`,
`cache` for an engine's cached listing (the line then also says the
case's `group`, `covers`, `requires` and `state`), or `coarse` for a
suite whose engine would say more than the enumerator does; a suite
only its engine can list, and has not, prints `suite NS.SUITE
not-discovered`. A case discovery could not decide ends with
`unresolved <why>`. A problem of a discovery is written to stderr with
its code and the verb exits 1; a name no suite has is a usage error
(`RELMAP-REQ008`, exit 2). The same tree lists the same cases whatever
order its entries were made in.

`list refs` and `refs check` follow every commit ref through the
rewrite records (`via direct`, `via replace:<slug>`, `via
fallback:<slug>`), then resolve it in the repository's history;
`refs check` ends with `refs check total=27 resolved=27 unresolved=0
unused=0 misfiled=0`. The section "Change records of a branch" below
covers what `refs check` reports and the verbs that correct it.

    $ relmap classify pkg/rs/ledger/src/cache.rs apps/console scratch/notes.rs
    file pkg/rs/ledger/src/cache.rs class rust-source part pkg/rs/ledger/src/cache.rs components [pkg/rs/ledger] workspaces [] inputs [] units [go-module:. rust-crate:pkg/rs/ledger] tags [code rust source]
    file apps/console absent
    file scratch/notes.rs outside every area
    $ relmap identity pkg/rs/ledger
    unit pkg/rs/ledger id tern-ledger inferred claims [rust:rust-crate=tern-ledger] binaries [tern-ledger] inferred
    $ relmap reach pkg/rs/ledger/src/cache.rs
    reach tools/tern impact public line tern path [pkg/rs/ledger build tools/tern]
    stopped pkg/es/runtime runtime to tools/tern
    $ relmap fingerprint pkg/rs/ledger
    fingerprint pkg/rs/ledger blake3:2b258fb399881a71cdb99349246aed489aa11cd1938c20a89202f9959f9fdc0e
    $ relmap config
    layers [repo core]
    set /categories/breaking/label "Breaking" from core
    $ relmap latest
    latest tern rc 0.4.0-rc.2 at -
    latest tern boundary 0.4.0-rc.1 at c0ffee…0020
    $ relmap pending
    change api-contract-pagination
    pending 5 changes
    $ relmap versions
    line tern 0.4.0-rc.2
    manifest Cargo.toml 0.4.0-rc.2 agrees

A change is released on a channel when a release record of its line
on that channel includes it and does not defer it; a record also
carries what the record it is built on (`base`) or promotes carries.
Released with no channel named means released on some channel of the
line that is not ephemeral, so a change only a preview includes is
still pending. `latest`, `pending`, `version`, `decide` and `export`
all answer by this rule.

A manifest that disagrees is a `version-drift` error (exit 1), and a
`Cargo.lock` entry that disagrees with its manifest a
`lock-version-drift` error; `relmap versions --write` writes the
changelog's version into each (`wrote PATH OLD -> NEW`, then
`versions written=N`) and leaves a file that agrees as it is.
`core.versions`, a check of `$relmap/profiles/core/tools.kdl`, runs
`relmap versions` in every `relmap check`, and its fix is `--write`. With
`--json`, `fingerprint` also lists the changes the hash covers, and
each `latest` row of a sealed release gives the seal's commit as
`sealed_at`.

`affected` writes one JSON document whose top-level keys are `schema`,
`query`, the change (`change`, or `hypothetical` naming the command
line), `impact`, `category`, `seed`, `units` (each with `unit`,
`outcome` — `release-required`, `rebuild-only` or `stale` —
`effective_impact`, `line`, `bump`, `version_file` and an `explain`
path), `stopped`, `unaffected`, `lines` (each line's verdict and its
`next` version per channel), `release` (the components to release and
the artifacts' `publish_order`), `rebuild_only` and `artifacts_stale`.

    $ relmap coverage
    boundary tern 0.4.0-rc.1 sealed-at 2194c8…
    commit e12b43a… lines [api] uncovered
    uncovered e12b43a… 2026-10-21 lines [api] units [@repo apps/console]
    coverage verdict=fail policy=error in-scope=10 uncovered=1 touches-warnings=0

`coverage` exits 1 while any in-scope commit is uncovered under the
error policy; the `verdict=` line names the policy in effect. Commits
accounted for print `referenced by [<slugs>]` or `exempt <name>`; one
exempted by hash prints `exempt exempt-commit`, its reason said on
stderr and, under `--json`, as its `reason`. Each
uncovered commit is followed by a `suggest` line naming the date
directory a record of it belongs in, the paths it may touch, and the
`relmap changes draft` command that drafts the record.

## Sources kdlith reads

`kdlith vet` resolves a `use` of a schema through the `kdlith.lock`
beside the schema's root, and reads the tree it names from a store;
kdlith never fetches. `relmap sources place` is the step that does: for
each `source` of a lock it writes the tree at the origin's `git=`,
`rev=` and `path=` into the store, at the place kdlith's store contract
gives it, and the vet then says `via=store`.

    $ relmap sources place
    placed webprobe sha256/ad6416cc… digest=sha256:ad6416cc… from https://github.com/example/webprobe@0f3c… path schema (host/kdlith.lock)
    $ kdlith vet schema --store map.local/kdlith-store host/schema.kdl
    use webprobe: schema webprobe version 2 at $webprobe/webprobe.kdl via=store digest=sha256:ad6416cc…

`LOCK` is a `kdlith.lock`, read from the current directory; with none
named the verbs take every tracked `kdlith.lock` below it. The store is
`map.local/kdlith-store` below the root (`--root`, else the nearest
directory at or above the current one that holds `map/`; the map is not
read), or the directory `--store` names. `map.local/` is git-ignored,
and reading the map leaves the store out: its `.kdl` files are schemas.

A pinned source (`pinned "sha256:HEX"`) goes to `sha256/HEX`, an
unpinned one to `origin/KEY`, where KEY is the SHA-256 of
`git=…`, `path=…` (when not empty) and `rev=…` (when written), each
followed by a newline; a lock with an unpinned source also gets every
pinned one at its `origin/KEY`, where `kdlith sources lock` reads it.
That copy is made from the verified `sha256/HEX` tree, never fetched
again, so a `rev=` that has moved cannot make it differ from the pin; an
existing copy is digested and left when it is the pin, else replaced as
below. Two sources of one lock may not share a name (`RELMAP-SRC001`,
as kdlith's `KDLITH-LOC005`). A `rev=` that git could read as more than
one name (it starts with `-`, holds `:`, `+`, `^`, `~`, `?`, `*`, `[`,
`\`, `..`, `@{`, white space or a control character, or ends in `/` or
`.lock`) and a `git=` that starts with `-` are `RELMAP-SRC001` too,
refused before any git call, and git runs with `protocol.ext.allow=never`.
The tree is the subtree at `rev:path` taken as the raw blobs `git
ls-tree` and `git cat-file` give, with no checkout, end-of-line
conversion, `.gitattributes` filter or `export-ignore`: every file,
dotfiles included, and nothing else. It is written into a hidden
sibling (`sha256/.tmp-…`), digested, and renamed to its place only when
its digest is the pin. A source that is not pinned prints the digest to
pin, which `kdlith sources lock` writes into the lock; relmap never
writes the lock.

A tree that is not what the lock pins is a refusal, never a warning:

| Condition                                                                                                                                     | Code            | Exit | What is left                                                                        |
| --------------------------------------------------------------------------------------------------------------------------------------------- | --------------- | ---- | ----------------------------------------------------------------------------------- |
| the lock does not read, has an empty `rev=` or a name twice, or `git=` or `rev=` that git could read as an option or an expression            | `RELMAP-SRC001` | 1    | nothing fetched                                                                     |
| the origin's tree digests to something other than the pin                                                                                     | `RELMAP-SRC002` | 1    | the fetched tree is removed; an existing target is untouched                        |
| the tree has no digest: a link or special file, a path that is not UTF-8 or holds a newline or `\`, a component that is `.git`, `..` or empty | `RELMAP-SRC003` | 1    | the fetched tree is removed                                                         |
| git is missing, a fetch or a write failed                                                                                                     | `RELMAP-SRC004` | 3    | what an earlier target of the source placed stays; the failed one is its own record |
| `--offline`, and neither the store nor the fetch cache can place it                                                                           | `RELMAP-SRC005` | 3    | nothing placed, nothing fetched                                                     |
| `--frozen`, and the entry is not pinned                                                                                                       | `RELMAP-SRC006` | 3    | before anything is fetched or made                                                  |
| a tree in the store at the pin's target (or `verify`) that digests otherwise, or not at all                                                   | `RELMAP-SRC007` | 1    | left as it is: `verify` writes nothing, `place` only with `--repair`                |
| the commit holds no directory at `path`                                                                                                       | `RELMAP-SRC008` | 1    | the fetched tree is removed                                                         |

An absent target is `absent` in `verify`'s output and a failure of its
exit code, with no error line: it is the state before `place`. `place`
re-digests a pinned target that exists: one that digests to the pin is
left (`present`, nothing is fetched), and one that does not (it was
edited after it was placed) is `RELMAP-SRC007`, exit 1, and left as it
is. `place --repair` replaces it with a freshly fetched tree that was
checked against the pin, by renaming the old one aside, the new one in
and removing the old, and says so on stderr (`replaced`); a reading
between the two renames sees no tree and is run again. The action
`kdl.kdlith-sources` does not pass `--repair`: an install over a
tampered store fails, and `relmap sources place --repair` is the fix.
Placing is serialized by `<store>/.lock`.

A source with two targets (a pinned one that also gets its
`origin/KEY`) reports each as its own record. When the copy fails after
`sha256/HEX` was placed, `sha256/HEX` is `placed` or `present`, the copy
is `refused` with its own `target`, and the exit is that failure's.

An existing `origin/KEY` of an unpinned source whose `rev=` is a commit
is not fetched again, and not compared with anything: `place` and
`verify` report it `present` or `unpinned` and print the digest the
store holds now, read unchecked, which is the digest to pin only if the
tree is the one that was placed. Of every path component, `.git` is
refused as a safety rule of relmap's, not a rule of the digest.

`--offline` fetches nothing, for any URL: a tree is placed from what an
earlier run left in the fetch cache (below), else exit 3. `--frozen`
places only what the lock pins: an unpinned source is `RELMAP-SRC006`
before anything is fetched for it, and a pinned one is placed as usual,
since the pin decides its content even when `rev=` is a branch name.
A `rev=` that is a 40-digit commit is fetched once; a branch or tag
name, or no `rev=`, is fetched again by each `place` of a tree that is
not pinned, and a pinned tree is not fetched again once it is present.

`--json` writes one record per placement, in this order:
`{"source","lock","origin":{"git","path","rev"},"commit","pinned",
"target","status","digest","code"}`, `status` being `placed`,
`present`, `replaced` or `refused` (then `code` is the `RELMAP-SRC` code
and `commit` is null). `verify --json` writes
`{"source","lock","target","pinned","status","digest"}`, `status` being
`verified`, `unpinned`, `absent` or `mismatch`, as kdlith's
`sources verify` writes it. Exit 0 when every target is in place and
verified, 1 when a tree is not what the lock pins, 2 for a usage error
(a `LOCK` that is not a file, no root and no `--store`) and 3 when the
result cannot be vouched for.

A map declares the step as the action `kdl.kdlith-sources`
(`reference/run_libraries.md` of the authoring profile): `relmap
install` places the trees, `relmap check` withholds an action that
`needs` it until they are placed. Nothing is collected: the store and
the fetch cache grow until they are removed by hand (`relmap store gc`
leaves both alone).

## Change records of a branch

A change record is dated by the commits it names, as they are written:
its directory is the UTC calendar day of the newest committer
timestamp among them. A named commit the repository no longer holds
takes the `committed` timestamp its rewrite record stores, and a
rewrite never re-dates a record
(`declarations/reference/change_records.md` in the authoring profile).
Three checks hold the rule:

| Code             | Raised by                         | When                                                                              |
| ---------------- | --------------------------------- | --------------------------------------------------------------------------------- |
| `RELMAP-PATH003` | `vet changelog`                   | a change or rewrite document is not at `<family>/YYYY/MM/DD/<slug>.kdl`           |
| `RELMAP-PATH004` | `vet changelog`                   | the three directories of a change, release or rewrite record name no calendar day |
| `RELMAP-PATH005` | `refs check`, the pre-commit hook | a change record's directory is not its date                                       |

`vet changelog` reads no commit dates, so it cannot say whether a real day is
the record's own; `refs check` can, and prints one line per misfiled
record with the directory it belongs in. A record naming a commit that
cannot be dated (it does not resolve, and no rewrite record stores its
timestamp) is not judged: its unresolved ref is the one finding.

    $ relmap refs check
    head 9b61d18…
    misfiled changelog/changes/2026/11/17/skip-rows.kdl belongs in changelog/changes/2026/11/18 (newest commit 402eff9… committed 2026-11-18T16:47:23Z)
    refs check total=50 resolved=50 unresolved=0 unused=0 misfiled=1

With `--json` the document carries the same records as `misfiled`,
each with `file`, `belongs`, `newest` and `committed`.

`relmap coverage --base REF` judges only the commits of `REF..HEAD`:
the floors of the walk are the merge bases of `HEAD` and `REF` (`git
merge-base --all`), so a branch that merged its base after diverging,
or whose base has moved ahead of it, answers for its own commits and
no others. The text says `base <REF> at <commit>...` after `head`, the
JSON `"base": {"ref": …, "commits": […]}`. A `REF` that names no
commit, or shares no history with `HEAD`, is `RELMAP-COV010` (exit 1).
Without `--base` nothing changes: the unqualified answer is the one
releases are decided on, and `decide --assume-covered` keeps its own,
stricter rule.

`relmap changes draft --base REF` proposes the records of a branch:
one per distinct set of units its uncovered commits change, since
commits that change the same units are most often one change to a
reader. Each draft names its commits oldest first, the units as
`touches` (never a path the map does not claim), and is filed by its
newest commit. Its `summary` is empty, with each commit's subject as a
comment above it, and `category` and `impact` are left to the
configuration's defaults; an empty summary does not vet, so a draft
cannot pass `vet changelog`, or the pre-commit hook, unedited, and no
other verb reads the changelog until it is written. The slug is
`draft-<last path segment of the first unit>-<first eight digits of
the oldest commit>`, to be renamed together with the file. Without
`--write` each draft is printed under a `draft <path>` line; with it
the files are written (`wrote <path>`), laid out by the format
actions that select them, and a path that exists is refused before
anything is written. A commit a record names already is
not drafted again: adding a later commit to a change is an edit of its
record, followed by `changes place`.

    $ relmap changes draft --base origin/main
    head 7c1d0aa…
    base origin/main at 84beb47…
    draft changelog/changes/2026/11/19/draft-notify-4be1f0c2.kdl commits=1 units [services/notify]
    // Drafted by relmap changes draft. Write the summary, and the category
    // and impact where the configuration's defaults do not fit; then rename
    // the slug together with this file.
    change draft-notify-4be1f0c2 {
        // feat(notify): quiet hours
        summary ""
        touches "services/notify"
        commit "4be1f0c2…"
    }
    changes draft base=origin/main uncovered=1 drafts=1 written=0

`relmap changes place` lists the misfiled records as `refs check`
does and exits 1 when there is one. With `--write` it moves each file
(`moved <from> to <to>`), removes a date directory the move emptied,
and re-creates every standing lock whose sources moved, as the hooks
re-create a stale lock; it stages and commits nothing, and exits 0
when every record was moved. A move that would date a change after a
release that includes it is refused (`relmap: <path> is not moved:
…`, exit 1): that release is dated too early, which `RELMAP-REL001`
would say next and no move can mend.

`relmap changes derive` is the migration to records that name no
commit (`declarations/reference/change_records.md`). It lists each
change record whose `commit` lines can go, as `migrate <path>
named=N derived=M adds [<commit> <exemption>, …]`, and each that keeps
them, as `skip <path>: <reason>` with the first reason that holds:

- it names a commit through a rewrite record, which would go unused,
  or one that does not resolve;
- it was not added by a pull request merge (a squash merge, a direct
  commit, or a branch not merged yet);
- it names a commit the merge that added it does not bring in;
- the merge brings in a commit it does not name and coverage does not
  exempt (another record's work, as in a pull request of several
  records).

The commits such a record takes besides those it names must all be
ones coverage exempts: the merge itself (`clean-merge`), `changelog:`
commits and whatever else the configuration's exemptions take. A
record that names no commit already is counted as `hashless`, so a
second run migrates nothing. The closing line is `changes derive
records=N migrate=N skipped=N hashless=N written=N`; `PATH`s restrict
it to the records at or under them. Without `--write` it writes
nothing and exits 0.

With `--write` it requires `relmap map --check` to pass, then drops
the lines (with the lines a `commit` continues onto), lays the files
out with the format actions, re-creates the standing locks and runs
`relmap map`, which rewrites the `commits` lists of the version files.
It compares coverage over the whole history (a referenced commit stays
referenced by the same records, and only an exempt one may become
referenced), the identity of every version file, and `decide --branch
B --remote R --json` (`main` and the repository's own tags by default)
with what they were before. Any difference puts every file back,
names the difference, and exits 1. A record a line's newest release
includes moves that release's `rebuilt_at` to the merge, so `decide`
differs and the run is refused: leave such records out by naming the
others.

    $ relmap changes derive
    migrate changelog/changes/2026/01/01/wren.kdl named=1 derived=3 adds [9b1c2d3e4f50 clean-merge, 4a5b6c7d8e9f changelog]
    skip changelog/changes/2026/01/02/robin.kdl: its pull request brings in commit 7d8e… (feat: finch), which it does not name and coverage does not exempt
    changes derive records=2 migrate=1 skipped=1 hashless=0 written=0

`relmap rewrites add NAME` writes a rewrite record
(`declarations/reference/rewrite_records.md`): `--replace OLD=NEW...`
a `manual` record of replace pairs, `--fallback NEW --changes
PATTERN...` a `fallback` record that lists as replaced every ref of
the named changes that does not resolve today. `OLD` is a full hash;
`NEW` is any revision. Each replaced commit carries the committer
timestamp git reports for it; for one the repository no longer holds
the verb says so and takes it from `--committed HASH=TIMESTAMP`. The
record is filed under the UTC day of its newest replacing commit, and
a name or a path that exists is refused. The `suggest` lines of `refs
check` are these commands, and run as printed; where git can no longer
date a replaced commit, the suggestion carries `--committed
<hash>=YYYY-MM-DDTHH:MM:SSZ` for the author to fill in.

    $ relmap refs check
    unresolved changelog/changes/2026/10/17/ledger-v2-schema.kdl commit f00d…0001 (not an ancestor of HEAD)
    suggest relmap rewrites add ledger-v2-squash --fallback c0ffee…0023 --changes 'ledger-v2-*'
    $ relmap rewrites add ledger-v2-squash --fallback c0ffee…0023 --changes 'ledger-v2-*'
    wrote changelog/rewrites/2026/10/19/ledger-v2-squash.kdl mode=fallback replaced=3

### Shallow checkouts

A checkout whose history is cut (`git clone --depth`) holds too little
to judge refs or coverage, and relmap says so instead of guessing. A
verb that reads commits asks git whether the repository is shallow
(`git rev-parse --is-shallow-repository`) when it meets a commit the
repository does not hold or `HEAD` does not reach, or a history that
ends. There:

- a ref whose commit is behind the cut reads `(not in this shallow
clone)` instead of `(no such commit)`, and one the checkout holds
  but cannot reach from `HEAD`, `(ancestry not in this shallow
clone)`; neither is given a `suggest` line, since a deeper checkout
  and no rewrite record is what it needs;
- a commit the checkout cuts at has no parent to compare with, so what
  it changed is not read: coverage shows it with no line, as `exempt
shallow-cut` unless a change names it;
- the run ends with `relmap: this checkout is shallow (<n> commits);
refs and coverage cannot be judged past its boundary. Deepen it: git
fetch --unshallow`.

`refs check` and `list refs` then exit 3, not 1, when those are their
only failures: the result vouches for nothing, and a consumer can tell
a wrong changelog from one that could not be looked at. A misfiled
record or any other finding is still exit 1. `coverage`, `decide`,
`explain` and `changes draft` do the same when their scope reaches the
cut, `lock suggest` and `changes place` when a ref is behind it, and
the pre-commit hook adds the line to its refusal. With `--base` and
every merge base, and the branch's commits, inside the depth, the
scope is whole and `coverage` judges normally.

    $ relmap map
    map: records=19 written=0 deleted=0 unchanged=19
    $ relmap map --check
    failed: map --check records=19 differ=1        # exit 1, with a GEN00x diagnostic per file
    $ relmap map suggest
    area "docs" "pkg" "tools" "*.md" "Cargo.toml"
    area "examples" "pkg/rs/ledger/tests/fixtures" role=fixture
    import "$relmap/profiles/go/tools.kdl"
    enable core.markdown-lint
    $ relmap map suggest --check
    error[RELMAP-AREA005]: scratch lies outside every area: no area reaches scratch/notes.rs; add area "scratch"
      --> scratch
    failed: map suggest --check areas=5 outside=1

With no document under `map/`, the draft is a whole first map:

    $ relmap map suggest
    // A first map, drafted from one walk of the repository: the run
    // library of each profile its files or units take, and its areas.
    repo demo {
        import "$relmap/profiles/core/tools.kdl"
        import "$relmap/profiles/node/tools.kdl"
        import "$relmap/profiles/rust/tools.kdl"
        area "."
    }

`map suggest` walks the whole repository once, leaving out what every
walk leaves out (ignored, excluded and untracked paths, pruned
directories, nested work trees, symbolic links), and prints the area
lines holding every classified file and marker, the fixture areas, and
the `import` and `enable` lines the map lacks for what it found
(`reference/map_tree.md` in the authoring profile); it writes nothing.
Run where `map/` holds no document, or only documents that hold
nothing (as `relmap map suggest > map/repo.kdl` makes the file before
the draft is written into it), it prints a whole map document instead,
the imports first. A `.gitignore` or `.gitattributes` the repository
already has stays its own in that draft (`disable core.gitignore`,
which `relmap files adopt` can later undo), so that a first check does
not fail on it; one it lacks relmap writes, which the draft says to do
once with `relmap files`.
`--check` reports each directory no area reaches into once, with the
count of what lies below it, and each stray file beside an area.

    $ relmap decide --branch beta
    decision es-runtime beta published 1.2.0-beta.1 tag runtime-v1.2.0-beta.1 rebuild-at 5d0e1f… release-file changelog/releases/2026/10/08/es-runtime-1.2.0-beta.1.kdl build-commit 7a41c2…
    tag-message runtime-v1.2.0-beta.1 blake3:310d6b…
    publish pkg-es-runtime runtime-package to [npm]
    target pkg-es-runtime runtime-package npm kind npm-registry access public
    order [runtime-package]
    decide branch=beta head=96db6c… channels=[beta] decisions=1 release=0 published=1 none=0 error=0

A decision is `release` (build and publish this version), `published`
(this version is published: its tag is made), `none` (nothing to
publish) or `error` (blocked, with its reason). For each line and
channel, `decide` looks at the release
records on the channel above the highest version whose tag the remote
has, lowest first, and answers once for each: `release` for a sealed
one, `none` with the reason `release is not sealed` for one without
`sealed` (it is still open), and `none` with `release record is not
committed` for a sealed record no commit of the branch touched. When
the channel's current release is tagged, it answers once for that
release: `published` when the tag's first message line is the version's
identity and the tag names its release commit, else `error` with
`published-version-changed` or `tag-moved` (with `expected`, the
release commit, and `found`, the tag's commit). Older tagged versions
are not checked again. A `published` decision carries everything a
`release` of that version would, built at the tagged commit, so a
pipeline can check that each target holds the release, or finish
publishing one that stopped after its tag was made; it is `published`
too while changes wait for the next release record, and then carries
their count as `pending`.

A release is built at its release commit: the commit of the branch's
first-parent history (HEAD's) that introduced the release record's
seal as it stands (the record's directory, in the directory form). It
is the commit that sealed the record, or that resealed it; on a merge,
the merge commit, so release commits are read on the history of the
branch that publishes. A later commit that rewrites the record and
keeps its seal does not move it. A published release's tag names that
commit or an ancestor of it whose record is the same file (or
directory), or the newest commit that touched the record or such an
ancestor of it: a merge that brought the record in as it stood does
not move the release. `decide` judges a release at its
release commit, and work that landed after it never blocks it. It is
`error` instead of `release` when that commit holds uncovered commits
that reach the line (`uncovered-commits`, with `version`, `tag` and
`commits`), or commits of a change that needs the line's release and
that neither this release nor one of the line's releases of lower
precedence, on any channel, carries, and that this one does not defer
(`unreleased-code`, with `build_commit` and each change's `commits`).
A never-tagged sealed release that would be that error is `none` with the
reason `never tagged, superseded by a later release` instead, once a
later release of its line and channel is `release`: it is never published.
Uncovered commits that reach a line make every decision of it but a
pending release `error` (`uncovered-commits`), as before.

A line with changes that need its release and that it has not
released on any channel that is not ephemeral is `none` with the
reason `unreleased changes need a release record` and their count, as
`pending N` (in JSON, `pending`), on each of its channels; this holds
for a line that delivers no artifact too, which `decide` never
publishes, and that is `none` even where its release is tagged. On a
line that delivers, such a tagged release is `published` with
`pending`.

The JSON document is `"schema": 3`. A `release` decision and a
`published` one carry `version`, `tag`, `identity` and `tag_message`
(the first line the annotated tag carries: the identity),
`build_commit` (the release commit; for `published`, the commit the
tag names, which is the same) and `at_head`, `release` (the record),
`rebuilt_at`, `coverage`, `components`, `order` and
`pending_not_blocking`; a `published` one adds `pending` when changes
wait for a record. Each component carries `component`, `record`,
`identity` and `publish`, one entry per artifact it delivers on the
channel:

- `artifact`, `kind`, `checksum` (or null) and `version_embedded`;
- `package`: the public identifier it publishes as, for an
  `npm-tarball` the npm package name and for an `oci-image` the
  component's declared `id` (`reference/artifacts_targets.md` in the
  authoring profile), else null;
- `files`: its `name` template expanded for the version, one
  `{"platform", "name"}` per platform, one with platform null when it
  declares none, none without a template;
- `to`: the name of each target it goes to on the channel;
- `targets`: each of those targets, with `name`, `kind`, and its
  settings, null or empty where it has none: `repo`, `access`,
  `registry`, `repository` (as declared, else, for an `oci-registry`,
  the package), `url`, `formula` (the delivery's), `channel_tags` (the
  tags the target gives the channel) and `environments` (each `env`
  and `name` bound to the channel, with `route` and `main` when
  declared). An `object-store` target adds `objects`, one `{"file",
"key"}` per file, the key its `key` template expanded with the
  line, version, channel, file and component, stored below the
  `url`'s prefix;
- `reuse_from`, when the map says the artifact may be reused.

The text form gives a release and a published decision the same
lines: `decision LINE CHANNEL release|published VERSION tag TAG
rebuild-at … release-file … build-commit HASH` (with `at-head`, and
`pending N` for a published one), a `tag-message TAG IDENTITY` line,
and per artifact a `publish COMPONENT ARTIFACT to [TARGET...]` line, a
`target COMPONENT ARTIFACT NAME kind KIND …` line per target with its
settings and `channel-tags [TAG...]`, an `object COMPONENT ARTIFACT
TARGET FILE key KEY` line per object, a `file COMPONENT ARTIFACT
PLATFORM NAME` line per file (`-` for no platform), and its
`environment` and `reuse` lines. The closing line counts each word.

`decide` exits 0 when no decision is `error` and 1 when one is; a run
that could not decide at all (the remote's tags, the coverage walk,
the derivation or the version files stopped it) prints no decision and
exits 3, since it cannot vouch for what the branch must publish.
`--assume-covered <COMMIT>` starts the coverage walk after a commit an
earlier run already checked. `--as-if-merged <REF>` decides as the
pipeline will once REF is merged into `--branch`: it resolves REF in
the checkout (so `HEAD` is the caller's commit), merges that commit in
a scratch worktree (HEAD and the working tree are untouched; exit 3 on
a conflict), runs decide there and prints the plan action's judgement as
`plan` lines (JSON: `as_if_merged.plan`): a release built from the merge
commit is `release`, one built from an older commit is `waiting` unless
`--green <COMMIT>` names it, since GitHub is not asked, and a waiting
release holds back the later ones of its line and channel. A REF the
branch already holds is refused (exit 2): the merge would bring
nothing, and the decision would be the branch's own. Tags are
read as decide reads them (`RELMAP-TAG001` when not fetched).
`--explain` adds the same `plan` lines for HEAD as it stands (JSON:
`plan`), with `--green` as above. Each `waiting` line ends with its
`reason` and `way-out`, in the release-plan action's words: a release
built from an older commit with no green run, which is gated by
merging a commit that touches its release record or by running the
gating workflow on that commit; or one behind an earlier release of
its line and channel, which publishes after it. `relmap explain LINE`
ends with the line's `plan` lines too.
`relmap release preflight --branch BRANCH [--root DIR] [--remote]
[--as-if-merged REF] [--green COMMIT] [--build ACTION [--build-dir DIR]]`
asks, before a merge, what the
release workflow's plan job would find: it runs `doctor`, `vet map`,
`vet changelog`, `map --check`, `check .github` (where the repository
has `.github/`) and `decide --explain` (or `--as-if-merged REF`), each
as its own run with its own output, then one `preflight step NAME
ok|findings|usage|withheld` line per step and a closing `preflight
branch=… steps=N failed=K [names]`. Every step runs; the exit is the
worst of theirs. It publishes nothing. With `--build ACTION` it also
builds each release decide plans that ships files, as the release
workflow's build job does: `relmap run ACTION` in the working tree with
`RELEASE_DIR` (`DIR/LINE-VERSION`, by default under the system's
temporary directory), `RELEASE_DECISION`, `RELEASE_LINE`,
`RELEASE_VERSION`, `RELEASE_TAG` and `RELEASE_FILES` (the release's
file names, one a line) set, so the action's own checks, such as the
version check of `core.release-build`, run. It reports `preflight step build LINE
VERSION ok|findings|withheld (relmap run ACTION) into DIR`: `findings`
when the action wrote nothing or a file no artifact of the release
names, `withheld` when it failed. The files stay in `DIR`. The build
is of the working tree, not of the release's build commit.
`relmap release prepare [--root DIR] [--base REF [--no-commits]] [--line LINE]...
[--channel] [--summary TEXT] [--paragraph TEXT] [--date YYYY/MM/DD]
[--write]` prepares a release in one step, as its own runs of `changes
draft --base REF` (with `--base`: records for the commits no record
covers, each with an empty summary to fill in; with `--no-commits`,
records that name no commit), `changes release` (each
line's next release record), `map` (the derived version files, with
`--write`), `versions --write` (step `version-files`: the new version
written into each version file the lines declare and the lockfiles
that repeat it), `vet changelog` and `versions`, reported and exiting
as `release preflight` does (`prepare written|dry-run steps=N
failed=K`). Without `--write` each step only shows what it would
write; `version-files` runs `versions --plan LINE=VERSION` for each
release `changes release` would write. A drafted
record's empty summary fails `vet changelog` until it is written.
`relmap release build [--root DIR] [--out DIR] [--line LINE]...
[--branch BRANCH] [--target TRIPLE]... [--build ACTION]` is relmap's
own release build, the one the release workflow's build job runs as
`release-build: core.release-build` (the action of
`$relmap/profiles/core/tools.kdl` that runs it): it makes the files of
a planned release that this runner builds and writes them into `--out`
or `RELEASE_DIR`. The release is the decision `RELEASE_DECISION` holds
(the build job and `release preflight --build` set it), else each
release `decide --branch BRANCH` (default `main`) plans, held to
`--line`. For each file of a `tarball` or `binary` artifact whose
platform this runner builds, it runs the component's build action (the
one `kind=build` action of the map whose task over the component has
it as a member, such as `rust.build` for a Rust crate, or `--build`'s)
over that component, with `--option target=TRIPLE` where the file's
target is not the host's and `--option profile=release` where the
action takes the option. It packs the component's binaries (its
identity's, `relmap identity`; each as the build captured it under its
name, `capture key="target.name" value="executable"`): a `tarball`
holds them at its top level, a `binary` file is the one executable. A
tarball also holds, beside them, the shared library of each `library`
its artifact names, built by the unit's build action for the same
target and found by its capture `cdylib:NAME` under the platform's
file name (`libNAME.so`, `libNAME.dylib`), and each file an `include`
names, under its file name, and nothing else. Each binary unpacked
from the file must answer `--version` with a line that has the
release's version as a word, alone, after a `v`, or followed by the
commit it was built from (`+g` or, after build metadata, `.g`, and 12
hex digits), which must be HEAD's; each library must be a shared
object of the target's machine by its ELF or Mach-O header, and each
included file the repository's; otherwise the file is refused (exit 1)
and nothing more is written. A `file` artifact's one file is made by
its `build` action, run once, and is the file the action captured
under the key `build` names, refused (exit 1) when that is no file
with content. A runner builds the targets of its own system and
architecture (gnu and musl alike on Linux) and, on an arm64 Mac, the
x86_64 macOS one too, run under Rosetta 2 (installed on a GitHub
runner that lacks it); `--target` names the targets instead. The
others are `release build skip NAME (TRIPLE is built on another
runner)`. A file of no platform is built for the host, by the first
build runner only: where `RELEASE_SLOT` (the release workflow's index
of the runner) is set and not 0, it is `release build skip NAME (a
file of no platform is built on the first runner)`, so two runners
never upload two builds of it. Each file written is `release build
wrote NAME (ARTIFACT of COMPONENT by ACTION for TRIPLE; --version:
SAID)`, with `; LIBRARY: WHAT` for each library (`libcli.so: ELF
64-bit x86_64 shared object`) and `; FILE: included` for each included
file, or for a `file` artifact `release build wrote NAME (ARTIFACT of
COMPONENT by ACTION, captured as KEY; N bytes)`, then `release build
wrote=N skipped=M into DIR`. A release that names no file this runner builds exits 1;
a file of another kind (an npm tarball, an image) is refused before
anything is built (exit 2): its repository names a release-build
action of its own. A build action it can drive takes a `target` and,
optionally, a `profile` option, captures each executable by name and
each shared library as `cdylib:NAME`; `rust.build` does.
`relmap release init [--root DIR] [--build ACTION] [--write]` gives a
repository the caller workflow: unless a file under
`.github/workflows` already calls relmap's reusable workflow
(`init step workflow kept`), it writes relmap's caller as
`.github/workflows/relmap.yml`, with `release-build: ACTION` set when
`--build` names the run action that builds a release's files. Without
`--build`, where the map's tarball or binary artifacts (declared, or
added below) ship files, it sets `release-build: core.release-build`
and `release-build-runs-on` to a runner per platform (`ubuntu-22.04`
for x86_64 Linux, `ubuntu-22.04-arm` for arm64 Linux, `macos-15` for
macOS). Then it
gives the map the entries doctor's `github-untracked` and
`workflow-lint-off` ask for, each only where no `repo` block has it:
`track ".github/"` in `map/git.kdl`, and in `map/run.kdl` the imports
`$relmap/profiles/core/tools.kdl` and `$relmap/profiles/github/tools.kdl`
and `enable core.workflow-lint github.act-list` (one `init step
map-entries added FILE: ENTRY` line each, `(new file)` where it creates
the document; `init step map-entries kept` when nothing is missing).
Each goes on a line of its own after the block's last node of its kind,
or else at the start (imports) or end of the file's first `repo` block,
and the rest of the file stays as written; a second run adds nothing.
Then it declares the delivery of the binaries of the map's lines (of
every component outside test, example, bench and fixture directories,
where it declares no line): each component that builds one (a Rust
crate with `src/main.rs`, `src/bin/` or a `[[bin]]`, a Go main package,
or a unit whose binaries the map declares) and that no artifact
ships yet gets, in `map/delivery.kdl`, `artifact BIN-archive
component="PATH" kind=tarball` named `BIN-{version}-{triple}.tar.gz`,
with a sha256 checksum, the x86_64 and arm64 Linux (gnu) platforms
(no macOS: a macOS archive is built and checked on a macOS runner, which
a private repository does not use; a public one adds them, with
`macos-15` in `release-build-runs-on`) and delivery to the map's GitHub release target, or to
`target github kind=github-release repo="OWNER/NAME"`, added for
`origin` (`init step delivery added FILE: ENTRY`; `kept` when each
binary has an artifact; `skipped` when `origin` is not on GitHub and
the map has no such target). Then it runs `map` (with `--write`) and
`doctor`, which names what is left. Without `--write` it prints the
workflow and the entries it would write (`would-add`) and writes
nothing (`init written|dry-run steps=N failed=K`).
`relmap doctor [--root DIR]` finds the traps of the release pipeline
without changing anything, each as a `doctor error|warn|info CODE`
line with a `fix:` line: `no-caller`, `no-push-trigger`,
`push-any-branch`, `paths-ignore`, `paths-swallow` (a `paths:` filter
that omits `changelog/releases`), `github-untracked`,
`workflow-lint-off`, `derived-stale` (`map --check` fails),
`tags-not-fetched`, `private-workflow` (a public repository calling
a private reusable workflow; asked of `gh` when `origin` is on
GitHub, `visibility-unchecked` when it cannot be), `no-release-build`
(the map ships tarball, binary or file artifacts and the caller names no
`release-build`; the fix is `core.release-build`) and `dist-script`
(information: `.github/release/dist.sh` builds archives that
`core.release-build` makes from the map). It exits 1 on an error.
`decide` takes its line order, its
artifact order and each target's environments from the same
functions that fill the delivery document of `export --target
delivery` (`reference/exports.md`), so the two cannot disagree.

    $ relmap explain --branch beta es-runtime
    explain es-runtime beta decision published 1.2.0-beta.1 tag runtime-v1.2.0-beta.1 release-file changelog/releases/2026/10/08/es-runtime-1.2.0-beta.1.kdl
    delivery es-runtime position 6 of 6 order [go-sdk notify api site-docs tern es-runtime]
    tag runtime-v1.2.0-beta.1 published on remote origin: 1.2.0-beta.1 is released at 7a41c2…, its release commit, with identity blake3:310d6b…; each target should hold it
    …

`explain <COMPONENT> <VERSION>` explains one derived version file
instead (by component key or path). Naming a line the branch publishes
nothing on is a usage error: `relmap: line tern publishes nothing
from branch beta`, exit 2.

## Deployments

```text
relmap deploy plan  [--branch B] [--remote R] [--env E]... [--live DIR | --no-probe]
                    [--to VERSION --env E] [--with ACTION]... [--now RFC3339] [--json]
relmap deploy probe --env E [--branch B] [--remote R] [--prepare DIR] [--drift] [--to VERSION]
                    [--now RFC3339] [--json]
relmap deploy apply --plan FILE --env E [--prepared DIR] [--evidence DIR]... [--files DIR]
                    [--allow-behind] [--with ACTION]... [--now RFC3339] [--json]
```

What a deployment is, and how each is judged, is in the authoring
profile's `reference/deployments.md`; the documents are in
`reference/exports.md`. Tags are read through git and never fetched,
as `decide` reads them.

- `--branch` (default: the branch HEAD is on) keeps the environments
  whose channel the branch may publish on: a feature branch deploys
  nothing to `stable`.
- `plan` probes each environment itself; `--live DIR` reads each
  environment's `live-<env>.json` instead (made at HEAD, else
  `RELMAP-DEP009`; each holding an answer for every deployment of its
  environment, else exit 3; an entry for another environment's
  deployment is skipped), and `--no-probe` probes nothing (each
  deployment `unprobed`). `--env` limits what is reported, not what is
  read: the environments it promotes from are probed (or read) too.
  `--to VERSION` rolls the one `--env` given to that published release
  (`RELMAP-DEP008` when none is); the plan records `to` for apply, and
  nothing else does: the next plan rolls forward again unless the
  release is yanked.
- `probe` writes the environment's probe document; `--prepare DIR`
  also runs the plan form of each deployment it judges `deploy` or
  `waiting` with a target (a reconcile of a drift `--drift` found
  included; not one `waiting` on its own target `pending`), into
  `DIR/<id>/`, handed the direction an apply would
  take; `--drift` runs each live deployment's drift form; `--to
VERSION` probes and prepares for that version, as a plan with
  `--to` judges it.
- `apply` refuses a plan made at another commit than HEAD
  (`RELMAP-DEP009`) or at a commit its branch on the remote has moved
  past (`RELMAP-DEP020`: a newer run plans again; `--allow-behind`
  applies it anyway, as a deliberate re-run does). It re-probes its
  environment, runs the drift form of each `drift reconcile`
  deployment live at its target, and judges again (with the plan's
  `to`), with the other environments' probe and result documents
  under `--evidence`, then, in order, applies each deployment it
  judges `deploy`: the prepared plan under `--prepared` (refused when
  the plan names another path than `<id>/plan`, when it is missing or
  for another build, `RELMAP-DEP010`), else the plan form then the
  apply form; then probes again (`RELMAP-DEP007` when the target is
  neither live nor `pending`). A deployment the probe answers with its
  target build `pending`, before the apply or after it, is `pending`:
  handed over and waiting outside the pipeline, nothing applied again. A deployment whose target is not the plan's version and build
  (`RELMAP-DEP013`) or whose live build changed since the plan
  (`RELMAP-DEP006`) is refused. `--files DIR` hands the forms local
  copies of the artifact's files, each checked against the tag's
  sha256 before any form runs (`RELMAP-DEP004`); a deployment none of
  whose files lies there is noted on stderr.
- What each form `apply` runs printed is kept, stdout and stderr with
  every secret value masked, as `relmap run` keeps its tasks', and a
  note on stderr says where: `relmap store log RUN-ID DEPLOYMENT`
  prints a deployment's back (`probe`, `drift`, `plan`, `apply` and
  `probe-after`), and the result document names each form's files. A
  form stopped at its timeout or by a signal has what it printed until
  then kept. On a success nothing of it is shown; what a plan or apply
  form printed that fails, is stopped, or could not be kept is shown on
  stderr too. The log holds the
  last 20 runs of the store, checks and hooks among them: copy out what
  must last, such as a way back a form prints.
- `--with ACTION` (`NS.ACTION`, or the name after the namespace) asks
  for an optional follow-up of the environments (`after ACTION
optional=#true`): `plan` records it in the plan, which then applies
  the environment even where every delivery is live, and `apply` runs
  the follow-ups its plan asked for and its own `--with` names. Once
  every deployment of the environment is `deployed` or `live`, `apply`
  runs, in order, each follow-up asked for and each that is not
  optional when it deployed something, as `relmap run ACTION` (its
  output on stderr); one that fails stops the rest and exits 3. A
  `--with` naming no optional follow-up of the environments is usage
  (exit 2).
- `plan` without `--json` prints one line per deployment,
  `deployment ID STATE version V`, then its `direction`, `reason`,
  `until` and `waits-on` where it has one, and last `from`: the version
  live, or the probe's state where none is (`pending`, `absent`,
  `unknown`); a deployment not probed has no `from`. Then a summary
  line with the counts; before it, one line per follow-up of an
  environment shown, `follow-up ENV ACTION always|asked|not-asked`.
  `apply` prints `follow-up ACTION ran|failed|skipped [reason R]` per
  follow-up before its summary.
- `--now` is the time soaks are judged at and documents are stamped
  with; without it, the clock's.

| Verb    | 0                                                           | 1                                                                                            | 2                                                            | 3                                                                                                                                                     |
| ------- | ----------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `plan`  | decided, no deployment `error` or `blocked`                 | a deployment `error` or `blocked`; `--to` refused                                            | usage                                                        | could not decide: the map or changelog does not vet, tags unreadable, a version file stale, a probe failed, a `--live` file missing or made elsewhere |
| `probe` | every probe answered                                        | `--to` refused                                                                               | usage                                                        | a probe, drift or plan form failed                                                                                                                    |
| `apply` | every deployment `deployed`, `live`, `pending` or `waiting` | a deployment refused or not live after apply; the plan made at another commit, or superseded | usage; a `--plan` that cannot be read or is no plan document | a plan or apply form failed, a probe failed, a follow-up failed, the remote's branch unreadable                                                       |

## Commits a tool makes

A tool that makes commits (an agent's commit runner) asks the map before
it stages anything, instead of learning from a refused hook:

    relmap commit check --message FILE [--author "Name <email>"] [--committer "Name <email>"] [--json]

reads the message in `FILE` (`-` for standard input) as git would commit
it and judges it as the `commit-msg` hook does: the commit policy (the
committed rules, the trailer values of both layers) and the scan's
patterns. It judges the author and the committer as the `pre-commit`
hook does, against every identity list in effect: the identities given,
else the ones git would use (`git var`, which `GIT_AUTHOR_*` and
`GIT_COMMITTER_*` steer), so a tool that sets those variables for its
commit passes them to the check too. Without `--message` only the
identities are judged; a role no list names is not. It runs no action
(the hook's `on commits` actions, such as `git.commit-lint`, still run
when git commits). Exit 0 when everything holds, 1 when anything does
not, 2 when the message cannot be read. `--json` writes one document:

    {"verb":"commit check","ok":false,"message":{"checked":true},
     "author":{"name":"…","email":"…","named":true},"committer":null,
     "problems":[{"code":"RELMAP-COMMIT010","name":"commit-trailer","subject":"message",
                  "message":"commit message: the message lacks the trailer Co-authored-by, which the policy requires"}]}

`subject` is `message`, `author` or `committer`; `author` and `committer`
are `null` where no list names that role, and `message` where none was
given.

    relmap commit policy [--json]

states what the map declares for the commit being made, both layers
read: `message` (`null` without a policy) with `style`, `types` (with
the style; `["open"]` under `types open`), `scopes`, `subjects` and
`refuse_subjects` (`regex`, `about`), `max_subject`, `body`,
`trailers`, `require_trailers`, `forbid_trailers`, `trailer_values`
(`key`, `values`, `layer`) and `floor` (`null` without one);
`authors` and `committers` (`layer`, `name` or `null` for any,
`emails`, `until`: the bound's full hash, or `null` without one); and
`scan`, the names of the patterns in effect. A tool composes from it:
the trailers it must add, with their value where one value is named,
and the identity to commit as where one is, never a bounded one, which
names no new commit. Neither verb writes anything.

## The run verbs

`check`, `fix`, `test`, `install`, `run` and `plan` take one set of
flags:

| Flag                    | Does                                                                                                                                                                                                                                                                                                                                                     |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--only NS.ACTION`      | run only this action; repeatable; for `check` and `fix`, `files`, `commits`, `committed-tests` and `scan` name the built-in tasks of those names, alone or beside actions                                                                                                                                                                                |
| `--kind KIND`           | run only actions of this kind (`typecheck`, `lint`, `format`, `test`, `generate`, `build`, `install`, `run`); repeatable; a kind the verb does not run is `RELMAP-REQ005`                                                                                                                                                                                |
| `--with LABEL`          | also run the actions that carry this label; repeatable, or comma-separated (`--with a,b`); a label no action or suite carries is refused, `RELMAP-REQ044`                                                                                                                                                                                                |
| `--option NAME[=VALUE]` | give the actions that take it this option: `NAME` a switch, `NAME=VALUE` one that carries a value; repeatable, a later one of a name replacing an earlier (below)                                                                                                                                                                                        |
| `--dependents`          | also run on every unit that depends, by map edge, on a requested one: the actions on units, workspaces and directories, and those on files that type-check, build or test; a format or lint of files reads only the files it is given and stays on the request                                                                                           |
| `--fail-on SEVERITY`    | the lowest finding severity that fails the run: `error`, `warn`, `info` or `hint` (default: the map's `fail-on`, else any finding)                                                                                                                                                                                                                       |
| `--max-tools N`         | the most tool processes alive at once, each weighted by its action's `slots` (default: the processors the run may use, its CPU affinity and cgroup quota considered; 2 where that cannot be read)                                                                                                                                                        |
| `--offline`             | fetch nothing: a tool is used only where it is already had                                                                                                                                                                                                                                                                                               |
| `--no-install`          | run no tool recipe: a tool is used only where it is installed; and no install of an action that provisions (`provision #true`), which then only probes                                                                                                                                                                                                   |
| `--install`             | install first what a task needs where an install action's probe does not hold, as `relmap install` would for that action, in place of the `needs-install` skip that withholds the verdict; the pre-commit hook runs without it                                                                                                                           |
| `--frozen`              | do not rewrite `map.local/tools.lock.kdl`; resolving a tool it records to anything else fails (`RELMAP-TOOL005`); a tool it does not record resolves as usual                                                                                                                                                                                            |
| `--env inherit\|clean`  | what a task inherits of the caller's environment (default `inherit`); `reference/tools_and_store.md`                                                                                                                                                                                                                                                     |
| `--env-allow NAME`      | pass this variable of the caller's environment to every task, in both modes: one `--env clean` leaves out, or a credential `--env inherit` withholds; repeatable or comma-separated                                                                                                                                                                      |
| `--keep-scratch`        | keep the run's scratch directory and print its path                                                                                                                                                                                                                                                                                                      |
| `--remember-format`     | remember each format check that ends clean and take that verdict for one over the same inputs in place of running it; off by default (`reference/run_verdicts.md`, Remembered format verdicts)                                                                                                                                                           |
| `--no-cache`            | run every format check, taking and keeping no clean verdict, even beside `--remember-format`                                                                                                                                                                                                                                                             |
| `--no-owned-writes`     | leave the owned files alone: no run writes one git does not keep before it plans, and `fix` writes none; one that is not current is the `files` task's `RELMAP-FILE001` (`FILE002` when missing), or, in a run without that task, a warning of the same code                                                                                             |
| `--output-limit KIB`    | the most of one output stream of a task read back to judge it (default 262144, 256 MiB); a longer one is `output-truncated`                                                                                                                                                                                                                              |
| `--json`                | one JSON record per task and finding, then a summary record, on stdout                                                                                                                                                                                                                                                                                   |
| `--base REF`            | where an action `on commits` starts its range, and where the change the `committed-tests` task checks starts (default: the merge base with the branch's upstream, else with the default branch on `origin` the changelog's stable channel publishes from; what the default branch already has is then left out, and an explicit base leaves out nothing) |
| `--from-root`           | `check` only: the `commits` task reads every commit `HEAD` reaches, its root included, in place of the window after a base (`--base` is refused beside it); the floor bounds the messages there as in every window (the authoring reference on the git files)                                                                                            |
| `--allow-skip REASON`   | list a prominent skip of this reason without withholding the verdict; `network-denied`, `credentials-missing` or `other-platform`; repeatable                                                                                                                                                                                                            |
| `--platform PLATFORM`   | run only the actions bound to the platform (`linux`, `macos`; `platform` on an action, below); on the run verbs it must be the host's (`RELMAP-REQ039`), and `plan` plans as a host of it would                                                                                                                                                          |

An action bound to platforms (`platform macos`) runs only on a host of
one of them. On any other its tasks are not started and are the
prominent skip `other-platform` (`RELMAP-EXE093`): the run is withheld,
because what that host would check is unchecked, and `--allow-skip
other-platform` lists the skip and keeps the verdict of what ran.
`--platform NAME` narrows a request to the actions bound to `NAME`;
an action bound to no platform is then listed as `unbound` and not run,
since a host of any platform runs it. On `plan`, `--platform` may name
another platform than the host's: the plan is the one a host of that
platform would make, its tools left unresolved, so `relmap plan check
--platform macos --json` on Linux says whether a change needs a macOS
host at all (its `plan` record's `tasks`).

`test` and `plan test` also take the flags that say which cases of the
suites a request means (`reference/suite_runs.md`):

| Flag                            | Does                                                                                                    |
| ------------------------------- | ------------------------------------------------------------------------------------------------------- |
| `--changed`                     | test what the paths that differ between the base (`--base`) and the work tree reach, untracked included |
| `--paths-from FILE`             | the same, from a listing as `git diff --name-status` prints it; `-` reads standard input                |
| `--case NS.SUITE::ID`           | run this case; repeatable                                                                               |
| `--suite NS.SUITE`              | run every case of this suite; repeatable                                                                |
| `--whole "REASON"`              | why the suites named with `--suite` run whole; required by a suite that does not run whole unasked      |
| `--tag TAG`                     | keep only the cases carrying this tag or one below it; repeatable                                       |
| `--covers ID`                   | keep only the cases that cover this id; repeatable                                                      |
| `--exclude NS.SUITE::ID=REASON` | leave this case out, with the reason reported; repeatable                                               |
| `--with LABEL`                  | as above, and also run the cases under a suite label of this name                                       |
| `--solo`                        | run every selected case in a batch of its own; refused where a suite's engine cannot be handed one case |
| `--order sorted\|reverse`       | the order the cases of a batch are run in, for the suites whose engine takes one                        |
| `--filter EXPR`                 | the option `filter`: only the tests the expression selects, in each test action's own filter syntax     |

An option is a value of the request that the actions which declare it
take (`option NAME`, `reference/run_declarations.md` of the authoring
profile): each puts it in its command line or environment as it says,
and the actions that do not declare it run as they would without it.
`relmap list actions` shows the options each action takes. An option
an action fixes for itself (`option NAME fixed=VALUE`) is no option of
the request: its tasks have that value on every run, whatever the
request gives, and the request's option of that name reaches only the
actions that take it. An option
no action in effect takes, or none of those the request plans, is
refused (`RELMAP-REQ036`), as is a value given to a switch or none
given to an option that carries one (`RELMAP-REQ037`). `--filter
EXPR` on `test` and `plan test` is the option `filter`, which a test
action maps to its own filter (go test's `-run`, libtest's filter,
vitest's `--testNamePattern`); with `--work`, which runs exactly the
tests its work files name, it is refused (`RELMAP-REQ018`). The go
and rust libraries' options, `reference/run_libraries.md`:

    $ relmap test --filter '^TestParse' --option race --option tags=integration pkg/go/parse
    $ relmap check --option goos=darwin --option goarch=arm64 pkg/go/proc
    $ relmap check --only rust.check --option target=aarch64-apple-darwin
    $ relmap check --with heavy --only go.govulncheck-lint
    $ relmap test --with mutation pkg/go/parse

An action that declares `scoped` runs only on a request that names
its paths: asked for on one that names none, by its label or by name,
the request is refused (`RELMAP-REQ038`), and one no label holds back
is skipped `unscoped`.

`test` further takes `--evidence DIR` and `--no-evidence`, which say
where a run over suites keeps its evidence tree, or that it keeps none,
and `--confirms RUN-ID`, which names the earlier run this one answers.
`plan test` selects a suite's cases as a run would, from what is known
without running anything, and shows each batch as a task.

`discover [NS.SUITE]…` runs the engine discovery of the named suites,
or of every suite under the current directory: each engine lists its
own cases in the `relmap-cases` protocol (version 1 is the one
implemented, as `relmap discover --help` says), the listing is checked
and cached, and the relations the map declares are compared with what
the engine reports. It is the one verb beside `test` that starts a
discovery command; it runs no test, and of the actions only those a
discovery command takes a capture from. Its flags are `--root`,
`--offline`, `--no-install`, `--env`, `--env-allow`, `--json`,
`--fail-on`, `--verify`, `--evidence DIR` and `--no-evidence`, and its
exits are those of the run verbs (`reference/suite_runs.md`).

`fix --widen` keeps what a fixer wider than the request writes outside
it instead of putting it back; `plan --widen` plans `fix` so. `plan
--batch N` hands at most N members to each invocation whatever an
action declares, which shows whether a tool's verdict depends on what
it is given together. `plan --explain` adds, for each file of the
request, the claim that left it out of an action's selection and the
file that claim read (`claim core.prettier-format leaves a.json:
ignore-file .prettierignore (.prettierignore)`, a `claim` record under
`--json`), and who serves each concern where several claim it, and how
that was decided (`choice format a.json: node.biome-format over
core.prettier-format (prefer: biome.json)`, a `choice` record).

The paths are files and directories, read from the current directory:
a file selects itself, a directory every file at or below it, and the
files select the directories, units and workspaces that hold them.
With no path, the request is everything under the current directory.
A path that leaves the repository (`RELMAP-REQ001`), does not exist
(`RELMAP-REQ002`) or lies in no area that no action's `inputs` reach
(`RELMAP-REQ003`) is a usage error; one that exists and that no action
selects is `no-targets` (exit 3).

The human view goes to stderr: one row per task with its form, status,
member count, findings, tests and seconds, then the skips with their
reasons, the findings, and one summary line; a note before it says
where what each task printed is kept, which `relmap store log RUN-ID
TASK` prints back (`reference/tools_and_store.md`). Under a finding
that carries a detail (what a tool printed when its exit is all its
parsers read, a failed test's output), the last 12 lines of it are
indented; `--json` and the log keep all of it. More than three skips of
one action for one reason that withholds nothing (the same
`config-missing` in many modules) are one row, named by the action,
with the first one's evidence and how many more there are; `plan`
lists them so too, and `--json` keeps a record for each.

    $ relmap test
    task                         form  status         n  find     tests     sec  note
    demo.unit-tests@crates/core  run   clean          1     0       1/1     0.0
    demo.soak                          skipped                                   opt-in: runs with --with heavy
    9 task(s): 0 error(s), 0 warning(s), 0 info, 0 hint(s); tests 6 passed, 0 failed, 0 skipped; complete; exit 0
    $ relmap run demo.nothing
    error[RELMAP-REQ004]: no action is named demo.nothing
      --> map
    0 task(s): 0 error(s), 0 warning(s), 0 info, 0 hint(s); vacuous (usage); exit 2

With `--json`, stdout carries a `task` record per task (`id`,
`action`, `form`, `status`, `cause`, `exit`, `members`, `widened`,
`blocked`, `findings`, `tests`, `changed`, `seconds`, `argv`,
`provenance`), a `finding` record per finding, and a closing `summary`
record (`counts`, `tests`, `tasks`, `state`, `cause`, `exit`,
`skipped`, `map_local`, and for `check` and `fix` `unchecked`, the
number of files of the request no action in effect selects or an
action that selects them holds under no target; and, when a secret
source ran, `secret_sources`: how many commands the sources ran, the
map's `secret-budget` and whether the run went over it, and each read
with its source, what it read and the names it served, never a
value);
`reference/run_verdicts.md` says how the summary is reached. Where
that number is not 0 the human view says so in a note naming the first
few, as `plan`'s `unchecked=` does: those files were checked by
nothing, which the verdict alone does not show unless the map's
`policy { unchecked withhold }` has them withhold a `check` (cause
`unchecked`, exit 3, each file named with `RELMAP-EXE026`).

`plan` writes its table to stdout, one row per task with its form, why
it is planned (`requested`, or the action that needs it), its phase,
its member count and its command line, then the skips, and a closing
line; under `--json`, one `task` record per task and a `plan` record.
A write of an owned file git does not keep that the run would make
before it plans is listed first, as the `files` task of form `write`
and phase 0, with what the write removes and adds; the closing line
ends `writes=N`, and under `--json` each is a `write` record (below)
and the `plan` record carries `writes`. Neither shows where no such
file needs writing, or under `--no-owned-writes`.

A run verb's write of such a file says, on stderr, what it changed:
`note: wrote .gitignore, which the map declares and git does not
keep: removed secret/; added nothing` (the first five lines of each,
then how many more; `created it` for a file that was absent). Under
`--json` it is also a `write` record on stdout, before the tasks:
`path`, `file` (`NS.NAME`), `done` (`true` in a run, `false` in a
plan), `created`, `summary`, `removed` and `added` (the non-blank
lines the write drops and brings, each once) and `diff` (the whole
unified diff).
A task's phase is the length of the longest chain of tasks it waits
for; it orders the table, and is no barrier: a run starts each task as
soon as what it waits for is done (`reference/run_verdicts.md`).

    $ relmap plan check crates/core/src/lib.txt
    task                       form  why          phase     n  command
    demo.types@crates/core     check requested        0     1  stub compile .  [widened]
    demo.dirs@crates/core/src  check requested        1     1  stub echo .  [widened; after demo.types@crates/core]
    demo.graph@.                     skipped                   cannot-narrow: the request is narrower than .
    plan: tasks=10 skipped=4 files=1 unchecked=0

A task is named `NS.ACTION@GROUP`, with `#N` after it where one group
is split into several invocations. `[widened]` marks a task that runs
on more than the request asks for and keeps only what lies inside it;
`after` names the tasks it waits for (a gate or a `needs`).

`plan` runs no action, installs nothing and fetches nothing. It asks
every tool a task uses its version where the tool is to be had so (on
the host, or already in the store), so `when="version …"` arguments are
decided as a run would decide them, and a task whose tool or action
`require` is unmet is listed as the `tool-unusable` skip a run would
make. It plans what the run would do with each tool: one the run
would install or fetch first keeps its tasks, with a note saying so
(`… is not had yet: the run installs it first (tool-missing: …)`); one
the run could not have either (no provider has it, it is not at its
pin, or `--no-install` or `--offline`, given to `plan` as to the run,
forbid what would get it) makes its tasks the skip the run would make.
An action that needs the network is a `network-denied` skip only under
`--offline`.
It exits 0 when the request can be planned, 2 when it cannot (cause
`usage` or `map-invalid`).

`plan test --work <DIR | REF>...` plans what `test --work` with the same
arguments would run, resolving references as it does and refusing what
it refuses (no argument, an absolute path that is no directory, a
reference nothing resolves, a directory outside its bounds, a work test
whose mirrored directory is missing). It lists each work-test directory
(`work-dir DIR: BOUNDARY`) and, under each task's row, the work files
the task places, `work test SOURCE -> PLACED (METHOD) [NAMES]` (a
companion as `work companion`), the files a template renders (`work
file PATH`) and the filter its arguments are given (`work filter
^(A|B)$`); a work test no task would place, because no test name is
found in it, has its `vacuous` row, and a file nothing would run its
`skipped` row with the reason. Under `--json`, each directory has its
`work-dir` record, each `task` record carries `work` (`method`,
`test_names`, `test_filter`, `source_dir`, `files`, and `items`:
`source`, `mirror`, `placed`, `test`, `names`, `base`, `files`; only a
task that places work tests carries it), and each such row a `work`
record as `test --work` writes it. `--work` plans `test` only, and is
written after the verb.

    $ relmap plan test --work /tmp/probe
    work-dir /tmp/probe: outside-repository
    task           form  why          phase     n  command
    demo.ov@pkg/a  run   requested        0     1  runner --filter ^(test_alpha)$
      work test /tmp/probe/pkg/a/alpha.t -> pkg/a/zz_alpha.t (overlay) [test_alpha]
      work filter ^(test_alpha)$
    plan: tasks=1 skipped=0 files=2 unchecked=0
