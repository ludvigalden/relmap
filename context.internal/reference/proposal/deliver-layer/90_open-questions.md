# Open questions

Numbered for the design pass; none is settled.

1. **Authority.** Planner/checker or true executor
   (`30_authority.md`)? If executor: the consent model, secret
   scoping, and what a dry-run is allowed to prove.
2. **Export schema versioning.** Does relmap's export gain an explicit
   schema version consumers pin, with a stated additive-versus-breaking
   policy? What is the compatibility window?
3. **Repository placement.** Same workspace (this proposal) versus a
   sibling repository. What growth signal would trigger the move, and
   does anything in the guard or the exports make the move harder
   later?
4. **Core versus declared.** Which generators and readiness checks are
   layer built-ins, and which stay as actions declared in consumer
   maps? The failure mode to avoid is a core shaped by its first
   consumer.
5. **Channel generality.** Production-only promotion, single-channel
   repositories, more than two channels: does relmap's channel model
   need widening, or do the mappings of provisional decision 5
   (`40_decisions.md`) cover it?
6. **Mixed-language versioning.** How do non-semver version schemes
   (Go modules, date schemes) ride the release-line and channel
   model?
7. **Infrastructure as deployable.** Are Terraform-style environments
   first-class lines with plan/apply delivery steps, or declared
   inputs of a service line? Skerry currently treats them as lines.
8. **Rollback.** Is a delivery rollback a new plan to a lower version
   (a release record on the lower version), or a distinct operation?
   What does readiness mean during a rollback?
9. **Credential lifecycle.** Mint-revoke scope per delivery, retention
   of tokens across a multi-step plan, and interaction with the
   run-secrets discipline.
10. **Ordering conflicts.** When the declared graph and the live
    account state disagree about delivery order, which wins, and how
    is the disagreement reported?
11. **Naming and publication.** Final name; whether the layer's user
    documentation ships in relmap's repository or its own; when the
    surface is stable enough to document as product.
12. **The self-check pattern.** The migrated tools' snapshot runners
    are deleted in favour of fixtures. Is anything lost that the
    fixture suite cannot express, and if so, is a local-mode runner a
    kept feature or scope creep?
13. **Execution records.** relmap's changelogs record declared
    changes, never executions. If the layer executes against real
    accounts (question 1), what artifact records what was executed,
    when, against which account, and with what outcome — and where
    does it live?
14. **Partial failure and resume.** A multi-step plan executed
    against a live account can fail midway. What are the resume,
    idempotency and re-entrancy semantics, and how does readiness
    re-evaluate against a half-applied account state? (Question 8
    covers version rollback, a different shape of failure.)
15. **Provider and target model.** Where do providers, per-component
    compute targets and environment instances (`62_providers.md`)
    live — map declarations, the layer's own declarations, or a
    split? How do they compose with lines and channels: is a
    delivery a (line, channel, instance) triple, and does the
    Terraform-environments shape of question 7 collapse into this
    model?
16. **Managed-service dependencies.** Is a dependency on an
    externally hosted service a new node/edge kind or a shape of
    the declared non-code input model? Do provider-side changes,
    invisible to the map, have any decision surface, or does the
    edge feed ordering and readiness only?
17. **Local substitutes and parity.** Is substitute-first mandatory
    — local dev and test never require a real external service
    without an explicit opt-in? Where does the substitute table
    live, and which tool checks parity: relmap at vet time, the
    layer, or both?
18. **Generality enforcement.** How is the generality principle
    (`62_providers.md`) enforced rather than stated — must the
    layer's fixtures include at least one provider vocabulary no
    fleet repository uses, and is provider vocabulary inside a
    layer built-in a blocking review defect?
19. **Cross-provider readiness.** When a component's compute and
    its managed services sit on different providers, readiness
    checks each dependency independently (the per-dependency
    readiness of `52_cases-keel-spar.md`); what does a partial
    outage of one provider do to a multi-step delivery plan, and
    how does it interact with questions 8 and 14?

Not every question blocks both migrations. As a working split
(provisional, for the design pass to re-cut): questions 1, 2, 4, 7
and 11 gate Skerry's migration — and 9 as well if executor authority
is confirmed; Stadga's is additionally gated by 5 and 6; the
remainder can be settled during or after the first migration without
blocking either.

Questions 15–19 are not gated by the two motivating migrations,
both single-provider, single-account repositories. They gate the
design pass itself: it must rule on the provider and
local-substitute model before any provider-heavy repository adopts
the layer, even though neither Skerry nor Stadga exercises it.
