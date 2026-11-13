---
description: >-
  Running relmap: how the CLI is invoked, its verbs and flags, the exit
  and error codes, the export targets, the version a build presents, the
  git hooks, and the lock lifecycle.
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
The map also says where relmap looks (its areas) and declares the
tools and actions the repository is checked, fixed and tested with;
this version reads and validates those declarations.

Run relmap from the repository root; every verb also takes
`--root <DIR>`. A usage error prints the command's help and exits 2. The
entry point for checking a repository's declarations is the vet tool
this package declares: `relmap vet map` validates every document under
`map/`, `relmap vet changelog` every document under `changelog/`, each
against the schema embedded in the binary; both read the declarations
and write nothing.

Read on demand:

- running conventions: the root, the index options, the exit strata,
  the diagnostic shape, and how git is read — `reference/invocation.md`
- every verb and subcommand with its flags and output shape —
  `reference/verbs.md`
- the exit strata and the `RELMAP-*` error-code registry —
  `reference/exit_and_error_codes.md`
- what the run verbs conclude: states, exit codes, tests, findings,
  gates and skips — `reference/run_verdicts.md`
- the export targets, their files, scoping and determinism —
  `reference/exports.md`
- the version a build presents: clean, `+unknown`, `+dirty` —
  `reference/presented_version.md`
- the git hooks and the changelog lock lifecycle —
  `reference/hooks_and_locks.md`
