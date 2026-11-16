# Generalization: repository kinds

The layer must serve a large variety of repositories, not two. A
working taxonomy, with what each kind needs from the contract:

1. **Single deployable service.** One release line; maybe one channel.
   Needs: version state, a readiness check or two, one delivery path.
   The layer must be useful here without requiring overlays, bindings
   or multi-service ordering — complexity opt-in, not upfront.
2. **Multi-service platform on one account** (Skerry's shape). Many
   deployables, shared bindings, dependency-ordered delivery. Needs:
   per-line versions, delivery ordering from the dependency graph,
   cross-service readiness, per-binding-kind checks.
3. **Policy- and identity-heavy platform** (Stadga's shape).
   Production-only promotion, overlays, issuer maps. Needs: channel
   models beyond the preview/stable pair, promotion as a distinct
   step, identity assertions in readiness.
4. **Library fleet.** No deployables at all. Needs: nothing from the
   layer — and must never be asked to install it. The interesting
   requirement is negative: the layer's absence changes nothing about
   how relmap serves these repositories.
5. **App plus edge.** A static application front, edge functions,
   cache invalidation after upload. Needs: bundle artifacts,
   atomic-ish upload-then-invalidate delivery as a built-in pattern.
6. **Data- and schema-heavy.** Migrations, schemas, contract-first
   APIs. "Delivery" is applying a schema or publishing a contract;
   there may be no runtime. Needs: schema artifacts as first-class
   deployables, contract publication steps, migration ordering
   (forward-only, with rollback as a new plan, not a revert).
7. **Mixed-language monorepo.** Go modules beside TypeScript packages
   beside Rust crates. Needs: per-ecosystem artifact kinds and version
   schemes under one delivery plan; the release-line model must not
   assume semver-for-everything.
8. **Infrastructure-defined.** Terraform environments as deployables
   with their own channel versions (Skerry's two environments).
   Needs: plan/apply as a delivery step with its own readiness
   semantics, and drift between declared and applied state surfacing
   in status.

A second, orthogonal axis cuts across every kind: which providers a
repository delivers to, and how local development stands in for
their managed services. That axis — providers, targets,
environment parity, local substitutes — is drafted separately in
`62_providers.md`, informed by the superseded examples of
`52_cases-keel-spar.md`, because it varies independently of
repository kind: a single-service repository can be multi-provider,
and a multi-service platform single-provider.

## What relmap's export surface must guarantee

Because the exports are the layer's only API, the contract between
the two binaries is the load-bearing seam, and the design pass should
treat export stability as a product requirement of relmap itself:

- **Explicit schema versioning.** Every export carries a schema
  identity the layer pins; a mismatch is a loud failure before any
  work, never a degraded run against guessed shapes.
- **Stability policy.** A stated rule for what changes are additive
  (new optional fields, tolerated by pinned consumers) versus breaking
  (new major schema version, requiring a layer release).
- **Determinism.** Same tree and declarations produce byte-identical
  exports regardless of worker count, path or time zone — already an
  export property, and one the layer's fixtures depend on.
- **Completeness for delivery.** Per-line channel state (current
  release per channel), delivery ordering derived from declared
  runtime edges, and reachability for "what does this change
  re-deliver" must all be derivable from exports alone. If the layer
  ever needs map internals beyond the exports, the boundary has
  leaked.
- **No git required — of the export verbs.** `export ndjson` and
  `export index` read declarations, not history, so those calls work
  in trees without git and in read-only checkouts. The seam's other
  two verbs are not git-free: `version` degrades to `+unknown`
  outside a repository, and `decide` reads git history and the
  remote's tags. Whether the layer's planning legs may lean on those
  git-reading verbs or must stay export-only is part of the seam the
  design pass owns.
