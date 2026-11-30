# The hand-off

relmap says what should be live and in what order. An established
tool makes it so. This file is the line between them.

**Superseded in part (2026-11-30, `../relmap/40_decisions.md`, S6).**
Since 0.4.0 `relmap deploy` takes these steps itself for the
deployments a map declares: it asks what is live, even where a
reconciling tool stands below, and runs the apply, each through the
declared action, whose commands call the platform's tool. "relmap
enforces none of these" no longer holds for what it deploys: it keeps
the delivery order, compares builds, treats a probe that cannot answer
as an error, and rolls back on a yank (`--to` also deploys another
published version). Platform readiness, bindings and resources stay
with their tools.

## Who does what

| Step                                             | Whose                                                              |
| ------------------------------------------------ | ------------------------------------------------------------------ |
| Which version of each component, per environment | relmap: the delivery document                                      |
| In what order                                    | relmap: the delivery document                                      |
| What must be applied before the code             | relmap names the files; a tool applies them                        |
| What is live now                                 | the platform, asked by its own tool                                |
| Whether the two differ, and what to do about it  | a reconciling tool where there is one; otherwise the delivery tool |
| Whether platform resources are ready             | the tool that manages them; a repository's own check for the rest  |
| Changing the account                             | the platform's tool, run by the delivery tool                      |
| Bindings, resources, routes, DNS                 | Terraform, or the platform's configuration file                    |
| A record of what was done                        | the delivery tool, and relmap's run record when it hosts one       |

## Two kinds of platform tool

**Ruled.** A delivery tool hands off differently depending on what
stands below it, and in neither case rebuilds it.

- **A reconciling tool** — Terraform, a Kubernetes controller, Helm —
  already compares, plans, applies and detects drift. The delivery
  tool gives it the desired versions in its own input format, in
  relmap's order, and runs it. It does not observe first: a second
  comparison beside the tool's own is a second opinion nobody asked
  for.
- **An imperative tool** — `wrangler deploy`, a registry publish, an
  upload — does what it is told every time. The delivery tool asks
  the platform one question first, "which build is live", and skips
  what is already there. That question is the whole of what earlier
  revisions called observation.

No repository in the fleet uses Kubernetes. The rule covers it
without designing for it.

## What a delivery tool should hold to

relmap enforces none of these: it does not know the tool exists. They
are what the two existing tools get right, and what a new one should
not lose.

- **The document's order is the only order.** The account never
  reorders a delivery.
- **Already live means the same build**, not the same version label
  (`../relmap/24_desired-state.md`). A tool stamps the build on what
  it deploys so that it can ask later.
- **Nothing in git says what is deployed.** The platform is the
  record of what runs. A tool that writes "production is at 1.4.0"
  into a file has rebuilt the gate file.
- **Fail closed.** A probe that cannot answer is a failure, never a
  skip: Skerry's rule, word for word.
- **Rollback is a withdrawal.** A tool does not deliver a version
  the document does not name. Taking a release out of service is a
  reviewed change to its release record.
- **Migrations before code, never unapplied.** The document lists
  what precedes the code; nothing lists what to undo.

## What is the repository's own

Each of these was, at some revision, proposed as part of relmap or of
a shared layer. Each is the repository's, or the tool's it runs.

- **Whether a tool lists commands or runs them.** Skerry's lists;
  Stadga's runs, given a named operator. Both are right for their
  repository. It is a property of each tool and each environment, and
  it is configured where that tool is configured.
- **Whether production waits for staging.** Skerry's tool checks that
  staging ran a version before promoting it, with a standing waiver.
  Under relmap, production's version is a stable release that
  promotes a prerelease; whether the tool also insists the build is
  live in staging first is the tool's rule.
- **Readiness.** Most of what Skerry checks — queues and their
  consumers, DNS records, email routing and sending — are resources
  its own Terraform modules declare. A clean `terraform plan` says
  they match. What remains (migrations applied, certificates and
  other asynchronous platform status) is a check the repository runs.
- **Configuration generation.** Typed environment files, local
  emulation stacks and deploy configuration are generated by the
  repository's programs from the repository's own topology source.

## What crosses from the repository to relmap

Only edges. relmap needs to know which component calls which, to
order delivery and to carry impact. It gets that from `edge`
declarations or from inference over structured files. It does not
need a binding's name, kind or attributes, and does not hold them.
