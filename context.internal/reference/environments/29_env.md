# What a consumer reads of a repository, without linking relmap — directed, built

## Why

A program that works in a developer environment on someone's behalf
(ctxmod is the first: it renders an agent's context from the
repositories it works in) wants to say what each repository offers:
the verbs that do something there, the actions to ask for by name and
the secrets they need, the tools and whether they can be had, the
repositories it needs. Before this change that took four calls (`list
actions`, `tools doctor --json`, `list repositories`, a `plan` per
verb), two of them text only, and nothing said which repository a root
is a checkout of, so two work trees of one repository looked like two
repositories. Such a consumer reads relmap through its JSON and does
not link it, so each answer has to be a record with a schema.

A consumer that resolves credentials for its own commands also wanted
the credential helpers a machine already has (`pass show …`, a
script) without declaring a `secret-source` for each.

## `relmap env` — built

One read-only call per set of roots, `relmap-env/1`: a header, then one
record per root with the repository's identity (the git common
directory and the origin URL, read from git's files and printed
without the user name or token a URL may carry), the map's
fingerprint and the lock's digest, each verb's plan size, the entry
actions with their labels, options, network and secret names, the
labels, the tools in use counted by state with the `relmap-tools/1`
record of each that is not fine, and the repositories the map needs.
The reference is "Environment" in the usage profile's `verbs.md`.

Decisions:

- **Nothing runs by default.** No task, no secret source, no version
  probe, no git process and no network; the lock is only read. A tool
  is `recorded` when the lock holds it and `unrecorded` otherwise.
  `--resolve` resolves as `tools doctor` does, which probes, the tools
  of carried libraries included; without it no carried program runs,
  so those tools are not counted. Measured
  on this machine: relmap's own repository in 0.37 s, a map of 40
  libraries in 2.2 s (one `check` plan is most of it, as it is for
  `tools list` there), fourteen roots in 6.5 s; `--resolve` over the
  fourteen took 23 s.
- **The roots are read in one process**, side by side at the
  available parallelism, and the four plans of a root side by side, not
  through the parent of `20_roots.md`: no child would add anything, and
  a child per root doubled the time.
- **An entry action** is one the map declares itself or `enables` by
  name, in effect, and either behind a label or run by no verb of its
  own accord. A library's labelled actions add to `labels` but are not
  entries: the map did not ask for them by name.
- **A suite's action counts as planned by `test`**: reading the map
  alone selects no case, so the plan skips it as having no targets,
  while a whole-repository `test` selects every case.
- **The map's fingerprint** is BLAKE3 over each document's path from
  the root, a NUL, its length and its bytes, in path order: a renamed
  document changes it, and two concatenations cannot collide.
- **A root whose map does not read** still gets a record, `state:
"map-invalid"`, with what is known without the map, and the call
  exits 3. A named root that is missing or holds no `map/` is a
  malformed request and exits 2: there is nothing to describe.

## `repository` in the tools records — built

`relmap-tools/1` records and their header gain `repository`, the git
common directory of the root's checkout, beside `root`. Added as the
contract allows (`28_contract.md`): a reader that predates it ignores
it. A served request outside any root has `null`.

## `from helper` — built

`secret NAME { from helper "PROGRAM" "ARG"… }` runs the command and
takes its standard output, trimmed, as the value. It is a binding's
source, in the written order with the others, and runs as a
`secret-source` with no tool would: the same environment, timeout,
redaction and once-per-run cache. A non-zero exit, a timeout, a program
not on `PATH` or empty output yields nothing, and the next source is
tried. The reference is "Sources" in the authoring profile's
`credentials.md`.

- **Spelled as a source name**, so it reads as the alternative to
  `from env` and `from NS.SOURCE` that it is. A repository may not name
  a `secret-source` `helper`, as it may not name one `env`.
- **The schema** gives `from` a list of the remaining positional
  arguments, which only `helper` may use; any other source given more
  than one value is `RELMAP-RUN031`.
- **Trimmed at both ends**, unlike `format value`, which drops one
  line break: a helper is any program, and white space around a
  credential is never part of it.

## Not exercised

- `--resolve` on macOS.
- A helper that needs the network under `--offline`: it is run, since
  relmap cannot know.
