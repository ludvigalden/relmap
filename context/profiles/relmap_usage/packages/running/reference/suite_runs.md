# Running suites

`relmap test` runs a suite (`reference/test_suites.md` of the authoring
profile) through the test action it binds, in **batches**: one
invocation of the suite's engine, one task. What sets a suite apart
from a plain test action is that relmap knows which cases it handed the
engine and holds the engine to them.

A suite is a candidate of a request when `--only` and `--kind` leave its
action in. A request narrowed to actions bound to no suite has no
candidate, and nothing below applies to it.

## Which cases run

A request **selects** cases: each selected case has at least one reason,
and what was left out, or could not be decided, is said. Sources produce
cases and are unioned; filters, labels and exclusions then remove some.

| Source                    | Selects                                                                                            |
| ------------------------- | -------------------------------------------------------------------------------------------------- |
| `PATH…`                   | the cases each path reaches as if it had changed; a directory stands for everything below it       |
| `--changed [--base REF]`  | the cases reached by the paths that differ between the base and the work tree, untracked included  |
| `--paths-from FILE` / `-` | the same, from `STATUS<TAB>PATH` lines as `git diff --name-status` prints them                     |
| `--case NS.SUITE::ID`     | that case; it runs although a label covers it                                                      |
| `--suite NS.SUITE`        | every case of the suite; a suite declared `whole deny` (the default) also needs `--whole "REASON"` |
| none                      | everything under the current directory: only suites declared `whole allow` accept that             |

The base of `--changed` is `--base`, else the merge base of `HEAD` with
the branch's upstream, else with `origin/HEAD`; with none of them the
request is refused (`RELMAP-REQ013`). In a listing, `A`, `M`, `T` and
`D` take one path; `R` and `C` take the old and the new one, and a
rename counts as the old path deleted and the new one added. Paths are
read from the repository's root. A listed path that does not exist and
is not marked deleted is `RELMAP-REQ002`. A change source with no
changed path selects nothing (`nothing-selected`, exit 3). The changed
paths are also what the plain test actions of the request are asked
about, as a hook's staged paths are.

A changed path reaches a case for one of these reasons:

| Reason       | The path                                                                                                                              |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| `uses`       | matches a path or pattern the case `uses`                                                                                             |
| `exercises`  | is, or lies in, what the case `exercises`; or lies in a unit from which a unit the case exercises is reached, with the chain in `via` |
| `defined-at` | is the file that defines the case, or lies in its definition directory                                                                |
| `requires`   | matches the `inputs` of a provider the case requires, directly or through `needs`; `via` names the provider                           |
| `engine`     | lies in a unit the suite's action is attached to, or matches the suite's `engine` patterns: every case of the suite                   |
| `named`      | (no path) the request names the case or its suite                                                                                     |
| `unscoped`   | (no path) the request names nothing and the suite allows that                                                                         |
| `scope`      | (no path) something in the suite's scope changed, nothing finer is known, and the suite is declared `whole allow`                     |

The chain of an `exercises` reason runs from the changed unit to the
exercised one over `build`, `contract`, `data`, `generates`, `ships`
and `runtime` edges: `["pkg/base","build","pkg/core","build","svc/api"]`.
A `tooling` edge is not followed. A path that is gone counts for the
nearest unit at or above it.

Then, in this order:

1. `--tag TAG` keeps the cases carrying the tag or one that descends
   from it, `--covers ID` those that cover the id; several values of one
   filter keep either, two filters keep what both keep. A case a filter
   drops is `excluded by=filter`. A filter is no source.
2. A case under a suite `label` is `excluded by=label`, with the label's
   reason, unless the request says `--with NAME` or names the case.
3. A case a suite `exclude` covers is `excluded by=declaration`; one the
   request leaves out with `--exclude NS.SUITE::ID=REASON` is
   `excluded by=request`. The reason is required (`RELMAP-REQ014`) and
   follows the last `=`.

Every excluded case is in the selection's records and in the summary's
`exclusions`, grouped by who excluded it and why. Cases named with
`--case`, `--suite`, `--tag` or `--covers` alone run no plain test
action: those have no cases.

### What cannot be decided

relmap never guesses and never widens by itself. What it cannot decide
is an **unresolved** entry of the suite; the run executes what was
selected and then ends withheld (`RELMAP-EXE051`, cause
`selection-unresolved`, exit 3), naming each entry and what resolves
it.

| `why`                 | The situation                                                                                                                                                                | Resolved by                                             |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------- |
| `scope-only`          | a changed path lies in the suite's roots, its action's `inputs` or its `uses`, is no case's definition and under no `complete` promise, and the cases' relations are partial | a `complete` promise for the path, or a whole-suite run |
| `base-unknown`        | a path in the suite's scope is gone: nothing recorded what depended on it                                                                                                    | a whole-suite run                                       |
| `topology-changed`    | a document under `map/` changed: nothing recorded how the suite read before                                                                                                  | a whole-suite run                                       |
| `opaque`              | the request reaches a suite that declares no discovery and may not run whole unasked                                                                                         | a whole-suite run, or `whole allow`                     |
| `dangling-dependency` | a case depends on a path that is not there                                                                                                                                   | fixing the case or what it names                        |

The relations of a statically discovered suite are **partial**: any
case may depend on something nobody stated. That is why a changed path
in scope that only one case claims still leaves the suite unresolved
unless the suite promises, with `complete "GLOB"…`, that for such paths
the stated relations are all there is. Under a `complete` promise a
changed path no case claims affects none, and the suite's record notes
it (`unclaimed-in-scope`). A suite declared `whole allow` selects every
case with the reason `scope` instead of leaving an entry.

A **whole-suite run** is one that selects every case the suite's labels
and exclusions leave. The suite's record and the summary's
`whole_suites` say by what right: `named` (with the reason given),
`reasoned` (each case has a reason of its own, as when the engine
changed), `scope` or `unscoped`. It makes `scope-only`, `base-unknown`
and `topology-changed` entries moot; they are kept, marked
`resolved-by-whole-run`. Under `whole deny` it is asked for with
`--suite NS.SUITE --whole "REASON"`.

### Every changed path is accounted for

Each path of a change source or typed in the request ends in one class,
written as a `seed` record:

| Class          | Meaning                                                                                                                            |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `attributed`   | it gave a case a reason, lies in a candidate suite's scope and was handled above, or a plain test action of the request selects it |
| `untested`     | a map declaration `untested "REASON" { … }` covers it; listed with the reason                                                      |
| `unattributed` | none of these: the run is withheld (`RELMAP-EXE052`, cause `seed-unattributed`, exit 3), whatever else passed                      |

A lockfile or a toolchain pin belongs in a suite's `engine` patterns or
a provider's `inputs`; prose belongs under `untested`.

A complete selection that holds no case ends `vacuous`
(`nothing-selected`, exit 3): the summary says `"complete":true,
"selected":0`. A gate may accept that pair; relmap does not turn it
into exit 0.

### What a request must get right

| Code            | Refused (exit 2)                                                                   |
| --------------- | ---------------------------------------------------------------------------------- |
| `RELMAP-REQ008` | `--suite` names no suite the request can run                                       |
| `RELMAP-REQ009` | `--case` or `--exclude` names no case: not `NS.SUITE::ID`, or the suite holds none |
| `RELMAP-REQ010` | `--tag` names a tag no facet declares                                              |
| `RELMAP-REQ011` | no source, and a candidate suite is declared `whole deny`                          |
| `RELMAP-REQ012` | `--suite` names a `whole deny` suite without `--whole "REASON"`                    |
| `RELMAP-REQ013` | the change source does not read: no base, a listing that is missing or malformed   |
| `RELMAP-REQ014` | `--exclude` without a reason                                                       |
| `RELMAP-REQ018` | `--work` with any of these flags: a work run selects by path only                  |

### Identity

`selection_id` is a BLAKE3 digest over the selection: per suite, what is
known of it and each case that is not unaffected with its state and
reasons. Two requests with one `selection_id` selected the same cases
for the same reasons, in whatever order they named them. `plan_id` is a
digest over the plan's tasks, each with its members and, for a batch,
the units and cases it hands the engine.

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
- one `selection` record per case that is not unaffected, before the
  tasks: `suite`, `case`, `state` (`selected`, `excluded`,
  `unresolved`), `origin`, and `reasons` (each `kind`, `path`, `change`,
  `via`), or `by` and `reason`, or `why`; an entry about a path or the
  suite itself has `case` null, `subject`, `why` and `resolved`;
- one `seed` record per changed or typed path: `path`, `change` (`A`,
  `M`, `D`), `class`, `reason`;
- one `suite` record per candidate suite: `discovery` (`mode`, `source`,
  `key`, `engine`, `engine_version`, `deps`), `whole` (`no`, `named`,
  `reasoned`, `scope`, `unscoped`), `notes` where there are any, and
  `counts` (`discovered`, `selected`, `unaffected`, `excluded`,
  `unresolved`, `dispatched`, `started`, `completed`, `not_run`);
- the `summary` record gains `selection_id`, `plan_id`, `selection`
  (`complete`, `selected`, `unresolved`, `unattributed`, `removed`),
  `exclusions` (each `suite`, `by`, `reason`, `count`, `cases`),
  `whole_suites` (each `suite`, `whole`, `reason`), `execution` (the
  case counts of the run), `unreconciled_suites`, `run_id` and
  `evidence`.

A run no suite is a candidate of writes none of these.

The human view prints, before the tasks, one line per candidate suite
with its counts, each selected case with one line per reason, each
excluded case with who excluded it and why, and each unresolved entry;
past twenty selected cases of one suite it prints their number instead
and leaves the list to the records. After the tasks it prints one line
of case counts per batch and each case that did not pass.

    suite demo.scenarios  discovered 5 (static)  selected 1  unaffected 4  excluded 0  unresolved 0
      selected alpha.case
        exercises svc/api via svc/base (build) svc/core (build)

`relmap plan test` takes the same sources, filters and exclusions, runs
nothing, prints every selected case with its reasons and, under each
batch, what it hands the engine; with `--json` it writes the
`selection`, `seed` and `suite` records, gives each batch's `task`
record `suite` and `batch` (`units`, `opaque`, `cases`), and its `plan`
record `plan_id` and `selection_id`.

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
