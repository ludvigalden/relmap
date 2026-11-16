# The problem: desired state without a converger

relmap has two halves. The decision half reads a repository's map and
changelog and answers what changed, what a change re-releases, what
version each release line is on, and in what order things go out. The
run half provisions tools and runs the actions a repository declares.

The first draft said both halves "stop short of delivery". That is
half true and the difference matters:

- The decision half already describes delivery. A map declares
  targets, the environments of each target and the channel each
  environment takes, artifacts and where each is delivered, and the
  runtime edges that order delivery. `relmap decide` already emits,
  per line and channel, the artifacts to publish, the environments
  they go to and their order.
- The run half already executes remote commands. The built-in
  libraries ship `cloudflare.wrangler-deploy` and
  `terraform.terraform-apply` as named-only actions, with secrets
  minted for the run and revoked after it.

What relmap lacks is the step between: nothing compares what the
declarations say should be live with what is live, and nothing turns
the difference into an ordered, gated set of steps. Call that step
**convergence**. It is the whole of the gap.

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

## The three failure modes

The first two are the first draft's, sharpened. The third is the
owner's, from the review of revision 2.

One: every delivering repository keeps building its own converger,
and each one re-derives state relmap owns. The cost recurs per
repository and the copies drift.

Two: convergence is added in the wrong place. Mixed into the code
that decides, it turns the part of relmap that is trusted because it
only reads into something that can change an account. Put into a
second tool that re-derives decisions, it reproduces failure mode one
with a shared name.

Three: platform behaviour is compiled in. A platform changes its
command line on its own schedule; an integration that answers with a
release is one a single owner cannot keep current, and one a
repository cannot correct for itself. relmap's answer everywhere else
is a declaration a repository can override.

The design in `20_layer.md` avoids all three by giving every kind of state
exactly one owner — relmap owns what is declared, decided and
desired; the platform owns what is observed — by putting convergence
in relmap's run half, in a crate of its own that the deciding crates
never depend on, and by making everything platform-specific data.
