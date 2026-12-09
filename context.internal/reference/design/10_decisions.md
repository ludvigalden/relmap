# Standing decisions

The owner's rulings that shape everyday work on relmap. A ruling
settles its item; anything a ruling does not settle, and that neither
the code nor `context/` carries yet, is a draft and is labelled as
one. The proposal and environments trees under `../` record their own
rulings beside their designs.

## Dependencies and builds

- kdlith is the only first-party dependency. Its `kdlith-*` crates are
  git dependencies pinned by revision in the root `Cargo.toml`, always
  at kdlith's latest revision: breakage in generated code is fixed
  where it arises, never by holding the pin back.
- A build against a local kdlith checkout is opt-in per command,
  through an uncommitted `--config` file holding the `[patch]` table.
  A patched build rewrites the lock's kdlith entries, so `Cargo.lock`
  is restored before committing.
- `Cargo.lock` and `rust-toolchain.toml` are committed, and the lock
  keeps kdlith's git sources, so `--locked` works on a clean checkout.
  The map's `bins` action and the pipeline's build step are the same
  `cargo build --release --locked`, so `relmap check` and
  `relmap test` refuse a lock a patched build rewrote.
- Every other dependency is a third-party crate, exact-pinned.
  relmap never depends on a repository that consumes it.
- relmap is MIT licensed, and generated crates inherit the workspace
  licence.

## A revision two repositories must share

Drafted on the ask for a check that a git dependency's revision here
equals the revision another repository pins; the owner has not ruled
on it yet. relmap offers no such check. Where two repositories must
agree on a revision, it is because one links the other's crates, and
then the consumer's own `Cargo.lock` already holds the answer: cargo
resolves the linked crate's dependency at the revision the consumer
pins for that crate, and two git revisions of one repository are two
sources it never refuses. The agreement is therefore one source per
package in the consumer's lock, which a map states with a lint action
of its own over that file: offline, read from a committed file the
lockfile check keeps true, and the same in a pipeline as on a laptop.
A check against another repository's checkout would read the
machine's state rather than the pin, would have no answer where the
checkout is absent (a pipeline, as a rule), so that it either
withholds every such run or never checks there, and would give the
`repository` declaration a revision it deliberately does not carry.
Repositories that do not link each other, as relmap and webprobe do
not, need no agreement for any build; keeping them on one kdlith is
a choice made by bumping the pins together, not a gate.

## Scope

- relmap decides, provisions and runs checks, fixers and tests, and
  deploys. It publishes no release that ships files itself: the
  reusable workflow builds and publishes those.
- Source tags are minted by relmap too (2026-12-05). This supersedes
  the ruling that relmap tags no release itself, on the owner's word:
  a repository that runs no workflow on a push, to spend no Actions
  minutes, still gets relmap's tags, never a hand-made one.
  `relmap publish` runs the workflow's gate (`install`, `check`,
  `test`) at the branch tip, asks `decide`, and mints each release's
  annotated tag with `release-mint`'s message. Where the workflow
  needs a green run of an older build commit, `publish` relies on
  `decide`'s `unreleased-code` refusal: no commit after the release
  reaches its line, so the gate at the tip covers what the tag names.
  A release that ships files stays the workflow's.
- Deployment stays (2026-11-30). This supersedes the earlier ruling
  that relmap never deploys. `relmap deploy`, shipped in 0.4.0,
  judges, probes and applies deployments through the `kind=deploy`
  actions a map declares. It is not the delivery engine the proposal
  cut: there is no `relmap deliver` verb, no phases, effect classes or
  readiness expectations, and no bindings or resources in the map
  (`../proposal/relmap/40_decisions.md`, S6).
- Changes are tracked only by declared changelog records, never by
  git status, the index or diffs.
- Run results are never cached; scratch directories are allowed.

## Verification

- No unit tests: no `#[test]` or `#[cfg(test)]` in the workspace's
  crates. Behaviour is verified by the fixture suite and by work
  tests, which are never committed. The map holds the tree to this
  with `committed-tests strict`; the fixture corpus plants test code
  on purpose and is fixture data.
- `relmap check` on relmap's own tree is the gate, with the fixture
  suite as its test action. A check another tool used to run is
  carried by a native check, a declared action in `map/run.kdl`, or an
  explicit owner decision to drop it.
- Tests run deliberately: no hook runs them unless the map says so.

## A batch claimed exclusive of its run

Drafted for `claim exclusive` (`context/`'s `test_suites.md` and
`suite_runs.md` state the built form), on the ask of a consumer whose
timing case must run with nothing else of its run on the host. Each
question took the strictest answer the scheduler can keep; the owner
has not ruled on it yet.

- **A claim, beside `memory` and `lock`.** It is what one invocation
  needs of the run, so it sits where those do: on a suite, or on a
  provider, where it reaches only the batches whose cases require the
  provider. A label's `solo` keeps its meaning, a batch of its own,
  and `--max-tools` stays a request's limit, not a declaration.
- **Every other task of the run, not only batches.** Builds, checks,
  prerequisites and actions bound to no suite are held as batches are;
  a run-scoped lock on every action could not say it without
  serialising them with each other too. The scheduler's own rule for a
  generator compared in place carries it: the task starts once nothing
  runs, nothing behind it in the queue starts first, and nothing
  starts until it has ended.
- **The run, and nothing wider.** A key would make it a lock and a
  scope would reach other runs, which relmap can keep out only by a
  lock both take; both are refused (`RELMAP-TST041`), as is the claim
  written twice. A host-wide form is left for a later ruling.
- **Measured, not assumed.** Every task's window is taken in the
  thread that runs it, and an exclusive batch's record names the task
  that ended last before it and the first that started after it. A
  window another task met makes the batch a tool error
  (`RELMAP-EXE074`): a measurement the run did not keep alone is not
  vouched for. The scheduler gives no fixture a way to reach it; the
  fixtures prove the window check on a planted overlap instead, in the
  harness's `alone` and `beside` expectations.

## A run lock counted to more than one holder

Drafted for `claim lock "KEY" scope=run count=N` (`context/`'s
`test_suites.md` and `suite_runs.md` state the built form), on the ask
of a consumer whose engine boots a stack per batch and whose host has
memory for three at once, a number no `slots` value divides out of
`--max-tools`.

- **A count on the lock, not a new claim.** A run lock already queues
  its holders before they start; a count only says how many hold it at
  once, so the queue, the time limit and the window keep their meaning:
  a task waiting for the key is not started, and its `seconds` never
  hold the wait.
- **The run only.** A checkout or host lock is one file another run
  takes whole; counting it would need N files and a choice among them.
  `count` on those, on memory or on `exclusive`, and a count below 1
  are refused where the map is read (`RELMAP-TST006`, `RELMAP-TST010`,
  `RELMAP-TST041`).
- **The smaller count holds.** Two claims of one batch that name one
  key merge to the smaller count, and one without a count to a single
  holder; between tasks, one more starts only while fewer hold the key
  than the smallest count any holder, or it, gives. Declarations that
  disagree therefore never let more run at once than any of them says.

## The longest ready batches first

Drafted for the run engine's queue (`context/`'s `suite_runs.md`, The
longest batches first, and `run_verdicts.md`, Order, state the built
form), on the ask of a consumer whose batches range from 10 s to 250 s:
planned last, the longest one set the run's end.

- **History, not a declaration.** The expectation is what the latest
  finished green run of the same work measured, read from the evidence
  directory; a map declares nothing. A run without history schedules
  as before.
- **The work, not the ordinal.** The key is the action, the suite and
  the sorted units handed to the engine (`expect_key`); `#N` moves with
  the selection and names other cases. Only a `clean` batch of a run
  whose summary is `complete` with exit 0, for this repository
  (`run.json`'s `repository`), counts; the twenty latest such runs are
  read.
- **By the store's state.** A batch is `cold` where a store cache its
  tools declare held nothing when the run was planned, else `warm`;
  each reads the runs of its own state, since a run in an emptied store
  builds what a warm one finds and orders its batches otherwise. Where
  the work is new, its cases at the suite's seconds per case stand in
  (`basis` `rate`); runs of the other state only where its own state
  has none.
- **The critical path, not the batch alone.** A task ranks by its own
  expectation and the longest path among the tasks that wait for it, so
  a gate and the build a gated batch needs rank with that batch: work
  the gate does not hold back fills the other slots while it runs, and
  the slots that come free once it opens go to the gated path first.
  Slots are never held idle for it.
- **Only the order.** Batches with an expectation are tried first,
  longest first; the rest and ties keep plan order. What a task waits
  for ahead of it, writers and exclusive batches, is still judged by
  plan order, so nothing but the choice among ready tasks moves.

## Rules over the names an import takes

Settled for `names` in a rule's `allow` (`context/`'s
`rules_checks.md` states the built form). Each question took the
strictest answer that fits the rule model, so no import can widen a
rule without its map saying so.

- **Rules carry it, not `check undeclared-import`.** The ask is an
  exception to a rule's `forbid`, which an `allow` already expresses.
  Names narrow an allow, so a violation is the rule's own
  `RELMAP-RULE001`; the check keeps its one question, whether a
  manifest backs an import. Imports still add no edge: the rule reads
  them beside the graph, as the check does.
- **One `names` term, on the `allow` only.** In `forbid` it would
  invert into "forbid everything but", which `allow` already says; in
  `any` its alternatives would read as "this unit or these names". The
  schema refuses both. A rule needing two name lists is two rules.
- **The names are a literal list of patterns, never read from files.**
  A list derived from other files (a contract's event schemas, say)
  would let an edit outside the map widen the rule unseen, and would
  be a second language in a declaration. A consumer that generates the
  list checks it against its sources itself. An empty list is an error
  (`RELMAP-MAP024`), not "every name", unlike `outside`, so a slip
  cannot open the allow.
- **What a form takes.** A named import or re-export takes the exported
  name, not its local one; a default import takes `default`. Every
  form not read as a list of names takes every name: a namespace
  import, `export *`, a bare import (it runs the module), `import(…)`,
  `require(…)`, an unknown form, an unreadable file. Only a pattern of
  `*` alone allows those, so a namespace import cannot bypass a list.
  `type-only=#true` holds the names to type imports; a type-only
  namespace import still takes every name.
- **Paths, not direct imports only.** The rule judges the imports of
  every unit with an edge into the allowed unit along the paths it
  judges, as `outside` judges the nearest manifest. A unit re-exporting
  an operation type to the `from` unit therefore breaks it. A unit on
  such a path whose imports relmap does not read cannot be judged, and
  the allow does not hold for it.
- **Languages.** TypeScript and JavaScript have their names read. Rust
  `use` and Go imports are read for their specifier only and take
  every name; reading their names (a `use` tree, a Go selector) is
  later work.

## Rules over the entry points an import names

Settled for `subpath` in a rule's `allow`, beside `names`. A list of
names copies what the allowed package already defines and drifts from
it: a new event type is refused until the map is edited, and nothing
but naming stops an operation type from matching `*ed`. Where the
allowed names live is the package's own declaration of the boundary.

- **The package's layout is the boundary.** An import is judged by the
  entry point it names, read from its specifier: past the package
  name in TypeScript, past the module path in Go. relmap does not
  read `exports` or an entry point's files, so a package that
  re-exports operations from its events entry point widens the rule;
  that is the package's declaration, reviewed where it is written.
- **The same shape as `names`.** On the `allow` only, at most once, a
  literal list of patterns, empty an error (`RELMAP-MAP025`), judged
  over the same importers along the same paths. Both terms together
  must both hold, so `names` can narrow an entry point further.
- **Fail closed where no entry point is named.** A relative import
  into the package's files, a Rust `use` (its module path is not read)
  and an unreadable file do not pass. A Rust subpath (the module path
  of a `use`) is later work.

## A repository's build directory, lent from a pool

Drafted for the tool store (`context/`'s `tools_and_store.md`, the
`cache … scope=` paragraphs, states the built form), on a host whose
store reached 26 GB: 20 GB of it cargo build directories, one per
checkout path, 10 of 16 left by worktrees that no longer existed, and
every new worktree compiling its dependencies from nothing.

- **A pool per repository, not a directory per path.** The repository
  is the git directory its worktrees share; the pool is also keyed by
  the tool's version and executable, so a toolchain never inherits
  another's units. Slots are lent one checkout at a time, the
  checkout's own first, then a gone checkout's, then one idle for 15
  minutes, then a new one while the pool has room, then the least
  recently used. Measured with cargo 1.100 (4 processors): relmap's
  `cargo test --no-run` from nothing 64 s, in a slot another worktree
  built 42 s; Stadga's release scenario engine 57 s and 42 s.
- **Handed over, never shared blind.** cargo judges a workspace unit by
  its files' times, and a unit's hash does not move with the checkout's
  path, so a slot built by one worktree served another's stale binary
  as fresh (shown with two worktrees of a two-line crate). On handover
  the fingerprints of every unit whose dep-info names a checkout's
  source (a relative path, or one outside cargo's registry, its git
  checkouts and the build directory) go; registry and git units stay.
  The reset reads the `.d` files of both build-directory layouts and
  takes about 0.1 s on relmap's.
- **Incremental data stays.** In relmap's build directory it is 1.5 GB
  of 3.3 GB after one build, and a warm rebuild takes 2.9 s against
  15.8 s without it for an edit of the binary's crate, 3.7 s against
  20.4 s for one of `tool-store`. Stale variants of earlier versions
  stay in a slot until the slot goes; the store's bound covers them.
- **Kept by itself.** After each run and on `tools exec`'s slow path,
  at most once per five minutes, upkeep collects what `store gc` does
  by default and then the least recently used down to
  `RELMAP_STORE_MAX_SIZE`. Sizes come from a `.size` beside each cache,
  measured again only for one used since, so a pass stats rather than
  walks. The caches every checkout shares (`scope=user`) are their
  tools' to trim and are left out.

## Task output, kept after the run

What a task prints is read to judge it and was gone when the run ended,
so a passing run's measurements, or a failing one's context beyond the
excerpt, could only be had by running the tool again outside relmap.

- **Kept in the store, per run.** Each run verb writes every process's
  two streams to `log/runs/<run-id>/<task>/FORM.stdout|stderr`, the
  same bytes the run judged (bounded by `--output-limit`, redacted
  with the run's secrets), and names the place in a note of the human
  view, which `--json` prints on stderr too; the JSON records are
  unchanged. `store log` reads it back by run id and task id.
- **Beside the evidence tree, not in it.** The evidence tree is a
  test run's record of its suites and is never pruned; kept output is
  for every run verb, so it is bounded instead.
- **Bounded by count.** A run that makes its directory removes the
  runs past the newest twenty that have finished, or that nothing was
  written to for a day; an unfinished one written to lately may be
  running and stays. A run that starts no process makes no directory.

## Committed content

- `context/` is public and user-facing; `context.internal/` (this
  module) is committed and development-only. Device-local material
  lives only in local overlays that are never committed, and committed
  content never refers to them.
- Commit subjects are conventional, lowercase and at most 72
  characters, with no body. Committed content names no work-tracking
  ids and no private tooling.
- A statement in `context/` describes the built CLI and schemas and is
  verified against them; unimplemented behaviour is left out, not
  marked as a draft there.
