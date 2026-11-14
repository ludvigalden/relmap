# Work tests

A work test is a temporary test kept out of committed source: it lives
under the **work root**, an ignored directory, and relmap places it
where its test tool runs it only when asked (`relmap test --work`).
Nothing relmap does for a work test writes into the repository.

## The work root

```kdl
work ".work" {
    tests "tests" "*/tests"
}
```

The core library declares this one (`profiles/core/work.kdl`, imported
by every run library that places work tests). A map's own `work` node
replaces the library's, and one under `map.local/` replaces the map's;
each layer declares at most one (`RELMAP-WORK007`). Without `tests`,
the patterns are `tests` and `*/tests`.

- The work root is never part of the map's index, ignored or not: no
  ordinary action ever selects a work file. The generated `.gitignore`
  ignores it; `relmap vet map` reports a work root git does not ignore
  (`RELMAP-WORK001`) and a file under it that a commit holds
  (`RELMAP-WORK002`), once the directory exists and the repository is
  a git work tree. The pre-commit hook refuses a commit that stages a
  path under it (`RELMAP-HOOK006`), and never runs a work test.
- A **binding root** is the first directory below the work root whose
  path, from the work root, matches one of the `tests` patterns:
  `.work/tests/`, `.work/probe/tests/`. A file in no binding root is
  left alone.
- Below a binding root a path **mirrors** the repository:
  `.work/tests/pkg/go/x/x_probe_test.go` belongs to `pkg/go/x/`,
  `.work/tests/crates/ledger/tests/probe.rs` to `crates/ledger` as an
  integration test, `.work/tests/crates/ledger/src/probe.rs` to it as
  an in-crate module. The mirrored directory must exist
  (`RELMAP-WORK003`, naming both paths, in `vet map` and refusing
  `relmap test --work`), unless it lies inside a unit of an action that
  takes the work test and places it in a work copy, which makes the
  directory: a crate with no `tests/` directory takes an integration
  work test.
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
  the files its variables read. `.git`, the work root, another
  repository's work tree and every file the `core.secrets` ignore set
  matches (anywhere: a `.env`, a `*.pem`) are left out; a directory a
  tool `prune`s is linked, not copied. Each work test is placed at its mirrored path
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
`{work.source-dir}` (the work tests' own directory under the work
root, absolute: an action that names it runs the work tests of each
directory as a task of its own, so the value is one directory). A name
used in a placed name is one of `{work.stem}`, `{work.name}` and
`{var.NAME}`.

## Results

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

`relmap plan test --work [PATH]...` shows, without running anything,
where each work test would be placed, by which task, under which names
and filter (usage `reference/verbs.md`).

## What the built-in libraries do

| Language                   | Placement                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Go (`go.test`)             | `overlay` into the mirrored package directory as `zz_work_NAME`, beside the package's own files: unexported names, internal imports and the package's `testdata` are the work test's own. `go test -json -overlay={work.overlay} -run {work.test-filter} ./DIR`; vet runs as go test runs it and reports the work file; an overlay maps Go files only, so data a work test keeps beside it (its own `testdata/`) is read through `RELMAP_WORK_DIR`, the work test's directory, set for its task (each directory of work tests runs as a task of its own); no `-count=1`, so an unchanged work test replays from go's test cache                                                                                                                                                                                                                                                                                                                                |
| Rust (`rust.test`)         | `copy` of the workspace: an integration test (`tests/**`) at `tests/zz_work_STEM.rs`, compiled as module `zz_work_STEM` of the test target `zz_work_STEM` whose root `tests/zz_work_STEM/main.rs` the rule renders (declared a `[[test]]` of the crate); an in-crate module (`src/**`) at its mirrored path, compiled through `#[cfg(test)] #[path = "PLACED"] mod zz_work_STEM;` appended to the file of the module whose directory it mirrors (`src/foo.rs`, else `src/foo/mod.rs`, for `src/foo/probe.rs`; the crate root, `[lib] path` of the crate's `Cargo.toml`, else `src/lib.rs`, else `src/main.rs`, for `src/probe.rs`), so `use super::*` reaches that module's private items; `cargo test --no-fail-fast -p ID -- --exact PATH::NAME…` with the work-scoped target directory, each name the full path of a test in the work test's module (`zz_work_STEM::NAME`, `foo::zz_work_STEM::NAME`), so no committed test runs and none is credited to it |
| TypeScript (`node.vitest`) | `template`: `vitest.work.config.mjs` with no bare import, importing the group's Vitest configuration by its absolute path, `root` the group's directory, `include` the work specs, and a `resolveId` plugin resolving an import relative to a work spec beside it, else in the directory it mirrors; `vitest run … --config` it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Python (`python.pytest`)   | `copy` of the project, the work test at its mirrored path, so the `conftest.py` files above it and imports relative to its package behave as for a committed test; pytest is given the work tests alone, with `-p no:cacheprovider` and `--junitxml`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
