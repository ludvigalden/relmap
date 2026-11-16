# The problem: decision support versus delivery

relmap has two halves. The decision half reads a repository's map and
changelog and answers: what changed, what a change re-releases, what
version every release line is on, in what order things must deliver.
The run half provisions tools and runs the checks, fixers and tests a
repository declares. Both halves stop short of delivery: relmap never
publishes or deploys. Pipelines take relmap's exported decisions and do
the publishing themselves. That boundary is deliberate and stays for
the core binary.

The gap is on the consumer side. Repositories that deliver anything
more complicated than a single package currently hand-roll their
delivery tooling, and that tooling rebuilds — worse and worse each
time — decision logic relmap already owns:

- Version state lives in per-directory gate files. Skerry keeps a
  `release.toml` beside every deployable holding the staging and
  production version numbers as plain records; Stadga has 18 of them
  (its tree carries a hundred-odd more `release.toml` files, but those
  are test fixtures of its release tool, not gates). Each file is a
  tiny database with no history, no dependency awareness and no
  cross-file consistency check beyond what the local tool improvises.
- Dependency graphs are re-derived from workspace manifests. Both
  Skerry and Stadga carry a workspace-graph crate whose job is to
  discover which packages depend on which, so their release tools can
  order deliveries and compute dependents. This is exactly the graph
  relmap's map declarations already carry, inferred from the same
  manifests plus hand-declared edges.
- Ordering and readiness are conflated with deployment. The release
  tools mix decision-side facts (what must ship, in what order) with
  account-facing work (is the platform in a state where shipping is
  safe), and each repository blends the two differently.
- Deploy configuration is generated from ad-hoc topology models. Each
  repository parses its own binding and environment declarations into
  its own model, then generates platform configuration files from it.
  The models drift apart between repositories that run on the same
  platform with the same concepts.

There are two failure modes to design against. One: every delivering
repository keeps rebuilding this layer badly, and the fleet pays the
cost forever. Two: deploy-facing capability creeps into relmap's core,
and the "never publishes or deploys" identity — which is load-bearing
for trust, because a decision tool that can also mutate your platform
account is a different class of artifact — erodes into a build flag or
a documentation note.

The proposal in `20_layer.md` is an attempt to avoid both: one shared,
optional home for delivery work that consumes relmap's decisions
without weakening relmap's boundaries.
