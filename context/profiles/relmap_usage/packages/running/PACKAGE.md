---
description: >-
  Running relmap: the verbs and their flags, exit and error codes, the
  export targets, the git hooks, the version a build presents, the lock
  lifecycle, and the behaviour when git is absent.
binds_to_depth: main...
---

# relmap usage

relmap reads two declaration families at a repository root: `map/`,
which describes what the repository contains (workspaces, versionable
components, the parts they are built from, public identifiers, and the
dependency edges between them), and `changelog/`, which records what
changed (dated change records, release records, and history-rewrite
corrections). From the declared changes and the map's dependency graph
it answers what a change means: which components rebuild, which
re-release, which commits no declared change accounts for. It never
builds, tags, or publishes anything itself; pipelines do the work.

The entry point for checking a repository's declarations is the vet
tool this package declares: `relmap vet map` validates every document
under `map/`, and `relmap vet changelog` every document under
`changelog/`, each against the schema embedded in the binary. Both
read the declarations and write nothing. Run relmap from the
repository root; a usage error prints the command's help and exits 2.
