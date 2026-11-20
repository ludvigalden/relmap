# What was verified

Every point revision 1 assumed, with what the code or the binary shows.
Read at relmap commit `84beb47` (0.1.1) on 2026-11-19, in a Claude Code
cloud session with relmap, ctxmod, devenv, Rig and toolkit-go attached.
Paths are from the repository root. "Ran" means the installed binary
was run and its output read; the changelog experiments ran in a scratch
clone, and the surveys in full clones of `main`.

## The date folder (E8)

**Assumed:** `vet changelog` may or may not report a change record
whose date directory does not match its newest commit.

**Found: it does not, and neither does any other verb.**

- No diagnostic exists for it. The registry
  (`pkg/rs/diagnostics/src/lib.rs`) has two path codes, both for
  release records (`RELMAP-PATH001`, `RELMAP-PATH002`). The only reader
  of a change's date directory is `ChangeFacts::date`
  (`pkg/rs/changelog-model/src/facts.rs`), used for
  `RELMAP-REL001` (a release dated before a change it includes), lock
  periods and exports.
- Ran, with `changes/2026/11/19/disabled-test-run.kdl` (one commit,
  committed 2026-11-19 UTC) moved each way:

  | The record is filed under          | `vet changelog` | `refs check`, `coverage`, `map --check` |
  | ---------------------------------- | --------------- | --------------------------------------- |
  | `2026/11/01` (earlier)             | ok, exit 0      | unchanged; coverage still `referenced`  |
  | `2027/01/01` (later)               | ok, exit 0      | unchanged                               |
  | `2026/13/45` (no such day)         | ok, exit 0      | not run                                 |
  | `changes/` itself (no date at all) | ok, exit 0      | coverage still `referenced`             |
  | a second copy under another date   | `KDLITH-REF002` | not run                                 |
  | its own folder, the file renamed   | `KDLITH-CTX002` | not run                                 |

  So the slug and its uniqueness are held; the date is not, not even
  that it is a date.

- A check of this kind existed before the first commit of `refs.rs`
  and was removed on purpose; its doc comment says "the misplaced-file
  check this once shared is gone: a rewrite never re-dates a change, so
  no file is misplaced". That argues only that a rewrite cannot
  misplace a file. It does not cover a record written into the wrong
  folder, which is what happened 27 times. The check designed in
  `40_changelog.md` dates a record by the commits as written and the
  dates rewrite records store, so it agrees with that decision.
- `vet changelog` reads no git at all: in a shallow clone it passes
  while `refs check` cannot resolve commits. A check that compares a
  folder with a commit's date therefore cannot live in `vet changelog`.
- **Survey of real records** (each record's folder against the UTC
  committer date of the newest commit it names, full history):

  | Repository | Change records | Misfiled | How                                           |
  | ---------- | -------------- | -------- | --------------------------------------------- |
  | relmap     | 44             | **27**   | all under `2026/11/17`, commits of 2026-11-18 |
  | ctxmod     | 64             | 0        |                                               |

  The 27 were added by one changelog commit (`a8be8ff`); their commits
  were committed a day after the folder they were filed under, the
  case revision 1 guessed at. With them misfiled, `vet changelog`,
  `refs check` and `coverage` all passed. They were moved to
  `2026/11/18` in commit `9b8aa48`; the same three verbs, `map --check`
  and `lock --check` pass after the move, and release 0.1.1
  (`2026/11/17`) includes none of them, so `RELMAP-REL001` is not
  touched.

## The other points

| #   | Assumed in revision 1                                                                        | Found                                                                                                                                                                                                                                                                                    | Where                                                                                            |
| --- | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| 1   | Every verb takes one `--root`, else the nearest directory holding `map/`                     | Half true. `--root` is one optional path on every verb. Only the run verbs, `tools` and `files` default to the nearest `map/` above; the others default to the current directory. `store` takes no root                                                                                  | `tools/relmap/src/lib.rs`, `run/mod.rs` (`nearest_root`), usage `invocation.md`                  |
| 2   | Roots can run concurrently up to `--jobs`                                                    | `--jobs` exists and means the changelog index's workers; it is a usage error before `check`, `tools`, `store`. The run verbs bound tool processes with `--max-tools`                                                                                                                     | `lib.rs` (`Cli.jobs`), `invocation.md`                                                           |
| 3   | The store locks per entry, so two roots pinning one tool build it once                       | True. An installer takes an exclusive `flock` on `<key>.lock`, re-reads the completion marker once it holds the lock, and adopts the entry another process finished. The key holds no repository path unless the recipe has `inputs`. Each root keeps its own `map.local/tools.lock.kdl` | `pkg/rs/tool-store/src/recipe.rs` (`recipe`), `store.rs` (`lock_file`)                           |
| 4   | A single bad `--root` is a usage error                                                       | True: `relmap: cannot open root <DIR>: <reason>`, exit 2                                                                                                                                                                                                                                 | `tools/relmap/src/paths.rs`                                                                      |
| 5   | The exit code can be the worst of the roots'                                                 | Not as written. `relmap install` with no install action is `vacuous (no-tasks)`, exit 3. Ran in relmap's own repository: exit 3. devenv already works around it by grepping the log for `vacuous` (`cloud.sh`, `relmap_run`)                                                             | ran; usage `run_verdicts.md`                                                                     |
| 6   | A pattern may meet symlinked checkouts                                                       | True, and relmap already settles it: a root is canonicalised when opened, and a checkout's caches are keyed by that canonical path. This session has `/home/ludvigalden/relmap -> /home/user/relmap`                                                                                     | `paths.rs` (`canonical_root`), `store.rs` (`cache_dir_keyed`)                                    |
| 7   | A resolved tool is used only inside runs                                                     | True. `tools` has `list`, `install`, `doctor`, `versions`, `outdated`; none prints a path or runs a tool                                                                                                                                                                                 | `run/store.rs`                                                                                   |
| 8   | Provenance is `host:`, `env:` or `store:`                                                    | True: `host:PATH`, `env:VAR`, `store:KEY`                                                                                                                                                                                                                                                | `tool-store/src/lib.rs` (`Provenance`)                                                           |
| 9   | A shim can resolve through the local lock without loading the map                            | False. The lock records version, pin, provenance, recipe hash and fetches, and no executable. Paths are in the store entry's marker (`<key>.ok`: name, path, BLAKE3), found only through the map's recipe. Loading relmap's own map takes 0.17 s here (`tools list`)                     | `tool-store/src/lock.rs`, `recipe.rs` (`Meta`); ran                                              |
| 10  | The host probe could find a shim                                                             | True as a risk, and there is one place to prevent it: the store keeps the invoking `PATH` once and every host lookup and probe uses it                                                                                                                                                   | `store.rs` (`Store::open`, `host`, `answers`)                                                    |
| 11  | Sibling checkouts are invisible to relmap                                                    | True. `go.mod` is read for `require` names only; a path that leaves the repository normalises to nothing and makes no edge and no finding. Rig's `go.mod:158` replaces toolkit-go with `../../ludvigalden/toolkit-go`                                                                    | `pkg/rs/map-model/src/infer.rs` (`normalize`), `profiles/go/profile.kdl`                         |
| 12  | `repo rig { … }` can carry the declaration                                                   | Rig has no `map/`. Of the five repositories attached, only relmap and ctxmod have one. E3 and E4 for Rig start with a map for Rig                                                                                                                                                        | observed                                                                                         |
| 13  | uiforge takes kdlith from git; Devbox replaces toolkit-go                                    | **Unverified**: neither repository is attached. relmap itself takes five kdlith crates by git revision (`Cargo.toml:33`), which shows the second kind of need: reachable, not checked out                                                                                                | `Cargo.toml`                                                                                     |
| 14  | `tool cc { version …; provide host }` is valid; a missing host tool is a bare `tool-missing` | True. `provide host` never installs; the failure is `RELMAP-TOOL001` with a cause such as `host: cc is not on PATH`. A `hint` child exists already, on a tool's `login` node only                                                                                                        | `tool-store/src/decl.rs`, `schemas/map/secrets.kdl`                                              |
| 15  | `rust.cargo` takes the host only when `cargo`, `rustfmt` and `cargo-clippy` all answer       | True: `provide host "cargo" "rustfmt" "cargo-clippy"`; names after the first must answer `--version`. The recipe installs under `{prefix}/rustup`. Ran `tools doctor` here: `not host: rustfmt does not run: … To install, run rustup component add --toolchain 1.94.1-… rustfmt`        | `profiles/rust/tools.kdl`; ran                                                                   |
| 16  | The duplicate toolchain is worth measuring                                                   | Measured here: the store's `rust.cargo` 1.94.1 entry is 627 MB; the host's rustup holds the same 1.94.1 toolchain at 570 MB                                                                                                                                                              | `relmap store ls`, `du`                                                                          |
| 17  | relmap has no machine configuration                                                          | True. `map.local/` is per checkout. The only machine-level inputs are environment variables (`RELMAP_STORE`, and test overrides such as `RELMAP_PLATFORM`)                                                                                                                               | grep of `RELMAP_`                                                                                |
| 18  | `tools list`, `tools doctor` and `install` have `--json` per record                          | True, without a version or a root, and with two different record shapes under one `type`; notes and timing are not in them                                                                                                                                                               | `run/store.rs`; `28_contract.md`                                                                 |
| 19  | relmap has a release pipeline to extend                                                      | False. `.github/workflows/` holds `ci.yml` (the gate) only. A tag `v0.1.1` exists; no binary is published                                                                                                                                                                                | observed                                                                                         |
| 20  | `coverage` reports every commit since the last sealed release                                | True, and the mechanism to bound it exists: `decide --assume-covered` passes a watermark into the same assessment, which drops everything the watermark reaches                                                                                                                          | `tools/relmap/src/coverage.rs` (`assess`), `changelog-model/src/coverage.rs` (`candidates_from`) |
| 21  | `changelog:` and `docs(changelog):` are both exempt by the core layer                        | True. The core layer exempts `changelog: `, `chore: ` and `docs: `, each `scoped=#true`, and a scoped exemption matches `type(scope): `                                                                                                                                                  | `profiles/core/changelog.kdl`                                                                    |
| 22  | (not assumed)                                                                                | `refs check` prints `suggest relmap rewrites add …`; `relmap rewrites` is not a verb (`unrecognized subcommand`)                                                                                                                                                                         | `tools/relmap/src/refs.rs:319`; ran                                                              |
| 23  | (not assumed)                                                                                | Cloud checkouts are shallow: 51 commits of relmap's 166, 77 of ctxmod's 486. There `refs check` reports commits that exist as `(no such commit)`: 3 for relmap (exit 1), 149 of 313 for ctxmod. On full clones both resolve everything                                                   | ran; E9                                                                                          |
| 24  | (not assumed)                                                                                | On ctxmod's `main`, `coverage` fails with 26 uncovered commits. A branch there fails `coverage` for commits it did not make, which is the scope problem E8 names                                                                                                                         | ran, full clone                                                                                  |

## Not verified

- Build and bootstrap timings quoted from devenv (2.5 minutes for
  `cargo install`, 7.5 minutes for a cold cloud session) are devenv's
  measurements; they were not repeated.
- uiforge and Devbox (row 13).
- macOS behaviour of anything above: everything ran on
  `linux-x64-gnu`. The store supports Linux and macOS only
  (`tool-store/src/sys.rs`).
