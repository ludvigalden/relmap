# Fit with what relmap has

A served thing is a **tool** of the **store**, declared in a **run
library**, resolved by a **pin** against **versions**, installed by a
**recipe**, recorded in the **local lock**, printed by **`tools path`**
and collected by **`store gc`**. There is no "asset" noun, no second
store, no second lock and no second declaration language. What is new
is listed below, and nothing else is.

## Reused as it is

| Concept                                              | Used for                                                   |
| ---------------------------------------------------- | ---------------------------------------------------------- |
| `tool`, `version`, `provide recipe`, `when`          | the carried library's declarations, unchanged (A1)         |
| `fetch` with `sha256`, `sha256-from`, `signature`    | the download and its trusted digest                        |
| `unpack`, `bin`, `{version}`, `{os}`, `{triple}`     | laying out the entry and naming what is served             |
| `versions git\|json`, range pins (`versions.rs`)     | open ranges and the range syntax of a request              |
| the store, its entry lock and completion mark        | one copy per version, installed once, never half-installed |
| the download cache by digest                         | rebuilds and `--offline`                                   |
| `map.local/tools.lock.kdl` and its guard             | locking a request's choice per repository                  |
| `--offline`, `--frozen`, `--refresh`, `--no-install` | the same meaning for a request                             |
| `tools path` and the `relmap-tools/1` records        | the serving interface, with fields added                   |
| `tools doctor`                                       | reports a served tool, probes included                     |
| `store gc`, `store ls`, `store verify`               | served entries, with the hold file added                   |
| `RELMAP_BIN "{relmap}"`                              | how a task's consumer finds the relmap of the run          |

## New

| Change | Where                                                                                                                                            | Kind                          |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------- |
| A1     | `--library FILE\|-` on `tools path`; vetting a document as a carried library (the restrictions of `20_declaring.md`), one new `RELMAP-RUN` code  | verb flag, vet rule           |
| A2     | `accept "RANGE"`, `versions recipes`, `bytes` in the tools schema (`pkg/kdl/schemas/map/run.kdl`), and `key=` beside `keyring=` for a signature  | schema                        |
| A3     | the locked, installed, listed rule for a request; the lock's `accept`, `library` and `chosen` fields                                             | `tool-store` resolution, lock |
| A4     | no `tofu` for a served entry; a mark of every file; the check at every serve; `--verify full`; a new `RELMAP-TOOL` code, `tool-digest-untrusted` | `tool-store`, diagnostics     |
| A5     | the content key of a served entry                                                                                                                | `tool-store` key              |
| A6     | `NS.TOOL@RANGE` requests; a root found or not; all-or-nothing output; the record's added fields; the hold file and `gc`'s respect for it         | CLI, records, `maint.rs`      |
| A7     | `RELMAP_STORE` for a task given `{relmap}`                                                                                                       | task environment              |
| A8     | `carries-library` (deferred)                                                                                                                     | schema, resolution            |
| A9     | `file` beside `bin` (deferred)                                                                                                                   | schema                        |

New codes are numbered when built, after main's.

## Not a provider

A served tool is not a fifth `provide` kind. The four (`host`, `env`,
`recipe`, `build`) say how a map's tool is had; serving is who asks
and with what declaration. A served tool has exactly one way to be
had, `provide recipe`, and A1 refuses the others.

## Where Stadga's Spectral stands

Stadga's Spectral was checked against this design and does not belong
in it. Its version is the one the workspace's lockfile resolves, its
integrity the lockfile's, its install pnpm's store, and its rulesets
the workspace's `node_modules`. Serving it from relmap's store would
download a second Spectral beside the one pnpm installed, out of reach
of those rulesets. What it needs is a provider that resolves an
executable the repository's package manager installed (the workspace's
`node_modules/.bin`), so that a map can say "the Spectral the workspace
installs" without depending on the caller's `PATH`. That is a fifth
`provide` kind, for a map's own tool, and a change of its own. Nothing
here precludes it, and a carried library refuses it (A1), since what a
workspace installed is no shared, checked copy.

## Fit with the layering

The proposal's rule is that each layer knows the one below it and
nothing above (`../proposal/00_overview.md`). #54 broke it: relmap's
library knows webprobe's builds. Here relmap knows no consumer.
webprobe knows relmap's carried-library grammar and its records, which
is a layer knowing the one below it.
