# Exports

`relmap export --out <DIR>` writes changelog data for pipelines and
embedding tools, and two documents of what the map declares and what
should be live. It runs no git: a repository without git history
exports the same files. It prints nothing on success and exits 0; a
target relmap does not export is a usage error
(`relmap: html is a future target and cannot be exported yet; the
targets are ndjson, index, metadata, markdown, graph and delivery`,
exit 2).

## Targets

With no `--target`, the four changelog targets (`ndjson`, `index`,
`metadata`, `markdown`) are written; `graph` and `delivery` are
written only when named. `--target` is repeatable, or takes a
comma-separated list.

| Target     | File                                                | Holds                                                                                                                                                                  |
| ---------- | --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ndjson`   | `changelog.ndjson`                                  | one JSON record per line: a header line (`kind: "header"`) naming the schema, the categories and the export scope, then one record per release and per included change |
| `index`    | `changelog.index.json` (plus the ndjson it indexes) | lookups over the records: `by_date`, `by_version`, `by_commit`, `by_component`, `ranges`, and the embedded `ndjson`                                                    |
| `metadata` | `changelog.metadata.json`                           | per release line: the line's current release (channel, date, version, whether it is stable) and the line's stable versions, as many as the configured window           |
| `markdown` | `CHANGELOG.md`                                      | the rendered changelog, one section per line                                                                                                                           |
| `graph`    | `graph.json`                                        | what the map declares about structure: components, edges, inputs, targets, artifacts and lines                                                                         |
| `delivery` | `delivery.json`                                     | desired state: each delivery that should be live, its version and build, and one total order                                                                           |

In the index, `ranges` holds one `[offset, length]` pair per ndjson
line, header included: the line's first byte and its length in bytes,
without the newline. The `by_*` lookups give line positions, counted
from 0 for the header, that index `ranges`.

A line's current release is the newest dated of its channels'
current releases (each channel's release of highest precedence), over
the channels that are not ephemeral; with `--branch`, a preview the
branch cut counts too. A maintenance release of an older version dated
after a newer one is therefore current. The version window holds the
stable (no-prerelease) versions.

## Schema identities

Every JSON file names its shape in a `schema` member:

| File                      | `schema`                                     |
| ------------------------- | -------------------------------------------- |
| `changelog.ndjson`        | `relmap.changelog/1.0`, in the header record |
| `changelog.index.json`    | `relmap.changelog-index/1.0`                 |
| `changelog.metadata.json` | `relmap.changelog-metadata/1.0`              |
| `graph.json`              | `relmap.graph/1.1`                           |
| `delivery.json`           | `relmap.delivery/1.1`                        |

An identity is `relmap.<document>/<major>.<minor>`. A minor adds
members, and a reader ignores members it does not know; removing,
renaming or changing the meaning of a member is a new major, in a
breaking release of relmap. A reader given another name or major
stops before doing any work. `CHANGELOG.md` carries none.

## The graph document

`graph.json` holds what the map declares and infers about structure,
and nothing else; bindings, resources and routes are not in it:

- `components`: each component by `path`, with its `kinds`, its
  `line` when it is in one, its `id` when it has one, and each of its
  `claims` (`dimension`, `kind`, `id` when the kind reads one);
- `edges`: each edge by `consumer`, `dependency` and `kind`, with its
  `origins`, each a `kind` (`artifact`, `binding`, `declared`, `input`,
  `manifest` or `produced-by`) and the `name` it carries when it
  carries one (the source artifact, the binding kind, the input, the
  manifest's kind), and its `ordering` where a binding orders it;
- `inputs`: each input's `name`, `kind`, the components that read it
  (`consumers`) and whether it is delivered before its consumers' code
  (`before_code`);
- `targets`: each target's `name`, `kind` and `environments` (`name`,
  `deployment`, `channel`, and since 1.1 `promote`, the environment it
  is promoted from or null, `approval`, `environment` or `none`,
  `soak`, `0s` without one, and `drift`, `report` or `reconcile`);
- `artifacts`: each artifact's `name`, `kind`, `component` or `part`,
  the artifact it is made `from`, and its `deliveries` (`target`, and
  `channel` when the delivery names one);
- `lines`: each line's `name`, `channels` and `members`.

## The delivery document

`delivery.json` holds what should be live. For every line, on every
channel it declares that is not ephemeral, its current release there
(its record of highest precedence that is not yanked; since 1.1, a
yanked release is never delivered) is delivered: each artifact of each
member with a version file of that release, to each target the
artifact goes to on the channel, once for each environment the target
binds to the channel, or once on the channel for a target that
declares no environment. Each delivery has:

- `id`: `<artifact>@<target>/<environment>`, or
  `<artifact>@<target>:<channel>` for a target with no environment;
- `component`, `line`, `channel`, `version`;
- `artifact` (`name`, `kind`), `target` (`name`, `kind`), and
  `environment` (`name`, `deployment`) where the target has one;
- `build`: the identity of the version whose build this is. An
  artifact declared `version-embedded=#false` and rebuilt at the same
  commit as the line's previous version on a channel that is not
  ephemeral is that version's build, followed back as far as it holds,
  so a stable release that promotes a prerelease and adds no change
  carries the prerelease's build;
- `after`: the deliveries it directly follows, on its channel and in
  its environment: those of the artifact it is made `from` and of
  artifacts of components its component builds on, within its
  release, and those of each line its line goes after over a
  `runtime` edge;
- `before_code`: each input its component consumes that is delivered
  before code, with its `files` (`path`, and the BLAKE3 `hash` of its
  bytes).

`order` lists every delivery's `id` once, each after the ones it
follows, ties by `id`.

The versions and builds come from the release records and the
committed version files under `changelog/versions/`, whose rebuild
commits are taken as written. The document is not written, and
neither is any other target the run selects, when the map or the
changelog fails `vet` (each finding is reported with its code), when
a version file the changelog derives is missing (`RELMAP-GEN002`) or
differs from what it derives in anything but its commits
(`RELMAP-GEN001`), or when the lines cannot be put in delivery order
(`RELMAP-DEC003`, naming the cycle); the export then exits 1. Run
`relmap map` to bring the version files up to date.

## The tree block

`graph.json` and `delivery.json` carry `tree` (`commit`: the commit
HEAD names) when the export runs in a git work tree whose HEAD names
a commit, read from the repository's files (a loose or packed branch
ref, or a detached HEAD) without running git, and leave it out
otherwise.

## Markdown tiers

`CHANGELOG.md` opens with the title `# Changelog` and renders each
line's releases newest-first, under `## <line>` when more than one
line is shown. The line's current release renders in full; when it
is a stable release, the two newest stable releases below it also
render in full; stable releases in positions three to ten render
condensed (heading, summary, one bullet); from position eleven each
release is one line under an `Older releases` heading. Prose and
list items are wrapped at spaces to 80 columns, continuation lines
indented under their list marker. A link is never split, nor is a
code span unless it holds spaces and fits on no line, each line it
continues on then starting at column 0, where markdown formatters
print it; a longer unbroken word stands alone on its own line. A prerelease that is not the
current release renders in date order and takes no stable position.

With `--tree`, each release the markdown keeps is also written in
full to `changelog/<line>/<version>.md`, under `# <line>`.

## Scoping

| Flag                      | Does                                                                                                                                                                             |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--include-pending`       | keep the changes not released yet (ndjson and index): on no channel that is not ephemeral, nor by a preview `--branch` cut                                                       |
| `--component <COMPONENT>` | keep only the records that reach the component (ndjson, index, markdown); repeatable. With no `--state`, one component also names the build whose state is computed, without git |
| `--direct-only`           | with `--component`, keep only changes that touch a named component themselves, not through a dependency                                                                          |
| `--state <FILE>`          | the state of the build the export is embedded in: the output of `relmap version --json`; it is recorded in the ndjson header                                                     |
| `--branch <BRANCH>`       | the branch the export is built on; never detected. A preview release cut on it can be the current release of its line                                                            |

The scope a run used is recorded in the ndjson header record
(`scope.components`, `scope.direct_only`, `scope.include_pending`)
beside the state (`state.unknown`, `state.dirty`,
`state.undeclared_evaluated`, `state.undeclared`, and
`state.short_hash` where the state carries one).

## Formatting

Every file is UTF-8 with LF line endings and ends with a newline.
Object keys are sorted by their UTF-8 bytes at every level, and
numbers are integers.

- `changelog.ndjson` is compact: one record per line, no spaces, in
  a fixed order (the header, the pending changes when included, then
  each release followed by its changes). Editing one record changes
  only that record's line.
- `changelog.index.json` and `changelog.metadata.json` are
  pretty-printed: two-space indentation, one key or value per line,
  empty arrays and objects as `[]` and `{}`. Editing one value changes
  only that value's lines. Each `ranges` pair takes four lines. A
  record whose length changes moves the offsets of every later
  record, so their `ranges` lines change too.

## Determinism

The same tree, declarations and flags produce byte-identical files:
worker count, path, locale and time zone do not enter the output.
Re-exporting to a second directory and comparing the files
byte-for-byte is the intended smoke check. `graph.json` and
`delivery.json` are pretty-printed like the index and carry no path,
clock or device-local state; an array is in the order this page
gives, or by name or path where none is given.

## The deploy documents

`relmap deploy` (`reference/verbs.md`) reads and writes five
documents, each with the identity rules above; their full examples
are the contract oracles under `tests/fixtures/contract/deploy/` of
relmap's repository. Keys are sorted at every level.

| Document            | `schema`                   | Written by                                                           |
| ------------------- | -------------------------- | -------------------------------------------------------------------- |
| the plan            | `relmap.deploy-plan/1.1`   | `deploy plan --json`; read by `deploy apply --plan`                  |
| `live-<env>.json`   | `relmap.deploy-probe/1.0`  | `deploy probe --json`; read by `deploy plan --live` and `--evidence` |
| `result-<env>.json` | `relmap.deploy-result/1.2` | `deploy apply --json`; read by `--evidence`                          |
| the input document  | `relmap.deploy-input/1.1`  | relmap, for a deploy task (`$RELMAP_DEPLOY_FILE`)                    |
| a probe's answer    | `relmap.deploy-live/1.1`   | a deploy action's probe; relmap reads every 1.x                      |

The plan holds `head`, `branch`, `remote`, `now`, `probed`, `to` (the
version a break-glass plan rolls to, which `deploy apply` judges with
again, or null), the `environments` in order (`name`, the environments
it comes `after`, `approval`, `apply`, its `deployments` and, since
1.1, its `follow_ups`: each follow-up's `action`, `target`, `optional`
and `with`, whether it runs once the environment is delivered; with
`--env`, the environments it promotes from are listed too, with
`apply: false`, and only the environments asked for have their
deployments in `order` and `deployments`), the total `order`,
`counts` by state, and each deployment: its `target` (`name`, `kind`,
`action`), `environment` (`name`, `deployment`, `channel`,
`settings`, `promote`, `drift`), `line`, `component`, `channel`, the
target `version`, `build`, `built` (the release's
built digest, present only when it keeps one), `tag`, `build_commit`
and `release`, `pending`, the `artifact` (`name`, `kind`, `files` with each file's
`sha256` from the tag, the `image` by digest, and its `sources`),
`before_code`, what is `live` with `probed_at`, and the judgement:
`state` (`deploy`, `live`, `waiting`, `blocked`, `error`, `unprobed`),
`direction` (`forward`, `back`, `reconcile`), `reason` (a `waiting`
deployment whose probe answers its target build `pending` has
`probe-pending`), `until`,
`after`, `waits_on`, `approval`, `prepared` and `code` (the code of
every `blocked` and `error` item). An environment's `apply` is true
when it holds a `deploy`, or a promotion with no soak waiting on a
`deploy` of the same build in this plan, or an optional follow-up the
plan was asked to run (`--with`). `deploy apply` deploys a
deployment only at the plan's `version` and `build`.

A probe document holds `head`, `environment`, `probed_at`, `drift`
and each deployment's `id`, target `version` and `build` (judged on
what the probe found, so a prepared plan is the one an apply would
deploy), `live`,
`prepared` (`path`, `version`, `build`, or null) and `task` (`exit`,
`seconds`). Beside it, `deploy probe --prepare DIR` leaves for each
prepared deployment `DIR/<id>/plan` (the plan file),
`DIR/<id>/prepared.json` (the `prepared` object) and
`DIR/<id>/plan.txt` (what the plan form printed, every secret value
masked, for a reviewer to read before approving); `DIR/<id>/` is made
private (mode 0700), since a saved plan can hold a stack's values in
clear.

A result document holds `head`, `environment`, `started_at`,
`finished_at`, `complete` (every deployment `deployed` or `live`) and
each deployment's `id`, `outcome` (`deployed`, `live`, `pending`,
`waiting`, `refused`, `failed`, `unverified`), `direction`, `version`, `build`,
`previous`, `live`, `reason`, `code` and the `tasks` it ran (`form`,
`exit`, `seconds` and, since 1.2, `log`: the `run_id` and the
`stdout` and `stderr` files what it printed is kept in, null where
nothing is). Besides the plan's reasons, `reason` is one of
`file-digest-differs`, `environment-refused` (another deployment's
file differs, so nothing is applied), `live-changed`, `target-changed`,
`prepared-mismatch`, `plan-failed`, `apply-failed`, `probe-failed`,
`not-live-after-apply` and `after` (a deployment it follows was not
deployed, or a form failed before it). Since 1.1 it holds the
environment's `follow_ups` in order: each one's `action`, `outcome`
(`ran`, `failed` or `skipped`), `reason` for a skipped one
(`not-asked`, `nothing-deployed`, `environment-incomplete` or
`follow-up-failed`), `exit` and `seconds`.

A `live` answer may carry `built`, the digest its stamp holds; one equal
to the target's `built` makes the deployment `live` (`reference/deployments.md`
of the authoring profile, "The built digest").

`pending` is the outcome of a deployment whose target build the probe
answers `pending`, `probe-pending` its reason: handed over by this
apply (its `tasks` hold the apply form) or by an earlier one (nothing
ran but the probe). It is neither `complete` nor a finding. Every
document's `live` may carry `state: pending`, with the `version` and
`build` that wait.

The input document holds `form`, `id`, `target` (`name`, `kind`),
`environment` (`name`, `deployment`, `channel`, `settings`), `line`,
`component`, `channel`, the `version`, `build`, `tag` and
`build_commit` the form is handed, `built` (the release's built digest,
present only when it keeps one), `direction`, `previous` (`version`
and `build` the probe saw live, or null), `pending` (since 1.1: the
`version` and `build` the probe saw handed over and pending, which a
deploy that moves past it replaces, or null), the `artifact` as the
plan carries it with each file's local `path` under `--files`,
`before_code`, and `notes` (since 1.1: the release notes of the
version handed, as data and as `markdown` and `text`, or null when
none is; the authoring profile's `reference/deployments.md`).
