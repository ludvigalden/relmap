# Invocation

relmap is one binary. Run it from the repository root holding `map/`
and `changelog/`; every verb that reads them also accepts `--root

<DIR>` to name that root instead. The default is the current
directory, except for the run verbs (`check`, `fix`, `test`,
`install`, `run`, `plan`) and `relmap tools`, which take the nearest
directory at or above the current one that holds `map/`, so they can
be run from anywhere inside the repository; their paths are read from
the current directory. `relmap tools exec` takes no `--root`: it runs
from the nearest root, which is what a shim relies on. `relmap store`
reads no repository and takes no `--root`. A `--root` that cannot be
opened is a usage error: the run prints `relmap: cannot open root
<DIR>: <reason>` and exits 2. Some verbs take several roots in one
invocation; Several roots, below.

## What a run reads

A verb that reads the map reads the documents under `map/`, then the
documents under `map.local/` when that directory exists (an
uncommitted sibling holding local overrides; `map.local/tools.lock.kdl`
is not one of them), and the files of the areas the map declares:
nothing outside an area is read. A run that read a local document says
so on stderr, `relmap: note: map.local/ applies: <paths>`, and a JSON
document carries the same paths as `map_local`.

A verb reads every document it finds, however many: a changelog only
grows, and no count of records stops a run. What stays bounded is one
document (16 MiB) and the imports of one reading (4,096 in all, and
64 documents in one chain), so that imports that multiply end. Past a bound the run fails
with `KDLITH-SRC003`, which names the bound and what to do.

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
release documents themselves and never run the index. With several
roots (Several roots, above) both go to every root, and how many
roots run at once is `--max-roots`, written after the verb, not
`--jobs`.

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

## Several roots

Eleven verbs run over several repositories in one invocation:
`install`, `check`, `test`, `coverage`, `tools install`, `tools
doctor`, `tools list`, `vet map`, `vet changelog`, `refs check` and
`list repositories`. On these verbs `--root <DIR>` may be repeated,
and `--roots <PATTERN>`, also repeatable, names every root a pattern
matches.

A pattern is an absolute path with exactly one `*`, which stands for
any run of characters within one path segment: `/home/user/*`,
`/repos/rel*`. It matches directories, never recursively, and of those
only the ones that hold the directory the verb reads:

| Verb                                                                              | A pattern matches directories holding |
| --------------------------------------------------------------------------------- | ------------------------------------- |
| `install`, `check`, `test`, `coverage`, `tools …`, `vet map`, `list repositories` | `map/`                                |
| `vet changelog`, `refs check`                                                     | `changelog/`                          |

A relative pattern, one with no `*` or more than one (`**` and
`/repos/*/*` included), and one holding `?`, `[` or `]` are usage
errors, and so is a pattern that matches no such directory: one
`relmap: --roots <PATTERN>…` line, exit 2, and nothing runs. A layout
two levels deep is two patterns, or one per owner.

Every root is made canonical, as a single `--root` is, and a root
reached twice runs once: a symbolic link to a checkout and the
checkout are one root, named by the checkout's path. The roots are
ordered by that path.

**One root, however it was named, is the verb as it always was**: a
pattern that matches one directory, or `--root` repeated for one
directory, writes what `--root <DIR>` writes and exits as it exits.
What follows holds from two roots up.

- Each root runs in a process of its own: the same relmap with the
  same arguments and that root as its single `--root`. One root's
  failure never stops another.
- Positional paths are refused (exit 2): they are read from the
  current directory and belong to one repository. The tool names
  `tools install` takes are not paths and go to every root. Every
  other option goes to every root unchanged, `--jobs` and `--trace`
  included.
- A root named with `--root` that cannot be opened is that root's
  failure, not the invocation's: the other roots run.
- No root reads standard input.

`--max-roots <N>` is the most roots that run at once. The default is
the available parallelism for `tools install`, `tools doctor`, `tools
list`, `vet map`, `vet changelog`, `refs check` and `list
repositories`, and 1 for `install`, `check`, `test` and `coverage`: a
run already fills `--max-tools` with tool processes, and `--max-tools`
stays each root's own limit. Two roots that pin the same tool install
it once: the second waits for the store's entry and takes it
(`reference/tools_and_store.md`). `--jobs` is not this bound: it
remains the changelog index's worker count, in every root.

### Output

Each root's output is kept whole and written root by root, in root
order, whatever order the roots ended in. Before a root's output one
line goes to stderr, `root <DIR>`; then that root's stderr; and its
stdout goes to stdout. After the last root one line goes to stderr:

    roots total=3 clean=2 findings=0 withheld=1 unopened=0

`clean`, `findings` and `withheld` count the roots by what each
counted as (below); `unopened` counts those whose own exit was 2.

Under `--json` every JSON object a root wrote to stdout carries
`"root": "<DIR>"` (added as its last member, or set where the object
has one already) and is written on one line: a record of the run and
tools verbs as it was, the one document of any other verb folded onto
a line, its members in the order the root wrote them. The stderr lines are as without
`--json`. Last comes one record:

    {"type":"roots","exit":3,"roots":[{"root":"/home/user/ctxmod","exit":0,"state":"complete"},{"root":"/home/user/relmap","exit":3,"state":"vacuous","cause":"no-tasks","counted":0}]}

`exit` is the invocation's exit. Each root has its own `exit` (`null`
where its process was ended by a signal or never ran), for `install`,
`check` and `test` the `state` of its summary record and its `cause`
where it has one (`reference/run_verdicts.md`), and `counted` where
the root counted as something other than its exit. Without `--json`,
`install`, `check` and `test` write no records, as on one root.

### The exit code

1. A malformed invocation (a pattern that is none or matches nothing,
   positional paths, a `--max-roots` that is no count of 1 or more)
   exits 2 and runs nothing.
2. Each root counts as its own exit, with two exceptions:
   - a root whose exit is 2 (it could not be opened, or its map does
     not read) counts as 3, and so does one ended by a signal or never
     run: the invocation was well formed, and that root's result
     vouches for nothing;
   - for `install` only, a root whose summary is `vacuous` with the
     cause `no-tasks` counts as 0: its map declares no install action.
     `relmap install` on that root alone still exits 3.
3. The exit is 3 if any root counts 3, else 1 if any counts 1, else 0.

An interrupt (SIGINT, SIGTERM, SIGHUP) is passed on to the roots that
are running, which end as an interrupted run ends; no further root
starts (`relmap: not run: the invocation was interrupted` under its
`root` line), every root still reports, and the exit follows the rule
above.

`fix`, `run`, `hook` and `store` stay single-root: several roots there
are a usage error that says why in one line (`relmap: fix takes one
root: …`). Every other verb takes one `--root` as before and knows no
`--roots`.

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

A reader that closes stdout early (`relmap list cases | head -3`)
ends the output, not the verb: what is left to print is dropped
silently and the verb exits as it would have. Any other failure to
write stdout is said once on stderr.

## Exit codes

| Code | Meaning                                                                                                                                                               |
| ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | the run is clean, a test run whose every test action the map disables, or a test run that executed no test where the map holds the tree to no committed test code     |
| 1    | findings, or a load failure (an unreadable declaration, a git command that failed, a file that must be re-created)                                                    |
| 2    | a usage error: clap's own, or an argument naming no usable path                                                                                                       |
| 3    | a run verb's verdict is withheld, partial or vacuous, or a verb that reads commits ran into the cut of a shallow checkout: the result cannot vouch for what was asked |

Over several roots the exit is made of the roots' exits (Several
roots, The exit code): there any verb can exit 3.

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

relmap itself never fetches, tags, commits, pushes or builds. It
reads the repository's commit history with git when a verb needs
commits (`cat-file`, `rev-list`, `log`, `diff-tree`, `merge-tree`),
reads a remote's tags through `git ls-remote` (`relmap decide`,
`relmap explain`, `relmap deploy`) and, for `relmap deploy apply`,
the tip of the plan's branch there, and stages what a hook wrote
through `git update-index`. An action a map declares does what its
commands do: the `kubernetes.gitops-commit` deploy action, which
`relmap deploy apply` runs, commits and pushes to the repository its
deployment names.
A verb that needs git fails closed when git cannot serve it: the run
prints `relmap: <git failure>` (coverage appends `; coverage needs
git`, decide and explain append `; decide reads tags through git and
never fetches`) and exits 1. `relmap deploy` exits 3 instead when it
cannot read the remote's tags or branch (`reference/verbs.md`,
"Deployments"). `relmap version` alone degrades instead of failing —
see `reference/presented_version.md`. A shallow checkout is not a git
failure: the verbs that read commits say what they could not see and
exit 3 (`reference/verbs.md`, "Shallow checkouts").
