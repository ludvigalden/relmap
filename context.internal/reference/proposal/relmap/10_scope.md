# What relmap is for

**Superseded in part (2026-11-30, `40_decisions.md`, S6).** "The line"
below no longer holds for deployment. Since 0.4.0 `relmap deploy`
compares what is live with what should be, plans, applies and detects
drift, each through the `kind=deploy` action a map declares; the
action's commands are what change the account. relmap still owns no
infrastructure topology, declares no readiness checks of platform
resources, and tags and publishes no release itself.

Of "What this cuts", the `relmap deliver` verb with its engine, phases
and gate, the readiness expectations, bindings and resources as map
nodes, and effect classes with an apply permission stay cut. Two rows
came back in another form: `deploy apply` refuses a stale plan
document, and a deployment is observed and stepped by its action's
forms and its environment's `steps`, not by behaviour a target kind
declares. The sentence quoted under "What relmap still runs" has been
corrected: relmap deploys.

**Directed.** relmap is an aggregator. It makes a repository's own
tools consistent and tells them what the repository knows about
itself. It replaces none of them.

## Four concerns

Everything relmap does answers one of four questions.

| Concern      | The question                                    | Reads                       | Writes                             |
| ------------ | ----------------------------------------------- | --------------------------- | ---------------------------------- |
| **Describe** | what is in this repository, and how is it wired | the map, the tree           | nothing, or the files the map owns |
| **Decide**   | what do the changes mean                        | the changelog, the map, git | nothing, or version files          |
| **Run**      | are the repository's tools satisfied            | the map's run declarations  | whatever the declared tools write  |
| **Export**   | what does another tool need to know             | all of the above            | documents, on request              |

Describe and Decide read and compute. Run starts the tools a map
declares, with their credentials, and knows nothing about what they
do. Export is the hand-off.

## The line

relmap computes; it does not converge. Stated as things relmap does
not do, each with the tool that does:

| relmap does not                                          | Because                                                               |
| -------------------------------------------------------- | --------------------------------------------------------------------- |
| compare what is live with what should be                 | Terraform, Kubernetes and their controllers do; a wrangler script can |
| plan and apply changes to an account                     | Terraform's plan and apply, a rollout, a deploy command               |
| detect drift                                             | the tool that owns the state                                          |
| own infrastructure topology: bindings, resources, routes | Terraform, a platform's configuration file, a Kubernetes manifest     |
| verify that platform resources are ready                 | the tool that manages them, or a program the repository writes        |
| build, tag, publish or deploy                            | a pipeline, a platform's command line                                 |

What no established tool answers, and relmap does: **which version of
which component should be live in which environment, and in what
order.** Every tool in the right-hand column takes that as input.
relmap produces it, as a document (`22_documents.md`), and stops.

## What this cuts from earlier revisions

| Cut                                                           | Why                                                                                                           |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| A `relmap deliver` verb with an engine, phases and a gate     | convergence is another tool's job                                                                             |
| Plan files with a staleness check                             | Terraform's plan and apply, rebuilt                                                                           |
| A vocabulary of readiness expectations                        | an assertion language inside declarations; and most of what it checked is resources Terraform already manages |
| Kinds that declare how they are observed and stepped          | behaviour in declarations                                                                                     |
| Bindings and resources as map nodes, written out to Terraform | relmap taking over Terraform's source of truth                                                                |
| Effect classes and an apply permission as relmap concepts     | relmap applies nothing; they are a delivery tool's (`../delivery/20_hand-off.md`)                             |

## What relmap still runs

The run half runs declared actions, and the built-in libraries
already declare remote ones: `cloudflare.wrangler-deploy`,
`terraform.terraform-apply`. That stays. It is aggregation: relmap
provisions the tool, supplies the credential, runs the command it was
given and records the result. A delivery tool built on relmap is run
the same way (`../client/20_programs.md`).

relmap's documentation says it "never tags, publishes or deploys
anything; pipelines do that". Under this scope that sentence is
accurate with one clarification worth writing down: relmap has no
verb that delivers, and it runs whatever a map declares when that is
named.

## Shared tools are built on top

**Directed.** Where several repositories need the same logic, it
becomes a tool of its own that stands on relmap, as relmap stands on
kdlith: its own repository, relmap pinned as a dependency, declared
in a consumer's map like any other tool. It does not become relmap
code. Parts 2 and 3 are that arrangement.
