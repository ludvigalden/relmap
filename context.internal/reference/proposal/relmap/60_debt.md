# Debt elsewhere in relmap

None of this blocks the changes of `50_changes.md`. It is specified
here because those changes, and anything built on relmap afterwards,
make each item more expensive to leave: other tools will read
relmap's output for a living, pin its releases, and run under it with
credentials.

Surveyed at `69816fe`. Items marked † rest on search rather than on
reading the code end to end and should be confirmed when picked up.
Each item states the evidence, the change, and the reason it is worth
doing sooner rather than later.

## A first pass already made

A cleanup pass on the branch `claude/relmap-debt-prep` took the parts
of five items that could be done without changing behaviour, checked
against the whole fixture suite (1,941 cases, less the three that
need kdlith):

- **Item 5**: `preserve_order` is now declared in relmap's own
  manifest. Routing every document through one writer remains.
- **Item 7**: the eleven copies of the root-opening code and its
  message are one function. The inconsistent exit classes remain.
- **Item 8**: the binary crate's twelve git builders are one, with
  the C locale and no credential prompt. `changelog-model` and
  `tool-store` still start git themselves.
- **Item 12**: `authority`, `tests` and `run/providers` are renamed
  `versions`, `test_layer` and `run/batching`. `list targets` and the
  type names remain.
- **Item 13**: the three reference statements are corrected. Rules
  are still documented and unimplemented.

The items below are written as surveyed, before that pass.

## Structure

### 1. One loaded session per invocation

**Evidence.** There is no shared loaded state. Each verb calls free
functions in `tools/relmap/src/vet.rs`, and each of those re-opens
the document set, re-canonicalises the root and re-reads sources.
`decide` indexes the changelog at least twice and parses the
changelog configuration two or three times, building a thread pool
per index; `version` indexes twice and runs a full coverage pass to
answer for one component; `export` with a component filter classifies
the map up to three times. The map is parsed and the tree walked on
every verb; only the changelog has a cache.

**Change.** One session value per invocation that loads the map, the
classification, the configuration and the changelog index at most
once, on demand, and is passed to verbs.

**Why first.** The new exports join everything the session holds.
Written against today's loaders they would be a fourth copy of the
loading sequence and the slowest verbs in the tool.

### 2. Domain logic out of the binary crate

**Evidence.** `tools/relmap/src` holds logic no other crate can call:
`files.rs` (2,507 lines: git facts, survey, orphan detection, the
adoption diff), `hook.rs` (1,157), `vet.rs` (1,308: the loader),
`version.rs`, `latest.rs`, `pending.rs`, the remote-tag reading in
`decide.rs`, and under `run/` the committed-tests rule engine
(`committed.rs`, 834), commit gathering, work-test resolution and
suite selection (`suites.rs`, whose `prepare` is about 850 lines†).
The crate's library target exposes only `Cli`, `Exit` and `run`.

**Change.** The binary crate becomes argument parsing, dispatch and
printing. Logic moves to the model crate that owns its subject, or to
a new one where none does (owned files).

**Why first.** `50_changes.md` item 1 is the first instance of this
move, and item 3 is the second. Doing each as a one-off leaves the
pattern in place for the next feature; the path of least resistance
is another two thousand lines beside `files.rs`.

### 3. Dispatch

**Evidence.** `lib.rs` is 1,337 lines: about 800 of argument structs
that repeat `--root` and its help text, a 320-line `match`, a
hand-maintained list of the verbs that read the changelog index with
a hand-copied refusal message beside it, and per-verb validation
that belongs to the verbs.

**Change.** Each verb owns its arguments and its validation; shared
flags are one flattened struct; whether a verb reads the index is a
property of the verb, not of a list.

### 4. The run model is one crate doing six jobs

**Evidence.** `run-model` holds parsing, planning (`plan.rs`, 3,426
lines, with a `plan` function of about 500†), vetting (`vet.rs`,
2,759), work tests, owned files and git-file rendering. Twenty-nine
files across the workspace exceed 800 lines.

**Change.** Split along the six subjects. No behaviour changes.

**Why it is listed.** Item 9 of `50_changes.md` touches planning and
execution; the smaller those are, the smaller the risk of that
change.

## Output

### 5. One JSON writer, and key order that is not an accident

**Evidence.** Three conventions: the export's own encoder (sorted
keys, compact or pretty), and `serde_json::to_string_pretty`
everywhere else, in insertion order. Insertion order holds only
because serde_json's `preserve_order` feature is on, and relmap does
not turn it on: kdlith's workspace does, and the feature reaches
relmap by unification through a git-pinned dependency. A change in
kdlith reorders every `--json` document relmap prints. Separately,
`vet::print_json` and several other sites use `unwrap_or_default()`
on serialisation. A `Value` cannot fail to serialise today, so
nothing is lost yet; the pattern is the hazard, because the day a
typed document replaces a `Value` a failure prints an empty line and
exits 0.

**Change.** Every machine-readable document goes through the
canonical encoder. A serialisation failure is an error.

**Why first.** A second tool is about to parse relmap's output for a
living.

### 6. One convention for machine output

**Evidence.** `--json` means one document for `decide`, one record
per task for the run verbs; `affected` prints JSON with no flag;
every `list` subcommand, `classify`, `versions` and `vet` have no
machine form. `decide` writes absent versions as `null` and absent
tags as nothing; `latest` writes `version: null` but omits `record`.
`decide` names components by dashed key, every other verb by path.

**Change.** A written convention — absent members are absent,
components are paths, every reporting verb has `--json` — applied to
every verb, with schema identities as in `22_documents.md`.

### 7. Exit codes and errors

**Evidence.** No error type crosses the binary: 277 `eprintln!` sites
against 54 coded diagnostics, and 115 functions returning
`Result<_, String>`†. The same condition exits differently by verb:
an unmapped path is a usage error for `reach` and a finding for
`affected`; "cannot open root" is a usage error in eleven copies of
the message while an unreadable map directory is a finding. `decide`
exits 1 both when it printed decisions containing an error and when
it could not run and printed nothing.

**Change.** One error type carrying a diagnostic code and an exit
class. Every failure has a code. `decide` distinguishes "decided,
with errors" from "could not decide".

## Duplication

### 8. One git wrapper

**Evidence.** Fourteen places start git. One wrapper
(`changelog-model/src/resolve.rs`) sets `LC_ALL=C` and
`GIT_TERMINAL_PROMPT=0` and returns typed errors; the other thirteen,
in `files.rs`, `hook.rs`, `run/` and `tool-store`, are ad hoc, with
five return conventions between them, and parse git's text under
whatever locale the user has†. `refs.rs` still documents itself as
"the only relmap command that runs git".

**Change.** One wrapper, in a crate every caller can depend on.

### 9. Repeated primitives

**Evidence.** Five glob matchers (`run-model/glob.rs`,
`map-model/glob.rs` and `wildmatch.rs`, `tool-store/hash.rs`,
`changelog-model/exempt.rs`); five path normalisers with different
rules; four "path as shown" helpers; four version comparisons; seven
directory walks; at least six graph traversals†.

**Change.** One of each, in a small utility crate, starting with
globs and path normalisation because their copies disagree.

**Why it is listed.** The copies already disagree: one path
normaliser rejects `..` and another resolves it lexically†. The new
exports are the next code that would otherwise pick one copy at
random, or add a sixth.

## Correctness

### 10. Determinism leaks in the changelog export

**Evidence.** `exports.md` promises byte-identical output regardless
of path. With one `--component` and no `--state`, the header's
`state.dirty` is read from a device-local file in the user's cache.
`relmap version`, a reading verb, can delete that file. The export
also trusts committed version files without the freshness check
`decide` applies, so it can report stale reach.

**Change.** The export reads nothing outside the tree; `version`
writes nothing unless asked; the export applies the freshness check.

### 11. Silent fallbacks

**Evidence.** An invalid glob in a run declaration compiles to a
pattern that never matches (`run-model/src/glob.rs`); version
identity hashing substitutes `null` for a value that fails to
serialise (`release-model/src/identity.rs`)†; ordering checks skip a
release whose version does not parse.

**Change.** Each is an error with a code.

### 12. Names

**Evidence.** `14_vocabulary.md` lists the words with several
meanings. In code: four unrelated `Index` types, `Component` in two
crates, `Declared` in three, two `PlanError`s, a module `authority`
that implements the verb `versions`, a module `tests` that is not
tests, `run/providers.rs` that is about batching flags, and the verb
`list targets`, which lists what a path selects and not targets.

**Change.** Rename the modules and the one verb. Types follow as the
crates they live in are touched.

### 13. Documentation that disagrees with the code

**Evidence.** Rules are documented and unimplemented (`50_changes.md`,
item 2). `presented_version.md` omits two members the code emits;
`exports.md` says the metadata window is at most five where the code
reads it from configuration.

**Change.** Fix each with the code change that touches it; rules by
implementing them.

## Build and suite

### 14. No pipeline

**Evidence.** No CI configuration exists. The gate runs wherever a
developer runs it.

**Change.** One pipeline that runs `relmap check` and the suite on
every change. For a tool about to change production accounts, "it
passed on my machine" is not a release criterion.

### 15. The suite runs serially through a text protocol

**Evidence.** 1,944 cases declared in one 25,016-line file, run in a
plain loop. The gate reads verdicts by matching `ok|FAILED NAME
(Nms)` lines, although the harness implements relmap's own record
protocol. Cases rely on real sleeps.

**Change.** The suite declares the protocol and reads records; the
harness runs cases in parallel; the manifest splits by group.

**Why first.** Every item of `50_changes.md` adds cases, and a tool
built on relmap will want to run the same harness.

### 16. Run-half hardening

**Evidence.** A secret shorter than six characters is not redacted,
and `HOME` is readable by every task, so a tool's login is too. A
generator without a `check` form runs twice under `fix`. A recipe's
`run` step output is verified against nothing. The fetcher's curl
allows `file` URLs.

**Change.** Redact every known value or refuse the short ones; a
private `HOME` for a task unless its tool declares a login; one
generator run per `fix`.

**Why it matters here.** A delivery tool hosted by `relmap run` makes
relmap the holder of write credentials for production accounts as a
matter of routine, in the same binary that runs every commit hook.

### 17. Platform support is implied, not stated

**Evidence.** `run-exec` and `tool-store` use Unix interfaces
unconditionally; the workspace does not build on Windows†. No
document says so.

**Change.** Say it, in the manifest and the documentation.

### 18. Tools pinned from other repositories

**Evidence.** A tool built from another repository's git revision is
provisioned by a shell one-liner inside a recipe's `run` step
(`map/run.kdl`, the `kdlith` tool); what a `run` step produces is
checked against nothing; moving pins resolve into a lock that is not
committed, so two machines can resolve differently.

**Change.** A recipe step that builds from a git revision or fetches
a release asset with a digest, and a committed tool lock.

**Why it is listed.** A shared tool built on relmap
(`../delivery/30_tools.md`) is provisioned in every repository that
uses it, pinned, exactly as relmap provisions kdlith today.

### 19. Target and artifact kinds are a closed list

**Evidence.** Component kinds are profile data. Target kinds and
artifact kinds are not: the schema fixes `github-release`,
`homebrew-tap`, `npm-registry`, `go-module-proxy`,
`cloudflare-worker` and seven artifact kinds
(`pkg/kdl/schemas/map/artifacts.kdl`), and the generic target object
carries one platform's fields (`route`, `main`) beside a registry's
(`access`, `dist-tag`). A repository that delivers anywhere else
cannot say so.

**Change.** Target and artifact kinds are declared by profiles, each
with the attributes it takes; the built-in kinds move into the
profiles that own them. A kind stays a name and attributes: it
declares no behaviour (`20_declarations.md`).

**Why it is listed.** It blocks nothing for the fleet's present
repositories, all of whose targets are in the list. It blocks the
first repository on another platform.

### 20. A hand-written scan of Terraform text

**Evidence.** The `terraform-bindings` inference is a line scan in
`map-model/src/infer.rs` for `<kind>_…binding { service = "…" }`
blocks. Neither motivating repository writes bindings that way, so it
yields no edge for either. It is the one place relmap's model reads a
platform tool's source language.

**Change.** Delete it. Edges come from `edge` declarations or from
inference over structured files, which the profiles already declare
for manifests. A repository that keeps its topology in Terraform
exposes what relmap needs as JSON that Terraform itself reads, or
declares the edges.

### 21. The stub chooses a reply by two arguments

**Evidence.** The suite's stub replays a recorded reply chosen by a
tool's first one or two arguments; the 504 `argv` files beside the
recordings are read by nothing.

**Change.** The stub chooses by the whole argument vector, with the
`argv` file as the key, and fails a call that matches no recording.

**Why it is listed.** A tool built on relmap and tested with the same
harness scripts commands that differ in their later arguments, and
its most important assertions are negative: this command was never
run.
