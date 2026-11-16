# The seam: two documents

The first draft's seam was four subprocess calls and the phrase "the
exports are the API". None of the four carries what delivery needs
(`12_ground-truth.md`). The seam is redefined as two documents relmap
writes, each a pure function of the map and the changelog.

| Document        | Target                     | State    | Consumers                                                           |
| --------------- | -------------------------- | -------- | ------------------------------------------------------------------- |
| `graph.json`    | `export --target graph`    | Declared | generators, the contract generators, anything that needs the wiring |
| `delivery.json` | `export --target delivery` | Desired  | the engine                                                          |

Both are written by `relmap export --out DIR`, like the existing
targets. Neither reads git. Neither is committed.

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

Desired state, complete for the engine. Illustrative:

```json
{
  "schema": "relmap.delivery/1.0",
  "tree": { "commit": "…", "dirty": false },
  "environments": [
    {
      "name": "staging",
      "platform": "cloudflare",
      "channels": ["rc", "stable"],
      "apply": "listed",
      "proven_in": [],
      "attributes": { "prefix": "demo-staging" }
    }
  ],
  "deliveries": [
    {
      "id": "api-bundle@api-worker/staging",
      "component": "services/api",
      "line": "api",
      "artifact": { "name": "api-bundle", "kind": "cloudflare.worker-bundle" },
      "target": {
        "name": "api-worker",
        "kind": "cloudflare.worker",
        "attributes": { "name": "demo-api-staging" }
      },
      "environment": "staging",
      "version": "1.4.0-rc.2",
      "channel": "rc",
      "build": "blake3:…",
      "withdrawn": ["1.4.0-rc.1"],
      "after": ["notify-bundle@notify-worker/staging"],
      "before_code": [
        {
          "input": "api-migrations",
          "files": [{ "path": "…", "hash": "blake3:…" }]
        }
      ],
      "bindings": [
        {
          "name": "DB",
          "kind": "cloudflare.d1",
          "resource": "cloudflare.d1:access"
        },
        {
          "name": "NOTIFY",
          "kind": "cloudflare.service",
          "delivery": "notify-bundle@notify-worker/staging"
        }
      ]
    }
  ],
  "resources": [
    {
      "id": "cloudflare.d1:access",
      "kind": "cloudflare.d1",
      "owner": "services/api"
    }
  ],
  "order": [
    "notify-bundle@notify-worker/staging",
    "api-bundle@api-worker/staging"
  ]
}
```

What relmap decides, so the engine does not:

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
  predecessors so a consumer can verify the order; it never has to
  compute it.
- **What precedes code.** The files of every input declared
  `ordering before=code`, with hashes.
- **What a withdrawal withdraws.** The versions of the line that must
  not be live, so the engine can tell a declared rollback from drift.

What relmap does not decide: anything about the account. The manifest
names resources by reference; which database identifier that is in
which account is an adapter's observation.

## Guarantees

**Ruled.** These are requirements on relmap, tracked in
`72_prerequisites.md`.

- **A document names itself.** `"schema": "relmap.<document>/<major>.<minor>"`.
  A consumer that reads a document of another name or major stops
  before doing any work.
- **Additive within a major.** A minor adds members; a consumer
  ignores members it does not know. Removing, renaming or changing
  the meaning of a member is a new major.
- **One major emitted, two read.** relmap emits one major per
  document. The engine reads the current major and the one before it,
  so a relmap upgrade never forces an engine upgrade on the same day,
  and the reverse.
- **Deterministic.** The same tree and declarations give the same
  bytes: sorted keys, integers only, no clock, no worker count, no
  path, no device-local state. The `tree` block is the one input from
  outside the declarations, present when relmap can read git and
  absent otherwise.
- **Complete.** The engine needs nothing else from the repository. If
  it ever needs a second file from relmap, the seam has leaked and
  the manifest is what changes.
- **Self-consistent or absent.** relmap refuses to write a manifest
  from declarations that fail `vet map` or `vet changelog`, from
  stale version files, or from a delivery graph with a cycle. There
  is no degraded manifest.
- **One spelling per thing.** Components by path, everywhere; absent
  members absent, never `null`.

## What the seam no longer includes

`relmap decide`, `relmap version` and the changelog export are not
part of the layer's seam. `decide` stays what it is: the answer, from
git history and remote tags, to whether a branch should publish. The
engine does not need git, tags or a branch name, because "what should
be live" is a fact about declarations, not about history. The tree
state a build was made from is a matter for the gate that precedes an
apply (`30_authority.md`), which is relmap's to run.

`decide`'s own `environments` and delivery order are computed by the
function that fills the manifest, so the two cannot disagree.
