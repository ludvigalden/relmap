# Open questions

The first draft ended with nineteen open questions, none settled, and
a note that the design pass should rule on them. This revision rules
on most. What remains is three lists: rulings that are the owner's,
questions that are genuinely open, and the disposition of each of the
nineteen.

## Awaiting the owner

Each is this pass's recommendation with the alternative it was
weighed against. `76_sequence.md` says what each blocks.

| Ruling | Recommended                                                                        | Alternative, and what it costs                                                                                                     |
| ------ | ---------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| A7     | The layer lives in relmap's repository as a separate Cargo workspace               | A sibling repository now: a physical boundary, at the price of shipping the fixture harness as a tool before any layer code exists |
| B3     | Stadga's production is `apply executed` from its migration; Skerry starts `listed` | Everything `listed`: one posture, and a regression for Stadga, whose tool executes today                                           |
| C5     | Rollback is a withdrawal recorded on the release                                   | An override held by the engine: nothing added to the changelog, and Decided state living outside it                                |
| D6     | Bindings are written in the map; Terraform reads a file relmap writes              | A JSON topology document as the source, read by both: declarations stay out of the map, relmap gains an extractor                  |
| E2     | The binaries are `deliver` and `deliver-<platform>`                                | A family prefix (`relmap-deliver`): unambiguous on a path, and it says relmap deploys, which the guard exists to deny              |

## Still open

1. **Sealing.** A release record gains `sealed at=HASH` "once the
   release is published", by hand or hook, and the newest sealed
   release is the floor coverage starts from. For a delivered line,
   is a release sealed when it is live in every environment that
   follows its channel? Who writes the seal: a person reading the
   journal, or a verb of relmap given one? The engine writes nothing
   to the repository, so this cannot be the engine.
2. **The home of the contract generator.** D1 moves it out of the
   layer. Skerry's and Stadga's are near copies of about four and six
   thousand lines. A shared tool of its own, in whose repository, on
   what line — or two copies until a third repository needs one?
3. **The operator.** `apply` takes `--operator NAME` as Stadga's tool
   does and records it. Should the name be bound to something — the
   identity behind the write credential — or is a declared name
   enough for a fleet this size?
4. **Stamping.** Should an adapter stamp the plan's digest onto what
   it deploys, where the platform has a place for it, so the account
   itself points at the journal? It makes observation richer and
   makes the stamp something every adapter must be able to read back.
5. **After the shift.** The gate runs before traffic moves. Keel
   planned liveness and readiness probes after each deploy. Is a
   `verify` phase after `shift` part of the engine, and does a
   failed verification stop the plan, or also propose a withdrawal?
6. **Registry targets.** relmap treats a delivery to a registry and a
   delivery to an environment alike. An adapter could observe a
   registry and publish to it, and `decide`'s tag comparison would
   have a second implementation. Is publishing through the layer a
   goal, or is the layer for environments only?
7. **Infrastructure.** D7 keeps Terraform environments out of the
   first version. Does plan-and-apply of a stack ever become a
   delivery with phases of its own, or does it stay a named action
   beside the layer for good?
8. **One gate or one per platform.** A repository on two platforms
   has one gate: a platform that cannot be observed blocks every
   shift. Should a repository be able to declare that deliveries with
   no binding across platforms gate separately?
9. **Documentation.** The layer's user documentation ships with the
   layer's workspace. When is the surface stable enough to document
   as product, and does relmap's documentation link to it or stay
   silent, as the guard's third statement suggests?

None of these blocks stage 4 of `76_sequence.md`. Questions 1 and 3
should be answered before the first `apply executed`.

## The nineteen, disposed

| Old | Question                     | Disposition                                                                                                     |
| --- | ---------------------------- | --------------------------------------------------------------------------------------------------------------- |
| 1   | Authority                    | ruled as a mechanism: B1, B2, B4, B5. Which environment executes: B3, the owner's                               |
| 2   | Export schema versioning     | ruled: A4                                                                                                       |
| 3   | Repository placement         | recommended: A7, with the triggers for a move in `20_layer.md`                                                  |
| 4   | Core versus declared         | ruled: A5 and the scope test, A6                                                                                |
| 5   | Channel generality           | ruled: C2, C3. relmap's channel model needs no widening; environments follow channels                           |
| 6   | Mixed-language versioning    | deferred: C7. Its motivating case was misread                                                                   |
| 7   | Infrastructure as deployable | ruled for the first version: D7. The rest is question 7 above                                                   |
| 8   | Rollback                     | recommended: C5. Readiness during a withdrawal: `24_engine.md`                                                  |
| 9   | Credential lifecycle         | ruled: B4. relmap's run half already mints, scopes and revokes                                                  |
| 10  | Ordering conflicts           | ruled: the manifest's order is the only order; an undeclared binding in the account is a finding                |
| 11  | Naming and publication       | E2, the owner's; publication is question 9 above                                                                |
| 12  | The self-check pattern       | ruled: the runner is deleted; running over recorded observations is the engine's offline mode                   |
| 13  | Execution records            | ruled: the journal, outside the repository. The rest is questions 1 and 4 above                                 |
| 14  | Partial failure and resume   | ruled: A2. Resuming is planning again                                                                           |
| 15  | Provider and target model    | ruled: environments as declarations; a delivery is an artifact, a target and an environment (`62_platforms.md`) |
| 16  | Managed-service dependencies | ruled: a resource is a node no line releases; it feeds readiness and rendering only                             |
| 17  | Local substitutes and parity | ruled in part, deferred in part: D9                                                                             |
| 18  | Generality enforcement       | ruled: the fixture adapter (`80_verification.md`)                                                               |
| 19  | Cross-provider readiness     | ruled: one gate. The rest is question 8 above                                                                   |
