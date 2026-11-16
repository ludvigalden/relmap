# Prerequisites in relmap

The layer cannot be built on relmap as it stands. This file lists
what must change in relmap first, each item with what is there today,
the change, and how to tell it is done. Breaking changes are allowed
and several items make them. `76_sequence.md` orders the items;
`74_debt.md` holds debt the layer does not depend on.

Items were surveyed at `69816fe`. Each says what it blocks:

- **engine** — nothing of the layer can be built or tested before it;
- **migration** — the first repository cannot migrate before it;
- **apply** — no environment can be `apply executed` before it.

## 1. One definition of release state — blocks: engine

**Today.** The manifest's central fact is "the current release of a
line on a channel". relmap answers that in three places with three
rules: `tools/relmap/src/latest.rs` walks the filesystem for the
newest dated record; `release-model/src/presented.rs` (`base`) takes
the newest by date from the index, falling back across channels;
`release-model/src/decide.rs` (`previous_of`) takes the highest
version. "Is this change released" has three answers too:
`pending.rs` says an ephemeral record includes nothing,
`version.rs` (`released`) says any record includes, and
`export/select.rs` (`pending`) is branch-aware. `decide`'s pending
count can therefore disagree with `relmap pending`. Much of this
logic lives in the binary crate, where nothing else can call it.

**Change.** One function each, in `release-model`, for: the releases
of a line on a channel in precedence order; the current release of a
line on a channel; whether a change is released on a channel. Every
verb and export calls them. Date order and version order are stated
to agree for any changelog `vet` passes, and the function uses one.

**Done when.** `latest`, `pending`, `version`, `decide` and `export`
have no ordering or membership logic of their own, and a fixture
changelog on which the old three rules disagreed gives one answer
from all five.

## 2. The graph and delivery exports — blocks: engine

**Today.** No export carries an edge, a target, an environment or an
order (`12_ground-truth.md`). Every JSON document says `"schema": 1`
from a constant private to its verb. Edge origins are strings
compared by prefix (`starts_with("artifact:")`), and an edge's
ordering is an optional string with one meaningful value.

**Change.**

- Two export targets, `graph` and `delivery`, as `22_manifest.md`
  specifies them, computed in `release-model` from the functions that
  already feed `decide` (`environments`, `line_order`,
  `delivery_order`, `reuse_from`), so `decide` and the manifest
  cannot disagree.
- A schema identity `relmap.<document>/<major>.<minor>` on both, with
  the additive-within-a-major rule written into the user
  documentation.
- Both written by the export's existing canonical encoder: sorted
  keys, integers only.
- Edge origin and ordering become enums in `map-model`.
- Refusal, not degradation: no manifest from declarations that fail
  `vet`, from stale version files, or from a delivery cycle.

**Done when.** The tern fixture, which already declares three targets
with environments, has blessed `graph.json` and `delivery.json`
files; re-exporting to a second directory gives the same bytes; and a
control case per refusal fails for its own reason.

## 3. Kinds and attributes as library data; environments as declarations — blocks: engine

**Today.** Component kinds are profile data. Target kinds and
artifact kinds are not: the schema fixes `github-release`,
`homebrew-tap`, `npm-registry`, `go-module-proxy`,
`cloudflare-worker` and seven artifact kinds
(`pkg/kdl/schemas/map/artifacts.kdl`), and the generic target object
carries one platform's fields (`route`, `main`) beside a registry's
(`access`, `dist-tag`). An `env` is a child of one target with its
channel repeated per target.

**Change.**

- Target kinds and artifact kinds are declared by profiles, each with
  the attributes it takes. The built-in kinds move into the profiles
  that own them.
- `environment` becomes a declaration of the repository: the channels
  it follows, its platform, `proven-in`, the apply permission, and
  attributes. A target's `env` entry keeps the target's own
  attributes.
- The same mechanism serves binding and resource kinds (item 4): it
  is one capability — a library-declared kind with typed attributes —
  and should be built once. Whether the schema language can express
  attributes a library declares, or needs an open attribute bag with
  vetting in `map-model`, is the first thing to find out, because it
  decides the size of this item.

**Done when.** No platform's name appears in a schema, a generated
reader or a model crate; the tern fixture's
map reads the same after its targets move to library kinds; and a
map naming a kind no library declares fails `vet map`.

## 4. Bindings and resources as data — blocks: migration

**Today.** A runtime dependency is visible to relmap only as an edge
with no name and no attributes. The one inference that produces such
edges, `terraform-bindings`, is a hand-written line scan in
`map-model/src/infer.rs` for `<kind>_…binding` blocks, which neither
motivating repository writes. Generators and readiness need each
binding's name, kind, reference and attributes, so both repositories
keep a topology parser (1,782 and 3,154 lines).

**Change.**

- `binding` and `resource` declarations in the map
  (`62_platforms.md`), with kinds as library data. A binding kind
  fixes its edge kind, whether it orders delivery, and whether it
  resolves to a component or a resource. Bindings produce the edges
  the inference was meant to.
- The Terraform text scan is deleted.
- An owned file carries the declared bindings out to Terraform as
  JSON variables, written and drift-checked by `relmap files`.

**Done when.** Skerry's stack, declared as bindings, yields the same
service order its tool computes today, and its unchanged generators
produce byte-identical output from the file relmap writes.

## 5. Withdrawal — blocks: migration

**Today.** Both repositories' tools can roll a channel back, writing
a marker `{from, to, marked_at}`. relmap has no equivalent: a lower
version after a higher one fails `vet changelog`, and a version
cannot be declared twice.

**Change.** A release record may carry `withdrawn`, with a reason.
Like `sealed`, it is not content and leaves the release's identity
unchanged. A withdrawn release is skipped when the current release of
its line and channel is computed (item 1) and is listed in the
manifest. The next release of the line must still be higher than the
withdrawn one.

**Done when.** A fixture changelog with a withdrawn newest release
exports a manifest naming the previous release and listing the
withdrawn version, and `vet changelog` passes on it.

This item is what decision C5 costs. If C5 is not adopted, the item
is dropped and rollback needs another home.

## 6. A fixture harness for more than one binary — blocks: engine

**Today.** `tests/tools/relmap-fixtures` knows three binaries by flag
(`--relmap`, `--kdlith`, `--stub`) and two case kinds that name them.
The stub replays a recorded reply chosen by a tool's first one or two
arguments; the 504 `argv` files beside the recordings are read by
nothing.

**Change.**

- Binaries under test are named: `--bin NAME=PATH`, any number, and a
  case's kind names one.
- The stub chooses a reply by the whole argument vector, with the
  `argv` file as the key, and fails a call that matches no recording.
  Platform commands differ in their later arguments, and "this
  mutating command was not called" must be assertable.

**Done when.** A case runs a binary other than relmap against a
scripted tool whose two recordings differ only in a late argument,
and a case asserts from the stub's log that a named command was
never invoked.

## 7. Rule evaluation — blocks: engine (the guard), migration

**Today.** `reference/rules_checks` documents `rule`, `check cycles`
and `check undeclared-import` and says a violation is an error. No
code evaluates any of them (`12_ground-truth.md`). The feature is
documented and absent.

**Change.** Implement the three as `vet map` findings with codes of
their own, over the graph relmap already builds.

**Done when.** The tern fixture's `libraries-below-tools` rule has a
control case that plants a violating dependency and fails with the
rule's code; relmap's own map carries the guard rule of
`20_layer.md`; and Stadga's Go module rule is expressible as a rule.

This item has value with no layer at all: it is a documented feature
that does not work.

## 8. Mutating actions in the run half — blocks: apply

**Today.** Nothing marks an action as changing something outside the
repository. `network #true` is advice the planner uses under
`--offline`; a label is opt-in, not consent. As a result a remote
action is treated like any other: a task finished earlier in the same
invocation is reused instead of run (`run-exec/src/earlier.rs`), a
gate may run it speculatively and cancel it, and an interrupt sends
TERM and then KILL after five seconds.

**Change.** An action may declare that it mutates. Such an action
runs only when named, is never reused, never run speculatively and
never retried; on interrupt it is signalled once and waited for, up
to a grace the action declares; and its record says so. The built-in
`wrangler-deploy` and `terraform-apply` carry the mark, so every
mutation path the libraries ship is visible the same way.

**Done when.** A fixture case shows a mutating stub action that
ignores TERM for longer than the default grace is waited for rather
than killed, and one shows it is not reused within an invocation.

## 9. relmap maps and releases itself — blocks: migration

**Today.** relmap's own map declares no component, no line, no edge
and no rule. It has no changelog, no tag and no toolchain file;
eleven crates say `0.1.0` and three say `0.3.2`. Its map declares,
on purpose, that the workspace commits no lockfile. No consumer pins
relmap: each uses whatever is on the developer's path. A manifest
contract between two tools is meaningless while one of them has no
versions.

**Change.** relmap adopts itself: a line for the command line and
its crates, lines for the engine and each adapter when they exist, a
changelog, tags, a toolchain file. The schema identities of item 2
are tied to relmap's releases in its changelog. The no-lockfile
choice is reversed: every direct dependency is pinned exactly, but
transitive ones float, including everything beneath the git-pinned
kdlith revision, and one of those floating edges already decides the
key order of relmap's JSON (`74_debt.md`, item 5). A tool that others
pin, and that will hold write credentials, has to build the same
twice.

**Done when.** `relmap version tools/relmap` answers from relmap's
own changelog, and a consumer's map can pin relmap to a release.

## 10. Drafting release records — blocks: migration (Skerry)

**Today.** A release record is written by hand, with a required
summary and paragraph. Decision C1 gives Skerry twelve lines and
Stadga eighteen; one change to a shared package needs a record per
line it reaches, twice where a prerelease is promoted.

**Change.** A verb that writes the release records a branch needs:
for every line with pending changes on a channel, a record at the
next version including them; for a promotion, a stable record that
`promotes` the named prerelease. It writes drafts for review and
decides nothing a person would not otherwise type.

**Done when.** On a fixture with a shared package reaching several
lines, one invocation writes one valid record per line.

## 11. Pinned tools from other repositories — blocks: migration

**Today.** A tool built from another repository's git revision is
provisioned by a shell one-liner inside a recipe's `run` step
(`map/run.kdl`, the `kdlith` tool); what a `run` step produces is not
checked against anything; moving pins resolve into a lock that is not
committed, so two machines can resolve differently.

**Change.** A recipe step that builds from a git revision or fetches
a release asset with a digest, and a committed tool lock.

**Done when.** A consumer's map provisions `deliver` and one adapter
at pinned releases, and two machines get the same store keys.

## What is not a prerequisite

- **Non-SemVer versions.** Deferred (C7).
- **A wider channel model.** Not needed: channels are already
  declared per repository, and environments follow them.
- **A baseline concept.** Not needed: a first record at the live
  version makes the first plan empty.
- **`decide` without git.** Not needed: the engine does not use
  `decide`.
