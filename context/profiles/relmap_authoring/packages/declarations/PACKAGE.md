---
description: >-
  Writing declarations for relmap: the map/ tree (areas, workspaces,
  components, parts, identifiers, dependencies, and the tools and
  actions a repository runs, and the suites and providers of its test
  layer), the built-in run libraries, the
  changelog/ tree (dated changes, releases, rewrites), the changelog
  configuration, the $relmap library imports, and the lock files as
  authored inputs.
binds_to_depth: main...
---

# relmap declarations

relmap reads two declaration families at a repository root:

- `map/` — what the repository contains: the areas relmap looks in,
  workspaces, versionable components, the parts they are built from,
  public identifiers, the dependency edges between them, and the
  tools and actions that check, fix, test and run it;
- `changelog/` — what changed: dated change records under
  `changelog/changes/YYYY/MM/DD/`, dated release records under
  `changelog/releases/YYYY/MM/DD/`, history-rewrite corrections under
  `changelog/rewrites/YYYY/MM/DD/`, and the configuration in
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

Read on demand:

- the map document set, repository-wide declarations, imports, the
  areas a map looks in, local documents, tags and file classes —
  `reference/map_tree.md`
- tools, parsers and actions: what a repository checks, fixes, tests
  and runs, and how a map switches and configures what its libraries
  declare — `reference/run_declarations.md`
- the built-in run libraries: every action they declare, what it
  selects and whether it is in effect by default —
  `reference/run_libraries.md`
- credentials: the secrets an action receives, the sources a map binds
  each name to, what tasks are kept from seeing, redaction and the
  `credentials-missing` skip — `reference/credentials.md`
- work tests: work-test directories and work references, the resolver
  a map declares, binding by mirrored path, the boundary checks of a
  run, and how a test action places a work test (overlay, template,
  work copy) — `reference/work_tests.md`
- suites, providers and untested paths: the test layer, what a suite
  says about the cases of a test action, the static enumerators, the
  providers a case requires, and what `vet map` refuses of them —
  `reference/test_suites.md`
- what may be committed as a test: the `committed-tests` policy
  (`changed`, `strict`, `allow`), what counts as test code, what a
  change may add, the `tests allow` exceptions and the tracked files
  git ignores — `reference/committed_tests.md`
- what a repository refuses to publish: the `scan` block's patterns
  (authored, from a named set, denied tokens), where a pattern reads
  (`in=`: every line, comments, prose) and the languages lexed, the
  built-in `core.work-ref` set, disabling a pattern, accepting a
  match, markers in comments, the window of history and what
  `map.local/` may say —
  `reference/pattern_scans.md`
- how long a block of comments may grow: the `comments` block, what a
  block is and how it is counted, the built-in kinds and their
  extensions, a map's own kinds and limits, and disabling a kind —
  `reference/comment_limits.md`
- the git files and the commit policy: the generated `.gitignore`
  (tracked set, ignore sets, rescues), the generated `.gitattributes`
  (normalisation, fixture data, class attributes, LFS, the `lfs` rule
  by size), adoption of a
  hand-written one, and the `commits` rules and local author —
  `reference/git_files.md`
- owned files: configuration files and `.editorconfig` relmap writes
  from declarations, their formats, layers, operations, placeholders,
  the `style`, adoption, and the files the libraries declare —
  `reference/owned_files.md`
- workspace and unit overrides, including public identifiers inference
  cannot derive — `reference/workspaces_units.md`
- release lines, version files, channels and tag templates —
  `reference/release_lines.md`
- declared dependency edges, non-code inputs and dependency rules —
  `reference/edges_inputs.md` and `reference/rules_checks.md`
- build artifacts and their delivery targets —
  `reference/artifacts_targets.md`
- deployments: deployment targets and their environments, promotion,
  soak and drift, `kind=deploy` actions, what a deploy task receives,
  the probe contract, and how relmap judges what to deploy —
  `reference/deployments.md`
- writing a profile document: kinds, markers, identity extractors,
  import inference and run libraries — `reference/profile_documents.md`
- change records — `reference/change_records.md`
- release records and per-component notes files —
  `reference/release_records.md`
- rewrite records for squash, rebase and amend corrections —
  `reference/rewrite_records.md`
- the changelog configuration and its layering over the built-in
  defaults — `reference/changelog_config.md`
- `$relmap` imports, source overrides, lock archives and the files
  relmap regenerates — `reference/library_locks_generated.md`
