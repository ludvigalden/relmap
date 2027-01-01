# Running suites

`relmap test` runs a suite (`reference/test_suites.md` of the authoring
profile) through the test action it binds, in **batches**: one
invocation of the suite's engine, one task. What sets a suite apart
from a plain test action is that relmap knows which cases it handed the
engine and holds the engine to them.

A suite is a candidate of a request when `--only` and `--kind` leave its
action in. A request narrowed to actions bound to no suite has no
candidate, and nothing below applies to it.

## What is known of a suite's cases

Selection reads an index of each candidate suite: its cases, where each
is defined and what each depends on.

| The suite declares  | `relmap test`, `relmap discover`                                   | `relmap plan test`, `relmap list cases`                                                               |
| ------------------- | ------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------- |
| a static enumerator | relmap enumerates the cases itself (`static`)                      | the same                                                                                              |
| an engine discovery | the engine lists them (`engine`), unless its listing is cached     | the cached listing (`cache`), or `not-discovered`                                                     |
| both                | the engine lists them and must agree with the enumerator           | the cached listing, or the enumerator's ids alone (`coarse`): each case carries the suite's relations |
| neither             | the suite is opaque: its cases are known only from what it reports | the same                                                                                              |

An engine's discovery executes repository code, so it runs only where a
run was asked for. `plan`, `list` and `vet` start nothing and write
nothing; a plan over a suite its engine has not listed yet says so
(`not-discovered`, or `coarse` with the remedy `relmap discover
NS.SUITE`).

A discovery command may take what an action its suite's action `needs`
captured, most often the program a build made
(`{capture.ACTION.KEY}`; `reference/test_suites.md` of the authoring
profile). `relmap test` and `relmap discover` run that action before
the listing, once per invocation, with the run's own `--offline`,
`--no-install` and environment flags. It writes no record and no table
row of its own: `relmap discover` says nothing of it unless it leaves a
discovery without its command, and a test run reports it once, as the
prerequisite of the batches that need it, without running it a second
time. Where it fails, is skipped or captures no such value, the suite
is not discovered (`RELMAP-EXE040`) and the run is withheld.

`relmap discover [NS.SUITE]…` runs the engine discovery of the named
suites, or of every suite under the current directory, and nothing
else:

    $ relmap discover
    suite demo.scenarios  discovered 3 (engine)  discovery: fresh key=blake3:86040fd8…
    discover: suites=1 discovered=1 cached=0

It takes `--root`, `--offline`, `--no-install`, `--env`, `--env-allow`,
`--json`, `--evidence DIR`, `--no-evidence`, `--fail-on SEVERITY` and
`--verify`. Its findings are what the listings say of the relations the
map declares (`RELMAP-EXE090` drift, a warning; `RELMAP-EXE091`
redundant, info); `--fail-on` says the lowest severity that fails it
(default: the map's `fail-on`, else any). `--verify` runs each
discovery twice, reads nothing from the cache, and refuses an engine
whose two listings differ (`RELMAP-EXE043`). With `--json` it writes
one `suite` record per suite (`discovery` with `mode`, `source`, `how`,
`key`, `engine`, `engine_version`, `deps`; `counts`; `notes`), one
`finding` record per finding, and a `summary` record (`verb`, `suites`,
`discovered`, `cached`, `state`, `cause`, `exit`, `evidence`).

| Exit | `relmap discover`                                                                                                                                                 |
| ---- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | every suite was discovered and nothing was found at the threshold                                                                                                 |
| 1    | a finding about a declared relation reaches the threshold                                                                                                         |
| 2    | a suite nothing declares is named (`RELMAP-REQ008`), or the map does not vet                                                                                      |
| 3    | a discovery cannot vouch: it failed, its listing was refused, a case of it is unresolved, a label splits a group, or it changed the work tree: `cause` says which |

### The discovery cache

A listing is a function of files, so it is kept: under the tool store,
in a directory of this checkout (`store gc` removes it once the
checkout is gone), never in the repository. Its key is a BLAKE3 digest
over the protocol version, the suite's declaration and those of the
providers it names, the discovery command as written, the content of
each of its arguments that names a file of the repository, the path
and content of every file its `inputs` select, the path and content of
the program it runs, and each value the command took from a capture
with the content of the file that value names. A file that was touched
and not changed is the same input; an edit, an addition or a removal is
not. A program that was built again and came out different is another
key, so a rebuilt engine lists again, whether the command names it as
its program or as an argument.

`relmap test` and `relmap discover` reuse an entry only when its key is
exactly the one computed now, and say so (`discovery: cached key=…`;
`"source":"cache"` in the suite's record). Nothing ages out and nothing
is reused on a near match. An entry that does not read is discarded,
the discovery is run again, and a note says so. `plan` and `list cases`
read an entry filed for the inputs as they are, whose program is still
the file it was, and never write one. A cached listing is checked
exactly as a fresh one: a file it depends on that has gone is found
either way.

`plan` and `list cases` run no action either, so for a command that
takes captures "the file it was" is said of what was built last: the
entry names each captured value and the digest of the file it named
when the listing was made, and it matches while each of those files
still has that content. They do not ask what a build would make now. A
source of the engine that changed since the last build therefore leaves
the entry matching until `relmap test` or `relmap discover` builds
again and finds the program different; a build output that was removed
or replaced leaves the suite `not-discovered` (or `coarse`).

### What the base knew

When discovery runs (or reads its cache) on a tree that is exactly a
commit (nothing modified, nothing untracked, no document under
`map.local/` read), each suite's cases, as discovered, are also filed
under that commit. A later `--changed` request reads the cases filed
under its base, where there are any, and so does a `--paths-from`
request that names the listing's base with `--base REF`:

- a path that is gone selects the cases that depended on it at the
  base and still exist (reason `base-dependency`);
- a change under `map/` selects the cases the declarations now describe
  differently (reason `relation-changed`);
- a changed file a case `uses` with a digest (authoring profile,
  `reference/test_suites.md`, Digests) reaches the case only where the
  head's digest differs from the base's; an equal pair holds it back,
  and the suite's `notes` say so (`digest-held: PATH changed, …`). Any
  pair that cannot be compared (`one-sided`, `unreadable`, `unfiled`,
  `not-a-file`, `added`, `deleted`) selects it, as a differing one
  (`changed`) does; the `uses` reason then carries `digest`, with
  `base`, `head` and `verdict`;
- a case the base knew and discovery no longer finds is listed as
  `removed`, in the selection's records and in the summary's
  `selection.removed`.

relmap checks out no other revision and runs no discovery on one, so
cases cannot be filed for a commit after the fact: without them the
same changes leave `base-unknown` and `topology-changed` entries
(below).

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
the branch's upstream, else with the default branch on `origin` (the
one the changelog's stable channel publishes from), and the later of the
two on a branch rebased and not yet pushed, so that what came to the
default branch since is no change of the branch. What a merge of that
branch into this one, committed and not yet pushed, brought in is left
out too: a path it changed that the branch had not, where the work tree
holds it as the merged commit does. One the branch has set back counts,
also where it is again as it was at the base. With `--base` given, every
path that differs counts. With no base to be had the
request is refused (`RELMAP-REQ013`). In a listing, `A`, `M`, `T` and
`D` take one path; `R` and `C` take the old and the new one, and a
rename counts as the old path deleted and the new one added. Paths are
read from the repository's root. A listed path that does not exist and
is not marked deleted is `RELMAP-REQ002`. A change source with no
changed path, or none but those left out, selects nothing
(`nothing-selected`, exit 3). The changed
paths are also what the plain test actions of the request are asked
about, as a hook's staged paths are.

A changed path reaches a case for one of these reasons:

| Reason       | The path                                                                                                                              |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| `uses`       | matches a path or pattern the case `uses`, unless the digests of that dependency at the base and the head are equal                   |
| `exercises`  | is, or lies in, what the case `exercises`; or lies in a unit from which a unit the case exercises is reached, with the chain in `via` |
| `binds`      | is, or lies in, what the case `binds`, or lies in a unit from which it is reached, as for `exercises`                                 |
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
   drops is `excluded by=filter`. A filter is no source: with no source,
   a suite declared `whole deny` that the filters leave a case to run
   is still refused (`RELMAP-REQ011`), and one they leave none is not
   run and needs no reason. Where its cases are unknown, nobody knows
   what the filters leave, and it is refused.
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
| `scope-only`          | the same, of a suite known by its ids alone (`coarse`, in a plan)                                                                                                            | `relmap discover NS.SUITE`, then the same request       |
| `base-unknown`        | a path in the suite's scope is gone, and no cases are filed under the base: nothing recorded what depended on it                                                             | a whole-suite run, or `whole allow`                     |
| `topology-changed`    | a document under `map/` changed, and no cases are filed under the base: nothing recorded how the suite read before                                                           | a whole-suite run, or `whole allow`                     |
| `opaque`              | the request reaches a suite that declares no discovery and may not run whole unasked                                                                                         | a whole-suite run, or `whole allow`                     |
| `not-discovered`      | the suite's discovery failed or was refused; the run's cause is the discovery's own (`discovery-failed`, `protocol-violation`, …)                                            | fixing the discovery                                    |
| `dangling-dependency` | a case depends on a path that is not there; the case still runs when a source reaches it                                                                                     | fixing the case or what it names                        |
| `load-problem`        | the engine could not load a file that may hold cases                                                                                                                         | fixing the file                                         |
| `binding-drift`       | the bindings the map declares for a case are not the ones its engine derives (`RELMAP-EXE092`); the case is not run                                                          | fixing the declaration or the case                      |

The relations of a statically discovered suite are **partial**, as are
those of an engine that says so in its listing (`deps` `partial` or
`none`); an engine that says `complete` promises the reverse for every
path. Under partial relations any
case may depend on something nobody stated. That is why a changed path
in scope that only one case claims still leaves the suite unresolved
unless the suite promises, with `complete "GLOB"…`, that for such paths
the stated relations are all there is. Under a `complete` promise a
changed path no case claims affects none, and the suite's record notes
it (`unclaimed-in-scope`). A suite declared `whole allow` selects every
case with the reason `scope` instead of leaving an entry. It does the
same for a `base-unknown` or `topology-changed` entry, which it keeps,
marked `resolved-by-whole-run` once every case runs, so the record says
why the suite ran whole. Where its labels and exclusions leave no case
to run, as in a suite under one label the request did not ask for with
`--with`, the entry is marked `resolved-by-exclusions` instead: nothing
of the suite runs, and each case's record says what left it out. A file
the engine could not load may hold a case they do not cover, so under a
changed map it still leaves the suite unresolved.

A **whole-suite run** is one that selects every case the suite's labels
and exclusions leave. The suite's record and the summary's
`whole_suites` say by what right: `named` (with the reason given),
`reasoned` (each case has a reason of its own, as when the engine
changed), `scope` or `unscoped`. It makes `scope-only`, `base-unknown`
and `topology-changed` entries moot; they are kept, marked
`resolved-by-whole-run`. Under `whole deny` it is asked for with
`--suite NS.SUITE --whole "REASON"`, and with `--with LABEL` for each
label it needs where labels hold every case.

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
| `RELMAP-REQ011` | no source, and a candidate suite declared `whole deny` has a case the filters keep |
| `RELMAP-REQ012` | `--suite` names a `whole deny` suite without `--whole "REASON"`                    |
| `RELMAP-REQ013` | the change source does not read: no base, a listing that is missing or malformed   |
| `RELMAP-REQ014` | `--exclude` without a reason                                                       |
| `RELMAP-REQ015` | `--confirms` names a run that cannot be answered (An earlier run, answered)        |
| `RELMAP-REQ016` | `--solo`, and a selected suite's engine cannot be handed one case                  |
| `RELMAP-REQ017` | a work case has the id of a committed case of its suite or of another work case    |
| `RELMAP-REQ018` | `--work` with any of these flags: a work run selects by path only                  |

### Identity

`selection_id` is a BLAKE3 digest over the selection: per suite, what is
known of it and each case that is not unaffected with its state and
reasons. Two requests with one `selection_id` selected the same cases
for the same reasons, in whatever order they named them. `plan_id` is a
digest over the plan's tasks, each with its members and, for a batch,
the units and cases it hands the engine.

### Work cases

`relmap test --work ARG…` is a run of its own: it selects the work
cases of the work-test directories named, every one with the reason
`work`, and no committed case; none of the sources and filters above
is taken with it. The other way round, no request on this page sees a
work case: they are found only under `--work`, from the directories
named, and are never cached. Which files are work cases, the refusal
of a case id that is taken (`RELMAP-REQ017`), and what the engine is
handed beside its batch are in the authoring reference for work tests.

## What the engine is handed

| `select` | `{cases}` expands to               | The batch holds            |
| -------- | ---------------------------------- | -------------------------- |
| `case`   | one argument per selected case id  | exactly those cases        |
| `group`  | one argument per group holding one | every case of those groups |
| `suite`  | nothing                            | every case of the suite    |

Under `select group` and `select suite` the engine runs cases nobody
selected: they are **widened** in. Each is in the batch, must report
like any other, is marked `"selected":false` in its record, and fails
the run when it fails: an observed failure is never dropped for not
having been asked for. A label or an exclusion that takes part of a
group cannot be honoured by an engine that is handed groups: the cases
selected of that suite are `not-run (partition-impossible)` and the
run is withheld (`RELMAP-EXE059`).

`{cases.file}` is a file in the task's scratch directory with the same
units as JSON lines: a header `{"type":"select","protocol":1,"suite":…,
"batch":…,"units":N,"selection":"blake3:…"}`, then `{"id":…}` per unit.
A `select case max=N` suite gets at most `N` units per batch, and a
selection too long for one command line is cut into several; batches of
one suite are numbered `NS.ACTION@.#1`, `#2`, ….

### Which cases share a batch

Batching is decided after selection and never changes which cases are
selected. A suite's selected cases are kept apart, in this order, by:

1. what the engine can be handed (`select`, above);
2. the providers they require: cases that require different providers
   never share a batch;
3. state and labels: under a provider's `state NAME share=same`, only
   cases with an equal token for the scope share a batch; a case that
   touches a `share=solo` scope, or lies under a label that says
   `solo`, runs alone;
4. `max` and the length of a command line. The cases of a `select
case` suite are cut into batches in the order of the `group` their
   listing gives them, then of their id, so the cases of one group are
   taken one after another and the set-up they share (a world the
   engine builds per batch, say) is made in as few batches as that
   order allows; a batch can still end inside a group. A case without a
   group stands under its own id. The order decides only which cases
   share a batch: within one, they are listed by id.

A batch's task is `NS.ACTION@KEY[#N]`. `KEY` is `.` for cases nothing
keeps apart; otherwise it names what does, joined by commas: the
providers the cases require beyond the suite's own (joined by `+`),
`SCOPE=TOKEN` for each shared scope they touch, and `solo`. Batches of
one suite run in the order of their keys, then of their smallest case
id, and a batch's cases are sorted by id: the same selection always
makes the same plan (`plan_id`).

An engine that is handed whole groups cannot split one. Where a group
holds cases that would have to be kept apart, relmap does not guess:
the suite's batch is not started, its cases are `not-run
(partition-impossible)` and the run is withheld (`RELMAP-EXE059`). The
declarations that can never be honoured by an engine that runs only
its whole suite are refused by `vet map` (`RELMAP-TST007`).

`--solo` runs every selected case in a batch of its own: the way to
see whether a case's verdict depends on what ran beside it. A selected
suite whose engine cannot be handed one case (`select group`, `select
suite`, no discovery) refuses the request (`RELMAP-REQ016`, exit 2).

`--order sorted|reverse` asks an engine to run the cases of each batch
in that order: `{cases.order}` carries the word, and `{cases}` and
`{cases.file}` list the units that way. It reaches a suite whose
engine takes an order: one relmap enumerates itself whose action names
`{cases.order}`. A selected suite it does not reach is named in a note
and under `ignored_by` in the summary's `order`, so a run that was not
reversed never passes for one that was. Two runs of one selection
under the two orders that disagree about a case show an order
dependence; relmap reports each run as it was and compares nothing.

## Providers and claims

Before a batch starts, relmap asks the host for what the batch's cases
need, in this order, and **never waits**: the first thing that is not
there ends the batch before its engine is spawned. Its cases are
`not-run` with the reason, the run is withheld (exit 3), and every
other batch runs as it would have.

| Asked                                   | Not there                                                                          | Code            | Cause and `not-run` reason |
| --------------------------------------- | ---------------------------------------------------------------------------------- | --------------- | -------------------------- |
| each provider's `platform`              | the host is another platform                                                       | `RELMAP-EXE055` | `precondition-unsupported` |
| each provider's `probe`, once per run   | it exits outside `ok`, is not found, or does not end in 30 seconds                 | `RELMAP-EXE054` | `provider-unavailable`     |
| each `claim lock` of the checkout, host | another run holds it; the holder is named as its lock file says                    | `RELMAP-EXE057` | `resource-busy`            |
| each provider's `precondition`          | it does not hold                                                                   | `RELMAP-EXE054` | `provider-unavailable`     |
| the memory claimed                      | more than the host has available                                                   | `RELMAP-EXE056` | `resource-unavailable`     |
| the memory claimed                      | the host does not say what it has available, and a claim is not written `advisory` | `RELMAP-EXE055` | `precondition-unsupported` |

Providers are asked in the order their `needs` give, a needed one
first, and the first that is not ready is the one named; those after
it are not asked.

After the batch, however it ended (its exit, its time limit, the run's
interrupt):

| Checked                        | Failing                                      | Code            | Cause               |
| ------------------------------ | -------------------------------------------- | --------------- | ------------------- |
| each provider's `precondition` | it held before the batch, not after          | `RELMAP-EXE070` | `precondition-lost` |
| each environment's `clean`     | the environment left something               | `RELMAP-EXE069` | `teardown-failed`   |
| a `claim exclusive`            | another task of the run ran beside the batch | `RELMAP-EXE074` | `not-alone`         |

Either makes the batch a tool error and the run withheld, also when
every case passed; the cases keep the records the engine gave them. A
batch that already ended as an error keeps its own cause, and the
check's finding is reported beside it.

**Memory.** The claims of the suite and of every provider the batch
depends on add up: that is what one invocation needs. What is
available is `MemAvailable` of `/proc/meminfo`, lowered to what the
memory cgroups relmap runs in leave it, read when the batch is about to
start: a container past its cgroup's limit is reclaimed or killed
whatever the host still has. A cgroup leaves its limit less its usage,
`memory.max` less `memory.current` in v2 and `memory.limit_in_bytes`
less `memory.usage_in_bytes` in v1, and relmap takes the least over its
own cgroup and every one above it; one that sets no limit (`max`, or
v1's largest number) or cannot be read lowers nothing, and a host with
no memory cgroup is held to `MemAvailable` alone. Where the host has no
`MemAvailable` a claim cannot be held, and only a batch whose claims
are all `advisory` runs, recorded as unchecked. Where the host does
say, an advisory claim is held like any other.

Tasks that claim memory, batches and the tasks of an action with a
`memory` line alike, run side by side only while the host has room for
all their claims. The first to start is held against what the host has
available then, as above. Another starts beside it while the claims of
those running and its own together are no more than the host had
available when the first of them started, and the host still has its
own claim available; `--max-tools` and the tasks' slots bound them as
they bound every task. One that does not fit waits for a running one to
end: it is never refused for memory a task of its own run holds, and
is held against the host, and refused if the host has less, only when
it starts with none of them running. So a run takes as many of them at
once as the host's memory and its processors allow, and one at a time
where there is room for one. Where the host does not say what it has
available, no two of them run at once. A task that claimed memory and was killed by
something other than relmap ends as `killed`, and the run starts
nothing further that claims memory (`resource-unavailable`).

**Exclusive.** A batch whose suite, or a provider it depends on, says
`claim exclusive` runs with no other task of its run: no other batch,
no build, check or test action, no prerequisite, whatever
`--max-tools` and the tasks' slots allow. It starts only once no other
task of the run runs, and no task starts beside it until it has ended,
so its providers' preconditions, before and after, are asked inside
the same window. A task the plan puts after it does not start ahead of
it while it waits; one the plan puts before it may. It never waits on
another relmap run: a `claim lock … scope=host` keeps those out, as
below. Two exclusive batches run one after the other. Exclusivity is
what the run schedules, and not a look at the host: a process that is
no task of the run is not held back, which is what a provider's
precondition is for.

Each task's window is measured from just before its work begins to
just after it ends, and the windows are compared once the run's tasks
have ended. An exclusive batch's `task` record carries `alone`: its
window (`from_ms`, `to_ms`, milliseconds since the run's tasks began),
`before`, the task started before it that ended last (`task`,
`ended_ms`, or null), `after`, the first task started after it
(`task`, `started_ms`, or null), and `overlapped`, every task whose
window met its own. Nothing ran beside it when `before.ended_ms` is no
later than `from_ms`, `after.started_ms` no earlier than `to_ms`, and
`overlapped` is empty. Where `overlapped` is not empty the batch is a
tool error (`RELMAP-EXE074`, `not-alone`) and its cases keep what the
engine said of them: the run cannot vouch for a measurement it did not
keep alone. Its `claims` hold `{"kind": "exclusive", "by": …,
"checked": true}`.

**Locks.** `scope=run` is a key one task of the run holds at a time, as
an action's `exclusive` key is. Written `count=N`, a run lock is held
by at most N tasks of the run at once: a capacity, such as the stacks
a host can boot side by side, and not a size. A task that would be one
holder too many waits in the run's queue for a holder to end, as for
any lock of its run; it is not started meanwhile, so its window, its
`seconds` and its time limit begin when it starts and never hold the
wait. The claims of one batch that name the same key hold it with the
smallest count among them, and one written without a count holds it
alone; between tasks, one more starts only while fewer hold the key
than the smallest count any of them, or it, gives the key. `count` is
for `scope=run` only: a lock of another run is one file, held whole.
`scope=checkout` and `scope=host` are
also lock files beside the run's scratch roots, the first named from
the repository's path and the key, the second from the key alone, each
holding who has it (process, task, repository). A lock is held for the
batch and let go when it ends; its file stays, empty. A relmap lock
keeps out other relmap runs of this user that use the same scratch
location, and nothing else: not another user, not a process that does
not take the lock.

A batch's `task` record says what was asked and found: `providers`
(each `name`, `kind`, `ready`, `why` when not, `probe_exit`, the
`probe` with its `argv`, `exit`, `held` and the end of its `output`,
the `precondition` runs `before` and `after`, and `clean`), `claims`
(each `kind`, `value`, `by`; a memory claim's `checked` and
`available` in bytes; a lock's `scope`, its `count` where it is
counted, and, when it is held elsewhere, `holder`), and, for a batch that claims memory or depends on a
precondition, `host` (`mem_available`, the figure claims are held
against, the lesser of `meminfo_available` and `cgroup_available`;
`swap_free`, `load1`, `cpus`; a member the host cannot give is null,
and `cgroup_available` is null where no cgroup limits memory). With an evidence tree, the whole
output of each command is kept there and its record names the file
(`log`).

## The longest batches first

A run tries the batches that are ready to start longest first, so a
long batch the plan puts last is not the one that starts last and
holds the run's end. What a batch is expected to take is the `seconds`
of its `task` record in the latest finished green run that did the
same work in a store of the same state: a run kept under the evidence
directory (`--evidence DIR`, else the default) whose `run.json` names
this repository, whose summary is `complete` with exit 0, and whose
journal holds a `clean` batch of the same work. The same work is the
same action, the same suite and the same set of units handed to the
engine, the case ids or group keys as sorted, never the batch's
ordinal (`#7`), which moves with the selection; its key is the
record's `expect_key`. A run that failed, was withheld, was
interrupted or never finished gives no expectation. The twenty latest
finished green runs of the repository are read, no older ones.

The store's state is `cold` where one of the store caches the batch's
tools declare (and the tools they need, any scope but `run`) holds
nothing yet when the run is planned, as after the store was emptied,
and `warm` where each holds something; a batch whose tools declare no
such cache has none. A run in an emptied store builds what a warm one
finds, so each reads the runs of its own state: a cold run is not
ordered by warm seconds, nor the reverse.

A batch no such run did (another set of cases, a new batch key) is
expected to take its cases at the seconds per case the latest such run
took for the same action and suite, over its clean batches together
(`basis` `rate`). Where no run of the batch's state did either, the
runs of the other state stand in, then those recorded before batches
said their state.

Tasks are tried by their critical path: a batch's own expected
seconds, and for any task the longest path among the tasks that wait
for it (those that need it, and those it gates or is otherwise ordered
before) added to its own. A gate, or a build a gated batch needs, so
ranks with the batch behind it: work no gate holds back goes ahead
beside the gate, and once the gate opens, the work it held back takes
the slots that come free first, longest first. Tasks with such a path
are tried before the rest, the longest first; the others, and ties,
keep plan order, so a run with no history schedules exactly as
before. Nothing else changes: which tasks run,
their slots, claims, memory admission, `--max-tools`, what each waits
for, and the plan order that writers and an exclusive batch are held
to (`reference/run_verdicts.md`, Order).

A batch's `task` record carries `expect_key`, `expected` and, where
its tools keep caches, `store` (`cold` or `warm`). `expected` is
`{"seconds", "run", "basis", "store"}`: the seconds, the id of the run
they are from, `work` or `rate`, and the state of that run's store
(left out for tools of no cache); or `null`. `relmap plan test` prints
under each batch `expected 12.3s, as run RUN measured the same work`,
or `expected 9.8s, its cases at the seconds per case run RUN measured
for the suite`, each followed by `in a cold store` (or warm) where the
store has a state, and `, for this batch's warm one` where the run
read is of the other state; or `expected none: no finished green run
did the same work or ran the suite`. Its `--json` task record has the
same members.

## An earlier run, answered

`relmap test --confirms RUN-ID` says that this run answers an earlier
one: typically a second, deliberate run of the cases that failed, each
alone (`--solo`). The earlier run is looked up under the evidence
directory (`--evidence DIR`, or the default) by its `run_id`. With no
path, change, `--case` or `--suite` in the request, the cases selected
are the ones that run holds a record for that is not `passed`. Every
case this run selects must be such a case; otherwise the request is
refused (`RELMAP-REQ015`, exit 2), as it is when the run is not kept
there, never finished, or holds no such case. The summary and
`run.json` name the run under `confirms`. relmap never merges the two
runs into one verdict: each stands as it was reported. `--confirms`
cannot be combined with `--no-evidence`.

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

A suite that declares `protocol 1` is read from the records its engine
writes to `{records.file}`, or its adapter prints
(`reference/test_suites.md` of the authoring profile), and is held to
more:

| Code            | Cause                | The engine                                                                                                                                                                           |
| --------------- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `RELMAP-EXE044` | `protocol-violation` | wrote something that is no record of the protocol, a `passed` case with a `failed` part, a `skipped` or `errored` case without a reason, no `end` record, or an `end` that miscounts |
| `RELMAP-EXE060` | `selection-rejected` | ended with a failing exit and not one record: it refused what it was handed, or failed before it began; its cases are `not-run (batch-error)`                                        |
| `RELMAP-EXE064` | `case-errored`       | reported a case it could not judge                                                                                                                                                   |
| `RELMAP-EXE066` | `case-vacuous`       | reported a case `passed` with `checks` 0 or absent, in a suite that says `checks required`                                                                                           |
| `RELMAP-EXE067` | `check-not-run`      | reported a standing check of the batch as `errored` or `not-run`                                                                                                                     |
| `RELMAP-EXE068` | `provider-failed`    | reported that the setup or a reset of its environment failed; after a failed setup the cases without a record are `not-run (provider-failed)`                                        |
| `RELMAP-EXE069` | `teardown-failed`    | reported that the teardown of its environment failed                                                                                                                                 |

A failed case and a failed standing check are findings (rules
`case-failed` and `check-failed`, severity error): the run can vouch
for what it ran, and exits 1, a failed check even though every case
passed. A failing exit that no record explains is `nonzero-no-findings`
as for any task. An adapter that fails leaves nothing to read, as for
any task: the batch is `parser-invalid` (`RELMAP-EXE016`) whatever its
engine exited with, never `selection-rejected`, and its cases are
`not-run (batch-error)`.

Every case of a batch ends in exactly one record:

| Status    | Written by | Meaning                                                          |
| --------- | ---------- | ---------------------------------------------------------------- |
| `passed`  | the engine | every check of the case held                                     |
| `failed`  | the engine | the case found a defect in what it tests                         |
| `errored` | the engine | the case could not be judged (`protocol 1` only): withholds      |
| `skipped` | the engine | the engine chose not to run it: withholds                        |
| `not-run` | relmap     | there is no record of the engine's; `reason` says why: withholds |

`not-run` reasons: `no-terminal-record` (the batch ended normally
without one), `case-duplicate`, `batch-error` (an exit the form does not
list, a signal, unreadable output), `interrupted` and `not-started` (the
batch was killed or the run interrupted), `prerequisite-failed`,
`provider-failed`, `batch-skipped`, and what kept a batch from
starting (Providers and claims): `provider-unavailable`,
`precondition-unsupported`, `resource-unavailable`, `resource-busy`,
`partition-impossible`. A batch killed at its time limit keeps the
cases the engine had reported by then; the others are `not-started`,
and the run is `partial`.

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
  `widened`, `passed`, `failed`, `errored`, `skipped`, `not_run`),
  `expect_key` and `expected` (The longest batches first) and, in
  `provenance`, `binaries`: each file a task it needs handed it through
  a capture, with its `blake3` digest; where its engine reported them,
  `providers` (each environment step: `name`, `phase`, `status`,
  `seconds`, `detail`) and `checks` (each standing check: `name`,
  `status`, `reason`, `members`, `opt_outs`); where it asked something
  of the host, also `providers`, `claims` and `host` (Providers and
  claims);
- one `case` record per case after its batch's task record: `suite`,
  `case`, `batch`, `selected`, `status`, `reason`, `duration_ms`,
  `checks`, `origin`, `synthesised` (true where relmap wrote the record),
  and `sub`, `detail` and `evidence` (the paths the engine named for the
  case, as it wrote them) where there are any; the records of cases no
  task was made for follow the tasks, with `batch` null;
- one `selection` record per case that is not unaffected, before the
  tasks: `suite`, `case`, `state` (`selected`, `excluded`,
  `unresolved`), `origin` (`committed`, or `work` for a work case, whose
  one reason has the kind `work` and its definition site as `path`), and
  `reasons` (each `kind`, `path`, `change`,
  `via`), or `by` and `reason`, or `why`; an entry about a path or the
  suite itself has `case` null, `subject`, `why` and `resolved`; a case
  the base knew and the head does not has the state `removed`;
- one `seed` record per changed or typed path: `path`, `change` (`A`,
  `M`, `D`), `class`, `reason`;
- one `suite` record per candidate suite: `discovery` (`mode`, `source`,
  `key`, `engine`, `engine_version`, `deps`, and `how`, `fresh` or
  `cached`, where an engine listed the cases), `whole` (`no`, `named`,
  `reasoned`, `scope`, `unscoped`), `notes` where there are any, and
  `counts` (`discovered`, `selected`, `unaffected`, `excluded`,
  `unresolved`, `dispatched`, `started`, `completed`, `not_run`);
- the `summary` record gains `selection_id`, `plan_id`, `selection`
  (`complete`, `selected`, `unresolved`, `unattributed`, `removed`),
  `exclusions` (each `suite`, `by`, `reason`, `count`, `cases`),
  `whole_suites` (each `suite`, `whole`, `reason`), `execution` (the
  case counts of the run), `unreconciled_suites`, `run_id`, `evidence`
  and `standing`: `checks`, each standing check a batch reported, and
  `opt_outs`, each opt-out an engine reported with its reason, whether
  of a check over a batch (`opt_outs` of a `check` record) or of one
  case (a `sub` entry that is `not-run` or `skipped`); under `--order`,
  `order` (`asked`, `ignored_by`); under `--confirms`, `confirms`.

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
record `plan_id` and `selection_id`. A plan asks nothing of the host:
under each batch it lists the providers the batch depends on with
their probes pending, and its claims, an exclusive one as `claims
exclusive (BY): starts once no other task of the run runs; none starts
beside it until it ends` and a counted lock as `claims lock KEY
scope=run count=N (BY): at most N tasks of the run hold it at once;
one waits for it before it starts`; with `--json` the batch's `task`
record carries them as `providers` and `claims`, and `impossible` for
a split the engine cannot be handed.

## The evidence tree

A test run with a candidate suite, and every `relmap discover`, keeps a
directory of its own, by
default `$XDG_STATE_HOME/relmap/runs/<run-id>/` (else
`$HOME/.local/state/relmap/runs/<run-id>/`), mode 0700, never inside
the repository. `--evidence DIR` names the parent; `--no-evidence` keeps
none, and the summary then says `"evidence":"none"`.

```text
<run-id>/
  run.json          the request, relmap's version, the repository's root, the commit and whether
                    the tree was dirty, map_local, selection_id, and the summary (written last)
  selection.ndjson  the selection's records
  journal.ndjson    every batch's task and case records as each batch ended, then the rest
  discover/<suite>/ stdout and stderr of the suite's discovery command, where it ran
  tasks/<task>/     cases.in (the selection file), stdout, stderr: all of each;
                    records, as a protocol-speaking engine wrote them;
                    providers/<provider>/precondition-before, precondition-after, clean
  providers/<name>/ probe
```

Each provider command is kept as three files: `.json` (its `argv`, its
`exit`, the exits that count as `ok`, whether it held), `.stdout` and
`.stderr`.

The run id is `<UTC yyyymmddThhmmssZ>-<pid>-<8 hex>`. The journal is
flushed record by record, so a run that is killed leaves what had
happened; a `run.json` without a `summary` member is a run that never
finished, and the next run under the same parent names each such run in
a note. relmap prunes nothing. The tree holds absolute paths and whatever
the engine printed: it is local output.

## The tracked-write guard

In a git work tree, relmap records the paths git shows modified or
untracked, each with a hash of its content, before any discovery and
before the suites run (after
it has written the owned files it is declared to own), and reads them
again after the last task. A path that entered or left the set, or whose
content changed, is reported by a task record `tracked-tree` with the
cause `tree-modified` (`RELMAP-EXE071`), and the run is withheld: an
engine that rewrites a case file or a golden has not tested what is
committed. Every reading pass is held to the same guard
(`reference/run_verdicts.md`, Reading passes leave the tree as it
was); a test run over suites records the tree this early instead. `relmap discover` is held to the same: a discovery lists,
and one that changed the tree ends withheld. Paths under `map.local/` are relmap's own and are left out.
