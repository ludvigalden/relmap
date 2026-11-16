# Platforms, resources and local environments

The first draft of this file, `62_providers.md`, proposed a provider
and target model, managed-service dependency edges, and an
environment-parity model with local substitutes, and asked five open
questions about them. Most of that model already exists in relmap
under other names (`12_ground-truth.md`), and most of the rest has
no repository that needs it. This revision keeps what shapes the
manifest and defers what does not.

## The generality principle, restated

**Ruled.** Kinds are library data; behaviour is an adapter's; the
engine and relmap's model hold neither (`26_adapters.md`). The first
consumer's shape is not canonical, and that is enforced by a fixture
adapter for a platform nobody uses, not by review alone.

## What a platform is

A platform is three things, with three homes.

- **Its kinds** — of target, artifact, binding and resource, with the
  attributes each takes — are map vocabulary, declared in a profile
  the way component kinds are. relmap's built-in `cloudflare` profile
  already declares the component kind `cf-worker`; the platform's
  other kinds join it there. They are data: declaring them gives
  relmap no behaviour.
- **Its adapter** is the program of `26_adapters.md`.
- **Its run library** ships with the adapter, not with relmap. It
  declares the adapter as a tool, its generators as `generate`
  actions, and adds the platform's secrets to the layer's two host
  actions with `configure`. A consumer imports it as a named source.

The split is what keeps the guard's third statement true
(`20_layer.md`): relmap's embedded library may describe a platform's
kinds and never names the engine or an adapter.

A platform declaration carries no credentials: a secret is a name
whose source the repository binds, as today.

## Environments

relmap's `env` is today a child of each target, with its channel
repeated per target. Twelve delivered components and two
environments repeat the same two bindings twelve times and give
account-level facts no home. **Ruled**: the environment becomes a
declaration of the repository, and a target's entry for it keeps only
what is the target's own.

```kdl
// illustrative
environment staging platform=cloudflare {
    channels rc stable
    apply listed
    attribute prefix "demo-staging"
    attribute zone "demo-staging.eu"
}
environment production platform=cloudflare {
    channels stable
    proven-in staging
    apply listed
    attribute prefix "demo-prod"
}
target api-worker kind=cloudflare.worker {
    env production route="api.demo.dev/*"
    env staging
}
```

This answers what the first draft's question 15 asked. A delivery is
one artifact, one target, one environment. The line is the artifact's
component's; the channel is whichever of the environment's channels
holds the highest release. Jurisdictions and federations are
environments: three that follow `stable`, on three accounts, are
three deliveries of each artifact, ordered among themselves by
`proven-in` where the repository wants a staged rollout.

## Bindings and resources

A binding is a named runtime dependency of a component. Its kind is
library data and fixes three things: the edge kind it implies, whether
that edge orders delivery, and whether its reference resolves to a
component or to a resource.

A resource is what a binding refers to when it is not a component: a
database, a queue, a bucket, a hosted service. **Ruled**: it is a
node of the graph that no line releases. It answers the first draft's
question 16:

- it is a new node kind, not a shape of the input model, because an
  input is files in the repository and a resource is not;
- an edge to it feeds readiness and rendering only. A change the map
  cannot see has no decision surface: relmap decides from
  declarations;
- a resource may name an owning component, which is how "this
  component owns the database its migrations apply to" is said.

```kdl
// illustrative
binding "services/access" DB kind=cloudflare.d1 ref="access"
binding "services/access" CASES kind=cloudflare.service ref="services/cases"
binding "services/access" MAIL_ZONE kind=cloudflare.text value="{environment.zone}"
resource access kind=cloudflare.d1 owner="services/access"
```

### Where bindings are written

Both repositories write bindings as literals in Terraform module
calls and parse them back with their own Rust. relmap's inference
reads a different Terraform form with a hand-written text scan and
finds none of them.

**Recommended (D6)**: the map is the source. relmap writes the
bindings out as a JSON variables file it owns — the owned-files
machinery already writes and drift-checks JSON — and the Terraform
stack reads that file. relmap parses no Terraform, the hand-written
scan is deleted, and both repositories' topology parsers go with it.

The alternative is a JSON topology document as the source, read by
Terraform natively and by relmap through a declared extractor. It
keeps the declarations out of the map at the price of a new
extractor in relmap. Either way, Terraform text is not a source
relmap reads.

## Local environments

The first draft proposed that every environment declare a substitute
for every managed-service dependency, with an offline parity check.
What the fleet has is narrower: both repositories generate a local
emulation stack from the same topology, and Stadga overlays fakes
and test fixtures on it. relmap's test layer already has the thing
that boots such a stack for a suite: a `provider` of kind
`environment`.

**Ruled**: a local environment is something an adapter renders from
the graph document, as a `generate` action, and a test-layer
provider boots. It needs no model of its own.

**Deferred**: a declared substitute table and a parity check
(question 17 of the first draft). The trigger is a repository with
a resource its local environment cannot emulate, where "dev and test
never reach the real service unasked" stops being true by
construction.

## Several platforms in one repository

Carried by the shape, with no mechanism of its own: a target's kind
names its platform, an environment names its platform account, and
the engine starts one adapter per account. A component on a second
platform is a target of another kind, delivered to an environment of
that platform.

What a partial outage of one platform does to a plan follows from
the engine's rules and needs no rule of its own: an adapter that
cannot observe produces findings for its deliveries, the gate fails,
and no shift runs — on any platform, because the gate is one gate
(`24_engine.md`). Whether a repository may ask for a gate per
platform instead is `90_open-questions.md`, question 8.
