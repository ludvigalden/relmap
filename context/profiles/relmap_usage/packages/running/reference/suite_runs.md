# Running suites

`relmap test` runs a suite (`reference/test_suites.md` of the authoring
profile) through the test action it binds, in **batches**: one
invocation of the suite's engine, one task. What sets a suite apart
from a plain test action is that relmap knows which cases it handed the
engine and holds the engine to them.

A suite is a candidate of a request when `--only` and `--kind` leave its
action in. A candidate the request reaches (no path, or a path in the
units its action is attached to, its roots, its action's `inputs` or its
own `uses` and `engine` patterns) has its cases selected; one the
request does not reach selects none and is listed with `selected 0`.

## What the engine is handed

| `select` | `{cases}` expands to               | The batch holds            |
| -------- | ---------------------------------- | -------------------------- |
| `case`   | one argument per selected case id  | exactly those cases        |
| `group`  | one argument per group holding one | every case of those groups |
| `suite`  | nothing                            | every case of the suite    |

`{cases.file}` is a file in the task's scratch directory with the same
units as JSON lines: a header `{"type":"select","protocol":1,"suite":…,
"batch":…,"units":N,"selection":"blake3:…"}`, then `{"id":…}` per unit.
A `select case max=N` suite gets at most `N` units per batch, and a
selection too long for one command line is cut into several; batches of
one suite are numbered `NS.ACTION@.#1`, `#2`, ….

## Reconciliation

When a batch's process has ended, what it reported is compared with what
it was handed. A parser's test `name` is read as the case id. Each row
makes the task a tool error, which withholds the verdict (exit 3):

| Code            | Cause             | The engine                                                   |
| --------------- | ----------------- | ------------------------------------------------------------ |
| `RELMAP-EXE061` | `case-missing`    | was handed a case and reported nothing for it                |
| `RELMAP-EXE062` | `case-unexpected` | reported a case it was not handed; the record is not adopted |
| `RELMAP-EXE063` | `case-duplicate`  | reported one case more than once; neither record is kept     |
| `RELMAP-EXE065` | `case-skipped`    | skipped a case it was handed                                 |

The task's own rules stand beside these: no test executed is `vacuous`,
a failing exit with every case passed is `nonzero-no-findings`, and a
failed case under a green exit fails the run (exit 1). Reconciliation
never repairs: it picks no winner among duplicates and adopts no
stranger.

Every case of a batch ends in exactly one record:

| Status    | Written by | Meaning                                                          |
| --------- | ---------- | ---------------------------------------------------------------- |
| `passed`  | the engine | every check of the case held                                     |
| `failed`  | the engine | the case found a defect in what it tests                         |
| `skipped` | the engine | the engine chose not to run it: withholds                        |
| `not-run` | relmap     | there is no record of the engine's; `reason` says why: withholds |

`not-run` reasons: `no-terminal-record` (the batch ended normally
without one), `case-duplicate`, `batch-error` (an exit the form does not
list, a signal, unreadable output), `interrupted` and `not-started` (the
batch was killed or the run interrupted), `prerequisite-failed`, and
`batch-skipped`.

**A selected case that did not run is never passed over.** Whatever
keeps a suite's action from running (the map disables it, it carries a
label nobody asked for, another action subsumes it, a gate blocks it,
it needs the network offline, an `outcome skip` rule matches) leaves its
selected cases `not-run (batch-skipped)`, with the skip's own reason as
`detail`, and the run withheld (`RELMAP-EXE058`, cause `batch-skipped`).
`--allow-skip` does not change that. The same skips keep their listed,
non-withholding meaning for an action no suite binds.

A suite with no `discover` is **opaque**: relmap cannot know what it
holds, so nothing can show that a case was silently not run. Its
reported cases stand as records, a skipped one still withholds, and the
summary names the suite under `unreconciled_suites`, so a green run over
it is not mistaken for a reconciled one.

## Records

With `--json`, beside the records of any run:

- a batch's `task` record gains `suite`, `cases` (counts: `dispatched`,
  `widened`, `passed`, `failed`, `errored`, `skipped`, `not_run`) and, in
  `provenance`, `binaries`: each file a task it needs handed it through
  a capture, with its `blake3` digest;
- one `case` record per case after its batch's task record: `suite`,
  `case`, `batch`, `selected`, `status`, `reason`, `duration_ms`,
  `checks`, `origin`, `synthesised` (true where relmap wrote the record),
  and `detail` where there is one; the records of cases no task was made
  for follow the tasks, with `batch` null;
- one `suite` record per candidate suite: `discovery` (`mode`, `source`,
  `key`, `engine`, `engine_version`, `deps`), `whole`, and `counts`
  (`discovered`, `selected`, `unaffected`, `excluded`, `unresolved`,
  `dispatched`, `started`, `completed`, `not_run`);
- the `summary` record gains `selection_id`, `selection` (`complete`,
  `unresolved`, `unattributed`, `removed`), `exclusions`, `whole_suites`,
  `execution` (the case counts of the run), `unreconciled_suites`,
  `run_id` and `evidence`.

A run no suite is a candidate of writes none of these.

The human view prints one line per candidate suite before the tasks,
one line of case counts per batch after them, and each case that did not
pass.

## The evidence tree

A test run with a candidate suite keeps a directory of its own, by
default `$XDG_STATE_HOME/relmap/runs/<run-id>/` (else
`$HOME/.local/state/relmap/runs/<run-id>/`), mode 0700, never inside
the repository. `--evidence DIR` names the parent; `--no-evidence` keeps
none, and the summary then says `"evidence":"none"`.

```text
<run-id>/
  run.json          the request, relmap's version, the commit and whether the tree was dirty,
                    map_local, selection_id, and the summary (written last)
  selection.ndjson  the selection's records
  journal.ndjson    every batch's task and case records as each batch ended, then the rest
  tasks/<task>/     cases.in (the selection file), stdout, stderr: all of each
```

The run id is `<UTC yyyymmddThhmmssZ>-<pid>-<8 hex>`. The journal is
flushed record by record, so a run that is killed leaves what had
happened; a `run.json` without a `summary` member is a run that never
finished, and the next run under the same parent names each such run in
a note. relmap prunes nothing. The tree holds absolute paths and whatever
the engine printed: it is local output.

## The tracked-write guard

In a git work tree, relmap records the paths git shows modified or
untracked, each with a hash of its content, before the suites run (after
it has written the owned files it is declared to own), and reads them
again after the last task. A path that entered or left the set, or whose
content changed, is reported by a task record `tracked-tree` with the
cause `tree-modified` (`RELMAP-EXE071`), and the run is withheld: an
engine that rewrites a case file or a golden has not tested what is
committed. Paths under `map.local/` are relmap's own and are left out.
