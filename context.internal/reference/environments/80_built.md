# What was built, and where it differs from the design

E1 to E9 are built, with E5 step 2 deferred as ruled. The design files
`20` to `40` remain the reasoning; the usage and authoring profiles
under `context/` are now the reference for the behaviour. This file
lists where the code differs from the design text, why, and what has
not been exercised.

## Decisions taken while building

Each was needed to make the design work on real input.

### Several roots (E1, `20_roots.md`)

- A `*` may stand in any one segment (`/x/*/repo`), not only the last.
- `refs check` and `list repositories` run their roots at the
  available parallelism by default, as the other verbs that only read
  do. `coverage` finds roots by `map/`, since it reads the map too.
- The verbs over several roots are one table in
  `tools/relmap/src/roots.rs`. `fix`, `run`, `hook` and `store` refuse
  several roots by name; any other verb is refused by clap.
- Children of `install`, `check` and `test` always run with `--json`,
  so the parent has their summary record; without the caller's
  `--json` the records are dropped and the human view, which those
  verbs write to stderr either way, is passed on.
- The `root <DIR>` and closing `roots …` lines go to stderr under
  `--json` as well. `"root"` is added as the last member of each
  object.
- An interrupt is forwarded to every child's process group; a child
  alive 30 seconds after the last signal is killed, no further root
  starts, and the parent exits 3.
- A child does not read stdin, so `test --paths-from -` cannot be used
  with several roots.

### The tools record (E6, `28_contract.md`)

- As designed. `tools list` records carry `state: "recorded"`.
- A record's `hints` are empty when the tool resolved from the host.
- Later, `repository` was added to the header and every record
  (`29_env.md`), as the contract allows.

### Tools outside a run (E2, `22_tools.md`)

- **No shim for a host-only name** (`22_tools.md` was amended).
- The answer file's stamp holds more than the design listed: the
  relmap executable itself (two builds can share a version), the value
  of each variable a `provide env` reads and the platform overrides,
  and the directories under `map/` and `map.local/`, so an added
  document is seen. A store marker is stamped by existence and size,
  not by modification time: the store moves that time itself, as the
  entry's last use.
- Answers are filled as names are run. Resolving every name up front
  would install every tool.
- A tool built from the repository's own files by a recipe with
  `inputs` keeps its answer with a stamp of its own: the stat of each
  input file, of every directory holding a file of the repository and
  of the ignore files, taken before the inputs are hashed. The design
  resolved it on every call, which in Rig (6291 input files, one
  go-module unit) cost 1.7 to 2.1 s a call here and 11 to 23 s on a
  loaded Mac; with the stamp a call costs about 20 ms, and an edit
  costs the next call one keying. A `provide build` tool is still
  resolved on every call. Literal input paths (`inputs unit=` writes
  one per file) are looked up in a set, not matched as patterns
  against every file of the repository.
- A fall-through searches the whole `PATH` without shim directories,
  not only what follows them.
- `tools exec` without `--shim` outside any root exits 3. An ambiguous
  name is `RELMAP-REQ019`, exit 2 from `tools path` and 3 from `tools
exec`; since 2026-12-28 only where the tools that provide it come to
  different versions, or one cannot be had (exit 3 from both).
- `tools shims` takes `--roots PATTERN` and reads every root itself.
  A foreign file at a name a shim is needed for fails the verb (exit
  1); a stray foreign file is reported.
- `store gc` removes the answer file of a checkout that is gone and
  counts it (`exec=N`).
- Measured on the fixture map, 300 calls, 4 shared cores: 1.2 to 3.0 ms
  for a direct exec, 2.8 to 3.8 ms more for a hit, 3.6 to 4.3 ms more
  through a shim, about 95 ms for a miss. The target was under 10 ms
  on a hit; `tests/stress/exec-latency.sh` fails above it.

### Hints (E4, E5 step 1, `26_host-tools.md`)

- `tools install` prints the `hint:` lines too; it shares the code
  with `tools doctor`.
- A skip's evidence is one line, so hints are appended to it as
  `; hint: NS.TOOL: COMMAND`.
- A `tool-unusable` skip that comes from an action's own `require`,
  on a tool that did resolve, carries no hints.
- A hint that names `{version}` is left out when no version is known.
- `rust.cargo`'s hint is `rustup toolchain install {version} --profile
minimal --component rustfmt --component clippy`. No other library
  tool has one: none has a command that is right on every
  distribution.

### Repositories (E3, `24_repositories.md`)

- `present` requires the checkout path to be the root of a git work
  tree. Remotes are compared without scheme, user, port, `.git`, a
  trailing slash and letter case; the raw `remote.origin.url` is read.
- `RELMAP-MAP015` (`repository-declaration`) is the `vet map` error for
  a checkout that is absolute or stays inside the repository, or an
  origin naming no host and path.
- `RELMAP-MAP014` (`undeclared-repository`) is built, with the reader
  work it needed: `go.mod` `replace … => PATH` and the `path` of Cargo
  dependencies are read. An absolute manifest path is ignored, since
  no `checkout` could declare it.
- relmap's own map declares `repository kdlith`.

### Release (E7, `30_release.md`)

- `.github/workflows/release.yml` and a new library,
  `pkg/kdl/profiles/relmap/tools.kdl`, declaring `relmap.relmap` with
  the release recipe; the asset base is a recipe argument a map can
  set. It is a library of its own because `core` reaches nearly every
  map.
- musl is built on the Linux runner of each architecture with the
  rustup musl target, and smoke-tested in an Alpine container.
- Both macOS targets build on an arm64 runner; the x64 archive is
  smoke-tested under Rosetta 2. The pinned actionlint rejects the
  Intel runner's label.
- The workflow publishes to `vars.RELEASES_REPOSITORY` (default: the
  repository itself) with `secrets.RELEASES_TOKEN` (default: the
  workflow's token).

### Change records and shallow checkouts (E8, E9, `40_changelog.md`)

- Hashes are printed whole. `misfiled=<n>` is the last member of the
  `refs check` summary line.
- The shallow probe runs only when a verb meets a commit it cannot
  find or reach, so a whole checkout pays nothing for it.
- In a shallow checkout a commit that is present but that `HEAD` does
  not reach reads `ancestry not in this shallow clone`, and a commit at
  the cut is `exempt shallow-cut` in `coverage` unless a change names
  it: git reports the whole tree as that commit's change.
- Exit 3 for "the cut stopped me" also applies to `list refs`,
  `decide`, `explain`, `lock suggest`, `changes draft` and `changes
place`.
- `changes place` without `--write` exits 1 when a record is misfiled.
- An unedited draft stops every verb that reads the changelog, a
  second `changes draft` included.
- `rewrites add` takes `--committed HASH=TIMESTAMP` for a commit git
  can no longer date and `--reason`; the suggestion `refs check`
  prints is a command that runs as printed, except that such a
  timestamp is left to fill in.
- The fixture harness gained a `shallow DEPTH` field.

## Not exercised

- The release workflow has never run on GitHub; its tag check was run
  by hand against the built binary. Nothing has been published.
- macOS: every case ran on `linux-x64-gnu`.
- `decide` and `explain` in a shallow checkout, a base sharing no
  history with `HEAD`, and the hook in a shallow checkout have no
  fixture case.
- `rust.cargo`'s hint was checked for syntax, not run.
