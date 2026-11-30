# The documents: what relmap exports

relmap's whole contribution to delivery, and to any tool built on it,
is two documents. They are how a program uses what relmap knows
without re-deriving it.

**Superseded in part (2026-11-30, `40_decisions.md`, S6):** the two
documents are no longer relmap's whole contribution to delivery. Since
0.4.0 relmap also deploys, with `relmap deploy`.

| Document        | Target                     | Holds                                             | Read by                                                |
| --------------- | -------------------------- | ------------------------------------------------- | ------------------------------------------------------ |
| `graph.json`    | `export --target graph`    | what the map declares about structure             | generators, rule tools, anything that needs the wiring |
| `delivery.json` | `export --target delivery` | desired state: what should be live, and the order | delivery tools; pipelines                              |

Both are written by `relmap export --out DIR`, like the existing
targets. Neither reads git. Neither is committed.

## Why JSON

relmap's rule is already: **KDL is what people write, JSON is what
programs read.** Every existing export is JSON
(`changelog.ndjson`, `changelog.index.json`,
`changelog.metadata.json`) and so is every `--json`. Nothing new
starts here. A program written in Rust, TypeScript or Go reads JSON
without a dependency; a KDL document would put a parser into every
one. Nothing a person declares moves out of KDL.

## The graph document

Everything the map declares about structure, in machine-readable form
for the first time:

- components, with their kinds and identifiers;
- edges, with kind, typed origin and ordering;
- targets, artifacts and deliveries, as declared;
- lines and the channels each uses.

`relmap list edges` stops being the only complete edge list. Both
motivating repositories keep a workspace-graph crate and a
contract generator that needs "is this app bound to that service";
both are lookups here.

The graph document carries what the map declares and nothing else. It
does not carry bindings, resources or routes: those belong to the
tool that manages them (`10_scope.md`).

## The delivery document

Desired state, from declarations relmap already reads: `target`,
`env`, `artifact`, `to`, edges, release records. Illustrative:

```json
{
  "schema": "relmap.delivery/1.0",
  "tree": { "commit": "…", "dirty": false },
  "deliveries": [
    {
      "id": "api-bundle@api-worker/staging",
      "component": "services/api",
      "line": "api",
      "artifact": { "name": "api-bundle", "kind": "worker-bundle" },
      "target": { "name": "api-worker", "kind": "cloudflare-worker" },
      "environment": { "name": "staging", "deployment": "demo-api-staging" },
      "channel": "rc",
      "version": "1.4.0-rc.2",
      "build": "blake3:…",
      "withdrawn": ["1.4.0-rc.1"],
      "after": ["notify-bundle@notify-worker/staging"],
      "before_code": [
        {
          "input": "api-migrations",
          "files": [{ "path": "…", "hash": "blake3:…" }]
        }
      ]
    }
  ],
  "order": [
    "notify-bundle@notify-worker/staging",
    "api-bundle@api-worker/staging"
  ]
}
```

What relmap decides, so no reader has to (`24_desired-state.md`):

- the **version** each delivery should be at;
- the **build** that version is, so a promotion that changed nothing
  is recognised as already live;
- the **order**, total, with each delivery's direct predecessors
  listed so a reader can check it and never has to compute it;
- what must be applied **before the code**, from inputs declared
  `ordering before=code`;
- which versions are **withdrawn**, so a reader can tell a declared
  rollback from drift.

What it does not hold: anything about an account, and anything a
reader would have to trust relmap to have observed. relmap observes
nothing.

## Guarantees

**Ruled.** These are requirements on relmap (`50_changes.md`, item
3).

- **A document names itself.** `"schema":
"relmap.<document>/<major>.<minor>"`. A reader given another name or
  major stops before doing any work.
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
  from stale version files, or from a delivery order with a cycle.
  There is no degraded document.
- **One spelling per thing.** Components by path, everywhere; absent
  members absent, never `null`.

## Other forms of the same facts

A reconciling tool wants desired versions in its own input format: a
Terraform variables file, a Helm values file, an image tag in a
Kustomize overlay. relmap already writes and drift-checks JSON and
TOML files a map owns (`relmap files`).

**Recommended**: relmap does not grow a writer per tool. A repository
that wants such a file has a program write it from the delivery
document, or declares an owned file whose values are a delivery's
version. The second needs one new placeholder family in owned files
and nothing else; it is taken up only when a repository asks
(`90_open-questions.md`, question 2).

## What `decide` keeps

`relmap decide` stays what it is: the answer, from git history and
the remote's tags, to whether a branch should publish. "What should
be live" is a fact about declarations, not about history, so the
delivery document needs no git, no tags and no branch name. `decide`
reads its environments and its order from the function that fills the
document, so the two cannot disagree.
