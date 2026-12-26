# The git files and the commit policy

relmap writes the repository's `.gitignore` and `.gitattributes` as
owned files (see `owned_files.md`): `core.gitignore` and
`core.gitattributes`, declared by the core library and in effect by
default. Both are taken over only as every owned file is: when absent,
already current, or adopted (`relmap files adopt PATH`); a hand-written
file is reported (`RELMAP-FILE004`) and left alone until the map adopts
it or disables it (`disable core.gitignore`). `configure core.gitignore
{ commit #false }` keeps the file out of git (it then ignores itself);
every run verb then rewrites it before it plans whenever it is not
current, naming the patterns the write removed and added, `relmap
plan` lists that write, and `--no-owned-writes` leaves the file alone
and reports it (`RELMAP-FILE001`).
Hand-written `.gitignore` files below the root are never touched.

Both files are computed from declarations, the files git tracks (and,
for an `lfs` rule, the untracked files git would add and their sizes),
and files a condition names; never from a walk of the classified tree,
so a file the output hides cannot change the output.

## `.gitignore`

### Declarations

| Declaration                                                        | Where                    | Meaning                                                                                                                                                                                                                                                                                                                                         |
| ------------------------------------------------------------------ | ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `gitignore { mode allowlist\|denylist }`                           | map                      | `allowlist` (default): `/?*`, then the tracked set re-included; `denylist`: the ignore lines alone                                                                                                                                                                                                                                              |
| `area "PATTERN"…`                                                  | map                      | each area's literal prefix (the part before its first wildcard) joins the tracked set                                                                                                                                                                                                                                                           |
| `track "PATTERN"… { when "COND"… }`                                | map, library, ignore set | committed paths no area maps (`LICENSE`, `.github/`), from the root; a trailing `/` names a directory; as in gitignore syntax a bare name (no `/` but a trailing one, `Cargo.lock`, `*.example.pem`) matches at any depth, and the line that re-includes it after an ignore line is the bare name too; a leading `/` or a `/` inside anchors it |
| `untracked "REASON" { under "PATH"… }`                             | map                      | each path is ignored, anchored at the root                                                                                                                                                                                                                                                                                                      |
| `ignore "PATTERN"…`                                                | map                      | ignored inside the tracked set: gitignore syntax from the root; a bare name matches at any depth, one with a `/` is anchored                                                                                                                                                                                                                    |
| `ignore-set NAME [default=off] { about; when; ignore …; track … }` | library, map             | a named baseline of ignore lines and the paths it tracks; `disable NS.NAME` turns one off, `enable` one declared `default=off`                                                                                                                                                                                                                  |

An ignore set is named in its document's namespace and shares the name
space of actions, tools and owned files (`RELMAP-RUN006`).

The **tracked set** is: every area's literal prefix; `track` (the map's,
the libraries', and the ignore sets' in effect, each whose conditions
hold); `map/`; `changelog/` where it exists; and the owned files in
effect that are committed. Under `area "."`, or an area whose pattern is
a top-level glob (`"*.md"`), every top-level entry `git ls-files`
reports joins it too, and a top-level glob is re-included as written
(`!/*.md`): ignore rules never apply to tracked files, so this cannot
hide anything.

`map.local/` is always ignored and cannot be tracked
(`RELMAP-FILE010`). Owned files declared `commit #false` are ignored.
relmap knows no directory of work tests ahead of a run
(`reference/work_tests.md`): under the allowlist a work-test directory
inside the repository is ignored like every directory the map does not
name, under a denylist it needs an `ignore` line of the map, and
`relmap test --work` refuses one git does not ignore.

Conditions (`when`) of `track` and of an ignore set read declarations
and named files only: `file PATH`, `tool NS.T`, `style`, `json|toml|yaml
FILE POINTER [equals=V]`, each optionally after `not`. `units` and
`workspaces` read the classified tree and are refused
(`RELMAP-FILE016`).

### Output

Groups in a fixed order, each after a `#` comment naming it, apart by a
blank line; an empty group is left out:

1. the allowlist head: `/?*`, then `!/NAME` (a file) or `!/NAME/` (a
   directory) per top-level entry of the tracked set;
2. nested re-includes: below a directory only part of which is tracked,
   `/DIR/*` and then each tracked entry in it, every ancestor
   re-included (`area "tests/tools"` gives `!/tests/`, `/tests/*`,
   `!/tests/tools/`);
3. the ignore sets in effect, in library order (core, ecosystem,
   structure, the map's), each its own group named `NS.NAME: about`;
4. relmap's local state: `/map.local/`;
5. the map's `ignore` and `untracked` lines;
6. owned files git does not keep;
7. **rescues**: a path of the tracked set the lines above would hide (an
   area `tools/build` against an ignore set's `build/`; `track
".env.example"` against `.env.*`) is re-included after them, each
   ignored directory on the way re-included and hidden again but for
   the way down, so nothing else in it shows; every file git tracks in
   a directory `track` names (`track "testdata/keys/"` against
   `id_rsa`); and every file git tracks in a `role=fixture` area that
   any line would hide (a fixture holding `target/` or a `.log`) is
   re-included with the directories that hide it. The map's own lines win over a tracked-set rescue: what it
   ignores stays ignored. A fixture file is kept out only by a map line
   anchored at the root (`/tests/fixtures/tmp/`), never by a bare name
   meant for the repository's own files.

Patterns relmap writes from paths are anchored (`/path`); a bare-name
`track` or `ignore` stays bare, so it matches at any depth as written. Lines are
sorted within a group (negations after the lines they undo),
deduplicated, and a negation that does nothing is dropped: one below a
directory the lines before it ignore (git cannot re-include it), or of
a path nothing before it ignores.

The head is `/?*`, not `/*`: git ignores the same top-level entries
with either (it never tests the root itself), but a reader built on
the `ignore` crate's matcher that tests the project root as the empty
path finds `*` matching it, and takes the whole tree for ignored.
Biome 2 with `vcs.useIgnoreFile` is one: under `/*` it indexes no
`package.json`, so the rules a package's dependencies turn on (React,
test frameworks) stop reporting, whatever `!/apps/` re-includes.
`?` needs a character, so every reader reads `/?*` as git does.

A file git tracks stays in the index whatever the rules say, so the
output only decides what `git status` shows and what `git add` takes.
An untracked fixture file that an ignore line hides is not rescued
until it is tracked (`git add -f`), since only tracked files are read.

### Checks

- `vet map` and `relmap files --check` list every file git tracks that
  the rendered `.gitignore`, with the hand-written ones below the root,
  would ignore (`RELMAP-FILE011`, an error): track it, or stop
  committing it (`git rm --cached`). Where the `.gitignore` is not
  relmap's, `relmap check` reports the tracked files the repository's
  own ignore files hide as `RELMAP-POL003`
  (`reference/committed_tests.md`).
- A map `ignore` that hides a whole area is `RELMAP-FILE012`.
- Outside a git work tree (a tarball) the tracked-file check is skipped
  with a note. A `.gitignore` whose rendering reads the files git
  tracks (an `area "."` or top-level glob takes git's top-level
  entries; a `role=fixture` area or a tracked directory keeps what git
  tracks in it) is then neither rendered nor checked: `files --check`
  says so in a note and finds nothing of it, and `relmap files` leaves
  the file as it is. Without git's list the rendering would differ from
  the checkout's, so relmap fails closed.
- `track`, `ignore`, `ignore-set`, `gitignore`, `attributes` and `lfs`
  under `map.local/` are `RELMAP-FILE014`: the committed files render
  the same on every machine.

## `.gitattributes`

| Source                                                                                                                | Lines                                                                                                                              |
| --------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| a library's `attributes "PATTERN" "ATTR"…` (the core library: `attributes "*" "text=auto" "eol={style.end-of-line}"`) | normalisation; `{style.NAME}` expands                                                                                              |
| a class's git attributes (below)                                                                                      | one line per glob of the class: a bare glob as written, one holding a `/` anchored at the root, an `in-dir` glob as `/DIR/**/GLOB` |
| `role=fixture` areas                                                                                                  | `/AREA/** -text`, after the classes so no class line reaches fixture bytes (CRLF parser inputs)                                    |
| the outputs of the `generate` actions in effect                                                                       | `/PATTERN linguist-generated`                                                                                                      |
| the map's `attributes "PATTERN" "ATTR"…`                                                                              | as written, in order: any attribute, `-attr`, `!attr`; `lfs` stands for `filter=lfs diff=lfs merge=lfs -text`                      |
| the map's `lfs` rules (below)                                                                                         | last: `/PATH filter=lfs diff=lfs merge=lfs -text` per file a rule sends through git-lfs and no line above already does             |

Class attributes are set with `set NAME VALUE` on a `class`:

| `set`                                                                                                        | Written                                                              |
| ------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| `binary #true`                                                                                               | `binary`                                                             |
| `diff #false` / `diff "DRIVER"`                                                                              | `-diff` / `diff=DRIVER`                                              |
| `eol "lf"`                                                                                                   | `eol=lf`                                                             |
| `lfs #true` / `lfs #false`                                                                                   | `filter=lfs diff=lfs merge=lfs -text` / `!filter !diff !merge !text` |
| `linguist-generated #true`, `linguist-documentation #true`, `linguist-vendored #true`, `export-ignore #true` | the attribute (`#false`: `-NAME`)                                    |

The ecosystem libraries set `linguist-generated` on their lockfile
classes (`Cargo.lock`, `pnpm-lock.yaml`, `go.sum`, `uv.lock`, …), so a
lockfile is marked generated wherever its library is imported.

The classes read are the map's own and those of the core profile and of
every profile the map imports or applies. A class that `overrides`
another is written after it and unspecifies (`!attr`) the attributes of
the classes it overrides that it does not set itself, so git's
last-match rule gives each file the attributes of the class relmap
chose; where a library line for every file (`*`) sets the attribute,
its value is written instead (`text=auto`), so the file is normalised
as any other. A class that claims files by `content` cannot carry git
attributes, and one that sets a name not in the table above is refused
(`RELMAP-FILE017`).

`vet map` lists, as warnings, the tracked files whose content in the
index has CRLF line endings under a normalising rule
(`RELMAP-FILE019`): `git add --renormalize` would rewrite them. relmap's
reader of `linguist-generated` reads the file written, so a generator's
outputs carry the `generated` tag.

### Large files through git-lfs: `lfs`

git attributes match paths, never sizes. An `lfs` rule (map only,
repeatable) names files by pattern and size, and relmap writes the
per-path lines:

```kdl
lfs over="500k" {
    glob "context/**"
    except "context/**/chunks/**"
}
```

- `glob "PATTERN"…` and `except "PATTERN"…` (each repeatable) are
  `.gitattributes` patterns from the root, matched as an `attributes`
  line's: one holding a `/` is anchored, a bare name (`*.pdf`) matches
  at any depth. No `glob` takes every file; an `except` takes a file
  back.
- `over` is the size a file must exceed, strictly: a whole number of
  bytes (`512000`), or a whole number with `k`, `M` or `G` for 1024,
  1024² and 1024³ bytes. For those units it reads as find's `-size`
  does, so `over="500k"` takes the files `find -size +500k` finds
  (larger than 512,000 bytes), and a file of exactly 500 KiB is not
  over. A bare number is bytes, not find's 512-byte blocks. Anything
  else is `RELMAP-FILE022`.
- The files are git's own lists, never a walk of the tree: the files
  git tracks and the untracked ones it would add (`git ls-files
--others --exclude-standard`), so a new large file has its line
  before its first `git add`. Its size is the file's in the work tree
  (a regular file; a link has none).
- **Sticky**: a tracked file the rule's patterns take whose entry in
  the index is a git-lfs pointer keeps its line whatever its size (a
  pointer checked out without git-lfs, a file that shrank), so no file
  moves back and forth between git-lfs and plain blobs. To leave
  git-lfs, `except` it.

Each such file is written `/PATH filter=lfs diff=lfs merge=lfs -text`,
in the last group of the file (`# What the lfs rules send through
git-lfs`), sorted by path. The path is escaped so the line matches it
alone: `*`, `?`, `[` and `\` take a `\`, and a path holding whitespace,
a `"` or a control character is C-style quoted, as git reads a pattern
that starts with `"` (`"/data/new file.bin" filter=lfs …`). A file the
lines above it already give `filter`, `diff` and `merge` set to `lfs`
and `text` unset, by git's last-match rule (an `attributes
"/context/**/raw/**" "lfs"`, a class's `set lfs #true`), gets no line
of its own; one a later line takes back (`attributes "/data/a.bin"
"-filter"`) does, and the group's place after every other line makes
it win. As the files grow, the rendering changes: a map with a rule
usually adopts the file (`adopt core.gitattributes`), so `relmap files`
rewrites it.

Checks:

- `relmap files --check`, the `files` task of `relmap check` and `vet
map` report the `.gitattributes` as not current when a file crossed
  the limit (`RELMAP-FILE001`).
- A tracked file the rule sends through git-lfs that the index holds as
  a plain blob is `RELMAP-FILE023`, where relmap writes the
  `.gitattributes`: write it (`relmap files`), then `git add
--renormalize PATH`.
- relmap tags each file `.gitattributes` sends through git-lfs `lfs`
  (`reference/map_tree.md`), and the core library's `core.large-files`
  passes over that tag: a map with a rule needs no `except` list for
  its size check.
- Outside a git work tree a `.gitattributes` with a rule is neither
  rendered nor checked, as a `.gitignore` that reads git's list is not;
  `files --check` says so in a note.
- An `lfs` under `map.local/` is `RELMAP-FILE014`.

## Adopting a hand-written file

`relmap files adopt .gitignore` (or `.gitattributes`) prints the `adopt`
line and the declarations the rendering lacks: a `.gitignore` line as
`ignore`, a negation as `track`; a `.gitattributes` line as `attributes`
(git-lfs's four attributes as `lfs`), but for a per-path git-lfs line
whose file the rendering already sends through git-lfs, as an `lfs`
rule does; lines are the same in any order of their attributes. The
rendered lines the file lacks
follow as comments, for the author to resolve by hand (a file without
`/*` or `/?*` adds a reminder of `gitignore { mode denylist }`; the
two are the same head). A negation keeps
its anchoring: `!/apps` becomes `track "/apps"`, `!*.example.pem` the
bare `track "*.example.pem"`, which matches at any depth as the line
did. `--write FILE` adds them to a map document and renders the file
from the declarations: when that rendering would decide any path of the
tree (the files git tracks and the others on disk, and their
directories) otherwise than the file does (ignored or kept; for a
`.gitattributes`, each attribute either names), the document is put
back as it was and the adoption fails, listing each such path with both
decisions. Otherwise, from then on `relmap files` writes the file from
the declarations, in its own order.

## The library's ignore sets

| Set                               | Ignores                                                                                                                                                                                                                                                              |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core.secrets`                    | `.env`, `.env.local`, `.env.*.local`, `.dev.vars*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `deploy_key*`, `id_rsa`, `id_ed25519`, cloud credential files                                                                                                                |
| `core.os`                         | `.DS_Store`, `._*`, `Thumbs.db`, `Desktop.ini`, `$RECYCLE.BIN/`, `*~`, …                                                                                                                                                                                             |
| `core.editor` (default off)       | `.idea/`, `.vscode/`, swap files, …                                                                                                                                                                                                                                  |
| `core.local`                      | `*.local`, `*.local.*`, `.direnv/`                                                                                                                                                                                                                                   |
| `core.build-output` (default off) | what builds and scratch work leave in any ecosystem: `build/`, `out/`, `tmp/`, `.tmp/`, `.temp/`, `.cache/`, compiled objects and libraries (`*.o`, `*.so`, `*.dll`, `*.exe`, `*.wasm`, …), local databases (`*.db`, `*.sqlite`), minified bundles, `*.tmp`, `*.bak` |
| `rust.artifacts`                  | `target/`                                                                                                                                                                                                                                                            |
| `node.artifacts`                  | `node_modules/`, `dist/`, `*.tsbuildinfo`, the frameworks' build and cache directories, `coverage/`, package-manager logs                                                                                                                                            |
| `bun.artifacts`, `deno.artifacts` | `node_modules/`                                                                                                                                                                                                                                                      |
| `python.artifacts`                | `__pycache__/`, `*.py[cod]`, `.venv/`, `.pixi/`, the tools' caches, `*.egg-info/`, coverage data                                                                                                                                                                     |
| `go.artifacts`                    | `*.test`, `cover.out`, `coverage.out`                                                                                                                                                                                                                                |
| `jvm.artifacts`                   | `.gradle/`, `build/`, `.kotlin/`, `*.class`                                                                                                                                                                                                                          |
| `dart.artifacts`                  | `.dart_tool/`, `build/`, the plugin lists                                                                                                                                                                                                                            |
| `dotnet.artifacts`                | `bin/`, `obj/`, `*.user`                                                                                                                                                                                                                                             |
| `gleam.artifacts`                 | `build/`                                                                                                                                                                                                                                                             |
| `ocaml.artifacts`                 | `_build/`, `_opam/`                                                                                                                                                                                                                                                  |
| `php.artifacts`                   | `/vendor/`                                                                                                                                                                                                                                                           |
| `ruby.artifacts`                  | `/vendor/bundle/`, `.bundle/`                                                                                                                                                                                                                                        |
| `swift.artifacts`                 | `.build/`, `DerivedData/`, `xcuserdata/`                                                                                                                                                                                                                             |
| `terraform.artifacts`             | `.terraform/`, `.terragrunt-cache/`, state files, crash logs, local overrides                                                                                                                                                                                        |
| `zig.artifacts`                   | `.zig-cache/`, `zig-cache/`, `zig-out/`                                                                                                                                                                                                                              |
| `cloudflare.artifacts`            | `.wrangler/`, `.mf/`                                                                                                                                                                                                                                                 |
| `cloud.artifacts`                 | `packer_cache/`                                                                                                                                                                                                                                                      |
| `build.artifacts`                 | `/bazel-*`, `.task/`, `.moon/cache/`, `.moon/docker/`                                                                                                                                                                                                                |

A tool's `prune` names are not ignore lines: "not walked" is not "not
committed" (`.yarn/releases` and `.moon/workspace.yml` are committed;
fixture trees hold `target/`). Each set names what its ecosystem never
commits. The ecosystem libraries also track their root manifests and
lockfiles where the manifest exists (`track "Cargo.lock" { when "file
Cargo.toml" }`).

## The commit policy

```kdl
// map/
commits {
    style conventional
    types "feat" "fix" "docs" "changelog"
    scopes "cli" "core"
    subject #": \S+ \S"# about="the description is more than one word"
    refuse-subject #"\bwip\b"# about="no work-in-progress commit"
    max-subject 72
    body #false
    require-trailer "Co-authored-by"
    forbid-trailer "Assisted-by"
    floor "1a2b3c4"
    author {
        email "agent@example.org"
    }
    author until="0123456789abcdef0123456789abcdef01234567" {
        email "old@example.org"
    }
}
// map.local/ only, or map/ where the repository commits them
commits {
    author "Name" {
        email "name@example.org"
    }
    committer "Name"
    trailer "Co-authored-by" {
        value "Name <name@example.org>"
    }
}
```

### The subject

- `style conventional`: the subject reads `TYPE(SCOPE)!: DESCRIPTION`,
  the scope and the `!` optional, lowercase throughout
  (`RELMAP-COMMIT007` refuses an uppercase character, `RELMAP-COMMIT008`
  a subject ending in a period), TYPE one of `build changelog chore ci
docs feat fix perf refactor revert style test` (`RELMAP-COMMIT001`,
  which also refuses an empty subject or one ending in whitespace).
  `changelog` is not a Conventional Commits type: it is the type of the
  commits that only write changelog records, which the core layer
  exempts from coverage (`changelog_config.md`).
- `types "TYPE"…` (repeatable) replaces that list: the types the
  repository writes. A type is a lowercase word (a letter, then letters,
  digits and hyphens). `types open`, the one word alone, widens TYPE to
  any word of the form `[a-z0-9/@_-]+` instead; `open` beside other
  types is `RELMAP-COMMIT006`. `scopes "SCOPE"…` (repeatable) names the
  scopes a subject may carry; each part of a comma-separated scope
  (`(cli, core)`) must be one. Without `scopes` any scope is allowed.
  Both belong to `style conventional`; without it they are
  `RELMAP-COMMIT006`.
- `subject "REGEX" about="…"` (repeatable): a form of the repository's
  own, which the subject must match, beside or instead of the
  conventional style: a component form (`#"^[a-z0-9][a-z0-9/_.-]*:
[a-z]"#`), a description of more than one word. `about` says it in
  words in the finding.
- `refuse-subject "REGEX" about="…"` (repeatable): what no subject may
  match, such as a work-in-progress marker (`#"\bwip\b"#`). Both forms
  are `RELMAP-COMMIT001`; one that is no regular expression is
  `RELMAP-COMMIT006`. Under `style conventional` the case and the full
  stop are the style's own rules (`RELMAP-COMMIT007`,
  `RELMAP-COMMIT008`): a form need not repeat them.
- `max-subject N`: the subject's length in characters
  (`RELMAP-COMMIT002`).

### The body and the trailers

The last paragraph of a message is its trailers when every line of it
reads `Key: value` (a key of letters, digits and hyphens, or `BREAKING
CHANGE`), or is indented and continues the value of the line before, as
git reads them. Keys compare without regard to case.

- `body #false`: nothing but the subject, and the trailers where they
  are allowed (`RELMAP-COMMIT003`); `#true` (default) allows a body.
- `trailers #false`: no trailer paragraph (`Co-authored-by: …`,
  `RELMAP-COMMIT004`); `#true` (default) allows one.
- `require-trailer "KEY"…` (repeatable): the message ends in a trailer
  of each key; `forbid-trailer "KEY"…`: in none of them
  (`RELMAP-COMMIT010`). A key both required and forbidden, or required
  under `trailers #false`, is `RELMAP-COMMIT006`.
- `trailer "KEY" { value "…"… }` (repeatable): a trailer of the key,
  where the message holds one, carries one of these values, as written
  (`RELMAP-COMMIT010`); one with no value is `RELMAP-COMMIT006`. Values
  are often identities (`Co-authored-by: Name <email>`), so the block
  may stand under `map.local/`.

### Who commits

`author ["NAME"] { email "…"… }` and `committer ["NAME"] { email
"…"… }` (each repeatable) are lists of identities: by name and address,
by address alone (no name: any name), or by name alone (no `email`: any
address). Addresses compare without regard to case. One with neither is
`RELMAP-COMMIT006`. The identity checked is the one git would make the
commit as, `git var GIT_AUTHOR_IDENT` and `GIT_COMMITTER_IDENT`, which
`GIT_AUTHOR_*` and `GIT_COMMITTER_*` steer: an author no list in effect
names is `RELMAP-COMMIT005`, a committer `RELMAP-COMMIT011`.

`until="SHA"` on an `author` or `committer` line bounds it to history:
the identity names the commit `SHA` and every commit it reaches, and no
other, so a repository that changed the identity it commits as keeps
its history valid without allowing the old identity for a new commit.
A commit after the bound, on any branch, is judged against the
unbounded lines alone, and the commit being made is always after it
(the hooks, `relmap commit check`). The bound is the commit's full
hash, 40 lowercase hexadecimal digits, which no move of a ref changes;
anything else is `RELMAP-COMMIT006`. A bound stands in the committed
map only (in `map.local/` it is `RELMAP-COMMIT006`: that layer judges
no history), and a role whose committed lines are all bounded would
name no new commit, which is `RELMAP-COMMIT006` too. Where the history
is read (the `commits` task, the `pre-push` hook), a bound that names
no commit of the repository, or one `HEAD` does not descend from, is
`RELMAP-COMMIT013`, and its line then names no commit at all. A
failure past the bound lists the bounded line with it (`any name
<old@example.org> until 0123456789ab`).

### Layers

The rules (`style`, `types`, `scopes`, `subject`, `refuse-subject`,
`max-subject`, `body`, `trailers`, `require-trailer`, `forbid-trailer`,
`floor`) hold for every machine and belong to the committed map, in one
`commits` block; in `map.local/` they are `RELMAP-COMMIT006`, and so are
two committed blocks. Identities and trailer values may stand in either
layer, and mean different things there:

- **committed** (`map/`): who may author, commit or be named in a
  trailer in this repository at all. They judge every commit: the one
  being made and the history the `commits` task reads.
- **local** (`map.local/`): who commits from this machine. They judge
  only the commit being made (the hooks, `relmap commit check`); the
  history is not this machine's to judge.

Where both layers hold a list, both must name the identity (or the
value). A public repository keeps names and addresses out of its
history: its lists stand under `map.local/`, and a committed rule says
only what must hold (`require-trailer "Co-authored-by"`), the local
block with which value.

### Exceptions and where it is checked

- `floor REV`: the commit at or before which no message is checked;
  anything git resolves (a hash, a tag, a branch), read again at every
  check. It bounds the messages in every window, an explicit `--base`
  older than it included: a commit the floor reaches is judged by its
  identities alone. `RELMAP-COMMIT009` when it names no commit of the
  repository, or one `HEAD` does not descend from.
- Subjects git writes itself (its merge messages `Merge branch '…'`,
  `Merge branches '…'`, `Merge remote-tracking branch '…'`, `Merge
commit '…'`, `Merge tag '…'`, a forge's `Merge pull request #N …`;
  `Revert "…"`, `fixup! …`, `squash! …`, `amend! …`) are not judged.
  Any other subject starting with `Merge` is someone's message and is.
  Comment lines and everything below the scissors line of `git commit
--verbose` are not part of the message.
- A message file that is not UTF-8, or that holds a carriage return
  ending no line (a CRLF line end is read as a line end), is
  `RELMAP-COMMIT012`.

The policy is checked by `relmap check`, as its `commits` task, over
the commits of its window to `HEAD`, against the committed map: each
message, merges aside, and the author and committer of each commit,
merges included, against the committed lists. The window starts after
an explicit `--base`, else after the merge base with the branch's
upstream, else with the default branch on `origin`: the one branch the
changelog's stable channels publish from (`channel stable
branch="main"` in the core layer), which must be fetched.

What the default branch's remote already has is not the branch's to
answer for, and unless `--base` says where to start it is left out.
Between a rebase and its push the upstream is the branch as it was, so
the window starts at the default branch's merge base with `HEAD` where
that lies after the upstream's; a commit the default branch brought in
by a merge is left out of the window and counted in the row (`, 4
already on origin/main left out`). The default branch is read as
last fetched: from the remote whose default branch the branch tracks,
else from the remote named `upstream` where it has that branch
(`origin` is then a fork, and what only the fork has is judged), else
from `origin`; no other remote is asked, and `origin/HEAD` is not
read. Commits not pushed are judged, on the default branch itself too.
Where the changelog names no default branch, or one that is not here,
the window after the upstream's merge base stands whole, and the row
says that its commits are not told apart. The window never
starts at the `floor` or the root on its own: without a base the task
is skipped (`no-base`, which withholds the verdict) and its row says
why. `relmap check --from-root` reads every commit `HEAD` reaches
instead, its root included. Whichever window runs, the `floor` bounds
its messages: a message is judged only if its commit is not reachable
from the `floor`, so a window that starts before the `floor` (an older
`--base`, or the root) judges no message at or before it. Identities
are judged across the whole window; the `floor` bounds the messages
alone, and an old identity is bounded by `until` on its own line
(above).
A window git cannot read (a `--base` naming nothing) withholds the
verdict (exit 3, `incomplete`), never passes. The task's row names the
window: `3 commit(s) since 1a2b3c4d5e6f, 1 merge(s) judged by identity
alone`, `40 commit(s) from the root`, with `, messages since
5e19d7e00b96 (the floor)` after it where a `floor` is declared, and how
many of its commits only a bounded line names (`, 36 named by an
identity bounded by until`).

The `commit-msg` hook checks the message being committed, and reads it
with the map's scan patterns (`pattern_scans.md`); the `pre-commit`
hook checks the identities the commit would be made as; the `pre-push`
hook checks the author and committer of every commit the pushed refs
reach that the remote does not hold (what its remote-tracking refs
reach, and each pushed ref's commit on the remote), merges included,
against the committed lists, its bounds read as the `commits` task
reads them, and refuses the push on any one they do not name or a
bound that does not read; `relmap commit check` does both before anything is staged, for a tool
that makes commits, and `relmap commit policy` states what the map
declares (`reference/verbs.md` of the usage profile). The git library's
`git.commit-lint` stays for repositories with a commitlint
configuration.
