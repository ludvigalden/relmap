# The problem

Repositories that deliver more than one package keep, in tooling of
their own, two things relmap already holds: which version of each
component should be live, and the graph that orders and connects
them. That is the whole problem this part addresses.

It is narrower than the first draft's. That draft saw a missing
"delivery layer" and proposed to build one. But the step from desired
to live — compare, plan, apply — is not missing: Terraform does it
for infrastructure, a platform's command line does it for code, and
each repository has a tool that drives both. What is missing is one
home for the facts those tools start from.

## What the consumers built instead

Repositories that deliver more than a single package hand-rolled the
missing step, and with it rebuilt decision logic relmap already owns:

- **Version state in gate files.** Skerry keeps a `release.toml`
  beside every deployable (14 files, 28 channel tables) and Stadga
  keeps 18. Each is a small database with no history and no
  dependency awareness, edited by `increment`, `promote` and
  `rollback` subcommands.
- **Dependency graphs re-derived.** Both repositories carry a
  workspace-graph crate over the pnpm manifests, and a second graph
  over service bindings for delivery order. Both graphs are things a
  map declares.
- **Topology parsed from Terraform literals.** Each repository parses
  its own module calls into its own model and generates platform
  configuration from it. The two models drift although the platform
  and the concepts are the same.
- **Dependency rules written as code.** Both carry rule checks over
  imports and modules — what a map's `rule` nodes are for.
- **Observation never built.** Neither tool reads the deployed
  version from the platform. `status` compares the gate files with a
  layout file an operator supplies; Skerry's live mode is "not
  available yet". The comparison the tools exist to make has only
  ever been made against hand-fed input.

A third repository shows the same gap from the other side. MBK is
mapped by relmap and deploys three Workers through hand-written
scripts that take nothing from relmap: the deployed revision is a git
hash, the account identifier is a constant in a script, and the
release line sits at `0.0.0` while the service runs.

## Three ways to get this wrong

Each was proposed, in some revision of this proposal.

One: **leave it.** Every delivering repository keeps its own version
state and its own graph. The cost recurs per repository and the
copies drift.

Two: **build the converger.** A shared tool, or relmap itself, that
observes accounts, plans and applies. It rebuilds what Terraform and
the platform's command line do, has to be kept current with every
platform it knows, and makes a tool trusted for only reading into one
that changes accounts.

Three: **put the logic in declarations.** Steps, checks and
conditions written as data so they can be overridden. A declaration
language that carries behaviour is a programming language without a
debugger (`../relmap/20_declarations.md`).

The proposal does none of the three. relmap states what should be
live, as a document. The repository's tool reads it and goes on doing
what it does. A shared tool is built later, on top, if two
repositories turn out to be running the same one (`30_tools.md`).

**Superseded in part (2026-11-30):** since 0.4.0 relmap itself probes,
plans and applies, through declared actions (`00_overview.md`).
