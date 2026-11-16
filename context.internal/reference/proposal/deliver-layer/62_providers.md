# Providers, targets, and environment parity (draft)

Everything in this file is **draft**. It is extracted from the
superseded Keel and Spar examples (`52_cases-keel-spar.md`) and the
fleet's stated forward direction; the design pass must rule on it
(questions 15–19 in `90_open-questions.md`) — the provider and
local-substitute model is part of what that pass owns.

## The generality principle

relmap and the deliver layer are general frameworks. Providers,
provider vocabularies, naming conventions and topology conventions
are **map data, never code**: no provider set, region list, service
catalogue or naming rule is baked into a binary. The layer's
built-ins — readiness kinds, artifact kinds, delivery steps — must
be expressible without any one platform's vocabulary leaking into
them; a built-in whose shape reads like a particular provider's
terminology is a defect, and the first consumer's shape is not
canonical. The two motivating migrations (one platform, one
account) and the superseded examples (another provider, a third for
one federation, managed services from several vendors) must both be
expressible in the same model.

## Providers and targets

Draft shape:

- A **provider** is a named external platform or service vendor a
  map declares: an edge compute platform, a hyperscaler, a managed
  database vendor, a CDN. Provider declarations carry no behaviour;
  they name credentials (by secret key, not value), endpoints and
  conventions.
- A **target** is where a component delivers: provider, compute
  kind (edge worker, container image, serverless function, virtual
  machine, static bundle) and environment instance. Per-component
  targets make mixed-provider repositories ordinary: most
  components on the primary edge platform, a GPU workload on the
  one provider that offers the hardware.
- An **environment instance** is a set of targets sharing provider
  accounts, jurisdiction and data residency — Keel's federations.
  The same line delivers to several instances. An instance is not a
  channel: a channel says when a version is public, an instance
  says where it runs.

How instances, channels and lines compose — is a delivery a
(line, channel, instance) triple, and does Skerry's
two-environment Terraform shape collapse into this model? — is
question 15.

## Managed-service dependencies

A component may consume a service it does not run: a database, a
queue, object storage, an identity provider, a payment provider —
hosted by any vendor, not necessarily the component's compute
provider. Draft: this is a dependency edge to a declared external
service, a sibling of the map's existing non-code declared inputs,
not a repo component. The edge feeds delivery ordering and
readiness (a component is not ready until its services answer)
even though no version of the service ever releases from this
repository. Whether it is a new node kind or a shape of the
declared-input model, and whether provider-side changes the map
cannot see have any decision surface at all, is question 16.

## Environment parity and local substitutes

Local development and testing must not require real external
services — for cost, latency and hermeticity. Draft shape:

- Every environment instance declares, for each managed-service
  dependency its targets carry, a **substitute** for local, dev
  and test environments: an in-memory implementation, a local
  container, an emulator or a stub.
- Parity is checkable offline: a dev/test environment that would
  reach a real external service without an explicit opt-in is a
  loud error, never a slow test or a surprise bill.
- Components depend on the service interface; the environment
  selects the implementation (Keel's substrate selection). The
  substitute table is data, so local environment files and
  container stacks can be generated from it rather than
  hand-maintained.
- Real-cloud dependencies for dev remain possible as an explicit
  opt-in (Spar's dev-with-cloud-deps), never the default.

Whether substitute-first is mandatory, where the substitute table
lives, and which tool checks parity is question 17.
