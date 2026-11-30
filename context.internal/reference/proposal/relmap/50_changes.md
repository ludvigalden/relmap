# Changes to relmap

Each item says what is there today, the change, and how to tell it is
done. Breaking changes are allowed and several items make them.
`70_sequence.md` orders the items; `60_debt.md` holds debt that
blocks nothing here.

**Superseded in part (2026-11-30, `40_decisions.md`, S6):** since
0.4.0 `relmap deploy` plans and applies deployments, so "What is not a
change to relmap" holds only for the `relmap deliver` verb, its engine
and its expectations.

Surveyed at `69816fe`. Each item says what waits on it:

- **documents** — the exports cannot be written before it;
- **first consumer** — no repository can replace its gate files
  before it;
- **independent** — nothing waits on it; it is worth doing for
  itself.

## 1. One definition of release state — documents

**Today.** Desired state's central fact is "the current release of a
line on a channel". relmap answers that in three places with three
rules: `tools/relmap/src/latest.rs` walks the filesystem for the
newest dated record; `release-model/src/presented.rs` (`base`) takes
the newest by date from the index, falling back across channels;
`release-model/src/decide.rs` (`previous_of`) takes the highest
version. "Is this change released" has three answers too:
`pending.rs` says an ephemeral record includes nothing, `version.rs`
(`released`) says any record includes, and `export/select.rs`
(`pending`) is branch-aware. `decide`'s pending count can therefore
disagree with `relmap pending`. Much of this logic lives in the
binary crate, where nothing else can call it.

**Change.** One function each, in `release-model`, for: the releases
of a line on a channel in precedence order; the current release of a
line on a channel; whether a change is released on a channel. Every
verb and export calls them.

**Done when.** `latest`, `pending`, `version`, `decide` and `export`
have no ordering or membership logic of their own, and a fixture
changelog on which the old three rules disagreed gives one answer
from all five.

## 2. Rule evaluation — independent; first consumer

**Today.** `reference/rules_checks` documents `rule`, `check cycles`
and `check undeclared-import` and says a violation is an error. No
code evaluates any of them (`12_ground-truth.md`). The feature is
documented and absent. Both motivating repositories carry dependency
rules as Rust because of it.

**Change.** Implement the three as `vet map` findings with codes of
their own, over the graph relmap already builds. relmap's own map
then declares its crates as components and carries one rule: the
deciding crates (`map-model`, `changelog-model`, `release-model`)
never depend on the executing ones (`run-exec`, `tool-store`).

**Done when.** The tern fixture's `libraries-below-tools` rule has a
control case that plants a violating dependency and fails with the
rule's code; relmap's own map passes its own rule; and a control
plants the forbidden crate dependency.

## 3. The graph and delivery documents — the point of the exercise

**Today.** No export carries an edge, a target, an environment or an
order. Every JSON document says `"schema": 1` from a constant private
to its verb. Edge origins are strings compared by prefix
(`starts_with("artifact:")`), and an edge's ordering is an optional
string with one meaningful value.

**Change.**

- One model of desired state in `release-model`, built from the
  functions that already feed `decide` (`environments`, `line_order`,
  `delivery_order`, `reuse_from`), over the declarations that exist
  today. `decide` reads its order and environments from it.
- Two export targets, `graph` and `delivery`, as `22_documents.md`
  specifies them.
- A schema identity `relmap.<document>/<major>.<minor>` on both, with
  the additive-within-a-major rule in the user documentation.
- Both written by the export's existing canonical encoder.
- Edge origin and ordering become enums in `map-model`.
- Refusal, not degradation.

**Done when.** The tern fixture, which already declares three targets
with environments, has blessed `graph.json` and `delivery.json`
files; re-exporting to a second directory gives the same bytes; and a
control case per refusal fails for its own reason.

## 4. relmap maps and releases itself — first consumer

**Today.** relmap's own map declares no component, no line, no edge
and no rule. It has no changelog, no tag and no toolchain file;
eleven crates say `0.1.0` and three say `0.3.2`. Its map declares, on
purpose, that the workspace commits no lockfile. No consumer pins
relmap: each uses whatever is on the developer's path. A promise
about exported documents means nothing from a tool that has no
versions, and a tool others build on must be one they can pin, as
relmap pins kdlith.

**Change.** relmap adopts itself: a line for the command line and its
crates, a changelog, tags, a toolchain file. The schema identities of
item 3 are tied to relmap's releases in its changelog. The
no-lockfile choice is reconsidered (`90_open-questions.md`, question
5): every direct dependency is pinned exactly, but transitive ones
float, and one of those floating edges decided the key order of
relmap's JSON until it was declared (`60_debt.md`, item 5).

**Done when.** `relmap version tools/relmap` answers from relmap's
own changelog, and a consumer's map can pin relmap to a release.

## 5. Withdrawal — first consumer

**Today.** Both repositories' tools can roll a channel back, writing
a marker into a gate file. relmap has no equivalent
(`24_desired-state.md`).

**Change.** A release record may carry `withdrawn`, with a reason.
Like `sealed`, it is not content. A withdrawn release is skipped when
the current release of its line and channel is computed (item 1) and
is listed in the delivery document. The next release must still be
higher.

**Done when.** A fixture changelog with a withdrawn newest release
exports a delivery document naming the previous release and listing
the withdrawn version, and `vet changelog` passes on it.

This item is what decision C6 costs. If C6 is not adopted, it is
dropped, and rollback state stays in each delivery tool.

## 6. Shell out of the declarations — independent

**Today.** The built-in libraries embed 25 shell one-liners in KDL
strings (`20_declarations.md`).

**Change.** Each becomes a script shipped with its library, or a
small tool, named by the declaration. `vet map` gains a warning for a
`sh -c` or `bash -c` argument that is more than one command; the
built-in libraries are held to zero.

**Done when.** The count is zero, the suite's recordings for the
affected actions still pass, and a control case shows the warning.

## 7. Verbs by concern — independent

**Today.** About thirty flat verbs, six validators, several colliding
names (`30_verbs.md`).

**Change.** The grouping of `30_verbs.md`, with the old names
accepted for one release and a note on standard error.

**Done when.** `relmap --help` shows the everyday verbs and four
groups; every old spelling still runs for one release and says what
replaces it.

## 8. Drafting release records — first consumer (Skerry)

**Today.** A release record is written by hand, with a required
summary and paragraph. One line per delivered component gives Skerry
twelve lines and Stadga eighteen; one change to a shared package
needs a record per line it reaches, twice where a prerelease is
promoted.

**Change.** A verb that writes the release records a branch needs:
for every line with pending changes on a channel, a record at the
next version including them; for a promotion, a stable record that
`promotes` the named prerelease. It writes drafts for review and
decides nothing a person would not otherwise type.

**Done when.** On a fixture with a shared package reaching several
lines, one invocation writes one valid record per line.

## 9. Mutating tasks in the run half — independent

**Today.** Nothing marks an action as changing something outside the
repository. A remote action is treated like any other: a task
finished earlier in the same invocation is reused instead of run
(`run-exec/src/earlier.rs`), a speculative gate may start and cancel
it, and an interrupt sends TERM and then KILL after five seconds.
relmap's libraries already ship `wrangler-deploy` and
`terraform-apply`, and a delivery tool hosted by `relmap run` is the
same kind of task.

**Change.** An action may declare that it mutates. Such a task is
never reused, never run speculatively and never retried; on interrupt
it is signalled once and waited for, up to a grace it declares; and
its record says so.

**Done when.** A fixture case shows a mutating stub action that
ignores TERM for longer than the default grace is waited for rather
than killed, and one shows it is not reused within an invocation.

## What is not a change to relmap

- **A delivery verb, an engine, plan files, expectations.** Cut
  (`10_scope.md`).
- **Bindings and resources as map nodes.** Cut: relmap needs edges,
  and has `edge` and inference for them.
- **A wider channel model, a baseline concept, non-SemVer versions.**
  Not needed (`24_desired-state.md`).
- **`decide` without git.** Not needed: the delivery document does
  not use `decide`.
- **Target kinds as library data, environments as declarations.**
  Right, and no longer blocking (`60_debt.md`, item 19;
  `24_desired-state.md`).
