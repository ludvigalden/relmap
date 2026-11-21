# Exports

`relmap export --out <DIR>` writes changelog data for pipelines and
embedding tools. It reads no git: a repository without git history
exports the same files. It prints nothing on success and exits 0; a
target relmap does not export is a usage error
(`relmap: html is a future target and cannot be exported yet; the
targets are ndjson, index, metadata and markdown`, exit 2).

## Targets

With no `--target`, every target is written. `--target` is
repeatable, or takes a comma-separated list.

| Target     | File                                                | Holds                                                                                                                                                                  |
| ---------- | --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ndjson`   | `changelog.ndjson`                                  | one JSON record per line: a header line (`kind: "header"`) naming the schema, the categories and the export scope, then one record per release and per included change |
| `index`    | `changelog.index.json` (plus the ndjson it indexes) | lookups over the records: `by_date`, `by_version`, `by_commit`, `by_component`, `ranges`, and the embedded `ndjson`                                                    |
| `metadata` | `changelog.metadata.json`                           | per release line: the line's current release (channel, date, version, whether it is stable) and the line's stable versions, as many as the configured window           |
| `markdown` | `CHANGELOG.md`                                      | the rendered changelog, one section per line                                                                                                                           |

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

An identity is `relmap.<document>/<major>.<minor>`. A minor adds
members, and a reader ignores members it does not know; removing,
renaming or changing the meaning of a member is a new major, in a
breaking release of relmap. A reader given another name or major
stops before doing any work. `CHANGELOG.md` carries none.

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
Re-exporting to a second directory and comparing the four files
byte-for-byte is the intended smoke check.
