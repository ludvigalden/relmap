# E1. Several roots in one invocation — directed

## Today (verified)

Every verb takes one optional `--root DIR`. Without it the run verbs,
`tools` and `files` take the nearest directory at or above the current
one that holds `map/`; the others take the current directory. A root
that cannot be opened is a usage error, exit 2.

devenv loops over the checkouts with a `map/`, runs `relmap install`
and then `relmap tools install` in each as a background job, keeps one
log per repository, and treats exit 3 with `vacuous` in the last three
log lines as success (`bootstrap/cloud.sh`, `job_relmap`,
`relmap_run`).

## Design

### Naming the roots

- `--root DIR` may be repeated.
- `--roots PATTERN` (new) may be repeated. A pattern is an absolute
  path with exactly one `*`, which stands for any run of characters
  within one path segment: `/home/user/*`, `/repos/rel*`. Two `*`
  (`…/Repos/*/*`), a relative pattern, `?`, `[…]` and `**` are usage
  errors; an owner/repository layout is two patterns or one per owner.
- A pattern matches directories, one level, never recursively: those
  holding `map/` for a verb that reads the map, those holding
  `changelog/` for a verb that reads only the changelog (`config`,
  `lock`).
- Every root is canonicalised as a single root is today
  (`paths::canonical_root`), and a root reached twice runs once. So a
  symlinked layout (`/home/<owner>/<repo>` linking to
  `/home/user/<repo>`, as cloud sessions have) names the same roots as
  the directories themselves, and a checkout's caches, keyed by that
  canonical path, are the ones a single-root run uses.
- Roots are ordered by canonical path. Records and text name a root by
  it.
- With more than one root, positional paths are refused (exit 2): they
  are read from the current directory and belong to one repository.
  Other options pass to every root unchanged.
- A pattern that matches nothing is a usage error. An explicit `--root`
  that cannot be opened is one root's failure, not the invocation's.

One root, however it was named, behaves exactly as today: same output,
same exit. Everything below applies from two roots up.

### How the roots run

Each root runs as a child process: the same executable
(`std::env::current_exe`) with the same arguments and a single
`--root`. This is the design, not a shortcut:

- "Each root runs exactly as a single-root invocation would" then holds
  by construction.
- The verbs write to stdout and stderr directly (`println!`,
  `eprintln!` throughout `tools/relmap/src`), `World::open` and the
  store's upkeep read the process's current directory, and a `Store`
  holds one repository and one resolution memo. Running two roots in
  one process would mean threading a writer and a root through all of
  it.
- Concurrency between roots is already safe between processes: the
  store's entry lock is a `flock` (`10_verified.md`, row 3), which is
  how devenv's parallel jobs work today.

The parent captures each child's stdout and stderr whole and writes
them root by root, in root order, so output never interleaves.

### Concurrency

`--max-roots N` (new): at most N roots at once.

- `tools install`, `tools doctor`, `tools list`, `list …`, `vet …`:
  default the available parallelism. These run one process each and
  spend their time waiting on downloads, probes or the entry lock.
- `install`, `check`, `test`, `coverage`: default 1. A run already
  fills `--max-tools` with tool processes, and two runs at once would
  double it. `--max-roots` may be raised; `--max-tools` stays each
  root's own limit.

`--jobs` is not used: it is the changelog index's worker count and
keeps that meaning, passed through to each root.

### Output

Text: before each root's output the parent writes one line to stderr,
`root <DIR>`, then that root's stderr, then its stdout to stdout. After
the last root, one line to stderr:

    roots total=3 clean=2 findings=0 withheld=1 unopened=0

`--json`: every line a child wrote to stdout is a JSON object (one
record per line for the run and tools verbs, one document for the
others); the parent adds `"root": "<DIR>"` to each and writes it as
one line. Last comes one record:

    {"type":"roots","exit":3,"roots":[{"root":"/home/user/ctxmod","exit":0,"state":"complete"},{"root":"/home/user/relmap","exit":3,"state":"vacuous","cause":"no-tasks","counted":0}]}

`state` and `cause` are copied from a run verb's summary record and
absent for other verbs; `counted` is present where it differs from
`exit` (below).

### The exit code

Not the numeric maximum: 2 (usage) is not worse than 3 (withheld), and
an install with nothing to install is not a failure of the
environment.

1. The invocation itself is malformed (a bad pattern, no match,
   positional paths): exit 2, nothing runs.
2. Each root's exit is counted as itself, with two exceptions:
   - a root that could not be opened, or whose map does not read
     (the child's exit 2), counts as 3: the invocation was well
     formed, and that root's result vouches for nothing;
   - for `install` only, a root whose summary is `vacuous` with the
     cause `no-tasks` counts as 0: the map declares no install
     action. A single-root `relmap install` there still exits 3.
3. The exit is 3 if any root counts 3, else 1 if any counts 1, else 0.

One failing root never stops the others.

### Verbs

Stage 1: `install`, `tools install`, `tools doctor`, `tools list`.
Stage 6: `check`, `test`, `vet map`, `vet changelog`, `coverage`,
`refs check`, and `list repositories` when E3 ships. `fix`, `run`,
`hook` and `store` stay single-root: the first two write or run on
request, and the last two have no root to multiply.

## devenv

One call per verb: `relmap install --roots "$ROOT/*" --json`, then
`relmap tools install --roots "$ROOT/*" --json`. It drops
`relmap_repo`, the `vacuous` grep in `relmap_run`, and the per-root
logs, and reads the records for the problems section of its generated
agent instructions.

## Verification

Fixture trees, driven by the fixture suite:

- two repositories pinning the same tool: one store entry, two lock
  files, the second root's record says `"installed": false`;
- one repository with a broken map beside a sound one: the sound one
  installs, the broken one's exit is 2 and counts 3, the exit is 3,
  both are in the `roots` record;
- `install` over a root with install actions and one without: exit 0,
  the second `counted: 0`;
- patterns: relative, two `*`, `rel*`, no match, a symlink to a root
  also matched directly (runs once, named by its canonical path);
- positional paths with two roots: exit 2;
- one root named by a pattern: byte-identical output to `--root`.
