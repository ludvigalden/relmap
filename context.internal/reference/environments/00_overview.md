# relmap for developer environments

Status: **built, revision 3.** E1 to E9 are implemented on this
branch, with E5 step 2 deferred. It is independent of the older
proposal under `../proposal/`, which it neither extends nor replaces.

Revision 1 marked what it assumed without reading the code as
"confirm". Revision 2 read the code and ran the binary for each of
those points (`10_verified.md`), turned every recommendation into a
design, and added one change the reading turned up (E9). The owner
ruled it as recommended and it was built; `80_built.md` says where the
code differs from the design text and what was not exercised. The
design files keep the reasoning and describe relmap as it was before
("Today"); the usage and authoring profiles under `context/` are the
reference for what relmap does now.

| File                   | What it holds                                                      |
| ---------------------- | ------------------------------------------------------------------ |
| `10_verified.md`       | what was checked against the code, how, and what it showed         |
| `20_roots.md`          | E1: several roots in one invocation                                |
| `22_tools.md`          | E2: the resolved tools outside a run (`path`, `exec`, `shims`)     |
| `23_probe-names.md`    | E2a: names a probe's program does not claim (2026-11-25)           |
| `24_repositories.md`   | E3: the repositories a repository needs                            |
| `26_host-tools.md`     | E4 and E5: hints for tools relmap does not install; toolchains     |
| `28_contract.md`       | E6: the JSON records an environment reads                          |
| `29_env.md`            | `relmap env`, `repository` in the tools records, `from helper`     |
| `30_release.md`        | E7: getting relmap onto a machine                                  |
| `40_changelog.md`      | E8 and E9: change records for a branch; shallow checkouts          |
| `70_sequence.md`       | the order of work                                                  |
| `80_built.md`          | where the code differs from the design, and what was not exercised |
| `90_open-questions.md` | the nine rulings, and what remains open                            |

## Why

A developer environment is the set of repositories someone works on
plus the machine they work on. Today three places provision it, and
they overlap:

- **relmap** provisions the tools a repository's map declares, pinned,
  into its content-addressed store (`tools_and_store.md` in the usage
  profile).
- **devenv** (`ludvigalden/devenv`, `bootstrap/`) sets up a machine:
  macOS with a home on an external volume (`macos.sh`), and cloud agent
  sessions (`cloud.sh`). It installs a personal toolbox with mise,
  builds relmap and other CLIs, runs `relmap install` and
  `relmap tools install` in every checkout with a `map/`, and decides
  which repositories a session needs (`repos.txt` plus heuristics on
  `map/`, `changelog/`, `context/` and `go.mod` replace paths).
- **Rig's dependency installer** declares a repository's external dependencies in
  `.config/deps.toml` (a C compiler, zig, cargo, ripgrep, fd, …) with
  an install command per system, and installs them; its `setup`
  package provisions a whole VM.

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
- **ruled**: the owner's ruling. On 2026-11-19 the owner ruled every
  recommendation of revision 2 as recommended, the nine open questions
  included (`90_open-questions.md`), and directed that all of it be
  built.
- **deferred**: no consumer needs it yet; the trigger is stated.
- **verified**: read in the code or observed by running relmap 0.1.1
  (commit `84beb47`); `10_verified.md` says how.
- **unverified**: could not be checked from the repositories at hand;
  the reason is stated.

## The changes

| Change | What                                             | Mark                   | File                 |
| ------ | ------------------------------------------------ | ---------------------- | -------------------- |
| E1     | several roots in one invocation                  | directed               | `20_roots.md`        |
| E2     | `tools path`, `tools exec`, `tools shims`        | ruled                  | `22_tools.md`        |
| E3     | the repositories a repository needs              | ruled                  | `24_repositories.md` |
| E4     | hints for tools relmap finds but never installs  | ruled                  | `26_host-tools.md`   |
| E5     | reusing a toolchain the machine already has      | ruled, step 2 deferred | `26_host-tools.md`   |
| E6     | one JSON contract for the tools verbs            | ruled                  | `28_contract.md`     |
| E7     | release binaries                                 | ruled                  | `30_release.md`      |
| E8     | change records for a branch, and their placement | ruled                  | `40_changelog.md`    |
| E9     | shallow checkouts                                | ruled                  | `40_changelog.md`    |
| env    | `relmap env`: a repository's offer in one record | directed               | `29_env.md`          |
| repo   | `repository` beside `root` in the tools records  | directed               | `29_env.md`          |
| helper | `from helper`: a credential helper as a source   | directed               | `29_env.md`          |

Numbers are stable identifiers, not an order; the order is in
`70_sequence.md`.

## What the verification changed

Five things in revision 1 did not survive the reading. Each is
explained where its change is designed.

1. **`vet changelog` does not catch a record in the wrong date folder.**
   Nothing does. 27 of relmap's own 44 change records were misfiled by
   a day and passed every check; commit `9b8aa48` moved them
   (`40_changelog.md`).
2. **`--jobs` is taken.** It is the changelog index's worker count and
   is refused before `check`, `tools` and `store`. E1 uses a new
   `--max-roots` (`20_roots.md`).
3. **"The exit code is the worst of the roots'" cannot be literal.**
   `relmap install` in a repository with no install action exits 3
   (`vacuous`), relmap's own repository included, so every mixed
   environment would exit 3 (`20_roots.md`).
4. **A missing sibling checkout must not be a `vet map` finding.** It is
   the machine's state, and `vet map` runs in CI. It moves to
   `list repositories` (`24_repositories.md`).
5. **There is no `relmap changelog` verb, and `refs check` already
   suggests a `relmap rewrites add` that does not exist.** The new
   writing verbs are named after the record families: `relmap changes
draft`, `relmap changes place` (`40_changelog.md`).

## What stays out of relmap

| Not relmap                                                        | Where it goes                                       |
| ----------------------------------------------------------------- | --------------------------------------------------- |
| System packages (apt, brew), services, mounts, users, sudo        | devenv's machine targets (from its `setup` package) |
| Shell configuration, git identity and hooks, SSH, keychains       | devenv                                              |
| Editors, Docker, agent configuration and plugins                  | devenv                                              |
| Which repositories to clone or attach, and from where             | devenv, reading E3                                  |
| How deep a checkout's history is                                  | devenv, told by E9                                  |
| A personal toolbox not tied to any repository (fzf, zoxide, jq …) | devenv (mise today)                                 |
| Secrets                                                           | a secrets manager or the platform                   |
