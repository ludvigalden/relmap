# The deliver layer: an optional delivery companion for relmap

Status: **draft proposal**. This bundle is not a specification of
shipped behaviour and not a commitment. It records the current best
understanding of a design problem, frames it for a design pass, and
enumerates the choices that pass must settle. Every concrete decision
named here is provisional unless the design pass and its review adopt
it; open questions are numbered in the last file.

References to the repositories Skerry and Stadga are made by name, with
their owners' permission, because they are the motivating migrations.
Other repositories in the fleet are described generically.

## Files

| File                   | Contents                                                                                              |
| ---------------------- | ----------------------------------------------------------------------------------------------------- |
| `10_problem.md`        | The gap between decision support and delivery, and the two failure modes to design against            |
| `20_layer.md`          | The proposed shape: an optional consumer binary, the structural guard, what the layer owns and is not |
| `30_authority.md`      | Planner/checker versus true executor — open, and settled first                                        |
| `40_decisions.md`      | The provisional decisions adopted for planning                                                        |
| `50_case-skerry.md`    | Case study: Skerry, with the per-piece fate table                                                     |
| `51_case-stadga.md`    | Case study: Stadga, with the per-piece fate table and the gate-count correction                       |
| `60_taxonomy.md`       | Generalization: repository kinds, and what the export surface must guarantee                          |
| `70_migration.md`      | The migration sketch, per repository kind                                                             |
| `80_verification.md`   | Verification: local modes, stubs, the guard gate, work tests                                          |
| `90_open-questions.md` | The fourteen open questions and the per-migration blocking split                                      |

The review round over the first draft deferred exactly one finding to
the design pass: the taxonomy in `60_taxonomy.md` lacks a
content/publication repository kind. It is recorded here so the handoff
carries it.
