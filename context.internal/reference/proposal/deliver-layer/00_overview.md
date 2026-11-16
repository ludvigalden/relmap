# Delivery in relmap

Status: **design draft, revision 3**. This bundle is not a
specification of shipped behaviour.

- The **first draft** framed a problem and listed nineteen open
  questions.
- **Revision 2** was a design pass against a read of relmap at
  `69816fe`, Skerry at `b4ce9d7` and Stadga at `bc264cc`. It grounded
  the proposal in the code and put delivery in a second binary with a
  compiled adapter per platform.
- **Revision 3**, this one, follows the owner's review of revision 2.
  The owner rejected the second binary and the compiled adapters:
  delivery is to be part of relmap and as declarative as the rest of
  it. The grounding, the state model and the release model stand;
  the architecture above them is replaced (`40_decisions.md`, "What
  revision 3 reversed").

Every position below carries one of four marks:

- **directed** — the owner's direction, taken as given and worked
  out.
- **ruled** — settled by a design pass on evidence read in the code;
  reopened only by new evidence.
- **recommended** — a pass's position, awaiting the owner's ruling
  because it costs a consumer repository something.
- **deferred** — no repository in the fleet needs it; the trigger that
  reopens it is stated.

Skerry and Stadga are named with their owners' permission as the
motivating migrations. Keel and Spar are named by the same permission
as retired repositories kept only as paper test cases
(`52_cases-keel-spar.md`).

## What the pass found

Seven findings reshaped the proposal. Each is evidenced in
`12_ground-truth.md`.

1. **relmap already has a delivery model.** Targets with environments
   bound to channels, artifacts and their deliveries, runtime edges
   with a delivery ordering, credential minting with revocation, and a
   `decide` that already names the environments a version goes to. The
   first draft reinvented these under new names.
2. **The seam the first draft named cannot carry delivery.**
   `relmap export` writes files, not standard output, and the files
   hold changelog data only: no edges, no per-channel release state, no
   order, no targets. `decide` needs git and the remote's tags.
3. **The channel mapping of the old decision 5 is unrepresentable.**
   One version belongs to exactly one release record of a line, so
   "staging and production both at 1.4.0" cannot be two channel
   states. relmap's own model is a prerelease channel plus `promotes`.
4. **The scope was "whatever the two repositories' tools did".** The
   two largest pieces, the contract generators, have no coupling to
   versions, channels or delivery; the bootstrap tools write
   application rows. Readiness and credential minting exist in Skerry
   only; live execution exists in Stadga only.
5. **The generality principle contradicted the porting plan and
   relmap's own schema.** No provider vocabulary in a binary, yet
   1,480 lines of one platform's readiness logic were to be ported
   into it; and relmap's schema already hard-codes
   `cloudflare-worker` as a target kind.
6. **Authority was posed as one binary choice.** The fleet already
   holds both answers: Skerry lists commands, Stadga runs them.
7. **Verification leaned on machinery that does not exist.** relmap
   documents dependency rules but never evaluates them; the fixture
   harness is hard-wired to three binaries; relmap's own map declares
   no component, line or rule; "work tests" are not a standing gate.

## The revised shape

relmap computes **desired state** as a pure function of the map and
the changelog. A new verb, `relmap deliver`, compares it with what is
live and plans the difference; under a declared permission it applies
the plan. It is built in three tiers, the way the rest of relmap is:

- a generic **engine** in relmap, which knows order, phases, the
  readiness gate and permission, and knows no platform;
- **library data**: a platform's kinds declare, in KDL, how each is
  observed, the steps that deliver it and what it must satisfy — and
  a repository overrides any of it with `configure`;
- **repository programs** where data does not reach: a repository's
  own check, step or generator, reading two documents relmap exports
  through a small client library.

There is no second binary. A repository that delivers nothing imports
no platform library and pays nothing. Nothing in git records what is
deployed: the platform is the record of what runs, and the run's
journal is the record of what was done.

## Files

| File                    | Contents                                                                              |
| ----------------------- | ------------------------------------------------------------------------------------- |
| `10_problem.md`         | The problem, restated against what relmap and the consumers actually do               |
| `12_ground-truth.md`    | What exists today in relmap and in the two repositories, with the evidence            |
| `14_vocabulary.md`      | One meaning per term; the collisions the first draft walked into                      |
| `20_layer.md`           | The architecture: five kinds of state, three tiers, the scope test, the boundary kept |
| `22_manifest.md`        | The documents relmap exports for programs, their guarantees, the client library       |
| `24_engine.md`          | The engine: plan, apply, phases, convergence, failure, the journal                    |
| `26_kinds.md`           | Delivery behaviour as library data: kinds, overriding, expectations, programs         |
| `30_authority.md`       | Effect classes, the per-environment apply permission, credentials                     |
| `40_decisions.md`       | Every decision with its mark, replacing the six provisional ones                      |
| `50_case-skerry.md`     | Case study: Skerry, with the fate table re-cut                                        |
| `51_case-stadga.md`     | Case study: Stadga, with the fate table re-cut and three corrections                  |
| `52_cases-keel-spar.md` | Retired examples kept as paper test cases                                             |
| `60_taxonomy.md`        | Repository kinds, and which of them the first version covers                          |
| `62_platforms.md`       | Platforms, resources and local environments: what is adopted, what is deferred        |
| `70_migration.md`       | The migration sequence per repository                                                 |
| `72_prerequisites.md`   | Changes to relmap that delivery depends on                                            |
| `74_debt.md`            | Debt elsewhere in relmap, unrelated to delivery, worth clearing before delivery lands |
| `76_sequence.md`        | The order of work, with what each stage unblocks                                      |
| `80_verification.md`    | Verification: recordings, the fixture platform, controls                              |
| `90_open-questions.md`  | The questions still open, and the disposition of each of the first draft's nineteen   |

Read `12`, `14`, `20` and `22` first; the rest follows from them.

## What this revision does not do

It does not rule on the questions marked **recommended**: the owner
does. It does not re-measure the line counts of the case studies; it
re-cuts their fate against the surveyed code. It specifies no syntax
as final: every KDL and JSON fragment is illustrative, and those in
`26_kinds.md` use a platform that does not exist.

It also does not prove its central claim. That a platform's delivery
behaviour fits in data, with programs only at the edges, is argued in
`26_kinds.md` and tested nowhere yet. `76_sequence.md` puts the test
— an engine planning against a fixture platform from data alone —
before any real platform is written down.
