# tern: map and changelog declarations for the fixture suite

`tern` is a fictional repository used by relmap's fixture suite. It holds a
Rust workspace, a pnpm workspace, and a root Go module in one tree. The
snapshot is `main` at HEAD `c0ffee…0030`, after a feature branch was
squash-merged and its commit refs were corrected.

Every `.kdl` file here validates against relmap's schemas in
`pkg/kdl/schemas/map` and `pkg/kdl/schemas/changelog`. The files under
`expected/` are hand-derived outputs for queries relmap does not yet
implement; they define the behaviour those queries must reproduce.

## Layout

| Path | Role |
|---|---|
| `sources.kdl` | Resolves `$relmap` to the repository's built-in profile library (`pkg/kdl`). |
| `map/*.kdl` | The repository map. Every file's root is `repo tern { … }`, contributing to one identity. `repo.kdl` is the entry. |
| `changelog/config.kdl` | The changelog configuration: a changelog-schema document layered over the built-in core defaults. |
| `changelog/changes/YYYY/MM/DD/<slug>.kdl` | One change per file, dated by the UTC committer date of the newest commit it referenced when written. A rewrite re-points the refs and never re-dates the file. |
| `changelog/releases/YYYY/MM/DD/<line>-<version>.kdl` | A release record in flat form. |
| `changelog/releases/YYYY/MM/DD/<line>-<version>/release.kdl` + `<component-path>.kdl` | A release record in directory form, with curated per-component notes. |
| `changelog/rewrites/YYYY/MM/DD/<slug>.kdl` | Commit-ref corrections after an amend or a squash. |
| `changelog/changes/2026/09.lock.rkyv` | A month lock. **Not committed**: see "Locks" below. |
| `changelog/versions/<component-key>/<version>.json` | The per-version commit maps the pre-commit hook regenerates. |
| `fixtures/history.tsv` | The synthetic commit graph: parents, committer time, changed paths, subjects. |
| `fixtures/tags.txt` | The remote tags CD sees, each on its release commit, with their identity annotations. |
| `expected/*` | Hand-derived outputs of relmap queries at HEAD. |
| `scenarios/feature-ledger-v2/` | The feature-branch tip before the squash, with its original hashes. |
| `scenarios/no-release/` | HEAD at `…0003`, before any release was sealed, with the expected whole-history coverage. |
| `scenarios/metadata-window/` | tern 0.4.0 and 0.5.0 released, a maintenance release 0.3.1 dated after them, and a two-release metadata window, with the expected metadata export. |
| `scenarios/markdown-tiers/` | notify with fourteen stable releases, two candidates and a maintenance release, with the expected `CHANGELOG.md` showing every proximity tier. |
| everything else | Minimal synthetic manifests and source stubs. They exist so that every `touches` path and every required input matches a file. |

## Commit hashes

All hashes are synthetic and 40 hex characters long. Main-line commits are
`c0ffee` + zeros + a four-digit sequence (`…0000` to `…0030`).
Feature-branch commits are `f00d` + zeros + two digits (`…01` to `…05`).
`fixtures/history.tsv` is the single source. Every `commit`, `sealed at`,
`replace`, and `fallback` hash in `changelog/` either appears in it or
resolves through a rewrite record. `…0017` appears in `history.tsv` as an
amended-away commit that is not an ancestor of HEAD. `f00d…01`–`05` were
squashed away and exist only as raw refs.

## Locks

Locks are **rkyv binary archives**, named `<family>/<YYYY>/<MM>.lock.rkyv`
(month) or `<family>/<YYYY>.lock.rkyv` (year). A repository commits its
locks, but this fixture holds none: a lock is generated, and committed
bytes would only go stale. The lock cases write each lock in their own
scratch tree with `relmap lock regenerate`.
`changelog/changes/2026/09.lock.example.md` describes what the September
archive contains.

A lock is a copy of its period's sources, never the only copy:

- Every read re-hashes the locked sources. A lock that is cut short,
  corrupted, written by a different relmap build, or older than its
  sources is passed over for the sources, so it never changes an answer.
- There is no lock schema versioning and no migration logic. Such a lock
  is re-created by `relmap lock regenerate` or by the hooks; a read never
  writes one.
- `changelog/config.kdl` therefore sets only `locks granularity=month`.

## Scenario at HEAD

- **Uncovered commit.** `…0029 build(deps): bump vite` matches no exemption.
  It reaches line `api` through `apps/console` and the `ships` edge, so
  `expected/coverage.json` fails and `expected/decide-main.json` blocks
  both api channels. Tern is not blocked.
  - **Fix:** add `changelog/changes/2026/10/21/console-vite-bump.kdl` with
    `category dependencies`, `impact public`,
    `touches "apps/console/package.json"`, and
    `commit "c0ffee0000000000000000000000000000000029"`. Api then releases a
    patch on top of whatever else is pending. The commit also changes
    `pnpm-lock.yaml`, but a change touches only what the map claims: the
    lock file is a manifest of the workspace, not of a unit, so the bump
    is declared through the package that requested it, and coverage
    suggests exactly that path.
  - **Exemption trap:** under the subject `chore(deps): bump vite`, the
    built-in scoped `chore` exemption would match the `chore(deps): ` form,
    and the bump would ship undeclared. Exemptions match subjects only, so
    a releasable dependency bump must use a non-exempt type such as
    `build(deps)`.
  - **No last release:** with no sealed release anywhere, every commit from
    `…0000` on is in scope. `initial import` becomes uncovered, and the
    merge `…0014` needs the clean-merge exemption or a reference. The
    remedy is to adopt history by migrating the last historical release as
    a sealed record.
- **Propagation.** `expected/affected-ledger-round-rs.json` follows
  `pkg/rs/ledger/src/round.rs`. The `-internal` variant shows the same walk
  with nothing release-required. Two more walks, against the pending changes:
  - `api-contract-pagination` (breaking): the `api-contract` input reaches
    `services/api` directly over a `contract` edge, which gives a major bump
    to `3.0.0`. `pkg/es/client` and `apps/console` are rebuilt only. Api is
    ordered after notify, with migrations first.
  - `tern-gen-theme-tokens` (public): the `tokens` input releases site-docs.
    Through console and `ships`, it also releases api at patch. tern-gen is
    rebuilt only.
- **Shared parts.** `pkg/go/internal/wire` is a part of both go-sdk
  (`.`, the root module) and `tools/syncd` (declared in `map/units.kdl`).
  `expected/affected-go-wire.json` follows a hypothetical public fix to it:
  go-sdk releases a patch and syncd is rebuilt. `syncd-batch-size` touches
  `tools/syncd/main.go`, also a part of both, so `…0027` reaches line
  go-sdk in `expected/coverage.json`; its internal impact releases nothing.
- **Lock check.** `expected/lock-suggest.json` lists September as the only
  closed period. Once its lock is written, `relmap lock --check` reports it
  valid. A lock cut short, written by a different relmap build, or older
  than an edited September change reports `recreate` with that reason,
  never a version error, while coverage and `latest` still equal
  `expected/coverage.json` and `expected/latest.json`.
- **`reason: line`.** No version file here uses it. It would appear if a
  releasable with no path from the changed units (for example a
  `pkg/es/docs-viewer`) joined line `tern`.
- **Amend correction.** `ledger-internal-cache` was drafted against
  `…0017`, committed 2026-10-13 UTC, so it sits in `10/13`. Rewrite
  `rc1-amend` (`10/15`, the date of its target `…0018`) maps the ref to
  `…0018` and leaves the change where it is.
- **Squash correction.**
  `scenarios/feature-ledger-v2/expected/refs-check-on-main-before-correction.json`
  is the state at `…0024`. Commit `…0025` clears it: it adds two rewrites
  and regenerates the preview's version files. It neither moves nor edits
  the change files: they stay in `10/17` and `10/18`, the dates of their
  original branch commits. The preview record (`10/18`) therefore never
  predates its changes. The rewrite records themselves sit in `10/19`, the
  date of their target. `ledger-v2-explicit` (`mode=manual`) maps the two
  refs the operator knew, `f…02` and the preview's seal `f…04`.
  `ledger-v2-squash` (`mode=fallback`) re-points every other ledger-v2
  change ref, here `f…01` and `f…03`. Explicit pairs are applied first, so
  the fallback only sees what they leave.
- **No release.** `scenarios/no-release/` is HEAD at `…0003`: tern 0.3.0 is
  recorded but not yet sealed, and nothing else is released. With no
  boundary, the whole history is in scope, so
  `scenarios/no-release/expected/coverage.json` reports `initial import` as
  uncovered and fails.

## Presented versions

`relmap version <component>` prints the version a build presents: the
line's latest release on the targeted channel (or the line's initial
version before any release), plus at most one marker. `+unknown.<hash>`
means a change that needs the component's release is in no release of
its line; the hash covers those changes' content. A bare `+unknown`
means a commit on the line since its last release is referenced by no
change. `+dirty` means the build was forced on this device with
`--force`, and wins over `+unknown`. On main:

| Component | Presents | Why |
|---|---|---|
| `content/docs` | `1.5.0+unknown.3b8dd7a17211` | `tern-gen-theme-tokens` and `ledger-v2-migrate-command` need a site-docs release; none includes them (`expected/version-docs.json`) |
| `services/api` | `2.7.0+unknown.6fdd3f1f5edd` | `api-contract-pagination` and `tern-gen-theme-tokens` are unreleased, and `…0029` is uncovered on line api |
| `tools/tern` | `0.3.0` (`0.4.0-rc.2` on rc) | every change needing a tern release is in rc.2 or the preview, and nothing on the line is uncovered (`expected/version-tern.json`) |
| `.` (go-sdk), `pkg/es/runtime`, `services/notify` | `0.9.0`, `1.2.0`, `1.0.0` | nothing unreleased reaches them as release-required, and their lines are covered |

Changes that only rebuild a component, such as the tern-line changes
reaching docs through tern-gen, do not make it unknown. A forced build
stays `+dirty` until a newly declared change needs its release.
`scenarios/unknown-undeclared/` adds `…0031 fix(notify): retry jitter`
with no change record, so notify presents a bare `1.0.0+unknown`.
Finding uncovered commits needs git: when git is not on PATH, or the
tree is in no git repository (a build from a source archive), they are
not looked for and every build is at least a bare `+unknown`; an
unreleased change still supplies its hash. Any other git failure is an
error.

## Exports

`relmap export --out DIR --target T` writes changelog data for pipelines,
embedding tools and readers, one file per target, and never runs git.
With no `--target` it writes all four:

| Target | File | Holds |
|---|---|---|
| `ndjson` | `changelog.ndjson` | A header line, then each kept release followed by the changes attached to it |
| `index` | `changelog.index.json`, with the NDJSON | The byte range of every NDJSON line, lookups by commit, version, date and component, and the NDJSON's size, line count and BLAKE3 hash |
| `metadata` | `changelog.metadata.json` | For each line, its current release and a window of its last stable releases, each with its summary and connected commits |
| `markdown` | `CHANGELOG.md` | The kept releases for readers, one `# <line>` section per line, newest first, in proximity tiers |

The NDJSON keeps every stable release and each line's current release,
the newest record on a channel that is not ephemeral. On main tern's
current release is `0.4.0-rc.2`; it carries every change since 0.3.0,
while `0.4.0-rc.1`, the ephemeral preview and es-runtime's beta are left
out (`expected/export-default.ndjson`, and its index
`expected/export-default.index.json`). `--component services/api` keeps
only the records that reach the API (`expected/export-api.ndjson`).
Commit refs are resolved through the rewrite records alone, so
`ledger-internal-cache` lists `…0018`, not the amended `…0017`.

The metadata window is the last five stable releases of each line on
main (`expected/export-metadata.json`). `scenarios/metadata-window/`
sets `metadata { window 2 }`, releases 0.4.0 (promoting rc.2) and 0.5.0
(the ledger-v2 changes) on 2026-10-22, and backports a closed-pipe fix
to a `maintenance/0.3` branch as 0.3.1 on a channel marked
`maintenance=#true`. tern's window is then 0.5.0 and 0.4.0: 0.3.0 falls
out, prereleases take no slot, and 0.3.1 takes none although, as the
newest record of the line, it is the current release
(`scenarios/metadata-window/expected/export-metadata.json`). 0.5.0's one
connected commit is the squash commit `…0023` the ledger-v2 refs are
re-pointed to. A metadata-only export reads change records only for
their commit refs. The scenario's history adds `…0031`–`…0036`, with the
maintenance branch merged back into main.

### Markdown

`CHANGELOG.md` keeps the same releases as the NDJSON
(`expected/export-default.md`). A release shows its curated items under
their category labels, in configuration order, then the summaries of
changes no item covers, then the migration notes of its changes;
internal changes without an item are left out. Authored text is written
as it is, with LF line endings and no trailing spaces. Seals and commit
refs are never shown, so sealing a release leaves the file unchanged. A
current prerelease is marked with its channel and lists everything it
carries since the last stable release: on main, rc.2 lists rc.1's
changes and its own CSV fix.

Each line's releases fall into three tiers by their position among the
line's stable releases, newest first:

- the current release, and the two newest other stable releases, in
  full: summary, paragraph, sections and migration notes;
- stable releases down to the tenth: the summary and a flat list of
  entries;
- older ones: a single line each under "Older releases".

A current prerelease takes no stable position, and a maintenance release
takes its position by date like any other. On main no line has more
than two stable releases, so `scenarios/markdown-tiers/` gives notify
1.1.0 to 1.12.0, the candidates 1.3.0-rc.1 (promoted to 1.3.0) and
1.13.0-rc.1, and the maintenance release 1.4.1 dated after 1.9.0
(`scenarios/markdown-tiers/expected/export.md`). The candidate is
current; 1.12.0 and 1.11.0 are in full; 1.10.0 to 1.4.0, with 1.4.1
between 1.10.0 and 1.9.0, are condensed; 1.3.0 and older are single
lines. The scenario's history adds `…0031`–`…0060`, with a
`maintenance/1.4` branch merged back into main.

`--tree` also writes `changelog/<line>/<version>.md`, one file per kept
release, each in full (`expected/export-tree/`). It leaves
`CHANGELOG.md` byte for byte as it is without the option and never
deletes a file an earlier run wrote.

Exports detect no branch. `--branch NAME` names the branch the export
is for, so a preview cut on that branch counts as its line's current
release, in every target. `scenarios/feature-ledger-v2/` with the
records main added after the fork removed is the feature tip, where rc.1
is tern's last candidate: given `--branch feature/ledger-v2`, the preview
is current and lists rc.1's changes with its own
(`scenarios/feature-ledger-v2/expected/export.md`); without it, rc.1 is
current and the preview is left out
(`scenarios/feature-ledger-v2/expected/export-without-branch.md`).
`--component` keeps the releases that reach the named components, with
their curated notes.

A repository can keep the file committed with `markdown path="…"` in
`changelog/config.kdl` (`../valid/markdown-committed/`). The hooks then
regenerate it after the version files, writing it only when its bytes
change; the pre-commit and post-rewrite hooks stage it with them, and
`relmap map --check` fails when it differs from what the changelog
renders. The committed file is always rendered without a branch or a
component filter. Do not edit it by hand: the next releasing commit or
`relmap map` overwrites it. Change the release and change records
instead.

## Rewrite modes

There is one record per mode, and the mode constrains the record's shape:

| Mode | Children | Example |
|---|---|---|
| `hook` | `replace` pairs only, written by the post-rewrite hook | `changelog/rewrites/2026/10/15/rc1-amend.kdl` |
| `manual` | `replace` pairs only, written by the operator | `changelog/rewrites/2026/10/19/ledger-v2-explicit.kdl` |
| `fallback` | exactly one `fallback` with a `changes` scope, no `replace` | `changelog/rewrites/2026/10/19/ledger-v2-squash.kdl` |

Every replaced commit stores its UTC committer date (`committed=` on a
`replace` pair or a fallback's `replaced` child), so a rewrite never needs
to re-date a change. Resolution does not depend on the mode: all live
records' `replace` pairs form one map, applied before any fallback.

## What the fixture demonstrates

| Behaviour | Where |
|---|---|
| Seals and deferrals are not content: they leave a version's identity unchanged and regenerate no version file | the comment above every `sealed at` and `defer` in `changelog/releases/**` |
| A rewrite never re-dates a change | `changelog/changes/2026/10/13/ledger-internal-cache.kdl`, `…/10/17/ledger-v2-schema.kdl`, `…/10/18/ledger-v2-migrate-command.kdl` |
| A part may belong to several components | `map/units.kdl` `unit "tools/syncd"`, `expected/affected-go-wire.json` |
| A line's first release takes its declared initial version; bump kinds do not apply, so first-release version files record `"bump": "initial"` | `map/lines.kdl` |
| The UTC committer date, not the author date, places a file | `changelog/changes/2026/10/13/ledger-rounding.kdl` |
| The Go line owns bare `v` tags | `map/lines.kdl` `line go-sdk` |
| Only sealed, non-ephemeral releases bound coverage | `changelog/releases/2026/10/18/tern-0.4.0-rc.2.kdl`, `scenarios/no-release/` |
| Only sealed releases are published, each at its release commit (the newest first-parent commit touching its record), and each tag names that commit | `fixtures/tags.txt`, `scenarios/sealed-releases/` and the `decide-sealed-releases`, `decide-unreleased-code`, `decide-tag-moved` cases |
| Strict length limits counted in graphemes (49/249/72) | the core defaults imported by `changelog/config.kdl` |
| Impact defaults to public | the core defaults imported by `changelog/config.kdl` |
| A rewrite's mode constrains its children | `changelog/rewrites/**`, see "Rewrite modes" |
| A fallback needs a changes scope | `changelog/rewrites/2026/10/19/ledger-v2-squash.kdl` |
| rkyv locks are re-created when invalid | `changelog/config.kdl`, `map/repo.kdl` class `changelog-lock`, `expected/lock-suggest.json` and the `tern-lock-*` cases |
