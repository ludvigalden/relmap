# Work tests

A work test is a temporary test kept out of committed source. It lives
in a **work-test directory**, which is any directory you name when you
run it (`relmap test --work`), and relmap places it where its test tool
runs it only then. relmap fixes no place for work tests, has no default
directory and no layout convention outside such a directory. Nothing
relmap does for a work test writes into the repository, into the
directory, or into a store a reference was resolved from.

## What `--work` takes

`relmap test --work ARG…` and `relmap plan test --work ARG…` take one or
more arguments. `--work` with none is a usage error
(`RELMAP-REQ030`, `work-needs-argument`): there is no place to default
to. A path beside `--work` is refused (`RELMAP-REQ034`); selection is
by the arguments, plus `--only` and `--with`.

| Argument                                  | Meaning                                                                                                |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| an absolute path to an existing directory | that directory is a work-test directory                                                                |
| anything else                             | a **work reference**, handed unread to the declared resolver, which answers with work-test directories |

A relative path is therefore a reference, even where a directory of
that name exists: relmap does not second-guess what a resolver reads.
An absolute path that is not an existing directory is a usage error
(`RELMAP-REQ033`, `work-dir-missing`), never a fallback to the
resolver.

A work test copied into the tree is committed test code, which
`relmap check` refuses (`reference/committed_tests.md`).

## Inside a work-test directory

- A path **mirrors** the repository:
  `DIR/pkg/go/x/x_probe_test.go` belongs to `pkg/go/x/`,
  `DIR/crates/ledger/tests/probe.rs` to `crates/ledger` as an
  integration test, `DIR/crates/ledger/src/probe.rs` to it as an
  in-crate module. The mirrored directory must exist
  (`RELMAP-WORK003`, naming both paths, refusing the run), unless it
  lies inside a unit of an action that takes the work test and places
  it in a work copy, which makes the directory: a crate with no
  `tests/` directory takes an integration work test.
- Work files are classified with the map's classes at the paths they
  mirror. A work file is a **work test** of an action when its class
  carries the `test` tag or the action's `work` block names its class
  in `test-names`; every other work file is a **companion** (data, a
  helper), placed with the work tests of its group. A work file of a
  class that carries the `test` tag in which no `test-names` expression
  of an action that would run it finds a name runs nothing: it is
  placed as a companion, gets a `vacuous` row of its own (`no test
names found`, with no task) and withholds the verdict. A work test's
  unit, workspace and group are those of the directory it mirrors.
- A task's companions come only from the work-test directories of the
  work tests it runs. Within a run a mirrored path belongs to one work
  file: two files of two directories that mirror one path refuse the
  run (`RELMAP-WORK011`, `work-mirror-collides`).
- `.git` and the directories a tool `prune`s are not entered. Where one
  directory of a run lies inside another, each file belongs to the
  innermost. A symbolic link below the directory is read where it
  resolves to a file inside the directory; one that leaves it, or
  resolves to nothing, is not followed and is reported (see
  "Every file is accounted for").

A work-test directory git ignores is no part of the map's index: plain
`relmap test`, `check`, `vet` and the census verbs never see its files,
and no ordinary action is ever given one. Work tests run only under
`--work`; no hook runs them.

## Boundary checks

Each check runs at `relmap test --work` (and `plan test --work`), on
every work-test directory of the run, after symbolic links in its path
are resolved. The resolved path is what the checks and the records use:
from the repository root for a directory inside the repository, absolute
for one outside.

| Where the directory lies        | Rule                                                                                                                                                                                              |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| the repository root, or above   | refused: `RELMAP-WORK008`, `work-dir-escapes`                                                                                                                                                     |
| inside the repository           | git must ignore it (`RELMAP-WORK009`, `work-dir-not-ignored`) and neither the index nor `HEAD` may hold a file of it (`RELMAP-WORK010`, `work-dir-tracked`: tracked or only staged); else refused |
| inside, and git cannot be asked | no git on `PATH`, or no repository: the run goes on, the directory reads `unchecked` and the summary says `work-boundary: unchecked`                                                              |
| outside the repository          | nothing to check against this repository's git; the directory reads `outside-repository`                                                                                                          |

Every refusal above is a usage error, exit 2, before anything is
placed.

What keeps work tests out of commits is therefore the ignore rule and
this check, not a location relmap knows: where relmap owns the
repository's `.gitignore`, its allowlist ignores every directory the
map does not name, and a file added from an ignored directory all the
same is `RELMAP-FILE011` in `vet map` (`reference/git_files.md`). The
pre-commit hook has no duty of its own for work files, and nothing
checks a commit made without relmap in its path.

## The resolver

A map, or a library, declares the tool that turns a work reference into
work-test directories:

```kdl
work {
    resolve tool=NS.TOOL {
        run "ARG"… "{ref}" "ARG"…
    }
}
```

- `tool` is an ordinary `tool` declaration: probed, provisioned and
  pinned like any other, and a resolver no provider has withholds the
  run that needs it (`RELMAP-TOOL001`, exit 3). `run` holds the
  arguments its executable is given. `{ref}` stands for the references
  of the run: an argument that holds it is repeated once for each
  reference. It is the one placeholder `run` expands; a `run` without
  it, or with another, is `RELMAP-WORK007`.
- A map's own `work` node replaces a library's, and one under
  `map.local/` replaces the map's; each layer writes at most one
  (`RELMAP-WORK007`). The built-in libraries declare no resolver. A
  reference given where none is declared is a usage error that names
  the declaration to write (`RELMAP-REQ032`); `--work /ABS/DIR` needs
  no resolver, and runs whether or not one is declared or installed.
- **Request.** One process per run, given every reference of the run;
  its working directory is the repository root; it inherits the
  caller's environment, less the credentials relmap withholds from
  every tool that does not declare them (`--env-allow NAME` passes
  one), and gets the tool's own `env` and `PATH`.
- **Response**, one JSON document on standard output:

  ```json
  {
    "work_resolve": 1,
    "dirs": [
      {
        "dir": "/abs/path",
        "ref": "<canonical reference>",
        "label": "<short display name>",
        "requested": true
      }
    ],
    "unavailable": [{ "ref": "…", "reason": "…" }]
  }
  ```

  `dirs` lists the work-test directories of the items the references
  name and of their descendants, in a stable order, each directory
  once; `requested` marks the items the request named. An item with no
  work-test directory is simply absent. `ref` and `label` are opaque to
  relmap: it shows them in its records and never reads them. Each `dir`
  is treated exactly as an absolute-path argument, boundary checks
  included; one a path argument or another reference also names is one
  directory. Unknown top-level keys are ignored.

| What the resolver does                                                                                                                                      | What relmap makes of it                                                                                       |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| exits non-zero with a diagnostic on standard error and no document (an unknown, ambiguous or malformed reference)                                           | a usage error, exit 2, `RELMAP-REQ031` `work-unresolved`, the resolver's lines passed on; nothing runs        |
| lists a reference under `unavailable` (its store is not on this device)                                                                                     | `RELMAP-EXE080` `work-unavailable`, exit 3; nothing runs, so what the other references hold is no pass either |
| answers an unknown `work_resolve` version, something that is not one JSON document, a relative, missing or repeated `dir`, or a document on a non-zero exit | a protocol violation: `RELMAP-EXE081` `work-resolve-protocol`, exit 3; nothing runs                           |
| answers no directory at all                                                                                                                                 | the run plans nothing and is `vacuous`, exit 3                                                                |

A resolver writes nothing when it resolves, runs fast, and needs no
network: it runs before every work run that names a reference.

### Migrating from a declared work root

Earlier versions declared one work root, `work "ROOT" { tests
"PATTERN"… }` (the core library declared one too), and `--work
[PATH]…` selected below it. That node, its
default, the `vet map` checks of the root (`RELMAP-WORK001`,
`RELMAP-WORK002`), the pre-commit refusal of staged work paths
(`RELMAP-HOOK006`), the generated ignore line for the root and the
"work tests left out" note of plain `relmap test` are gone; the three
codes are retired and not reused.

- What was a binding root is now any directory you name, by its
  absolute path: `relmap test --work "$PWD/ROOT/tests"`. The files in
  it need no change; paths inside mirror the repository as before.
- Selecting by a path of the root or a mirrored path
  (`--work pkg/a`) is gone: name the directories, or keep work tests
  that are run apart in directories of their own.
- A map that still writes `work "ROOT"` does not read: the reader
  reports the argument, and `RELMAP-WORK007` under it says what to
  write instead. Delete the node; add a resolver only if you run by
  reference.
- A directory inside the repository must now be ignored by your own
  rules: nothing ignores `.work` for you unless the map's ignore rules
  or its allowlist do.

## The `work` block of a test action

```kdl
action test kind=test tool=go.go {
    …
    args vet "-vet=off" unless="work"
    run "go" "test" "-json" "{vet}" "{work-overlay}" "{members}" { … }
    work {
        test-names #"^func ((?:Test|Fuzz)\w*)\("# class=go-test
        place overlay {
            mapping json {
                object "Replace"
            }
            name "zz_work_{work.name}"
        }
        args work-overlay "-overlay={work.overlay}" "-run" "{work.test-filter}"
    }
}
```

| Child                                  | Meaning                                                                                                                                                                                                           |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `test-names "REGEX" [class=CLASS]`     | the test names a work test of the class declares (no `class`: every class): for each match, its group `name`, else its first group that matched, else the whole match; `^` and `$` match at line ends. Repeatable |
| `place overlay\|template\|copy { … }`  | a placement rule; the first whose `when` conditions all hold for a work test places it                                                                                                                            |
| `var NAME { read …; default "VALUE" }` | a value read at the root of each work test's unit (its group's directory when the action selects no unit kind), as an action's `var` is read, for its placed name and edits: `{var.NAME}`                         |
| `env NAME "VALUE"`                     | set for work tasks only                                                                                                                                                                                           |
| `args NAME "ARG"… [when=] [unless=]`   | an argument group that expands for work tasks only, and as nothing for the action's other tasks                                                                                                                   |

Beside these, an action's own argument groups take the condition
`work` (`when="work"`, `unless="work"`): whether the task runs work
tests. `configure NS.A { work { … } }` replaces an action's work block
as a whole. A work block on an action of another kind than `test` is
`RELMAP-WORK007`, as is a block that names no `test-names` or no
`place`, or a rule of the wrong shape.

### Placement rules

`when "path GLOB"`: the work test's mirrored path, read from the root
of its unit (its group's directory when the action selects no unit
kind), matches the pattern (`path "src/**"`). Any other condition is
`RELMAP-RUN004`.

- **`place overlay { mapping json { object KEY }; name "TEMPLATE" }`**:
  the engine writes the mapping (the placed path of each work test and
  companion beside it to its work file, canonical absolute paths) as a
  JSON object under KEY into the task's scratch, `{work.overlay}`. The
  key is the library's to declare (it is what the tool reads); a rule
  without one is `RELMAP-WORK007`, and the engine supplies none. The
  placed path is the mirrored directory and the expanded `name`. The
  tree is untouched; a placed path that exists is refused
  (`RELMAP-WORK004`): the overlay would silently shadow it.
- **`place template { file "NAME" "LINE"… }`**: each file rendered
  into the task's scratch directory `{work.dir}`, its lines joined, with
  `{%NAME%}` placeholders (braces of code stay literal): `config` (the
  task's configuration file, absolute), `work.files` (the work tests'
  files, a JSON array of absolute paths), `work.mirror` (a JSON object
  from each work file's directory to the directory it mirrors, both
  absolute), `work.dir`, `group.root`, `repo`, `unit.path`,
  `unit.root`. The work tests run where they lie.
- **`place copy [{ name "TEMPLATE"; file "PATH" "LINE"…; edit …; qualify … }]`**:
  a **work copy** of the group under
  `$XDG_CACHE_HOME/relmap/work/CHECKOUT/GROUP/` (`~/.cache` when the
  variable is not set; both keys the BLAKE3 of the checkout's
  canonical path and of the group's directory; made readable by its
  owner alone, 0700): the group directory's files on disk, and of each
  directory above it only what the task reads there, from declarations:
  the marker files of the kinds of the units and workspaces rooted
  there and of the action's own kinds, the action's `config` names, and
  the files its variables read. `.git`, the run's work-test
  directories, another repository's work tree and every file the
  `core.secrets` ignore set matches (anywhere: a `.env`, a `*.pem`) are
  left out; a directory a tool `prune`s is linked, not copied. Each work test is placed at its mirrored path
  (with `name`, in its mirrored directory), each companion at the path
  it mirrors; a placed path the repository holds is refused
  (`RELMAP-WORK004`). Each `file "PATH" "LINE"…` of the rule is
  rendered per work test at PATH from its unit's root, its lines
  joined, `{%NAME%}` placeholders taking the item values listed below,
  and placed with it. Then each `edit` of the rule applies, per work
  test:
  - `edit append-line "FILE" "TEXT" { else "FILE"… }`: the line
    appended to the first of the files the copy holds;
  - `edit json|toml "FILE" { merge "FRAGMENT"; set "/POINTER" VALUE;
delete "/POINTER"; append "/POINTER" VALUE… { item "FRAGMENT"… };
remove "/POINTER" VALUE… { item "FRAGMENT"… } }`: the operations of
    owned files (`owned_files.md`), in order, and the file edited in
    place as an owned file is, its comments and layout kept (a merge
    patch and an `item` in the file's own format, an `item` one element
    such as a TOML `[[test]]` table's body; a pointer that is not one,
    or a fragment or item that does not read, is `RELMAP-WORK007`).
    A FILE is read from the work test's unit root; the files, the line
    and every string an operation writes take `{work.placed}`
    (absolute, in the copy), `{work.mirror}`, `{work.source}` (the work
    file, absolute), `{work.stem}`, `{work.name}`, `{work.parent}` (the
    directory it mirrors, from its unit's root: `src/foo` for
    `src/foo/probe.rs`, `.` at the root), `{unit.path}`,
    `{unit.root}`, `{repo}` (the copy's root), `{group.root}` and
    `{var.NAME}`.

  `qualify "PATH" separator="SEP" [strip="DIR"]` (any placement) says
  how the tool names the work test's tests: `PATH SEP NAME`, PATH
  expanded with `{work.stem}`, `{work.name}`, `{work.parent}`,
  `{unit.path}` and `{var.NAME}`, its `/` turned into SEP, a first
  directory DIR and every `.` dropped (`qualify
"{work.parent}/zz_work_{work.stem}" separator="::" strip="src"` names
  `src/math/twice.rs`'s test `doubles` `math::zz_work_twice::doubles`).
  `{work.test-names}` and `{work.test-filter}` then give the full
  names, and a test record is the work test's only when its name is one
  of them (or a subtest of one, `NAME/case`): a committed test of the
  same short name, run or not, is never credited to it.

  The copy keeps a manifest of each file's digest, size and
  modification time as written, of what is linked, and of what relmap
  placed or edited; what a use places and edits is recorded before
  the copy changes. Every use takes the copy's lock for the whole
  task (a second run on the same group waits, and says so), then
  brings the copy to the repository with this use's placements: a
  file whose content and stamp are unchanged is left alone (so a
  build tool's fingerprints hold), a changed one is written through a
  temporary name and a rename, and whatever the copy holds beyond
  that (an earlier run's placements, files the repository no longer
  has, a tool's leftovers) is removed; an edited file is the
  repository's file with this use's edits. A run killed at any point,
  SIGKILL included, leaves the repository untouched, and the next use
  repairs the copy. The task runs with the copy as its root, and every
  cache of its tools scoped to the checkout is keyed further by
  `work` (`CARGO_TARGET_DIR` and the like), so it never disturbs what
  the checkout's own tasks built.

### Placeholders of a work task

An action with a work block expands, in its forms, argument groups and
environment: `{work.test-filter}` (the test names as an anchored
alternation, `^(A|B)$`, for `-run` or a filter argument),
`{work.test-names}` (one argument per test name; spaced in a longer
argument), `{work.files}` (one argument per work test: its placed
path, absolute; the work file itself under a template),
`{work.overlay}` and `{work.dir}` (in the task's scratch), and
`{work.source-dir}` (the directory the work tests lie in, inside their
work-test directory, absolute: an action that names it runs the work
tests of each directory as a task of its own, so the value is one
directory, and every file at or below it is the task's to read). A name
used in a placed name is one of `{work.stem}`, `{work.name}` and
`{var.NAME}`.

## Results

A work run writes one `work-dir` record per work-test directory, before
its tasks: `dir`, `boundary` (`checked`, `unchecked` or
`outside-repository`), the resolver's `ref` and `label` (`null` for a
directory named by its path) and `requested`. The human view has the
same as `work-dir DIR: BOUNDARY` lines.

Every finding and test record a work task's tool reports is read back
through the placement table and the copy root, so it names the work
file; a failed test the output places nowhere is placed in the work
test that declares it. Each work test gets its own row (a `work`
record, after its task's): `passed`, `failed`, `vacuous` (no executed
test of the ones it declares was attributed to it: never passed), or
`error`. A vacuous row makes its task a `vacuous` tool error. A work
test that does not compile (its file or placed path named in the
output, or a finding located in it, before any test ran) fails its
group as `work-not-compiled` (`RELMAP-WORK005`), naming the file; the
other work tests of the group are `vacuous`, withheld by it. A
placement that fails is `work-placement-failed` (`RELMAP-WORK006`).

### Every file is accounted for

Each file of a work-test directory of the run is a work test a task
runs, a companion a task places, a file at or below the directory a
task is handed as its work tests' own (`{work.source-dir}`), or it gets
a `work` row of its own with status `skipped` and a `reason`:

| `reason`                | The file                                                                          |
| ----------------------- | --------------------------------------------------------------------------------- |
| `label`                 | is a work test of an action that runs only with a label the run does not give     |
| `disabled`              | is a work test of an action that is off                                           |
| `not-selected-by-only`  | is a work test of an action `--only` leaves out                                   |
| `config-missing`        | is a work test of an action that found no configuration it requires for its group |
| `no-work-block`         | is test code that no test action's `work` block takes                             |
| `not-a-test`            | is neither a work test nor a companion of a task of the run                       |
| `link-leaves-directory` | is a symbolic link that leaves the directory or resolves to nothing               |

**Any such row withholds the verdict** (`RELMAP-EXE082`,
`work-skipped`, exit 3): asking for a directory and not running what is
in it is never a pass. The work tests that did run are reported beside
it. Where several actions would take a file, the row gives the reason
of the one closest to running it.

The summary record of a work run, and of one refused before it started,
carries `"scope":"work"` and `"work":{"dirs":N,"tests":N,"boundary":…}`:
the directories it was over, the work tests its tasks placed, and the
weakest standing of its directories (`unchecked`, else `checked`, else
`outside-repository`; `null` without one). The summary line ends `;
scope: work`, and with `; work-boundary: unchecked` when a directory
inside the repository could not be checked. A run over directories that
hold no work test plans nothing and is `vacuous`, exit 3. A work run
supports a claim about work in progress; it does not stand in for the
committed tests.

`relmap plan test --work ARG…` shows, without running anything, each
directory, where each work test would be placed, by which task, under
which names and filter, and the rows of the files nothing would run
(usage `reference/verbs.md`).

## What the built-in libraries do

| Language                   | Placement                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Go (`go.test`)             | `overlay` into the mirrored package directory as `zz_work_NAME`, beside the package's own files: unexported names, internal imports and the package's `testdata` are the work test's own. `go test -json -overlay={work.overlay} -run {work.test-filter} ./DIR`; vet runs as go test runs it and reports the work file; an overlay maps Go files only, so data a work test keeps beside it (its own `testdata/`) is read through `RELMAP_WORK_DIR`, the directory the work test lies in, set for its task (each directory of work tests runs as a task of its own); no `-count=1`, so an unchanged work test replays from go's test cache                                                                                                                                                                                                                                                                                                                      |
| Rust (`rust.test`)         | `copy` of the workspace: an integration test (`tests/**`) at `tests/zz_work_STEM.rs`, compiled as module `zz_work_STEM` of the test target `zz_work_STEM` whose root `tests/zz_work_STEM/main.rs` the rule renders (declared a `[[test]]` of the crate); an in-crate module (`src/**`) at its mirrored path, compiled through `#[cfg(test)] #[path = "PLACED"] mod zz_work_STEM;` appended to the file of the module whose directory it mirrors (`src/foo.rs`, else `src/foo/mod.rs`, for `src/foo/probe.rs`; the crate root, `[lib] path` of the crate's `Cargo.toml`, else `src/lib.rs`, else `src/main.rs`, for `src/probe.rs`), so `use super::*` reaches that module's private items; `cargo test --no-fail-fast -p ID -- --exact PATH::NAME…` with the work-scoped target directory, each name the full path of a test in the work test's module (`zz_work_STEM::NAME`, `foo::zz_work_STEM::NAME`), so no committed test runs and none is credited to it |
| TypeScript (`node.vitest`) | `template`: `vitest.work.config.mjs` with no bare import, importing the group's Vitest configuration by its absolute path, `root` the group's directory, `include` the work specs, and a `resolveId` plugin resolving an import relative to a work spec beside it, else in the directory it mirrors; `vitest run … --config` it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Python (`python.pytest`)   | `copy` of the project, the work test at its mirrored path, so the `conftest.py` files above it and imports relative to its package behave as for a committed test; pytest is given the work tests alone, with `-p no:cacheprovider` and `--junitxml`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
