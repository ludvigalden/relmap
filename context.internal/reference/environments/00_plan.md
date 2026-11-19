# relmap for developer environments

Status: **new proposal, first draft.** Nothing here describes shipped
behaviour. It is independent of the older proposal under
`../proposal/`, which it neither extends nor replaces. Every syntax
fragment is illustrative.

## Why

A developer environment is the set of repositories someone works on
plus the machine they work on. Today three places provision it, and
they overlap:

- **relmap** provisions the tools a repository's map declares, pinned,
  into its content-addressed store (`tools_and_store.md`).
- **devenv** (`ludvigalden/devenv`, `bootstrap/`) sets up a machine:
  macOS with a home on an external volume (`macos.sh`), and Claude Code
  cloud sessions (`cloud.sh`). It installs a personal toolbox with mise,
  builds relmap and other CLIs, runs `relmap install` and
  `relmap tools install` in every checkout with a `map/`, and decides
  which repositories a session needs (`repos.txt` plus heuristics on
  `map/`, `changelog/`, `context/`, `.ctx/` and `go.mod` replace
  paths).
- **Rig's runpack** declares a repository's external dependencies in
  `.config/deps.toml` (zig, a C compiler, cargo, ripgrep, …) and
  installs them, and its `setup` package provisions a whole VM.

The plan draws one line and moves work across it:

| Question                                                                         | Owner      |
| -------------------------------------------------------------------------------- | ---------- |
| What does this repository need to check, fix, test and build, at which versions? | **relmap** |
| What does this machine, person or agent need to be usable?                       | **devenv** |

devenv depends on relmap and asks it everything on the left. relmap
learns nothing about machines: no system packages, services, shell
configuration, secrets, SSH or editors, and no decision about which
repositories to clone.

## Marks

- **directed**: the owner's direction, taken as given.
- **recommended**: a position awaiting the owner's ruling.
- **deferred**: no consumer needs it yet; the trigger is stated.
- **confirm**: a fact this draft assumes and has not read in the code.

## Changes

Each change says what is missing today, what relmap gains, what devenv
does with it, and how the change is verified. Numbers are stable
identifiers, not an order; the order is under "Sequence".

### E1. Several roots in one invocation — directed

**Today.** Every verb takes one `--root` (or the nearest directory
holding `map/`). devenv loops over checkouts and runs `relmap install`
and `relmap tools install` once per repository, sequentially or as its
own background jobs, and merges the output itself.

**Change.** The verbs an environment needs accept a set of roots:

- `--root DIR` may be repeated;
- `--roots PATTERN` names roots by an absolute path with exactly one
  `*` segment, such as `/home/user/*` or
  `/Volumes/Vault/dev/Repos/ludvigalden/*` (`…/Repos/*/*` has two and
  is refused; repeat `--roots` instead). A pattern matches the
  directories that hold `map/` (or `changelog/` for changelog verbs),
  never recursively, sorted;
- an explicit absolute path list and patterns combine; a root named
  twice runs once.

Verbs first: `install`, `tools install`, `tools doctor`, `tools list`.
Then `check`, `test`, `vet map`, `vet changelog`, `coverage`.

**Semantics.** Each root runs exactly as a single-root invocation would
in that directory; there is no cross-repository logic. The store is
shared and already locks per entry (`pkg/rs/tool-store`), so a tool two
roots pin identically is built once. Roots run concurrently up to
`--jobs`. Text output groups by root; `--json` writes one record per
root carrying the root. The exit code is the worst of the roots', and a
root that cannot be opened is reported and counted, not fatal to the
others (unlike today's usage error for a single bad `--root`).

**devenv.** Replaces its per-checkout loop and job handling with one
call per verb over `--roots "$ROOT/*"`, and reads the JSON for the
problems section of its generated `CLAUDE.md`.

**Verification.** Fixture trees with two repositories pinning the same
tool (one store entry, two lock records); one with a broken map (the
other still installs, exit nonzero, both reported); pattern edge cases
(relative pattern, two `*`, a `*` inside a segment such as `repo-*`,
which is allowed or refused by ruling, no match, a symlinked match).

### E2. Using the resolved tools outside a run — recommended

**Today.** A tool relmap resolves is used only inside relmap's runs. An
agent or editor that calls `golangci-lint`, `biome` or `cargo` directly
gets whatever is on PATH, possibly a different version than the one
`relmap check` uses. To avoid that, devenv installs those tools a
second time with mise.

**Change.** Three verbs, in increasing reach:

- `relmap tools path [NS.TOOL | EXE]... --json`: the resolved
  executable of each named tool (or every tool) for the root, with its
  provenance (`host:`, `env:`, `store:`); it provisions what is
  missing unless `--no-install`.
- `relmap tools exec EXE -- ARGS`: runs the executable the nearest
  root's map resolves for that name, provisioning it first. An
  executable name two tools of the root provide is an ambiguity error
  naming both.
- `relmap tools shims --out DIR [--roots …]`: writes one small shim per
  executable the roots' tools provide, each running
  `relmap tools exec <exe> -- "$@"`. With `DIR` on PATH, every
  repository gets its own pinned version by working directory, the way
  rustup's proxies do.

**Edge cases the change must settle.**

- `provide host` must never resolve to a shim: the shim directory is
  left out of PATH while relmap probes the host, or a shim calls itself.
- Outside any root, a shim fails with a message naming the executable
  and the missing `map/`, or falls through to the next executable of
  that name on PATH (ruling; falling through is friendlier, failing is
  more predictable).
- A shim's cost per call: resolving through the local lock without
  loading the whole map, measured against a direct exec.

**devenv.** Puts the shim directory on PATH for every shell and agent,
and drops repository tools (biome, ruff, taplo, rumdl, shellcheck,
shfmt, hadolint, golangci-lint, …) from its mise list. mise keeps only
the personal toolbox.

**Verification.** Two roots pinning different versions of one tool:
the shim runs the right one in each; the host-probe exclusion (a shim
directory first on PATH, `tools doctor` still reports the real host
executable); exec latency.

### E3. Repositories a repository needs — recommended

**Today.** A repository's dependence on a sibling checkout is invisible
to relmap. Rig's and Devbox's `go.mod` replace
`github.com/ludvigalden/toolkit-go` with
`../../ludvigalden/toolkit-go`; uiforge's `Cargo.toml` takes kdlith from
git. devenv guesses these from file markers and keeps a manifest
(`bootstrap/repos.txt`) in another repository.

**Change.** The map declares the repositories it needs to be worked on,
and where it expects them:

```kdl
repo rig {
    requires repository "github.com/ludvigalden/toolkit-go" {
        path "../../ludvigalden/toolkit-go"   // where a checkout must sit
        reason "go.mod replace"
        for build test                        // what fails without it
    }
}
```

`relmap list repositories --json` (with E1, over several roots) reports
each declaration, whether a checkout is present at `path` and its
remote. `vet map` warns when a declared path is absent and, as a later
step, when a relative `replace` in `go.mod` (or a `path` dependency in
`Cargo.toml`) points outside the tree with no declaration covering it.

**devenv.** Reads the union over the attached checkouts instead of its
own heuristics. `repos.txt` shrinks to what is not a repository's
fact: which repositories the environment itself treats as core
(relmap, ctxmod, devenv) and their visibility.

**Verification.** A declaration resolved present, absent and present at
another path; the undeclared-replace warning on Rig's `go.mod`.

### E4. Tools relmap finds but never installs — recommended

**Today.** Some dependencies are the machine's: a C compiler, `git`,
`docker`. Rig declares them in runpack's `.config/deps.toml` with
`apt-get` and `brew` commands, and runpack runs those. relmap can say
`provide host` and stop, but then a missing tool is a bare
`tool-missing` skip with no remedy.

**Change.** A tool may carry an install hint per system, shown by
`tools doctor`, by the skip and in JSON, and never run:

```kdl
tool cc {
    version "cc" "--version"
    provide host
    hint linux="apt-get install -y build-essential" macos="xcode-select --install"
}
```

With that, runpack's repository-level `deps.toml` entries become map
declarations: recipe-installable ones (zig from its tarball, ripgrep,
fd, ast-grep) as ordinary tools, and machine ones (cc) as host tools
with hints. runpack's `ensure` for repositories is then retired;
machine provisioning moves to devenv.

**devenv.** Reads the hints from `tools doctor --json` and acts on them
per platform (it may run `xcode-select --install` on macOS; in a cloud
container it reports them in `CLAUDE.md`).

**Verification.** A host-only tool absent: the skip and doctor carry
the hint for the current system; present: provenance `host:`.

### E5. Reusing a toolchain manager the machine already has — recommended, measure first

**Today.** `rust.cargo` takes the host toolchain only when `cargo`,
`rustfmt` and `cargo-clippy` all answer at the pinned version
(`pkg/kdl/profiles/rust/tools.kdl`). On a machine whose rustup has the
pinned toolchain without `rustfmt` the host is refused and the recipe
installs a second copy of the toolchain under the store's own
`RUSTUP_HOME`. A cloud session hit exactly this:
`rust.cargo: not host: rustfmt does not run … 'rustfmt' is not
installed for the toolchain '1.94.1-…'`.

**Change, smallest first.**

1. In the skip and in `tools doctor`, say what would make the host
   acceptable (`rustup component add --toolchain 1.94.1 rustfmt
clippy`), using E4's hint mechanism. devenv runs it.
2. Optionally, a recipe variant that installs into the host's
   `RUSTUP_HOME` when the machine opts in (a machine-level setting
   outside every repository), so the toolchain exists once. This
   trades the store's isolation for disk; measure the duplicate first
   (toolchain sizes in `relmap store ls` on a real machine).

The same question exists for node (the store versus a machine's node)
and go. Answer it for rust first.

**Verification.** The hint on a host toolchain missing a component; with
the opt-in, one toolchain on disk and the tool resolving to it.

### E6. One stable JSON contract for an environment — recommended

**Today.** `tools list`, `tools doctor` and `install` have `--json` per
record. A consumer that sets up a machine needs, per root and tool: the
pin and where it came from, the resolved version and provenance, whether
the host satisfies the pin, the store key and size, the hint (E4), and
for installs, the outcome and timing.

**Change.** Document that record schema as a contract with a version
field, emitted identically by the single-root and multi-root (E1) forms,
and kept stable across releases the way other export documents are.

**devenv.** Builds its "Tools on PATH" and "Problems during setup"
sections of `CLAUDE.md` from it instead of parsing text.

**Verification.** A golden per verb; a schema check in relmap's own
test suite.

### E7. Getting relmap onto a machine — recommended

**Today.** devenv builds relmap with `cargo install --path tools/relmap`
(about 2.5 minutes on four cores, plus a rustup toolchain), and only
where the private repository is attached.

**Change.** Prebuilt release binaries per platform (linux x64/arm64 gnu
and musl, macos x64/arm64) with checksums, produced by relmap's own
release pipeline, and a documented, stable download location. Whether
that location is public is the owner's decision; devenv is meant to
become public and should bootstrap without access to private
repositories.

**devenv.** Downloads and verifies the binary; builds from source only
as a fallback.

**Verification.** The pipeline's artifacts run `relmap --version` on
each platform; devenv bootstraps from them in a fresh cloud session.

### E8. Changelog records for a branch — recommended

**Today.** Agents are instructed (devenv `bootstrap/claude-md/changelog.md`)
to write change records as the last step before a pull request: one
record per noticeable change of the whole pull request, listing every
commit that carried it, in `changelog/changes/YYYY/MM/DD/` by the newest
commit's UTC date, then `relmap vet changelog`, `refs check` and
`coverage`. They do that by hand, and two things are hard:

- **Scope.** `coverage` reports every commit since the last sealed
  release, not the branch's.
- **The date path.** When a later iteration adds a newer commit to a
  record, the record's date directory changes (confirm whether `vet
changelog` reports a record whose directory no longer matches).

**Change.**

- `relmap coverage --base REF`: only the commits in `REF..HEAD`.
- `relmap changelog draft --base REF [--write]`: proposes records for
  the branch's commits that are neither exempt nor named, grouped by
  the units they touch, with `touches`, `commit` and the date path
  computed, leaving `summary`, `category` and `impact` for the author.
  Without `--write` it prints them.
- `relmap changelog place [--write]`: moves records whose directory no
  longer matches their newest commit, as `vet changelog` would require.

**devenv.** The changelog instructions shrink to "run `relmap changelog
draft --base origin/main`, edit the summaries, vet, commit".

**Verification.** A branch with exempt and non-exempt commits: draft
proposes records only for the latter; a record gaining a newer commit:
`place` moves it and `vet changelog` passes.

## What stays out of relmap

| Not relmap                                                        | Where it goes                                             |
| ----------------------------------------------------------------- | --------------------------------------------------------- |
| System packages (apt, brew), services, mounts, users, sudo        | devenv's machine targets (from runpack's `setup` package) |
| Shell configuration, git identity and hooks, SSH, keychains       | devenv                                                    |
| Editors, Docker, Claude Code configuration and plugins            | devenv                                                    |
| Which repositories to clone or attach, and from where             | devenv, reading E3                                        |
| A personal toolbox not tied to any repository (fzf, zoxide, jq …) | devenv (mise today)                                       |
| Secrets                                                           | vaultmod or the platform                                  |

## Sequence

| Stage | Work                                 | Worth on its own                                                                  |
| ----- | ------------------------------------ | --------------------------------------------------------------------------------- |
| 1     | E1 (install, tools verbs), E6        | devenv's setup becomes one call per verb with a parsable result                   |
| 2     | E2                                   | one version of every repository tool, on PATH; mise loses its repository tools    |
| 3     | E4, E3                               | runpack's repository-level part and devenv's repository heuristics can be retired |
| 4     | E7                                   | devenv bootstraps without building relmap or reading a private repository         |
| 5     | E8, E5                               | cheaper changelog work for agents; no duplicate toolchains                        |
| 6     | E1 for check, test, vet and coverage | one-call validation across an environment                                         |

E7 has no dependency and may run beside any stage.

## Open questions

1. **Pattern syntax (E1).** Is a `*` inside a segment (`/repos/rel*`)
   allowed? Does a pattern follow symlinked directories (cloud sessions
   link `/home/<owner>/<repo>` to the checkouts)?
2. **Shims outside a root (E2).** Fail, or fall through to the next
   executable on PATH?
3. **Where E3's declaration lives.** In the map (`repo` root), or in a
   document of its own so tools other than relmap can read it without
   relmap?
4. **Machine-level settings (E5).** relmap has no machine
   configuration today. Is one acceptable for opt-ins like a shared
   `RUSTUP_HOME`, or must every such choice stay in `map.local/`?
5. **Release visibility (E7).** Public binaries, or a private location
   that devenv reads with a token?
6. **Changelog subject convention (E8).** relmap's own history uses
   `changelog: `; devenv instructs `docs(changelog): `. Both are exempt
   by the core layer. Pick one.
