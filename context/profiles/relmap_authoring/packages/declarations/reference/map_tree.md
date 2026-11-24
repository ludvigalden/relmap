# The map tree

A repository's map is the set of documents under `map/`, each with one
`repo NAME` root. The declared name is free-form: agreeing on one name
across documents and matching the repository's directory or git name
is a convention, not a check `relmap vet map` performs. Any document
shape can live in any file; the common split is one file per area
(units, lines, edges, inputs, artifacts, rules), but relmap imposes no
file names.

A document may instead root at `profile NAME`; profile documents are
the vocabulary of kinds and classes a map imports (see
`reference/profile_documents.md`).

```kdl
repo demo {
    import "$relmap/profiles/core/profile.kdl"
    import "$relmap/profiles/rust/profile.kdl"
    import "$relmap/profiles/node/profile.kdl"
    import "$relmap/profiles/terraform/profile.kdl"
    import "$relmap/profiles/content-site/profile.kdl"
    import "$relmap/profiles/go/profile.kdl"
    import "$relmap/profiles/rust/tools.kdl"
    import "$relmap/profiles/node/tools.kdl"

    area "pkg" "tools" "site" "*.md" "*.toml"
    area "examples" role=fixture

    apply content-site {
        at "site"
    }
    disable node.biome-format

    policy {
        version-authority changelog
        unknown-unit error
        part-edges rust
    }

    facet role {
        tag library parent=code description="A crate or package other units link"
        tag internal-tool parent=code description="Built for this repository, never published"
    }

    class release-record {
        tags config generated
        glob "*.json" {
            in-dir "changelog/versions"
        }
        overrides json-config
        set linguist-generated #true
    }

    exclude "probe trees" {
        dir "probes"
        path "expected"
    }
    untracked "generator output is rebuilt, never committed" {
        under "gen"
    }
}
```

## Imports

`import "PATH"` pulls another document's declarations into the map.
Paths starting `$relmap/` reach the built-in profile library embedded in
the binary; every other path is relative to the repository root.

- `repeated=reject|coalesce|instantiate` decides what happens when the
  same document arrives more than once (several ecosystem profiles each
  import the core profile with `repeated=coalesce`). Documents are read
  in byte order of their paths, so when two map documents import one
  library, each import after the first says `repeated=coalesce`;
- `as=NAME` is accepted and changes nothing: what a library declares
  is named after its profile (`rust.rustfmt`), however it is imported.

References a document does not declare must resolve through an import:
a tag or inference named nowhere fails `relmap vet map` with
`KDLITH-REF001`.

## Applying a profile by directory

A structure profile selects the directories its component markers match.
`apply PROFILE { at PATH ... }` extends a profile to directories its
markers would not select.

## Areas

A map says where relmap looks. `area "PATTERN"…` names files and
directories from the repository root; `*` matches within one path
segment, and `.` is the whole repository. A map with no area reads
nothing, and every verb that reads files fails with `RELMAP-AREA001`;
`relmap map suggest` drafts the lines.

- A directory an area matches is walked in full, less what the
  sections below leave out. A file it matches is taken as it is.
  Nothing outside an area is read: a new file or package under an area
  needs no edit, and a stray directory beside one is never seen.
- A unit is a directory holding a kind's marker, inside an area or at
  an ancestor of one: with `area "pkg"`, the `go.mod` or the workspace
  `Cargo.toml` at the root still makes the root module and the
  workspace, though no area holds the file itself. Such a marker, and
  the manifests its kind reads beside it, are the only things read
  above an area.
- A file belongs to the nearest unit of each kind at or above it: a
  source file of a node package inside a crate inside a root Go module
  belongs to all three.
- `area "PATTERN"… role=fixture` declares a tree that holds real
  markers but is data (example projects, a fixture corpus): its files
  are classified like any other, and its markers make no unit; a file
  of it no class claims is no warning, as data needs no class. Every
  file of it carries the `fixture` tag in the run verbs, so an action
  can pass such data by (`not-tags fixture`); the core library's
  whitespace, final-newline and conflict-marker checks do. A fixer
  never keeps what it writes into fixture data: `relmap fix` puts such a
  file back, as it does a file outside the request, and says so. Where
  areas nest, the deepest one decides.
- A pattern that matches no file or directory is a warning
  (`RELMAP-AREA002`); a value that is no path pattern (`**`, a leading
  `/`, a `..` segment) is `RELMAP-AREA003`.

Never walked, inside any area:

- what git ignores, what the map excludes or declares untracked (the
  next sections);
- a directory named by a `prune` of a tool the map or an imported
  library declares, at any depth (`target`, `node_modules`);
- another repository's work tree: a directory holding its own `.git`
  stops the walk, unless an area names that directory itself;
- symbolic links, which are neither followed nor listed.

`relmap map suggest` walks the whole repository once, with those
exclusions, and prints the `area` lines that hold every classified
file and every marker: each top-level directory holding one, then the
root files, a whole extension (`"*.md"`) where several files share it
and every one is wanted; `area "."` when that is everything. On a
line of its own, `role=fixture`, come the fixture areas the map
declares and every outermost directory named as test inputs
conventionally are (`fixtures`, `__fixtures__`, `testdata`,
`test-data`, `test_data`, `__snapshots__`, or a name ending in
`-fixtures` or `_fixtures` that is no unit itself, as a harness crate
named so is). Then the lines the map
lacks:

- `import` for the core run library, and for each ecosystem found
  outside fixture data: by a marker of one of its kinds, or by its
  classes claiming a file no class of the map claims. That is the
  profile's `tools.kdl` where one of its actions would run on what was
  found, else its `profile.kdl`, which classifies the files and runs
  nothing (a Typst document, a Ruby script beside no `Gemfile`);
- `enable` for each opt-in action of those libraries whose
  configuration file lies at or above a file it selects (`rumdl.toml`
  for `core.markdown-lint`, a `.shellcheckrc` beside the scripts for
  `core.shell-lint`).

A repository with no map yet (no document under `map/`) gets the same
as one first document: it is surveyed with every built-in profile, and
a `repo` node named after the directory holds the imports, then the
areas and enables. A class read from one directory alone (`in-dir`,
such as a site's `pages`) counts only through a unit of its profile.
Write the draft to a file outside `map/` first: an empty document under
`map/` is a map.
`relmap map suggest --check` writes nothing and fails
(`RELMAP-AREA005`) when a classified file or a marker lies outside
every declared area; it is the step for CI.

## Local documents

`map.local/` is an uncommitted sibling of `map/`. Its `.kdl` documents
are map documents with the same `repo NAME` root; they are read after
the committed ones, for every verb, and add to them: an `exclude`, an
`area`, an `env`, a `disable`, a `configure` (which is laid over every
committed layer; see `reference/run_declarations.md`). Each run that
reads one says so on stderr, and every JSON document a verb writes
carries `map_local`, the paths of the local documents read (`null`
when there is none; `[]` in a run verb's summary and `plan` records). `map.local/tools.lock.kdl` is the local record of
resolved tools and is never read as a map document.

Only a local document may let the walk into a path git ignores:
`include "PATH"…` lifts the ignore rules for that path (and for the
directories above it), so a tool that is developed on one machine and
never committed can be mapped there. Inside the included directory
the ignore rules, the exclusions and the prunes apply as everywhere.
In a committed document `include` is `RELMAP-AREA004`.

## Run declarations

`enable`, `disable`, `configure`, `env`, `accept-licence`, `fail-on`,
`tool`, `recipe-template`, `parser`, `action`, `gate` and `fix-order`
declare what the repository checks, fixes, tests and runs;
`reference/run_declarations.md` is their reference.

## Policy

`policy` holds repository-wide behaviour:

- `version-authority changelog|manifest` — whether release records set
  versions and manifests are checked against them (the default), or
  manifests set versions release records must agree with;
- `unknown-unit error|warn|ignore` — the severity `vet map` gives a
  file in an area that no class claims (default `warn`; `error` makes
  `vet map`, and the pre-commit hook that runs it, fail on one);
- `part-edges KIND...` — the part kinds whose edges cross component
  boundaries; by default edges are component-level only;
- `hook-tests never|staged` — what the pre-commit hook's check duty
  runs of the tests the staged paths select: `never` (the default) runs
  the checks and no test, `staged` runs the test actions the staged
  paths select after the checks. The line is written once among the
  committed documents (two that disagree are `RELMAP-TST020`); one
  under `map.local/` stands on that machine over it;
- `committed-tests changed|strict|allow` — how much committed test
  code `relmap check` refuses: what the change being checked adds (the
  default), all of it, or none. `reference/committed_tests.md` is its
  reference, with the `tests allow` exceptions a map declares beside
  it;
- `unchecked withhold` — files of a `relmap check` request that no
  action in effect selects, or that an action selects but holds under
  no target of its kind (a `.rs` file under no crate), withhold its
  verdict (cause `unchecked`, exit 3, each file named with
  `RELMAP-EXE026`). Without the line they are counted and noted and
  change nothing; `fix`, `plan` and the pre-commit hook are
  unaffected. A line under `map.local/` stands on that machine, as the
  one value only tightens the check.

## Facets, tags and file classes

A `facet` groups tags; a tag may name a `parent` tag and carries a
`description`. Tags repeat across profiles and the map; a tag is
declared once and referenced everywhere by its name.

A `class` names a set of files. The files its globs match carry the
class's tags and attributes, an `overrides` class gives way to it on
those files, and a declaration that names an `inherits` class names
it too:

- `glob PATTERN...` — patterns expanded against the tree; a child
  `in-dir "DIR"` scopes them below one directory;
- `content REGEX` — an expression the head of the file (its first
  2 KiB, read as text) must match for the class to claim it, so
  "generated, as its first line says" is a class:
  `content #"\A// Code generated .* DO NOT EDIT\."#`. With globs, both
  must hold; a class of `content` alone tests every file;
- `tags TAG...` — tags the matched files carry;
- `set KEY VALUE` — attributes, keyed and repeatable;
- `schema "PATH"` — the KDL schema the files are read under, from the
  repository root (`$relmap/schemas/map/root.kdl` names one relmap
  carries); `core.kdl-format` formats them under its layout rules, and
  `{schema}` in an action's `member` stands for it. A class that names
  none takes the schema of the first class it inherits that does;
- `overrides CLASS` — the class displaced on matched files;
- `inherits CLASS...` — the classes its files also answer to. Wherever
  a declaration names one of them, directly or through what that one
  inherits, it names this class too: an action's or a choice's
  `classes` and `covers`, a work block's `test-names class=`, a kind's
  `contains` and `manifests`; and a `tests allow kind=` of their
  language covers its files. Tags and attributes are not inherited:
  the class states its own.

`overrides` decides which class a file takes; `inherits` decides what
else that class is read as. A class that takes files from a library's
class, yet should be read as another of the library's classes, says
both, and the library's declarations reach it with nothing restated.
The crates under `tests/tools` below are a runner, not tests: their
sources leave the test class every Rust file under a `tests/`
directory takes, and `rust.rustfmt` formats them and the
committed-tests rule looks for test names in them as in any Rust
source:

```kdl
class runner-source {
    tags rust code source
    glob "*/src/**/*.rs" {
        in-dir "tests/tools"
    }
    overrides rust-test
    inherits rust-source
}
```

A file that `.gitattributes` marks `linguist-generated` (set, or
`=true`) carries the `generated` tag whatever its class, as GitHub
reads the attribute: every `.gitattributes` from the root down to the
file's directory is read from disk, a deeper file after a shallower
one and the last matching line deciding, so `-linguist-generated`
or `linguist-generated=false` takes it back. The actions that pass
over generated files (`not-tags generated`) pass over these.
Read the same way, a file `.gitattributes` sends through git-lfs
(`filter=lfs`, by an `lfs` rule, an `attributes` line or a class)
carries the `lfs` tag; `core.large-files` passes over it.

A file in an area that no class claims (outside fixture data) is
listed by `relmap vet map` alone, as the warning `RELMAP-MAP005`,
naming the path to declare a
class for or exclude; `policy { unknown-unit error }` makes it an error,
`unknown-unit ignore` silences it. Every other verb reads the file as a
file of no class and goes on.

## Exclusions and untracked paths

`exclude "REASON" { dir DIR...; path PATH... }` leaves directories and
paths out of the map entirely. The two forms match differently:

- `dir` names one directory, and matches every directory of that name
  at any depth: `dir "node_modules"` leaves out `node_modules/` at the
  root and inside every package. A `dir` value is a single name; one
  holding `/` (or `.`, `..`) fails `relmap vet map` with
  `RELMAP-MAP013`, because no directory is named that way;
- `path` is a path from the repository root, and leaves out that file
  or directory and everything below it, at that place only:
  `path "examples"` leaves out the root `examples/` and keeps
  `docs/examples/`.

`untracked "REASON" { under PATH... }`
declares paths that are mapped but never committed, such as generator
output.

Both apply inside areas: an area never brings back what an `exclude`
or an `untracked` leaves out.

## Repositories this one needs

`repository NAME { … }` declares another repository this one needs. Two
kinds of need exist: a checkout that must sit at a path beside this
repository (a `go.mod` that replaces a module with `../support-go`),
and a repository that must only be reachable (a `Cargo.toml` that
takes crates from git).

```kdl
repo rig {
    repository support-go {
        origin git="https://github.com/example/support-go"
        checkout "../../example/support-go"
        reason "go.mod replaces the module with this path"
    }
    repository kdlith {
        origin git="https://github.com/ludvigalden/kdlith"
        reason "Cargo.toml takes the kdlith crates from git"
    }
    repository extras optional=#true {
        origin git="git@github.com:example/extras.git"
        checkout "../extras"
        reason "the examples build against it when it is there"
    }
}
```

| Child              | Meaning                                                                                                                                                |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `origin git="URL"` | where the repository comes from; required. Any URL git takes that names a host and a path: `https://HOST/OWNER/NAME`, `ssh://…`, `git@HOST:OWNER/NAME` |
| `checkout "PATH"`  | a checkout must sit at this path, relative to the repository root and leaving it: it starts with `..`. Absent: the repository must only be reachable   |
| `reason "TEXT"`    | why, in a line; required                                                                                                                               |
| `optional=#true`   | (property) the repository works without it; the default is `#false`                                                                                    |

The name is unique among the map's `repository` nodes. No revision is
declared: which commit is used is the manifest's or the developer's
business. `relmap vet map` checks the declaration and never looks at
the path, which is the machine's state and no fact of the map: a
`checkout` that is absolute, or that stays inside the repository once
its `.` and `..` segments are resolved, and an `origin` that names no
host and repository, are `RELMAP-MAP015`. `relmap list repositories`
says what is at each path on this machine (`reference/verbs.md` of the
usage profile).

`relmap vet map` also reads the paths the manifests of the map's
units take dependencies from: the `path` of an entry of a Cargo
`dependencies`, `build-dependencies` or `dev-dependencies` table
(`name = { path = "…" }` or `[dependencies.NAME]`), and the directory
a `go.mod` `replace … => PATH` directive names, on one line or in a
`replace ( … )` block. One that leaves the repository with no
`repository` declaring a checkout at that path, or at a directory
above it, is the warning `RELMAP-MAP014`, once per manifest and path.
Such a path never makes an edge: it ends at no unit of this map. An
absolute path is not reported; no `checkout` could declare it.

## Ignored files

Inside its areas the map describes the files git would show, so the
walk leaves out every path git's ignore rules exclude; the ignore
rules win over an area. Those files are never classified,
and a map never needs to name a local or ignored directory. The rules
are read from disk with git's semantics, and the walk works the same
without git installed and outside a repository:

- every `.gitignore` in the tree: a deeper file decides before a
  shallower one, the last matching line in a file wins, and `!PATTERN`
  re-includes a path an earlier line ignored;
- the repository's `.git/info/exclude`, including the one a linked
  worktree shares with its main repository;
- the global excludes file: `core.excludesFile` from git's system,
  global and repository config, or else `git/ignore` under
  `$XDG_CONFIG_HOME` (by default `~/.config`). Included configs are
  followed as git follows them: `include.path`, and
  `includeIf.<condition>.path` for the `gitdir:`, `gitdir/i:`,
  `onbranch:` and `hasconfig:remote.*.url:` conditions, read from disk;
  a missing included file is skipped, and includes nested more than 10
  deep (as a circular include is) stop the walk with an error.
  Only config files are read: a `core.excludesFile` given with
  `git -c`, or through the `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`
  and `GIT_CONFIG_VALUE_<n>` environment variables, is not seen.

A directory that is ignored is not entered, so nothing below it can be
re-included; the same is true in git. `.git` itself is never walked.
Because the global excludes file is per user, the same tree can give a
different file set on another machine. Keep committed content out of
it. An `exclude` in the map applies on top of the ignore rules, and is
the way to leave out files git does track.
