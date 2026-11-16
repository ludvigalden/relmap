# Superseded historical examples: Keel and Spar

Named by permission, like Skerry and Stadga. Keel (`fcb7c15`) and
Spar (`74ce043`) were surveyed read-only. Both are **entirely
superseded** as repositories: nothing here proposes migrating them,
and their delivery stack will not be reused. They are kept as test
cases because both express a shape of delivery the two motivating
migrations do not — delivery to external platforms and managed
services from several providers — and a general layer must cover
that shape whether or not any fleet repository ever adopts it.

Keel's production architecture is documented target state (its
`DEPLOYMENT.md` specifies it as decisions, not a running system);
Spar's deployment stack was implemented. That asymmetry is itself
instructive: the proposal must model delivery shapes that were
planned as well as ones that ran.

## Keel

A Go platform of 14 service bricks. The patterns its deployment
documentation carries:

- **Jurisdictional federations.** Three fully separate deployments
  (EU, Global, Sovereign), each with its own cloud project, its own
  managed-service instances and its own auth; the Sovereign
  federation uses a different, local provider per region. A
  deployment environment is a first-class axis: one release line
  delivering to three independent targets that differ in provider
  and residency, not only in promotion stage.
- **Dual-mode topology.** Production runs each brick as a separate
  container with HTTP between bricks; development and testing run
  a bundled single container with in-process transport. One
  logical deployable, two compute shapes, selected by environment.
- **Cross-provider managed services.** Compute on one provider's
  serverless container platform; the primary database from a
  third-party managed vendor (EU-incorporated, running on the same
  hyperscaler, chosen for certification and residency rather than
  convenience); internal object storage on the compute provider
  while public assets sit on a CDN provider's storage; a managed
  message stream; billing and OIDC as SaaS dependencies. No single
  "platform account" exists — one delivery touches several vendors.
- **Local substitutes.** The full test suite runs against an
  in-memory store and an in-process event bus: no database, broker
  or cloud service is required for local development or testing.
  The mechanism is pluggable substrates — the store is memory or
  Postgres, the event bus in-process, database-backed or Kafka —
  selected at wiring time, with every handler written once against
  the interface. Local defaults suffice; the real substrates are
  opt-in per environment variable.
- **Secrets by name.** Every credential is a named key resolved
  through a secret resolver at startup; no plaintext in
  environment files, source control or logs.
- **Ordered delivery with probes.** Per-brick deploy commands run
  in dependency order; each deployable exposes liveness (process
  alive) and readiness (dependencies reachable, migrations
  applied) endpoints, and probing them is the post-deploy
  verification step.

## Spar

The framework Keel built on: bricks (one binary each), a per-brick
marker file declaring identity and deploy configuration, and a
deploy CLI generic over targets. Its patterns:

- **Targets as data.** A brick's deploy block declares the target
  kind (serverless container service, Kubernetes, local compose)
  and per-target settings (region, autoscaling bounds, service
  account) in the marker file — never in workflow YAML. The deploy
  flow is target-generic: resolve markers, build, containerize,
  push, deploy through the target's backend.
- **The local substitute is a stack.** Local multi-brick
  development boots the dependencies (Postgres, Redis, a tracing
  backend) as containers in a compose file alongside the bricks;
  an idempotent provision command applies database migrations to
  the local database and emits the connection string the next step
  consumes.
- **Real-cloud dev as the explicit alternative.** A dev command can
  instead provision real cloud resources (database, cache, object
  storage) for the development loop, deliberately, so dev
  exercises the same code paths as production. Substitute-first
  versus real-deps-for-dev is a genuine fork, not a settled
  matter.
- **Per-dependency readiness.** Liveness is always 200; readiness
  is 200 only when dependencies are reachable, with
  per-dependency detail in the response body — the same readiness
  semantics Keel planned to deploy against.

## What these cases test that Skerry and Stadga do not

Skerry and Stadga are single-provider, single-account repositories.
Keel and Spar add:

1. **Multiple providers per repository**, including per-environment
   provider choice (jurisdiction) and per-component provider choice
   — a GPU workload forces a provider the rest of the system does
   not use, and the fleet's forward direction (edge-platform-first
   compute, other providers only where a workload forces one) makes
   this mixed shape the expected case, not the exception.
2. **Dependencies on managed services the repository does not
   run** — an edge to a service, not to a repo component.
3. **Environment parity as a declared property**: local development
   and testing use stand-ins for the external services, and the
   substitute mapping is itself data.
4. **Deployment configuration as data** rather than pipeline YAML.

The concepts these demand — a provider/target model,
managed-service dependency edges, environment parity with local
substitutes — are drafted in `62_providers.md`.
