# The documents: what programs read

Revision 2 made two exported documents the seam between two
binaries. With delivery inside relmap there is no such seam: the
engine reads the same model in memory. The documents remain, for a
different reader. They are how a **repository program** — a custom
check, a generator, a pipeline step — uses what relmap knows without
re-deriving it.

That is the "client library" the owner asked for, and it needs
something stable to be a client of. Today's consumers have nothing:
four repositories carry a copied `build.rs` that locates relmap,
shells out twice, validates one token and wires up rebuild triggers
by hand (`12_ground-truth.md`).

| Document        | Target                     | State    | Read by                                                         |
| --------------- | -------------------------- | -------- | --------------------------------------------------------------- |
| `graph.json`    | `export --target graph`    | Declared | generators, contract generators, anything that needs the wiring |
| `delivery.json` | `export --target delivery` | Desired  | custom checks and steps; pipelines that deliver without relmap  |

Both are written by `relmap export --out DIR`, like the existing
targets. Neither reads git. Neither is committed. `delivery.json` is
a serialisation of the model `relmap deliver` plans from, so the
document and the verb cannot disagree.

## Why JSON

relmap's rule is already: **KDL is what people write, JSON is what
programs read.** Every existing export is JSON (`changelog.ndjson`,
`changelog.index.json`, `changelog.metadata.json`) and so is every
`--json`. Nothing new starts here. A repository program is written in
Rust, TypeScript or Go, all of which read JSON without a dependency;
a KDL document would put a parser into every one of them. Nothing a
person declares moves out of KDL.

## The graph document

Everything the map declares about structure, in one place, for the
first time in machine-readable form:

- components, with their kinds and identifiers;
- edges, with kind, typed origin and ordering;
- bindings, with name, kind, the component or resource bound, and
  attributes;
- resources, with kind, reference, owning component where one owns
  it, and attributes;
- targets, artifacts and deliveries;
- environments, with the channels each follows.

The contract generators' one need from the topology — is this app
bound to that service — is a lookup here. `relmap list edges` stops
being the only complete edge list.

## The delivery document

Desired state. Illustrative:

```json
{
  "schema": "relmap.delivery/1.0",
  "tree": { "commit": "…", "dirty": false },
  "environments": [
    {
      "name": "staging",
      "platform": "nimbus",
      "channels": ["rc", "stable"],
      "apply": "listed",
      "proven_in": [],
      "attributes": { "prefix": "demo-staging" }
    }
  ],
  "deliveries": [
    {
      "id": "api-bundle@api/staging",
      "component": "services/api",
      "line": "api",
      "artifact": { "name": "api-bundle", "kind": "nimbus.bundle" },
      "target": {
        "name": "api",
        "kind": "nimbus.service",
        "attributes": { "name": "demo-api-staging" }
      },
      "environment": "staging",
      "version": "1.4.0-rc.2",
      "channel": "rc",
      "build": "blake3:…",
      "withdrawn": ["1.4.0-rc.1"],
      "after": ["notify-bundle@notify/staging"],
      "before_code": [
        {
          "input": "api-migrations",
          "files": [{ "path": "…", "hash": "blake3:…" }]
        }
      ],
      "bindings": [
        {
          "name": "DB",
          "kind": "nimbus.database",
          "resource": "nimbus.database:access"
        },
        {
          "name": "NOTIFY",
          "kind": "nimbus.service-call",
          "delivery": "notify-bundle@notify/staging"
        }
      ]
    }
  ],
  "resources": [
    {
      "id": "nimbus.database:access",
      "kind": "nimbus.database",
      "owner": "services/api"
    }
  ],
  "order": ["notify-bundle@notify/staging", "api-bundle@api/staging"]
}
```

What relmap decides, so no reader has to:

- **The version of each delivery.** An environment follows one or
  more channels. A delivery's version is the highest-precedence
  release of its line among those channels that is not withdrawn. An
  environment following `rc` and `stable` therefore never falls
  behind production after a hotfix cut straight on `stable`.
- **The build of each delivery.** The identity relmap already derives
  per component and version, carried across a promotion that adds no
  change (`reuse_from`). Equality of builds, not of version labels, is
  what "already live" means: a stable release that promotes
  `1.4.0-rc.2` unchanged has the same build, so an environment
  already running it needs no step.
- **The order.** One total order over deliveries: callee first over
  runtime edges that order delivery, source artifact before derived
  artifact, ties by identifier. `after` lists each delivery's direct
  predecessors so a reader can verify the order; it never has to
  compute it.
- **What precedes code.** The files of every input declared
  `ordering before=code`, with hashes.
- **What a withdrawal withdraws.** The versions of the line that must
  not be live, so a declared rollback can be told from drift.

What relmap does not decide: anything about the account. The document
names resources by reference; which database identifier that is in
which account is an observation.

When relmap hands this document to a repository program during a
delivery (`26_kinds.md`), it is narrowed to the deliveries in scope
and each carries its observation.

## Guarantees

**Ruled.** These are requirements on relmap, tracked in
`72_prerequisites.md`.

- **A document names itself.** `"schema":
"relmap.<document>/<major>.<minor>"`. A reader given a document of
  another name or major stops before doing any work.
- **Additive within a major.** A minor adds members; a reader ignores
  members it does not know. Removing, renaming or changing the
  meaning of a member is a new major, and a breaking release of
  relmap.
- **Deterministic.** The same tree and declarations give the same
  bytes: sorted keys, integers only, no clock, no worker count, no
  path, no device-local state. The `tree` block is the one input from
  outside the declarations, present when relmap can read git and
  absent otherwise.
- **Self-consistent or absent.** relmap refuses to write a delivery
  document from declarations that fail `vet map` or `vet changelog`,
  from stale version files, or from a delivery graph with a cycle.
  There is no degraded document.
- **One spelling per thing.** Components by path, everywhere; absent
  members absent, never `null`.

## The client library

**Ruled** in shape; which languages is `90_open-questions.md`,
question 3.

- A small Rust crate in relmap's workspace with typed readers for
  the exported documents, the schema check, and the one thing every
  current consumer hand-rolls: locating relmap, exporting, and
  declaring what a build must be re-run for. It replaces the four
  copied build scripts on the day it exists.
- A JSON Schema per document, exported by relmap, so a repository
  program in another language generates its types instead of
  guessing them.
- The library reads documents. It does not link relmap's model
  crates: those are internal and move freely, and the documents are
  the promise.

## What stays out of the documents

`relmap decide` stays what it is: the answer, from git history and
remote tags, to whether a branch should publish. "What should be
live" is a fact about declarations, not about history, so neither
document needs git, tags or a branch name. `decide`'s own
`environments` and delivery order are computed by the function that
fills the delivery document, so the two cannot disagree.
