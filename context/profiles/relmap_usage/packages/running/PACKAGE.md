---
description: >-
  Running relmap: how the CLI is invoked, its verbs and flags, the exit
  and error codes, what the run verbs conclude, how tools are
  provisioned, the export targets, the version a build presents, the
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
re-release, which commits no declared change accounts for. The map
also says where relmap looks (its areas) and declares the tools and
actions the repository is checked, fixed, tested and run with: `relmap
check`, `fix`, `test`, `install` and `run` provision those tools and
run those actions as sub-processes, and say what they found. `relmap
deploy` deploys published releases to environments through the
`kind=deploy` actions the map declares: `plan` judges, `probe` asks
what is live and `apply` deploys (`reference/verbs.md`,
"Deployments"). relmap itself tags no release: pipelines tag and
publish, and a publish action the map has, such as `node.npm-publish`,
runs when `relmap run` names it.

Run relmap from the repository root; every verb that reads it also
takes `--root <DIR>`. A usage error prints the command's usage line
and exits 2. The
entry point for checking a repository's declarations is the vet tool
this package declares: `relmap vet map` validates every document under
`map/`, `relmap vet changelog` every document under `changelog/`, each
against the schema embedded in the binary; both read the declarations
and write nothing.

Read on demand:

- running conventions: the root, the index options, the exit strata,
  the diagnostic shape, and how git is read — `reference/invocation.md`
- every verb and subcommand with its flags and output shape, and
  `relmap env`, what a repository offers in one read-only record
  (`relmap-env/1`) — `reference/verbs.md`
- the exit strata and the `RELMAP-*` error-code registry —
  `reference/exit_and_error_codes.md`
- what the run verbs conclude: states, exit codes, tests, findings,
  gates and skips — `reference/run_verdicts.md`
- running suites: batches, what an engine is handed, the
  reconciliation of its cases, case and suite records, the evidence
  tree and the tracked-write guard — `reference/suite_runs.md`
- how tools are provisioned: pins, the local tool lock, `--offline`,
  `--no-install` and `--frozen`, the tool store and its upkeep, a
  task's environment, serving a tool to a program (`--library`,
  `--builtin`, `--prefer-host`), and installing relmap from a release —
  `reference/tools_and_store.md`
- the export targets, their files, scoping and determinism —
  `reference/exports.md`
- the version a build presents: clean, `+unknown`, `+dirty` —
  `reference/presented_version.md`
- the git hooks and the changelog lock lifecycle —
  `reference/hooks_and_locks.md`
- running relmap in GitHub Actions: the caller file, what a repository
  sets up first, triggers and minutes, concurrency, and which relmap a
  run takes — `reference/github_workflows.md`
- a WASI-first Rust repository's map: the `wasm32-wasip1` build, the
  `node:wasi` fixture lane, the real-wasmtime lane, placing kdlith's
  sources and the shared-pin check — `reference/wasi_repositories.md`
