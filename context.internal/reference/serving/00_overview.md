# Serving tools to the programs that need them

Status: **design, revision 2, ruled.** A1 to A8 are built on the
branch of draft PR #56 (`75_built.md` says what, and the details the
building settled); A9 stays deferred. The owner ruled on 2026-11-25
(`90_open-questions.md`): four recommendations as built, and four
exceptions, now built too (content keys for every download-only recipe
of a map, preferring what is installed for a map's ranges, the
per-serve check by metadata, and A8 now). It is independent of `../proposal/` and builds on what
`../environments/` built (E2's `tools path`, E6's records).

## The problem

Some programs need other programs, or files, that they do not build:
webprobe launches browsers (lightpanda and Chrome for Testing), an
agent profile launches lightpanda, a release tool needs a pinned
relmap. Each such program today downloads, checks and keeps what it
needs in a root of its own, with its own trust store, garbage
collection and offline story, and nothing records per repository which
build was used.

relmap already does all of that for the tools a map declares: a
per-user content-addressed store, recipes, version ranges, digests and
signatures, a local lock, `--offline` and `--frozen`, `store gc`. What
it cannot do is serve those things to a program that asks for them.
The stopgap, #54 (merged as an interim), shows where the gap is. It declares
webprobe's two browsers in a built-in library
(`$relmap/profiles/webprobe/tools.kdl`) and hands their store paths to
webprobe through an action's `env`. That works, and has four faults
this design removes:

1. **The pins live in two places**: relmap's library and webprobe's
   own `browsers.manifest.json`. A webprobe release that moves a
   browser needs a relmap release too, and drift between them is found
   only at run time.
2. **Only exact versions.** Each recipe is written for one version
   (`when="version = 1.0.4"`); another pin has no recipe.
3. **The consumer is wired by per-action `env`.** Only a task that
   relmap starts, with `WEBPROBE_LIGHT_BINARY` and
   `WEBPROBE_BROWSER_PATH` set from `{tool.NAME}`, sees the store's
   copies. `webprobe doctor` from a shell, a readiness probe and every
   other entry point sees webprobe's own root instead.
4. **The declarations must live inside relmap,** because a map imports
   `$relmap/…` or a path inside its own repository, and nothing else
   (`10_verified.md`).

## Goals

- The program that needs something states what it needs, from its own
  release, once: a name, the versions it accepts, and the digests it
  trusts. relmap holds no copy of it.
- Any entry point of that program, inside a relmap run or not, asks
  relmap for an absolute path and gets one, or a refusal it can act on.
- A version range is resolved by preferring a version already in the
  store that satisfies it, else the newest that does. Inside a
  repository the choice is locked, so it stays reproducible there.
- Every served file is checked, always: the download against a digest
  that is pinned, published by its upstream or signed, never one
  trusted on first use; the served path against what was installed.
- One copy per version in the per-user store, whichever program or
  repository asked for it.
- No parallel mechanism: what is served is a tool of the store,
  declared in the existing grammar, recorded in the existing lock,
  collected by the existing `store gc`.

## Non-goals

- **Taking a program's dependency from the host.** A host copy cannot
  be checked against the digest of a download (`40_integrity.md`). A
  caller may still ask for it knowingly, with `--prefer-host` (A11,
  `75_built.md`).
- **Packages a repository's package manager installs** (a Spectral
  that pnpm resolves from the workspace's lockfile, run through
  `pnpm exec`). Their version and integrity belong to that lockfile and
  that package manager's store; serving them would make a second copy
  of both. That needs a provider that finds what the workspace
  installed, which is another change (`60_fit.md`).
- **Solving versions across programs.** Each request gets its own
  path; two programs needing disjoint ranges get two entries, side by
  side (`30_resolving.md`).
- **Running a consumer's build steps.** What is served is fetched and
  unpacked, never built by commands a consumer supplies.

## Marks

As in the other design trees:

- **directed** — the owner's direction, taken as given.
- **ruled** — the owner's ruling (`90_open-questions.md`).
- **recommended** — a position awaiting the owner's ruling.
- **deferred** — no consumer needs it yet; the trigger is stated.
- **verified** — read in the code or observed by running the branch's
  relmap (`10_verified.md` says how).
- **unverified** — could not be checked from here; the reason is
  stated.

## The changes

| Change | What                                                                        | Mark     | File              |
| ------ | --------------------------------------------------------------------------- | -------- | ----------------- |
| A1     | a carried library: a run library a program passes to relmap                 | ruled    | `20_declaring.md` |
| A2     | `accept`, `versions recipes` and `bytes` in a tool declaration              | ruled    | `20_declaring.md` |
| A3     | resolving a request, and a map's range: locked, then installed, then listed | ruled    | `30_resolving.md` |
| A4     | no trust on first use, a mark of every file, a check at every serve         | ruled    | `40_integrity.md` |
| A5     | entries of download-only recipes keyed by what they hold                    | ruled    | `30_resolving.md` |
| A6     | `tools path` serves `NS.TOOL@RANGE` from a carried library, with records    | ruled    | `50_serving.md`   |
| A7     | a task given `{relmap}` is given the run's store too                        | ruled    | `50_serving.md`   |
| A8     | `carries-library`: a map reaches a tool's carried library                   | ruled    | `20_declaring.md` |
| A9     | `file` beside `bin`: a served path that is no executable                    | deferred | `20_declaring.md` |
| A10    | `tools path --builtin`: relmap's own libraries, by their recipes alone      | directed | `75_built.md`     |
| A11    | `--prefer-host`: the host's executable when its version is in range         | directed | `75_built.md`     |

`60_fit.md` says, change by change, what is reused and what is new.
`70_migration.md` is what happens to #54, what webprobe adds and what
Stadga changes. `75_built.md` is what was built of it. `80_alternatives.md` holds the designs not taken, and
`90_open-questions.md` what the owner rules on.

## Reading order

`20_declaring.md`, `30_resolving.md` and `50_serving.md` carry the
design; `40_integrity.md` is the reason it can be trusted.
