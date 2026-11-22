# Retired examples: Keel and Spar

Named by permission, like Skerry and Stadga. Keel (`fcb7c15`) and
Spar (`74ce043`) were surveyed read-only. Both are **entirely
retired** as repositories: nothing here proposes migrating them, and
their delivery stack will not be reused. They are kept as paper test
cases because both express a shape of delivery the two motivating
migrations do not — delivery to several platforms and to hosted
services the repository does not run.

This file describes them in their own words, so "provider" below
means a vendor. In the proposal's vocabulary (`../relmap/14_vocabulary.md`),
that is a platform. The last section says where each of their demands
lands.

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

## What the proposal takes from these cases

Skerry and Stadga are single-platform repositories. Keel and Spar
add demands neither makes. Each is listed with where it lands now
that relmap stops at a document.

| Demand                                                                | Where it lands                                                                                                                |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| Several platforms per repository, chosen per component or environment | a target's kind names its platform; the list of kinds is closed today and has to open first (`../relmap/60_debt.md`, item 19) |
| The same line delivered to several independent environments           | several `env` entries on one channel, which relmap already has; one delivery each in the document                             |
| Dependencies on hosted services the repository does not run           | not relmap's: the tool that manages the service                                                                               |
| Deployment configuration as data rather than pipeline text            | relmap's `target`, `env` and `artifact` for what relmap decides; the platform tool's own files for the rest                   |
| Environment parity as a declared, checked property                    | the repository's generators and relmap's existing test-layer providers                                                        |
| One logical component, two compute shapes by environment              | two targets; no fleet repository does it                                                                                      |
| Per-dependency readiness probes after delivery                        | the delivery tool's                                                                                                           |

Only the first two touch relmap at all, and only the first needs a
change to it.
