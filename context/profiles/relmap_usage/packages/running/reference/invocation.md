# Invocation

relmap is one binary. Run it from the repository root holding `map/`
and `changelog/`; every verb that reads them also accepts `--root

<DIR>` to name that root instead. The default is the current
directory, except for the run verbs (`check`, `fix`, `test`,
`install`, `run`, `plan`) and `relmap tools`, which take the nearest
directory at or above the current one that holds `map/`, so they can
be run from anywhere inside the repository; their paths are read from
the current directory. `relmap store` reads no repository and takes no
`--root`. A `--root` that cannot be opened is a usage error: the run
prints `relmap: cannot open root <DIR>: <reason>` and exits 2.

## What a run reads

A verb that reads the map reads the documents under `map/`, then the
documents under `map.local/` when that directory exists (an
uncommitted sibling holding local overrides; `map.local/tools.lock.kdl`
is not one of them), and the files of the areas the map declares:
nothing outside an area is read. A run that read a local document says
so on stderr, `relmap: note: map.local/ applies: <paths>`, and a JSON
document carries the same paths as `map_local`.

## Index options

Two options steer the changelog index. They are written before the
verb (`relmap --jobs 4 vet changelog`), are not listed in any verb's
own help, and are accepted only before a verb that can run the
changelog index: `vet`, `list changelog`, `list releases`, `list refs`,
`refs`, `changes`, `rewrites`, `affected`, `fingerprint`, `pending`, `versions`, `version`,
`coverage`, `map` (not `map suggest`), `decide`, `explain`, `export`,
`lock suggest` and `hook run`. Before any other verb (`check`,
`tools`, `store`, …) either is a usage error (exit 2); so is it before
`config` and `latest`, which read the changelog configuration and the
release documents themselves and never run the index.

| Option       | Does                                                                                                       |
| ------------ | ---------------------------------------------------------------------------------------------------------- |
| `--jobs <N>` | index the changelog with this many workers (default: the available parallelism)                            |
| `--trace`    | trace the changelog index to stderr: each phase, each document with the worker that read it, and a summary |

`--trace` lines start with `trace:`; a run of the changelog index
prints, for example, `trace: index phase 1 of 2: rewrites workers=8
documents=3`, one `trace: index worker=<n> family=<family>
path=<path>` line per document, and a closing summary. A verb that
reads the map or the changelog loads each of them once and only when
it needs it; `--trace` ends with `trace: session map=<n> config=<n>
index=<n>`, how many times the run read the map (its documents, the
walk of its areas and their classification), the changelog
configuration and the changelog index, each `0` or `1`. `--help` (or
`-h`) and `--version` (or `-V`) print and exit 0.

## Output

Verbs that report facts write one line per fact, sorted, and end with
a summary line (`refs check total=27 resolved=27 unresolved=0 unused=0
misfiled=0`,
`pending 5 changes`). Where a verb accepts `--json`, it instead
writes one JSON document carrying every fact; the document opens with
a `"schema"` and a `"query"` envelope naming the verb, and a verb that
reads the map adds `"map_local"`: `null`, or the sorted paths of the
`map.local/` documents the map was read with (a run verb's summary and
`plan` records hold `[]` rather than `null`). `relmap
affected` always writes one JSON document; `relmap export` writes
files and prints nothing on success. The run verbs are the
exception: their human view (a table of tasks, the skips, the
findings and a summary line) goes to stderr, and stdout carries
records alone, one JSON record per line under `--json`
(`reference/run_verdicts.md`).

## Exit codes

| Code | Meaning                                                                                                                                                               |
| ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | the run is clean, or a test run whose every test action the map disables                                                                                              |
| 1    | findings, or a load failure (an unreadable declaration, a git command that failed, a file that must be re-created)                                                    |
| 2    | a usage error: clap's own, or an argument naming no usable path                                                                                                       |
| 3    | a run verb's verdict is withheld, partial or vacuous, or a verb that reads commits ran into the cut of a shallow checkout: the result cannot vouch for what was asked |

## Diagnostics

Findings are printed to stderr in one shape:

    <level>[<code>]: <message>
      --> <site>

`<level>` is `error`, `warning` or `info`. An error fails the run
(exit 1); a warning or info never does. `<code>` is a stable
`RELMAP-*` identifier from the registry the binary carries
(`reference/exit_and_error_codes.md`); some conditions' severity can
be set by the map's own configuration. `<site>` is the document or
path the finding names. Load failures that no registered code covers
print one `relmap: <reason>` line and exit 1.

## How git is read

relmap never fetches, tags, commits, pushes or builds. It reads the
repository's commit history with git when a verb needs commits
(`cat-file`, `rev-list`, `log`, `diff-tree`, `merge-tree`), reads a
remote's tags through `git ls-remote` (`relmap decide`, `relmap
explain`), and stages what a hook wrote through `git update-index`.
A verb that needs git fails closed when git cannot serve it: the run
prints `relmap: <git failure>` (coverage appends `; coverage needs
git`, decide and explain append `; decide reads tags through git and
never fetches`) and exits 1. `relmap version` alone degrades instead
of failing — see `reference/presented_version.md`. A shallow checkout
is not a git failure: the verbs that read commits say what they could
not see and exit 3 (`reference/verbs.md`, "Shallow checkouts").
