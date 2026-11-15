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
| `relate "CASE-GLOB" { exercises; uses; requires; tags }`         | relations for the cases the pattern matches, where discovery cannot know them; they add to what is derived and never remove                                    |
| `label NAME { reason "TEXT"; cases "GLOB"…; requires P…; solo }` | cases that run only when the label or the case is named; `solo` gives each a batch of its own                                                                  |
| `exclude "REASON" { cases "GLOB"… }`                             | cases left out of every run, with the reason                                                                                                                   |
| `whole allow\|deny`                                              | whether every case may run without a reason: with no source in the request, or when a change hits the suite's scope and nothing finer is known; default `deny` |
| `checks required`                                                | a passed case reports at least one executed check; needs `protocol 1`                                                                                          |
| `claim memory "SIZE" [advisory]`                                 | what one invocation needs: `512MiB`, `2GiB`                                                                                                                    |
| `claim lock "KEY" scope=run\|checkout\|host`                     | a lock one invocation holds                                                                                                                                    |

### Static enumerators

| Form                                                                     | A case is                                                                                                                                      |
| ------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `discover static dirs [marker="FILE"] [depth=N]`                         | each directory `N` levels below a root (default 1), holding `FILE` when one is named                                                           |
| `discover static files "GLOB"… { except "GLOB"… }`                       | each file under a root matching a pattern and no exception                                                                                     |
| `discover static lines "FILE" { case REGEX; dep REGEX [prefix="DIR/"] }` | each line of `FILE` the `case` expression matches; its group `id` is the case, and a `dep` line's group `path` names a file the open case uses |
| `discover static markers "GLOB" key="KEY"`                               | each file matching a pattern, named by the scalar at its top-level `KEY`                                                                       |

A pattern of `files`, `except` and `markers` without a `/` matches a
name at any depth below the root; one with a `/` is read from the root.
A case's id is its path from the root (`dirs`, `files`), the captured
name (`lines`) or the scalar (`markers`): never a position, so
reordering a manifest or a directory changes no id. An id is at most
512 bytes, holds no control character, has no whitespace at either end
and does not start with `-`: it is handed to engines as an argument.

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
discovery says what a work case is.

### What a change reaches

A request that names paths or a change selects cases through these
declarations (usage profile, `reference/suite_runs.md`):

- a change in a unit the action is attached to, or in a file an
  `engine` pattern names, reaches every case;
- a change to a path a case `uses`, to what it `exercises` or to a unit
  that one is built from or runs with, or to the `inputs` of a provider
  it requires, reaches that case;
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

| Child                                 | Meaning                                                                                             |
| ------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `kind capability\|environment`        | who runs the lifecycle: nobody (a probe decides readiness), or the engine inside its own invocation |
| `about "TEXT"`                        | what the provider is                                                                                |
| `needs PROVIDER…`                     | providers this one depends on; the chain has no circle (`RELMAP-TST009`)                            |
| `inputs "GLOB"…`                      | files the environment is made of                                                                    |
| `platform linux\|macos…`              | the platforms it exists on; absent, every platform                                                  |
| `probe "PROGRAM" "ARG"… { ok CODE… }` | a read-only readiness check, run as written from the repository root; `ok` defaults to 0            |
| `precondition { run … { ok … } }`     | a read-only check that must hold around every dependent batch                                       |
| `clean { run … { ok … } }`            | `environment` only: a read-only check that nothing is left behind                                   |
| `claim memory …`, `claim lock …`      | as on a suite                                                                                       |
| `state NAME share=any\|same\|solo`    | `environment` only: a state scope cases share inside one invocation, and how                        |

A check's command takes no placeholder.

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

| Code            | Refused                                                                                                                                                                                                                                                |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `RELMAP-TST001` | a suite binds an action nothing declares                                                                                                                                                                                                               |
| `RELMAP-TST002` | a suite binds an action that is not of kind `test`                                                                                                                                                                                                     |
| `RELMAP-TST003` | a suite binds an action that is not `on repo`: any other action's findings are filtered to the request, which would hide a failed case                                                                                                                 |
| `RELMAP-TST004` | two suites bind one action                                                                                                                                                                                                                             |
| `RELMAP-TST005` | `select case` or `select group`, and the action's run form has no place for the cases                                                                                                                                                                  |
| `RELMAP-TST006` | a suite the schema admits and relmap cannot use: two enumerators, an enumerator given another's arguments, an expression that does not compile or lacks its group, cases selected with no discovery, a claim that is no size or a lock without a scope |
| `RELMAP-TST007` | a suite that selects by `suite` and declares a `label`, an `exclude`, a `relate` with `requires`, or requires a provider with a state shared `same` or `solo`: its engine cannot tell the cases apart                                                  |
| `RELMAP-TST008` | a provider nothing declares, named by a suite, a `relate`, a label or another provider                                                                                                                                                                 |
| `RELMAP-TST009` | providers that need one another in a circle; the chain is named                                                                                                                                                                                        |
| `RELMAP-TST010` | a provider relmap cannot use: a capability with a `state` or a `clean` check, a check that names a placeholder                                                                                                                                         |
| `RELMAP-TST011` | an engine discovery without `inputs`                                                                                                                                                                                                                   |
| `RELMAP-TST012` | a tag no facet declares                                                                                                                                                                                                                                |
| `RELMAP-TST013` | a document under `map.local/` that configures, enables or disables a suite-bound action, or declares `untested`                                                                                                                                        |
| `RELMAP-TST014` | a suite or a provider declared under `map.local/`                                                                                                                                                                                                      |
| `RELMAP-TST015` | an `exercises`, `uses` or `root` written without a wildcard that names no file, directory or input                                                                                                                                                     |

The test layer is the same on every machine, which is why nothing of
it lives in `map.local/`. A run verb (`check`, `fix`, `test`,
`install`, `run`, `plan`) does not start while one of these stands
(exit 2, cause `map-invalid`); the census and release verbs do not
read the layer and answer as they would without it.
