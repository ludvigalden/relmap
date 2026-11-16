# The order of work

Seven stages. Each names what it unblocks and what it is worth if the
work stops there. Item numbers are those of `72_prerequisites.md`
(P) and `74_debt.md` (D).

| Stage | Work                                                                                                      | Unblocks                                       | Worth on its own                                                         |
| ----- | --------------------------------------------------------------------------------------------------------- | ---------------------------------------------- | ------------------------------------------------------------------------ |
| 0     | relmap maps and releases itself (P9); a pipeline (D14)                                                    | every later stage is released, not just merged | consumers can pin relmap                                                 |
| 1     | One loaded session (D1); one definition of release state (P1); one JSON writer (D5); rule evaluation (P7) | the exports; the guard                         | faster verbs; one answer to "what is latest"; a documented feature works |
| 2     | Kinds and attributes as library data, environments (P3); bindings and resources (P4); withdrawal (P5)     | the manifest's shape                           | relmap's schema holds no platform; maps can say what Terraform said      |
| 3     | The graph and delivery exports (P2); the harness for several binaries (P6)                                | the engine                                     | a machine-readable graph for every consumer                              |
| 4     | The engine and the fixture adapter, offline: `status`, `ready`, `plan` over recorded observations         | the Cloudflare adapter                         | nothing yet: this is the first layer-only investment                     |
| 5     | The Cloudflare adapter: `observe`, `check`, `steps`; pinned tools (P11); release drafting (P10)           | Skerry's migration, `apply listed`             | live status for any Cloudflare repository                                |
| 6     | Mutating actions (P8); run-half hardening (D16); `apply`                                                  | Stadga's migration, `apply executed`           | every mutation path relmap ships is marked                               |

## What the order says

- **Stages 0 to 3 are relmap getting its own house in order.** They
  touch no delivery code and every one of them is worth doing if the
  layer is never built. That is deliberate: the layer-only investment
  does not start until the seam it stands on exists and is tested.
- **Stage 4 is the cheapest point to stop and look.** An engine that
  plans offline against a fixture platform, from manifests relmap's
  own suite blesses, proves or breaks the architecture before any
  platform code is ported.
- **Skerry before Stadga, and listed before executed.** Skerry
  supplies the readiness semantics and needs no mutation. Stadga
  needs `apply`, which needs stage 6.

Within a stage the items are independent and can proceed side by
side. Across stages the dependencies are real: P2 computes what P1
defines over what P3 and P4 declare.

## A first live exercise before either migration

**Recommended.** MBK is already mapped by relmap, deploys three
Workers to the same platform, and carries none of the two
repositories' tooling. After stage 5 it can declare its targets and
environments and run `deliver status`: read-only, no migration, no
gate file to replace. It is the cheapest proof that observation
works against a real account, and it exercises the single-service
row of `60_taxonomy.md`, which neither motivating migration does.

## What blocks what

Replacing the first draft's split of open questions by migration:

| To start                          | Needs                                                                     |
| --------------------------------- | ------------------------------------------------------------------------- |
| Any engine code                   | stages 1 to 3; rulings A7 (placement) and E2 (names)                      |
| Skerry's migration, steps 1 and 2 | P7, P4; ruling D6 (where bindings are written)                            |
| Skerry's migration, steps 3 to 6  | stage 5; ruling C5 (withdrawal)                                           |
| Stadga's migration                | Skerry's adapter work; stage 6; ruling B3 (its environment is `executed`) |
| A second real platform            | a repository that needs one; then the protocol can be declared stable     |

## Debt that can trail

D2, D3, D4, D6 to D13, D15 and D17 block nothing above. D2 and D7 are
best taken with stage 1 because P1 already moves logic out of the
binary crate and D5 already touches every printing site. D15 is best
taken with P6 because both rework the harness.
