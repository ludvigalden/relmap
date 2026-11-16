# The proposal: an optional consumer binary

## Shape

The deliver layer is a **second binary in relmap's workspace**,
alongside the relmap CLI: a pure model crate (`pkg/rs/deliver-model`)
plus a command line (`tools/deliver`), mirroring the layout of
`tools/relmap` over the `pkg/rs/` model crates. It inherits the
workspace's conventions: exact-pinned dependencies, the shared lint
configuration, the no-unit-tests verification policy.

It is a relmap consumer, not a relmap extension. It invokes
`relmap export ndjson`, `relmap export index`, `relmap version --json`
and `relmap decide --branch <ref> --json` as subprocesses and parses
their output — the same stable data contract any outside pipeline
gets. It links no relmap crate, and no relmap crate links it. The
exports are the API. The spawn-and-parse mechanic itself — a separate
consumer binary speaking the export contract, rather than a linked
library or a shared daemon — is likewise provisional and may be
revisited by the design pass, not only its repository placement
(question 3 in `90_open-questions.md`).

## The structural guard

The boundary between decision and delivery is enforced structurally,
not by convention. A gate in the fixture/work-test tier fails if:

- any crate under `pkg/rs/` outside the deliver crates grows a
  dependency edge to them, or
- the deliver crates grow a dependency edge to any relmap model or
  reader crate, or
- the `relmap` binary references the deliver crates at all.

The gate must be demonstrated red under a planted mutant before it is
believed green. As long as this guard holds, the statement "relmap
never publishes or deploys" is a fact about the artifact graph, not a
promise about behaviour.

## What the layer owns

Delivery legs that today live as per-repository tools:

- **Readiness**: fail-closed checks of platform account state before
  any traffic shifts, per binding kind.
- **Planning**: turning "these lines have new versions, deliver them in
  this order" into an account-facing step list.
- **Artifacts**: building and tagging versioned deployables.
- **Delivery**: executing or listing (see `30_authority.md`) the
  platform commands that move a version onto a channel.
- **Status**: declared-versus-running comparison per deployable.
- **Credentials**: narrow, read-only or short-lived token minting and
  revocation for delivery operations.
- **Platform CLI wrappers**: typed, read-mostly wrappers over the
  platform's command line.
- **Configuration generation**: deploy configuration files (typed
  environment objects, platform worker configuration, local emulation
  stacks) generated from declarations.
- **Contract generation**: API schema to client/server code.
- **Bootstrap**: one-shot platform provisioning (organization setup,
  first operator records).

Repository-specific generators do not move into the layer's core. A
consumer declares them in its own map as `generate` actions, and
relmap's run half provisions and runs the layer exactly like any other
declared tool.

## What the layer is not

It is not part of relmap, not installed by relmap, not mentioned by
any relmap core verb. A repository that delivers nothing — a library,
a data corpus, a documentation site rendered elsewhere — never
installs or invokes it. In relmap's own map the layer is a separate
component on its own release line, versioned independently, so its
existence is itself an instance of the declaration model it serves.
