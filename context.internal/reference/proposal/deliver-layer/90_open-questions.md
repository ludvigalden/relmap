# Open questions

The first draft ended with nineteen open questions, none settled.
What remains is three lists: rulings that are the owner's, questions
that are genuinely open, and the disposition of each of the nineteen.

## Awaiting the owner

Each is this pass's recommendation with the alternative it was
weighed against. `76_sequence.md` says what each blocks.

| Ruling | Recommended                                                                        | Alternative, and what it costs                                                                                    |
| ------ | ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| B3     | Stadga's production is `apply executed` from its migration; Skerry starts `listed` | Everything `listed`: one posture, and a regression for Stadga, whose tool executes today                          |
| C5     | Rollback is a withdrawal recorded on the release                                   | An override passed to `deliver`: nothing added to the changelog, and Decided state living outside it              |
| D6     | Bindings are written in the map; Terraform reads a file relmap writes              | A JSON topology document as the source, read by both: declarations stay out of the map, relmap gains an extractor |
| D11    | Generators become fragments per kind composed by owned files, after a trial        | Generators stay repository programs: no new vocabulary, and two near-identical programs in two repositories       |

Revision 2 also asked about placement and binary names. The owner
answered both: delivery is a verb of relmap (A3, E2).

## Still open

1. **Sealing.** A release record gains `sealed at=HASH` "once the
   release is published", by hand or hook, and the newest sealed
   release is the floor coverage starts from. For a delivered line,
   is a release sealed when it is live in every environment that
   follows its channel? `deliver apply` writes nothing to the
   repository, so who writes the seal: a person reading the journal,
   or a verb given one?
2. **Generators as data.** D11 proposes a trial. The honest
   uncertainty: composing a deploy configuration from per-kind JSON
   fragments is plausible; composing a typed source file from
   per-kind text fragments is where template vocabularies start to
   grow. Where is the line, and does a typed-environment file stay a
   program even if configuration becomes data?
3. **The client library's languages.** A Rust crate is certain:
   every existing consumer is Rust. MBK's deploy scripts are
   TypeScript. Is a JSON Schema from which a repository generates its
   own types enough, or does relmap ship a package?
4. **The operator.** `deliver apply` takes `--operator NAME` as
   Stadga's tool does and records it. Should the name be bound to
   something — the identity behind the write credential — or is a
   declared name enough for a fleet this size?
5. **Stamping.** Should a step stamp the plan's digest onto what it
   deploys, where the platform has a place for it, so the account
   itself points at the journal? It makes observation richer and
   makes the stamp something every library must be able to read back.
6. **After the shift.** The gate runs before traffic moves. Keel
   planned liveness and readiness probes after each deploy. Is a
   `verify` phase after `shift` part of the engine, and does a failed
   verification stop the plan, or also propose a withdrawal?
7. **Registry targets.** relmap treats a delivery to a registry and
   a delivery to an environment alike. A registry kind could declare
   an observation and a publish step, and `decide`'s tag comparison
   would have a second implementation. Is publishing through
   `deliver` a goal, or is it for environments only?
8. **Infrastructure.** D7 keeps Terraform environments out of the
   first version. Does plan-and-apply of a stack ever become a
   delivery with phases of its own, or does it stay a named action
   for good?
9. **One gate or one per platform.** A repository on two platforms
   has one gate: a platform that cannot be observed blocks every
   shift. Should a repository be able to declare that deliveries with
   no binding across platforms gate separately?
10. **How far the vocabulary is allowed to grow.** A5 closes
    expectations at four shapes. The pressure to add a fifth will
    come with the first check that almost fits. What is the rule for
    admitting one: a second repository needing the same shape, and
    nothing less?

None of these blocks stage 4 of `76_sequence.md`. Questions 1 and 4
should be answered before the first `apply executed`; question 2
before Skerry's migration step 2.

## The nineteen, disposed

| Old | Question                     | Disposition                                                                                                     |
| --- | ---------------------------- | --------------------------------------------------------------------------------------------------------------- |
| 1   | Authority                    | ruled as a mechanism: B1, B2, B4, B5. Which environment executes: B3, the owner's                               |
| 2   | Export schema versioning     | ruled: A8                                                                                                       |
| 3   | Repository placement         | directed: A3. Delivery is part of relmap                                                                        |
| 4   | Core versus declared         | directed and ruled: the three tiers, A4, and the scope test, A6                                                 |
| 5   | Channel generality           | ruled: C2, C3. relmap's channel model needs no widening; environments follow channels                           |
| 6   | Mixed-language versioning    | deferred: C7. Its motivating case was misread                                                                   |
| 7   | Infrastructure as deployable | ruled for the first version: D7. The rest is question 8 above                                                   |
| 8   | Rollback                     | recommended: C5. Readiness during a withdrawal: `24_engine.md`                                                  |
| 9   | Credential lifecycle         | ruled: B4. relmap's run half already mints, scopes and revokes                                                  |
| 10  | Ordering conflicts           | ruled: desired state's order is the only order; an undeclared binding in the account is a finding               |
| 11  | Naming and publication       | directed: E2. Delivery is documented with relmap                                                                |
| 12  | The self-check pattern       | ruled: the runner is deleted; running over recorded observations is `deliver status --observations`             |
| 13  | Execution records            | ruled: the run's journal, outside the repository. The rest is questions 1 and 5 above                           |
| 14  | Partial failure and resume   | ruled: A2. Resuming is planning again                                                                           |
| 15  | Provider and target model    | ruled: environments as declarations; a delivery is an artifact, a target and an environment (`62_platforms.md`) |
| 16  | Managed-service dependencies | ruled: a resource is a node no line releases; it feeds readiness and rendering only                             |
| 17  | Local substitutes and parity | ruled in part, deferred in part: D9                                                                             |
| 18  | Generality enforcement       | ruled: the fixture platform (`80_verification.md`)                                                              |
| 19  | Cross-provider readiness     | ruled: one gate. The rest is question 9 above                                                                   |
