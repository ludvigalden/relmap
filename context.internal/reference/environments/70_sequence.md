# The order of work

Each stage is worth shipping on its own. Revision 1 put the changelog
work fifth; the verification moves its first part to the front,
because a check that is missing let 27 wrong records into relmap's own
changelog, and adding it touches nothing else.

| Stage | Work                                                                                     | Worth on its own                                                                    | Needs                                                      |
| ----- | ---------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| 0     | E8 part 1 (the date-folder checks), E9 (shallow checkouts), E8 part 5 (true suggestions) | wrong records stop passing; a cloud session's `refs check` stops reporting nonsense | nothing                                                    |
| 1     | E6, then E1 for `install` and the `tools` verbs                                          | devenv's setup is one call per verb with records it can read                        | E6 before E1, so the parent adds `root` to a stable record |
| 2     | E2                                                                                       | one version of every repository tool on `PATH`; mise loses its repository tools     | E6 (`tools path --json`)                                   |
| 3     | E4 with E5 step 1, then E3                                                               | runpack's repository part and devenv's repository heuristics can be retired         | a map for Rig, for both                                    |
| 4     | E7                                                                                       | devenv bootstraps without building relmap or reading a private repository           | a public releases repository to publish to                 |
| 5     | E8 parts 2 to 4 (`coverage --base`, `changes draft`, `changes place`), `rewrites add`    | a branch's records are drafted, placed and judged by commands                       | stage 0                                                    |
| 6     | E1 for `check`, `test`, `vet`, `coverage`, `refs check`, `list repositories`             | one-call validation across an environment                                           | stages 1, 3, 5                                             |

E7 depends on nothing in relmap's code and may run beside any stage.
E5 step 2 is deferred (`26_host-tools.md`).

## What each stage touches

So that stages can be planned without reading every design file.

| Stage | Code                                                                                                                                                                                                                 |
| ----- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0     | `pkg/rs/diagnostics` (three codes), `changelog-model` (index: dated places; the comparison beside `resolve`), `tools/relmap/src/refs.rs`, `hook.rs`, `coverage.rs` (the suggest line), one shallow probe in `git.rs` |
| 1     | `tools/relmap/src/run/store.rs` (one record shape), `lib.rs` (repeatable `--root`, `--roots`, `--max-roots`), a new parent module that spawns and collects                                                           |
| 2     | `tool-store/src/store.rs` (`Store::open`: drop marked directories from the probe `PATH`), `run/store.rs` (three verbs), `maint.rs` (collect answer files)                                                            |
| 3     | `schemas/map/run.kdl` (`hint`), `schemas/map/root.kdl` (`repository`), `tool-store/src/decl.rs`, `profiles/rust/tools.kdl`, `list.rs`                                                                                |
| 4     | `.github/workflows/` only                                                                                                                                                                                            |
| 5     | `lib.rs` (the `changes` and `rewrites` groups, `coverage --base`), `coverage.rs` (watermarks from merge bases), new modules for draft and place                                                                      |
| 6     | the parent module of stage 1, per verb                                                                                                                                                                               |

## Records of this work

Every stage that changes what a relmap user sees gets change records
under the rule this plan now enforces. The design files under
`context.internal/` are documentation: commits that touch only them
are `docs:` and exempt.
