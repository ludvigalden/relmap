# Suites, providers and untested paths

The test layer of a map says what a repository's own test engines
hold. A **suite** is bound to one repository-level test action and
says where its cases are, how they are found and the finest unit its
engine can be told to run. A **provider** is an environment a suite or
a case requires. `untested` names paths whose change needs no test.

A case is never declared: its engine or an enumerator finds it. The
layer is read beside the dependency graph and never into it: no suite,
provider or relation changes what `reach`, `affected`, `fingerprint`,
`list edges`, `decide` or any other release verb answers.

## `suite`

```kdl
repo demo {
    action scenarios kind=test tool=demo.runner {
        on repo
        attach "tools/runner"
        inputs "tests/scenarios/**" "tests/worlds/**"
        run "runner" "run" "{cases}" {
            parse demo.runner-results
        }
    }
    suite scenarios action=demo.scenarios {
        about "One case per file under tests/scenarios"
        root "tests/scenarios"
        discover static files "*.yaml" {
            except "catalog.yaml"
        }
        select case
        exercises "services/access"
        uses "tests/worlds/**"
        requires stack
        tags sign-in
        whole deny
    }
}
```

A suite is named `NS.NAME` in its document's namespace, as an action
is. Suites and providers have name spaces of their own: a suite may
share the name of the action it binds.

| Child                                                            | Meaning                                                                                                                                                        |
| ---------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `action=NS.ACTION` (property)                                    | the action the suite's engine is run through: of kind `test`, `on repo`, bound by no other suite                                                               |
| `about "TEXT"`                                                   | what the suite holds                                                                                                                                           |
| `root "PATH"…`                                                   | where case definitions live; required once the suite discovers cases                                                                                           |
| `discover static ENUMERATOR …`                                   | relmap enumerates the cases itself (below); at most one                                                                                                        |
| `discover engine { run …; inputs …; timeout … }`                 | the engine's own command lists the cases; `inputs` names the files its listing is a function of and is required; at most one                                   |
| `select case\|group\|suite [max=N]`                              | the finest unit the engine accepts, and the most of them per invocation; default `suite` (the engine runs everything, and is handed nothing)                   |
| `protocol 1`                                                     | the engine writes relmap's case records; absent, the action's declared parsers are read                                                                        |
| `exercises "PATH"…`                                              | what every case of the suite tests: a unit, a file, or `input:NAME`                                                                                            |
| `uses "GLOB"…`                                                   | test material every case reads                                                                                                                                 |
| `requires PROVIDER…`                                             | providers every case needs: `NAME` in the suite's namespace, or `NS.NAME`                                                                                      |
| `tags TAG…`                                                      | tags every case carries; each is declared in a `facet`                                                                                                         |
| `engine "GLOB"…`                                                 | files that are part of the engine beside the units the action is attached to (lockfiles, toolchain pins)                                                       |
| `complete "GLOB"…`                                               | paths for which the cases' own relations are complete: a change there reaches only the cases that name it                                                      |
| `relate "CASE-GLOB" { exercises; uses; binds; requires; tags }`  | relations for the cases the pattern matches, where discovery cannot know them; they add to what is derived and never remove                                    |
| `label NAME { reason "TEXT"; cases "GLOB"…; requires P…; solo }` | cases that run only when the label or the case is named; `solo` gives each a batch of its own                                                                  |
| `exclude "REASON" { cases "GLOB"… }`                             | cases left out of every run, with the reason                                                                                                                   |
| `whole allow\|deny`                                              | whether every case may run without a reason: with no source in the request, or when a change hits the suite's scope and nothing finer is known; default `deny` |
| `checks required`                                                | a passed case reports at least one executed check; needs `protocol 1`                                                                                          |
| `claim memory "SIZE" [advisory]`                                 | what one invocation needs (`512MiB`, `2GiB`), held against what the host has available; `advisory`: unchecked where the host cannot say                        |
| `claim lock "KEY" scope=run\|checkout\|host`                     | a lock one invocation holds: among the run's tasks, the runs in this checkout, or this user's runs on the host                                                 |
| `claim lock "KEY" scope=run count=N`                             | a run lock at most N invocations of the run hold at once (N ≥ 1); one more waits for a holder to end before it starts; `scope=run` only                        |
| `claim exclusive`                                                | no other task of the run runs beside one invocation: it starts once none runs, and none starts until it has ended; no key, no scope, once (`RELMAP-TST041`)    |

### Static enumerators

| Form                                                                     | A case is                                                                                                                                      |
| ------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `discover static dirs [marker="FILE"] [depth=N]`                         | each directory `N` levels below a root (default 1), holding `FILE` when one is named                                                           |
| `discover static files "GLOB"… [id=path\|stem] { except "GLOB"… }`       | each file under a root matching a pattern and no exception                                                                                     |
| `discover static lines "FILE" { case REGEX; dep REGEX [prefix="DIR/"] }` | each line of `FILE` the `case` expression matches; its group `id` is the case, and a `dep` line's group `path` names a file the open case uses |
| `discover static markers "GLOB" key="KEY"`                               | each file matching a pattern, named by the scalar at its top-level `KEY`                                                                       |

A pattern of `files`, `except` and `markers` without a `/` matches a
name at any depth below the root; one with a `/` is read from the root.
A case's id is its path from the root (`dirs`, and `files` by
default), the file's stem with `id=stem` (`files`: the name up to its
last `.`, wherever below the root the file lies, so two files of one
stem are one case found twice), the captured name (`lines`) or the
scalar (`markers`): never a position, so reordering a manifest or a
directory changes no id. An id is at most 512 bytes, holds no control
character, has no whitespace at either end and does not start with
`-`: it is handed to engines as an argument.

The enumerators read the tree as the map's walk does: what git ignores,
what the map declares `untracked` or a tool prunes, nested work trees
and symbolic links are no cases. A root inside an `exclude` is still
enumerated; its files do not become part of the map. Static
enumeration runs nothing, so `relmap list cases` and `vet map` see its
cases at any time.

Every case carries the suite's own `exercises`, `uses`, `requires` and
`tags`, what each `relate` whose pattern matches its id adds, and the
providers of the labels it is under; a `lines` enumerator adds a `uses`
for each `dep` line of the case's block.

What a static discovery refuses (`relmap list cases`, `vet map`):

| Code            | Refused                                                                                                                  |
| --------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `RELMAP-EXE040` | the file a `lines` enumerator reads cannot be read                                                                       |
| `RELMAP-EXE041` | the suite holds no case: an empty suite proves nothing                                                                   |
| `RELMAP-EXE042` | two cases share one id                                                                                                   |
| `RELMAP-EXE044` | an id that is no case id (a file named `-x.yaml`, a name with a control character)                                       |
| `RELMAP-EXE045` | a `cases` pattern of a `relate`, a label or an exclusion matches no case: a renamed case must not drop out of one unseen |
| `RELMAP-EXE047` | a case depends on a path that is not there; the case is listed `unresolved dangling-dependency` and the others stand     |
| `RELMAP-EXE050` | a marker file cannot be read or lacks its key                                                                            |
| `RELMAP-TST016` | the suite's exclusions cover every case it holds (`vet map`)                                                             |

`RELMAP-EXE040` to `RELMAP-EXE045` leave the suite not discovered.

### Engine discovery

```kdl
suite scenarios action=demo.scenarios {
    root "tests/scenarios"
    discover engine {
        run "scenario-runner" "describe" "--format" "relmap-cases"
        inputs "tests/scenarios/**" "tests/worlds/**"
        timeout "2m"
    }
    select case
    protocol 1
}
```

`run` is the command that lists the cases. It is run from the
repository's root with the tool of the suite's action on its PATH, a
temporary directory of its own, none of the caller's credentials, and a
time limit (`timeout`, else the default of a test action). Its
arguments may name `{repo}` (the root, absolute), `{relmap}` (relmap's
own executable), `{scratch}` (a directory removed when the command
ends) and `{capture.ACTION.KEY}` (below); any other placeholder is
`RELMAP-TST030`. `inputs` are the files the listing is a function of:
their paths and content are the cache's key (`reference/suite_runs.md`
of the usage profile), so every file that defines a case must match one
of them.

An engine that is built from the repository lists its cases with the
program the build made. The discovery command names it as the suite's
action does, by a capture of an action that action `needs`:

```kdl
action build kind=build tool=rust.cargo {
    on repo
    run "cargo" "build" "--message-format=json" "-p" "scenario-runner" {
        capture key="target.name" value="executable" {
            where "reason" equals="compiler-artifact"
            where "executable" exists=#true
        }
    }
}
action scenarios kind=test {
    on repo
    needs demo.build
    run "{capture.build.scenario-runner}" "run" "{cases}"
}
suite scenarios action=demo.scenarios {
    root "tests/scenarios"
    discover engine {
        run "{capture.build.scenario-runner}" "describe" "--format" "relmap-cases"
        inputs "tests/scenarios/**"
    }
    select case
}
```

`{capture.ACTION.KEY}` names the action by its name within a namespace
(`build`; the suite's action's namespace first) or by its whole name
(`demo.build`), and may stand anywhere in the command. Only an action
the suite's action needs can be named: it is the one that runs before
the listing, and a capture of any other action is `RELMAP-TST030`. In
`relmap test` and `relmap discover` the needed action runs first, with
what it needs in turn, planned as a prerequisite of the suite's action
is; the command is then filled with what it captured. A needed action
that fails, is skipped or captures nothing under the key leaves the
suite not discovered (`RELMAP-EXE040`, naming the action and what
became of it): relmap does not guess where a program might be. The
action runs once per invocation: a test run's batches take it as it
ended before the listing, and the run reports it where it reports any
prerequisite. One that captured an absolute path where nothing is any
more by then is not taken: it runs again, with a note naming the key
and the path (`not taken as it ended before: what it captured under
KEY is gone (PATH)`).

The command executes repository code. relmap starts it in `relmap test`
and `relmap discover` and nowhere else: never while planning, listing
or vetting. It must list and nothing more: boot nothing, need no
network, and write nothing into the work tree (a tracked write is
caught, `RELMAP-EXE071`).

The command prints the **`relmap-cases` protocol, version 1**, to
stdout: one JSON object per line. What it prints to stderr is kept as
evidence. Its environment holds `RELMAP_CASES_PROTOCOLS`, the versions
relmap reads (`1`). It exits 0; any other exit is a failed discovery.

```json
{"type":"hello","protocol":1,"engine":"scenario-runner","engine_version":"0.4.0","select":"case","deps":"complete"}
{"type":"case","id":"account/sign-in.yaml","at":{"path":"tests/scenarios/account/sign-in.yaml"},"group":"account","tags":["sign-in"],"covers":["ACC-4"],"deps":[{"rel":"exercises","path":"services/access"},{"rel":"uses","path":"tests/worlds/small.yaml","role":"world"}],"requires":["stack"],"state":{"values":"none"}}
{"type":"problem","severity":"error","code":"unreadable","message":"not a scenario document","at":{"path":"tests/scenarios/broken.yaml"}}
{"type":"end","cases":1,"problems":1}
```

| Record              | Field                      | Meaning                                                                                                                                                                                                            |
| ------------------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `hello`, first line | `protocol`                 | required; an integer relmap reads, or the stream is refused                                                                                                                                                        |
|                     | `engine`, `engine_version` | required; kept as provenance                                                                                                                                                                                       |
|                     | `select`                   | required; `case`, `group` or `suite`, equal to the suite's own `select`                                                                                                                                            |
|                     | `deps`                     | required; `complete` (every dependency is reported, and an unlisted path in the suite's scope affects no case), `partial` or `none`                                                                                |
|                     | `states`, `order`          | optional; the state scopes tokens are reported for, and `true` where the engine honours `{cases.order}`                                                                                                            |
| `case`              | `id`                       | required; a case id as above                                                                                                                                                                                       |
|                     | `at.path`, `at.line`       | the path is required: the definition, from the repository's root, under a `root` of the suite and matched by the discovery's `inputs`                                                                              |
|                     | `group`                    | required under `select group`: the unit the engine is handed for the case                                                                                                                                          |
|                     | `tags`, `covers`           | optional; tags a facet declares, and opaque ids `--covers` matches exactly                                                                                                                                         |
|                     | `deps[]`                   | optional; `rel` is `exercises`, `uses` or `binds`, `path` is from the repository's root (`uses` may be a pattern, `input:NAME` an input), `role` free text, `digest` on a `uses` of one file only (Digests, below) |
|                     | `requires[]`               | optional; providers the map declares, by name in the suite's namespace or `NS.NAME`                                                                                                                                |
|                     | `state{}`                  | optional; one token per state scope a required provider declares                                                                                                                                                   |
| `problem`           | `severity`, `message`      | required; `error` (a file that may hold cases could not be loaded), `warning` or `info`; `code` and `at.path` optional                                                                                             |
| `end`, last line    | `cases`, `problems`        | required; how many `case` and `problem` records the stream holds                                                                                                                                                   |

Unknown keys are ignored. An unknown record `type` is refused: it may be
a record that must not be dropped. The same inputs must give the same
records, in any order; dependencies are paths, never the engine's own
concepts; where the engine cannot tell which of several things a case
depends on, it reports all of them.

A suite that declares both a static enumerator and an engine discovery
is **hybrid**: the enumerator's ids are what the verbs that run nothing
see, and the engine must list exactly the same ids; it adds tags,
relations, groups and tokens.

What a listing is checked for, fresh or read from the cache:

| Code            | Refused                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `RELMAP-EXE040` | the command could not be started, exited with anything but 0, was killed at its time limit, or printed more than was read; or an action it takes a capture from failed, did not run or captured no such value                                                                                                                                                                                                                                    |
| `RELMAP-EXE041` | the stream lists no case                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `RELMAP-EXE042` | two `case` records share an id                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `RELMAP-EXE043` | the static enumerator and the engine list different ids (up to twenty are named on each side), or two runs under `relmap discover --verify` list different records                                                                                                                                                                                                                                                                               |
| `RELMAP-EXE044` | the stream breaks the protocol: no `hello` first, a `protocol` relmap does not read, a line that is no JSON object, an unknown `type`, no `end` or one whose counts differ, a `select` other than the suite's, an id that is no case id, a case without its `group` under `select group`, a case defined in a file `inputs` do not name, a `digest` on a relation other than `uses`, on a pattern or an input, or of a file `inputs` do not name |
| `RELMAP-EXE045` | a `cases` pattern of a `relate`, a label or an exclusion matches no listed case                                                                                                                                                                                                                                                                                                                                                                  |
| `RELMAP-EXE046` | a reported dependency lies outside the suite's scope (its roots, the action's `inputs` and attach cover, the suite's `uses`, `exercises` and `engine`); the case is unresolved                                                                                                                                                                                                                                                                   |
| `RELMAP-EXE047` | a reported dependency names nothing in the tree; the case is unresolved                                                                                                                                                                                                                                                                                                                                                                          |
| `RELMAP-EXE048` | a case names a tag no facet declares, a provider nothing declares, or a state scope none of its providers declares; the case is unresolved                                                                                                                                                                                                                                                                                                       |
| `RELMAP-EXE049` | a case is defined under no root of the suite; the case is unresolved                                                                                                                                                                                                                                                                                                                                                                             |
| `RELMAP-EXE050` | a `problem` of severity `error`: the cases listed stand, and the file is an unresolved `load-problem` entry of every request that reaches the suite                                                                                                                                                                                                                                                                                              |
| `RELMAP-EXE092` | the bindings a case's `relate` rules declare are not the ones its engine derives (below); the case is unresolved                                                                                                                                                                                                                                                                                                                                 |

`RELMAP-EXE040` to `RELMAP-EXE045` leave the suite not discovered.

A `relate` rule of a suite whose engine lists its cases is compared with
what the engine reports for the cases it matches. A declared
`exercises` or `uses` the engine reports itself for every one of them
is redundant (`RELMAP-EXE091`, info). One the engine does not report,
where it says `deps` are `complete`, is drift (`RELMAP-EXE090`,
warning): the engine misses a derivation or the declaration is stale.
Declared relations only ever add to what is derived.

### Bindings

A case **binds** a unit or a file when its own definition says which
one it is bound to: a queue consumer's scenario names the job it
takes, a handler's case the route it serves. The engine reads that
field and reports it as a dependency of the case's record,
`{"rel":"binds","path":"svc/mailer","role":"job"}`; a binding reaches
the case as `exercises` does, and the selection gives the reason
`binds`.

A `relate` rule may state what its cases are bound to:

```kdl
relate "mail/*" {
    binds "svc/mailer"
}
```

Where the suite's engine lists its cases, the bindings the rules
matching a case declare must be exactly those the engine derives for
it, whatever the listing's `deps` says: a declared binding the engine
does not derive, or one it derives that no matching rule declares, is
`RELMAP-EXE092` (`binding-drift`), and the case is unresolved. The
declaration and the field it mirrors therefore cannot part in silence.
A case no rule with `binds` matches keeps the bindings its engine
derives; a suite no engine lists has its declared bindings and nothing
to hold them against.

### Digests

A file is the finest thing a path names, and a case often depends on
part of one: the functions it runs, the rows it reads. An engine that
knows which part may say so with a `digest` on the `uses` dependency,
a digest of that part computed by the engine itself:

```json
{
  "rel": "uses",
  "path": "services/drive/src/dispatch.ts",
  "digest": "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
}
```

A change of the file then reaches the case only where the digest the
listing of the head gives differs from the one the cases filed under the
base give (usage profile, `reference/suite_runs.md`, What the base
knew). relmap reads nothing of the part: what the digest is of, and that
equal digests mean the case does not depend on what changed, is the
engine's promise, as `deps complete` is.

- A digest reads as `ALGORITHM:HEX`: the algorithm in lowercase letters
  and digits, words joined by `-`; the hex in lowercase, at least 32
  digits, in whole bytes. The two sides are compared as written.
- It qualifies a `uses` of one file. On `exercises` or `binds`, on a
  pattern or on an input, the listing is refused (`RELMAP-EXE044`): it
  would narrow what nobody can compare.
- The file must be one the discovery's `inputs` name, as a case's
  definition must, or the listing is refused (`RELMAP-EXE044`): a cached
  listing would give the digest of the file as it was.
- A dependency stated twice with different digests, or also stated
  without one (by a `relate`, the suite's own `uses` or a static
  enumerator), carries none: a declaration names the whole file.
- The case is selected, the reason naming both digests and why they did
  not hold it back, where the base gives none and the head one or the
  reverse (`one-sided`), where either is no digest (`unreadable`), where
  no cases are filed under the base or the case is not among them
  (`unfiled`), where the path is a directory (`not-a-file`), or where it
  was added or deleted (`added`, `deleted`).
- Only an equal pair holds the case back, and only from that path: a
  path it also `exercises`, `binds` or matches otherwise still reaches
  it. The changed path is then claimed by the case, and the suite's
  record notes it (`digest-held`).

A dependency neither side gives a digest is reached by its path, as
ever.

Under `select group` the engine is handed whole groups, so a label or
an exclusion must take every case of a group or none: one that takes
part of a group cannot be honoured, and the cases selected of the suite
do not run (`RELMAP-EXE059`, `partition-impossible`).

### The run records of `protocol 1`

A suite that declares `protocol 1` has its engine write what became of
each case as records: one JSON object per line and nothing else, in
the file its action is handed as `{records.file}`. Nothing the engine
prints is read for them, so its own output can stay what it is, and
such an action needs no parser (`RELMAP-RUN023` does not apply to it).

```json
{"type":"env","provider":"stack","phase":"setup","status":"ok","seconds":71.2}
{"type":"case-start","id":"account/sign-in.yaml"}
{"type":"case","id":"account/sign-in.yaml","status":"passed","duration_ms":4180,"checks":23,"sub":[{"name":"arm:rebuild","status":"not-run","reason":"no projection declared"}]}
{"type":"check","name":"arm:quiescence","status":"passed","members":1}
{"type":"env","provider":"stack","phase":"teardown","status":"ok"}
{"type":"end","dispatched":1,"terminal":1}
```

| Record            | Fields                                                                                                                                                                                                           |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `case-start`      | `id`: the engine began the case                                                                                                                                                                                  |
| `case`            | `id`; `status` (`passed`, `failed`, `errored`, `skipped`); `reason`, required for `skipped` and `errored`; optional `duration_ms`, `checks` (how many checks the case executed), `detail`, `evidence[]`, `sub[]` |
| `sub[]` entry     | `name`; `status` (`passed`, `failed`, `errored`, `skipped`, `not-run`); optional `reason`. A `failed` part of a `passed` case is refused                                                                         |
| `check`           | a standing check over the whole batch: `name`; `status` (`passed`, `failed`, `errored`, `not-run`); optional `reason`, `members`, `opt_outs[{case, reason}]`, `detail`                                           |
| `env`             | a step of an environment the engine runs itself: `provider`; `phase` (`setup`, `reset`, `teardown`); `status` (`ok`, `failed`); optional `seconds`, `detail`                                                     |
| `end`             | `dispatched` (the cases the engine was handed) and `terminal` (the `case` records it wrote); the last record                                                                                                     |
| `finding`, `test` | as an adapter writes them; a `test` is read as the case of that name                                                                                                                                             |

`failed` means the case found a defect in what it tests; `errored`
means it could not be judged (its setup, its environment, the engine).
An engine keeps the two apart. An engine handed a case or a group it
does not know refuses the whole invocation: a failing exit, and no
record.

The same records may come from an adapter instead: the action's run
form names a `format=adapter` parser, and that parser's program writes
`case-start`, `case`, `check`, `env` and `end` beside `finding` and
`test`. Only an action bound by a `protocol 1` suite may be read that
way. The program of an adapter every user of which is suite-bound may
name `{cases}` (one argument per unit of the batch, as in the action's
own command), `{cases.file}` and `{records.file}`:

```kdl
parser e2e-cases format=adapter tool=demo.e2e-adapter {
    run "{tool.e2e-adapter}" "records" "--case" "{cases}"
}
```

### One document per invocation, read through an adapter

An engine that judges one document per invocation and prints a stream
of its own needs no change to speak the protocol: the suite hands it
one case at a time, and an adapter turns each run's stream into that
case's record.

```kdl
repo demo {
    provider browser {
        kind capability
        platform linux
        probe "pagecheck-adapter" "ready" {
            ok 0
        }
    }
    parser pagecheck-cases format=adapter tool=demo.pagecheck-adapter {
        run "{tool.pagecheck-adapter}" "records" "--case" "{cases}"
    }
    action e2e kind=test tool=demo.pagecheck {
        on repo
        inputs "tests/e2e/**"
        timeout "20m"
        run "sh" "-c" #"exec "$0" run --format ndjson <"tests/e2e/$1""# "{tool.pagecheck}" "{cases}" {
            ok 0
            findings 1 2 3 4 5
            parse demo.pagecheck-cases
        }
    }
    suite e2e action=demo.e2e {
        about "One document per case"
        root "tests/e2e"
        discover static files "*.kdl"
        select case max=1
        protocol 1
        exercises "apps/site"
        requires browser
        checks required
    }
}
```

`max=1` makes every document a batch of its own: one run of the
engine, then one run of the adapter, which reads that run's output on
its standard input and is told the document, since the engine's stream
need not name it. The adapter answers with one `case` record for the
document (its `checks`, a `sub` entry per step, under `evidence` the
directory the engine kept of the run) and an `end` record. Every exit
by which the engine says that it judged the document, or why it could
not, is listed under `ok` or `findings`; the record then says which it
was:

| The engine's exit                                                                    | The adapter writes                                                                                                                       | The run                                                                   |
| ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| `ok`                                                                                 | `passed`                                                                                                                                 | complete, exit 0                                                          |
| a `findings` exit                                                                    | `failed`                                                                                                                                 | complete, exit 1 (`case-failed`)                                          |
| a `findings` exit                                                                    | `errored`, the reason saying what kept the document from being judged (it was refused, a step broke, a browser or a lease was not there) | withheld, exit 3 (`case-errored`)                                         |
| one the form does not list (a usage error, the engine's own exit after an interrupt) | no `case` record                                                                                                                         | withheld, exit 3 (`unexpected-exit`); the case is `not-run (batch-error)` |

The exit and the record are held against each other, and neither
passes a document alone: a `passed` record under a `findings` exit is
`nonzero-no-findings`, a `failed` record under exit 0 fails the run,
and exit 0 with no `case` record leaves the document `case-missing`.
An adapter that itself fails has written nothing that is read: the
batch is a parser error (`parser-invalid`), whatever the engine exited
with. The provider's probe is asked once, before the first document;
where it does not hold, no document's engine is started.

### The action's command line

A suite-bound action may name four placeholders beside the ones every
action has:

| Placeholder      | Stands for                                                              |
| ---------------- | ----------------------------------------------------------------------- |
| `{cases}`        | one argument per unit handed to the engine                              |
| `{cases.file}`   | a file in the task's scratch directory listing those units              |
| `{records.file}` | a file in the task's scratch directory the engine writes its records to |
| `{cases.order}`  | the order asked of an engine that honours one                           |

A suite that says `select case` or `select group` binds an action whose
run form names `{cases}` or `{cases.file}` (`RELMAP-TST005`); one that
selects by `suite` names neither.

A suite-bound action's `work` block needs no `test-names`: its suite's
discovery says what a work case is. Its placement is `place template`
(any other is `RELMAP-WORK007`), and the suite takes work cases where
it has a static enumerator and says `select case`: under
`relmap test --work`, a work file the enumerator yields at the path it
mirrors is a case of the suite with the origin `work`. What the engine
is handed, and what it must do with it, is in `reference/work_tests.md`
("Work cases of a suite").

### What a change reaches

A request that names paths or a change selects cases through these
declarations (usage profile, `reference/suite_runs.md`):

- a change in a unit the action is attached to, or in a file an
  `engine` pattern names, reaches every case;
- a change to a path a case `uses`, to what it `exercises` or `binds`
  or to a unit that one is built from or runs with, or to the `inputs`
  of a provider it requires, reaches that case; a `uses` whose digest is
  the same at the base and the head does not (Digests, above);
- a change to anything else under a root, the action's `inputs` or the
  suite's `uses` reaches no case in particular. A statically discovered
  suite cannot rule it out either, so the selection is left unresolved
  unless a `complete` pattern promises the stated relations are all
  there is for that path, or `whole allow` lets every case run for it.

`whole deny` suits a suite that is expensive to run whole: it then runs
whole only when asked with `--suite NS.SUITE --whole "REASON"`, and the
reason is kept. `whole allow` suits a cheap one.

## `provider`

```kdl
provider stack {
    kind environment
    about "The stack one runner invocation boots"
    inputs "infra/stack/**" "pnpm-lock.yaml"
    claim memory "2GiB"
    claim lock "stack-ports" scope=host
    state values share=same
    state clock share=solo
    clean {
        run "sh" "tools/no-listener.sh" {
            ok 0
        }
    }
}
provider browser {
    kind capability
    needs stack
    platform linux
    probe "runner" "doctor" {
        ok 0
    }
}
```

| Child                                               | Meaning                                                                                             |
| --------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `kind capability\|environment`                      | who runs the lifecycle: nobody (a probe decides readiness), or the engine inside its own invocation |
| `about "TEXT"`                                      | what the provider is                                                                                |
| `needs PROVIDER…`                                   | providers this one depends on; the chain has no circle (`RELMAP-TST009`)                            |
| `inputs "GLOB"…`                                    | files the environment is made of                                                                    |
| `platform linux\|macos…`                            | the platforms it exists on; absent, every platform                                                  |
| `probe "PROGRAM" "ARG"… { ok CODE… }`               | a read-only readiness check, run as written from the repository root; `ok` defaults to 0            |
| `precondition { run … { ok … } }`                   | a read-only check that must hold around every dependent batch                                       |
| `clean { run … { ok … } }`                          | `environment` only: a read-only check that nothing is left behind                                   |
| `claim memory …`, `claim lock …`, `claim exclusive` | as on a suite                                                                                       |
| `state NAME share=any\|same\|solo`                  | `environment` only: a state scope cases share inside one invocation, and how                        |

A check's command takes no placeholder. It is run as written from the
repository root, with the environment a task without tools gets, and
has 30 seconds: it answers a question and does no work. That it writes
nothing is the declaration's promise; the tracked-write guard of a run
is what catches one that does.

What a run does with each child (usage profile,
`reference/suite_runs.md`, Providers and claims):

- `platform`: on any other platform the batches that depend on the
  provider are not started (`precondition-unsupported`), and its probe
  is not run.
- `probe`: run once per run, before the first batch that depends on the
  provider. An exit outside `ok` leaves every such batch not started
  (`provider-unavailable`). `relmap plan test` runs none and lists it
  as pending.
- `needs`: a needed provider is asked before the one that needs it, and
  a batch depends on both.
- `precondition`: run before and after every batch that depends on the
  provider. Failing before, the batch is not started; holding before
  and failing after, the batch is a tool error (`precondition-lost`)
  and its cases keep what the engine said of them.
- `clean`: run after every batch that depends on the provider, however
  the batch ended. Failing, the batch is a tool error
  (`teardown-failed`), also when every case passed.
- `claim`: counts for every batch that depends on the provider, beside
  the suite's own. `claim exclusive` on a provider holds the run for
  every batch whose cases require it, and only for those: on a
  provider a label requires, it reaches that label's cases alone.
- `state NAME share=…`: how the cases of one batch may share the scope.
  A case carries one token per scope it touches; one without a token
  does not touch the scope. `any` constrains nothing: the engine
  isolates or resets the scope per case. Under `same`, only cases with
  an equal token share a batch. Under `solo`, a case that touches the
  scope runs alone.

A provider counts for a batch when one of the batch's cases requires
it: a provider only a `relate` or a label names is asked only when such
a case is selected. Cases that require different providers never share
a batch.

## `untested`

```kdl
untested "prose carries no behaviour" {
    glob "*.md"
    path "context"
}
```

Paths (`path`, from the root) and patterns (`glob`) whose change needs
no test, with the reason as the first argument.

## What `vet map` refuses

| Code            | Refused                                                                                                                                                                                                                                                       |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `RELMAP-TST001` | a suite binds an action nothing declares                                                                                                                                                                                                                      |
| `RELMAP-TST002` | a suite binds an action that is not of kind `test`                                                                                                                                                                                                            |
| `RELMAP-TST003` | a suite binds an action that is not `on repo`: any other action's findings are filtered to the request, which would hide a failed case                                                                                                                        |
| `RELMAP-TST004` | two suites bind one action                                                                                                                                                                                                                                    |
| `RELMAP-TST005` | `select case` or `select group`, and the action's run form has no place for the cases                                                                                                                                                                         |
| `RELMAP-TST006` | a suite the schema admits and relmap cannot use: two enumerators, an enumerator given another's arguments, an expression that does not compile or lacks its group, cases selected with no discovery, a claim that is no size, a lock without a key or a scope |
| `RELMAP-TST007` | a suite that selects by `suite` and declares a `label`, an `exclude`, a `relate` with `requires`, or requires a provider with a state shared `same` or `solo`: its engine cannot tell the cases apart                                                         |
| `RELMAP-TST008` | a provider nothing declares, named by a suite, a `relate`, a label or another provider                                                                                                                                                                        |
| `RELMAP-TST009` | providers that need one another in a circle; the chain is named                                                                                                                                                                                               |
| `RELMAP-TST010` | a provider relmap cannot use: a capability with a `state` or a `clean` check, a check that names a placeholder                                                                                                                                                |
| `RELMAP-TST011` | an engine discovery without `inputs`                                                                                                                                                                                                                          |
| `RELMAP-TST012` | a tag no facet declares                                                                                                                                                                                                                                       |
| `RELMAP-TST013` | a document under `map.local/` that configures, enables or disables a suite-bound action, or declares `untested`                                                                                                                                               |
| `RELMAP-TST014` | a suite or a provider declared under `map.local/`                                                                                                                                                                                                             |
| `RELMAP-TST015` | an `exercises`, `uses` or `root` written without a wildcard that names no file, directory or input                                                                                                                                                            |
| `RELMAP-TST030` | an engine discovery whose command names a placeholder other than `{repo}`, `{relmap}`, `{scratch}` and a `{capture.ACTION.KEY}` of an action the suite's action needs                                                                                         |
| `RELMAP-TST040` | an action's `memory` that is no size, or says more than a size and `advisory`                                                                                                                                                                                 |
| `RELMAP-TST041` | a suite's or a provider's `claim exclusive` given a key (a key is a lock's), given a scope (it holds its own run; only a lock reaches other runs), or written twice on one declaration                                                                        |

The test layer is the same on every machine, which is why nothing of
it lives in `map.local/`. A run verb (`check`, `fix`, `test`,
`install`, `run`, `plan`) does not start while one of these stands
(exit 2, cause `map-invalid`); the census and release verbs do not
read the layer and answer as they would without it.
