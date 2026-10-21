---
description: >-
  How to declare a repository for relmap — the map/ and changelog/
  trees, components and parts, dated change, release, and rewrite
  records, and commit coverage. Draft spec: the relmap binary does not
  exist yet.
binds_to_depth: main...
---

# relmap declarations (draft spec)

**Status: draft spec.** relmap is designed but not built. Nothing in
this package describes a working binary: node names, file layouts, and
verbs are the current draft and may change before the first release.
Do not report a relmap run as evidence until the binary exists and the
run actually happened.

relmap reads two declaration trees at a repository root:

- `map/` — what the repository contains: workspaces, versionable
  components, the parts they are built from, public identifiers, and
  the dependency edges between them;
- `changelog/` — what changed: dated change records, release records,
  and history-rewrite corrections.

From declared changes and the map's dependency graph, relmap decides
which components need a rebuild and which need a re-release. It never
builds or publishes anything itself.

Read on demand:

- the map tree: components, parts, identifiers, dependencies — `reference/map_tree.md`
- the changelog tree: changes, releases, rewrites, locks — `reference/changelog_tree.md`
- commit coverage and its exemptions — `reference/commit_coverage.md`

A minimal change record is in `examples/change.kdl`.
