# The tools

## Repository programs first

**Directed.** The first delivery tools on relmap are the ones that
exist: Skerry's and Stadga's release tools. Each keeps everything it
does to an account and loses only what relmap decides.

What changes in such a tool:

| Today                                                         | On relmap                                                   |
| ------------------------------------------------------------- | ----------------------------------------------------------- |
| reads a `release.toml` per component for the desired version  | reads the delivery document, through the client library     |
| `increment`, `promote`, `rollback` write gate files           | gone: a release record, a promotion, a withdrawal           |
| builds a workspace graph to find dependents                   | gone: relmap's reach                                        |
| sorts deliveries over service bindings                        | gone: the document's order                                  |
| checks dependency rules over imports and modules              | gone: map `rule` nodes                                      |
| mints a short-lived token for one probe                       | gone when hosted by `relmap run`: a `secret-source` does it |
| readiness checks, command wrappers, delivery legs, generators | unchanged                                                   |

Nothing is designed for this step. It is a deletion and a change of
input.

## When a shared tool earns its place

**Directed**: if a shared tool is built, it is built on top of
relmap, in a repository of its own, as relmap is built on kdlith. It
pins relmap, uses the client library, and is declared in a consumer's
map like any other tool (`../client/20_programs.md`).

**Ruled**: it is built on evidence, after the first repository has
adopted (`../relmap/70_sequence.md`, stage 5), and the evidence is
specific:

- two repositories run the same program against the same platform;
- what they share is larger than what differs;
- the difference fits in configuration, not in forks.

The first of these already holds. Skerry's and Stadga's command
wrappers and generators are near copies, and their delivery legs
differ mainly in that one lists and one runs. After stage 4 it is
known, in lines, how much of each tool is left and how much is the
same.

## What a shared tool would and would not be

It would be the common part of the two release tools for one
platform: the probe for what is live, the delivery legs, the
generators over the repository's topology source, with "list or run"
and "wait for staging" as its configuration.

It would not be:

- **part of relmap**, or named by relmap's libraries;
- **generic over platforms**. A tool for one platform, written by
  people who deploy to it. Earlier revisions designed a
  platform-neutral engine and a protocol; nothing in the fleet needs
  one, and a second platform would get a second tool;
- **a reconciler**. Where Terraform manages a resource, the tool runs
  Terraform;
- **the owner of topology**. It reads the repository's source, as
  each repository's tool does today.

## The topology source is the repository's

Both repositories write bindings as literals in Terraform module
calls and parse them back with their own Rust — about 1,800 lines in
one and 3,200 in the other, reading a language neither parser fully
implements.

**Recommended**, as a change inside those repositories and not in
relmap: keep the topology in a JSON file that Terraform reads with
`jsondecode` and that the generators read directly. The parsers
disappear, Terraform stays the tool that manages the resources, and
relmap infers the edges it needs from the same file with the
extractors it already has for manifests.

## Contract generators and bootstrap tools

Neither is delivery. A contract generator is a function of API
schemas; its one coupling to topology — is this app bound to that
service — is a lookup in the graph document. A bootstrap tool writes
application rows; one of the two never contacts an account. Both stay
repository programs. Whether the two near-identical contract
generators become one shared tool is the same question as above, with
the same test, asked separately.
