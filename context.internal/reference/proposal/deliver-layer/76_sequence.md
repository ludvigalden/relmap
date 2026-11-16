# The order of work

Seven stages. Each names what it unblocks and what it is worth if the
work stops there. Item numbers are those of `72_prerequisites.md` (P)
and `74_debt.md` (D).

| Stage | Work                                                                                                             | Unblocks                                       | Worth on its own                                                         |
| ----- | ---------------------------------------------------------------------------------------------------------------- | ---------------------------------------------- | ------------------------------------------------------------------------ |
| 0     | relmap maps and releases itself (P9); a pipeline (D14)                                                           | every later stage is released, not just merged | consumers can pin relmap                                                 |
| 1     | One loaded session (D1); one definition of release state (P1); one JSON writer (D5); rule evaluation (P7)        | desired state; the boundary rule               | faster verbs; one answer to "what is latest"; a documented feature works |
| 2     | Kinds as library data, environments (P3); bindings and resources (P4); withdrawal (P5)                           | the shape of desired state                     | relmap's schema holds no platform; maps can say what Terraform said      |
| 3     | The graph and delivery documents, and the client library (P2, P11)                                               | repository programs                            | four copied build scripts are deleted; generators can read the graph     |
| 4     | The engine against the fixture platform, offline: `deliver status` and `deliver plan` over recorded observations | real platform libraries                        | nothing yet: this is the first delivery-only investment                  |
| 5     | The Cloudflare library's delivery kinds; the stub keyed on whole commands (P6); release drafting (P10)           | Skerry's migration, `apply listed`             | live status for any Cloudflare repository                                |
| 6     | Mutating tasks (P8); run-half hardening (D16); `deliver apply`                                                   | Stadga's migration, `apply executed`           | every mutation path relmap ships is marked                               |

## What the order says

- **Stages 0 to 3 are relmap getting its own house in order.** They
  touch no delivery code and every one of them is worth doing if
  delivery is never built. The delivery-only investment does not
  start until what it stands on exists and is tested.
- **Integration raises the price of the debt.** With delivery in the
  same binary as every commit hook, the session refactor (D1), the
  move of logic out of the binary crate (D2) and the run-half
  hardening (D16) are no longer hygiene. D2 in particular: delivery
  must not become the next 2,000 lines in `tools/relmap/src`.
- **Stage 4 is the cheapest point to stop and look.** An engine that
  plans offline against a platform that does not exist, from data
  alone, proves or breaks the three tiers before any real platform is
  written down.
- **Skerry before Stadga, and listed before executed.** Skerry
  supplies the readiness semantics and needs no mutation. Stadga
  needs `apply`, which needs stage 6.
- **Programs first, data second.** A repository's existing check code
  can run as an `expect` program from stage 5 (decision D8). Moving
  each check to data is then a change that can be made, compared and
  reverted one check at a time, with the repository's own cases as
  the judge.

Within a stage the items are independent and can proceed side by
side. Across stages the dependencies are real: P2 serialises what P1
defines over what P3 and P4 declare.

## A first live exercise before either migration

**Recommended.** MBK is already mapped by relmap, deploys three
Workers to the same platform, and carries none of the two
repositories' tooling. After stage 5 it can declare its targets and
environments and run `relmap deliver status`: read-only, no
migration, no gate file to replace. It is the cheapest proof that
observation works against a real account, and it exercises the
single-service row of `60_taxonomy.md`, which neither motivating
migration does. Its media check is also the first real repository
program.

## What blocks what

| To start                          | Needs                                                                     |
| --------------------------------- | ------------------------------------------------------------------------- |
| Any engine code                   | stages 1 to 3                                                             |
| Skerry's migration, steps 1 and 2 | P7, P4; ruling D6 (where bindings are written)                            |
| Skerry's migration, steps 3 to 6  | stage 5; ruling C5 (withdrawal)                                           |
| Stadga's migration                | the Cloudflare kinds from Skerry's; stage 6; ruling B3 (it is `executed`) |
| A second real platform            | a repository that needs one                                               |

## Debt that can trail

D3, D4, D6 to D13, D15, D17 and D18 block nothing above. D2 and D7
are best taken with stage 1 because P1 already moves logic out of the
binary crate and D5 already touches every printing site.
