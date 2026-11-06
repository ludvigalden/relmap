---
description: >-
  Writing declarations for relmap: the map/ tree (workspaces,
  components, parts, identifiers, dependencies), the changelog/ tree
  (dated changes, releases, rewrites), the changelog configuration, the
  $relmap library imports, and the lock files as authored inputs.
binds_to_depth: main...
---

# relmap declarations

relmap reads two declaration families at a repository root:

- `map/` — what the repository contains: workspaces, versionable
  components, the parts they are built from, public identifiers, and
  the dependency edges between them;
- `changelog/` — what changed: dated change records under
  `changes/YYYY/MM/DD/`, dated release records under
  `releases/YYYY/MM/DD/`, history-rewrite corrections under
  `rewrites/YYYY/MM/DD/`, and the configuration in
  `changelog/config.kdl`.

Every document is validated against the schema embedded in the relmap
binary (`relmap vet map`, `relmap vet changelog`), and documents may
import shared vocabulary through the `$relmap` library, inspectable
with `relmap library`. A changelog period may additionally carry a
committed lock archive, regenerated from its sources by the lock
verbs; when a lock stands, it is an authored input alongside the
documents it serves.

A change exists only because it is declared: relmap never infers a
change from the state of the repository's working tree or its history.
