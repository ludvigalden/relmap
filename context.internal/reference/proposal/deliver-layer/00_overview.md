# The deliver layer: an optional delivery companion for relmap

Status: **draft proposal**. This bundle is not a specification of
shipped behaviour and not a commitment. It records the current best
understanding of a design problem, frames it for a design pass, and
enumerates the choices that pass must settle. Every concrete decision
named here is provisional unless the design pass and its review adopt
it; open questions are numbered in the last file.

References to the repositories Skerry and Stadga are made by name, with
their owners' permission, because they are the motivating migrations.
Keel and Spar are named by the same permission as superseded
historical examples (`52_cases-keel-spar.md`): entirely retired as
repositories, kept as test cases for the multi-provider delivery
shape they express. Other repositories in the fleet are described
generically.

## Files

| File                    | Contents                                                                                              |
| ----------------------- | ----------------------------------------------------------------------------------------------------- |
| `10_problem.md`         | The gap between decision support and delivery, and the two failure modes to design against            |
| `20_layer.md`           | The proposed shape: an optional consumer binary, the structural guard, what the layer owns and is not |
| `30_authority.md`       | Planner/checker versus true executor — open, and settled first                                        |
| `40_decisions.md`       | The provisional decisions adopted for planning                                                        |
| `50_case-skerry.md`     | Case study: Skerry, with the per-piece fate table                                                     |
| `51_case-stadga.md`     | Case study: Stadga, with the per-piece fate table and the gate-count correction                       |
| `52_cases-keel-spar.md` | Superseded historical examples: Keel and Spar, and the multi-provider delivery patterns they test     |
| `60_taxonomy.md`        | Generalization: repository kinds, and what the export surface must guarantee                          |
| `62_providers.md`       | Draft: providers and targets, environment parity with local substitutes, the generality principle     |
| `70_migration.md`       | The migration sketch, per repository kind                                                             |
| `80_verification.md`    | Verification: local modes, stubs, the guard gate, work tests                                          |
| `90_open-questions.md`  | The nineteen open questions and the per-migration blocking split                                      |

The review round over the first draft deferred exactly one finding to
the design pass: the taxonomy in `60_taxonomy.md` lacks a
content/publication repository kind. It is recorded here so the handoff
carries it.

A later generality pass, informed by the superseded Keel and Spar
examples, added the provider/target model with environment parity
and local substitutes (`62_providers.md`) and the generality
principle: providers, naming and topology conventions are map
data, never code, and neither the fleet's first platform nor its
forward edge-platform-first direction is canonical. That model is
draft throughout; the design pass must rule on it alongside the
open questions.
