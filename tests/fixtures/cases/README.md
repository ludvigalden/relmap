# Fixture cases

The cases `tests/tools/relmap-fixtures` runs, one KDL file per group.
A group is named by its file's stem, and relmap's own suite lists one
case per group (`discover static files "*.kdl" id=stem`). Each case of a
group runs in its own scratch copy of its fixture; the committed tree is
only read. The schema the files are read under is
`pkg/kdl/schemas/cases/root.kdl`: it is internal to this repository's
harness and makes no stability promise.

```kdl
defaults kind=relmap fixture="run/libs/go"

// go.build: go list records: a compile error at its position, and the package importing it at its directory.
case libs-go-build-findings {
    env "STUB_TOOLS" "%tree%/rec/build-findings:%tree%/rec/versions"
    env "STUB_ROOT" "%tree%"
    step "stub" "link" "%case%/bin" "go" "gofmt" "gofumpt" "golangci-lint"
    run "check" "--only" "go.build" "--json"
    exit 1
    records "expect/build-findings.jsonl"
}
```

## Nodes

- `defaults` (optional, first, at most once): setup the file's cases
  share. A value a case gives wins over the default; a list (layers,
  steps, env, …) is the defaults' entries followed by the case's own.
- `case NAME`: a case. It runs one command (`run` with its
  expectations), or holds `check NAME { run …; expectations }` nodes,
  each one command run in the same composed tree: a scenario. A
  scenario's check must leave the tree as it found it; one that changes
  it fails as a setup error, so a command that writes is a case of its
  own. A history case holds neither.
- `table NAME { template { … }; row NAME … }`: one case per row, named
  `TABLE/ROW`. The template is a case whose texts may hold
  `%row.KEY%`, spelled from the row's `only=`, `target=`, `rec=`,
  `verb=`, `layer=`, `flags=`, `args=`, `tools=` and `stub-tools=`; a
  row's `exit=` replaces the template's exit. A command word that is one
  placeholder by itself becomes the value's words, split at spaces, or
  no word when the row leaves it empty, and a `layer "%row.layer%"` the
  row leaves empty is no layer. Any other placeholder the row leaves
  empty, and a row value the template never uses, are refused.

Names are lowercase letters and digits in words joined by `-` or `.`,
unique within their file. Every argument is a string unless said
otherwise.

## Setup

| Node | Meaning |
| --- | --- |
| `kind=relmap\|kdlith\|program\|history` (property) | what runs: the relmap or kdlith binary, a program the case's PATH resolves (the first `run` word; an unresolvable one reads as exit 127), or no command (the fixture's history is materialised and checked) |
| `fixture="DIR"` (property) | a directory under tests/fixtures |
| `overlay "NAME"` | `<fixture>/scenarios/NAME`, copied over the fixture without its `expected/` directory |
| `layer "DIR" [at="AT"]` | repeatable: a directory under tests/fixtures copied over the fixture after the overlay, in the order written, holding only the files a control adds or replaces; with `at=`, copied to the directory AT of the composed tree instead of its root |
| `path-without "PROGRAM"…` | the case runs with the harness's PATH minus every entry that holds one of these programs |
| `remove "FILE"…` | files of the composed tree removed before the case runs |
| `rename "FROM" "TO"` | repeatable: a file of the composed tree moved before the case runs, parents made; how a layer ships a `.gitignore` or a `.git/` file, which this repository cannot hold by that name |
| `symlink "LINK" "TARGET"` | repeatable: a symbolic link made at LINK holding TARGET as written; a fixture is plain files, so a link exists only where a case makes one |
| `config-home "DIR"` | relmap cases outside history: a directory under tests/fixtures copied to the case's config home. Every relmap and program case runs with a scratch HOME and XDG_CONFIG_HOME and no system git config |
| `in-history ["HASH"]` | relmap cases: the composed tree's `fixtures/history.tsv` is materialised as a git repository whose work tree is the composed tree, HEAD at the fixture commit HASH (detached) or at main. Fixture hashes in the changelog and in the words of `run`, `step`, `try` and `env` (but after `refs/fixture/`) become real commits, and real commits in stdout and stderr are mapped back before the expectations are checked |
| `remote-tags "FILE" [unfetched=#true]` | in-history cases: FILE of the composed tree (tab-separated tag, fixture commit, identity, and optionally a message file) is served from a bare repository set as the work tree's origin, each row an annotated tag; the work tree fetches the tags unless `unfetched=#true` |
| `shallow N` | in-history cases: the materialised history becomes a shallow checkout cut at N commits |
| `step "PROGRAM" "ARG"…` | repeatable: a command run in the composed tree before the case's own, with the case's environment; `relmap` is the relmap binary, `stub` the stub tool. One that does not exit 0 fails the case |
| `try "PROGRAM" "ARG"…` | as `step`, whatever the command exits with; steps and tries run in the order written |
| `env "NAME" "VALUE"` | repeatable: a variable set for the steps and the commands |
| `unset "NAME"…` | variables removed for the steps and the commands |
| `cwd "DIR"` | the directory of the composed tree the commands run in |
| `signal "NAME" "FILE"` | the command is sent the signal NAME once FILE exists in the composed tree |
| `settle SECONDS` | the harness waits this long (0 to 30) after the command ends before it checks anything |

## Expectations

| Node | Holds when |
| --- | --- |
| `exit N` | the command exits N |
| `stdout "TEXT"` / `stderr "TEXT"` | the stream contains TEXT |
| `stdout-lacks "TEXT"` / `stderr-lacks "TEXT"` | the stream does not contain TEXT |
| `errors "CODE"…` | the `error[CODE]` lines of stderr name exactly these codes, as a multiset; no codes means no error line |
| `absent "FILE" "NODE"` | FILE of the composed tree opens no NODE node |
| `json "FILE"` | stdout is one JSON document structurally equal to FILE of the composed tree (keys in any order, arrays in order); a `seconds` member is a wall-clock duration, so any number there matches any other |
| `json-fixture "FILE"` | as `json`, FILE read from the committed fixture, so a scenario's `expected/` directory can be named |
| `stdout-bytes "ORACLE"` | stdout equals ORACLE of the committed fixture byte for byte; a `.json` oracle compares as `json` first |
| `json-at "FILE" "POINTER"` | the value POINTER selects in stdout equals the one it selects in FILE |
| `written "FILE" "ORACLE"` | the run wrote FILE, equal to ORACLE of the committed fixture (or of the composed tree, where a layer put it); in history, real commits are mapped back first |
| `records "FILE"` | stdout is JSON lines equal, record by record, to FILE of the committed fixture once what varies from run to run is levelled; `relmap-fixtures --bless` writes FILE instead, once the case's other expectations hold |
| `file-holds "FILE" "TEXT"` / `file-lacks "FILE" "TEXT"` | FILE holds, or does not hold, TEXT after the run; `\n` in TEXT is a line break |
| `no-file "PATH"` | nothing exists at PATH after the run |
| `no-files-below "PATH"` | no file lies at or below PATH after the run |
| `overlap "FILE" N` | the most `start` lines of FILE not yet followed by an `end` line, at any point, is N |
| `alone "FILE" "NAME"` | between FILE's `start NAME` and `end NAME` lines, nothing else that logged there was running: none had started and not ended, and none started |
| `beside "FILE" "NAME" "OTHER"` | OTHER was running at some point between FILE's `start NAME` and `end NAME` lines: what `alone` refuses, caught |

The files `written`, `file-holds`, `file-lacks`, `no-file`,
`no-files-below`, `overlap`, `alone` and `beside` look at lie in the composed tree, or,
written `%case%/PATH`, in the case's own directory. In the words of
`run`, `step`, `try`, `env` and in the stream and file texts, `%tree%`
stands for the composed tree and `%case%` for the case's own directory,
which holds the tree, the case's home and its temporary files, and
`%platform%` for the host's platform as the tool store names it
(`linux-x64-gnu`, `macos-arm64`). In the words of `run`, `step`, `try`
and `env`, `%kdlith%` stands for the kdlith binary `--kdlith` names, so
a relmap case can format with the real formatter (`env "KDLITH_BIN"
"%kdlith%"`); without `--kdlith` it stays unspelled. `%repo%` there
stands for the relmap checkout under test (`--repo`), so a program case
can run a script of the repository's own that lies outside the
fixtures, such as a workflow action's.

A case needs at least one expectation. Expected document counts are the
number of `.kdl` files under the family directory of the composed tree.

## Running

```sh
relmap-fixtures --relmap R --kdlith K --stub S                 # every group
relmap-fixtures … libs-go                                      # one group
relmap-fixtures … libs-go/libs-go-build-findings               # one case
relmap-fixtures … libs-go/parsers/gofmt-findings               # one table row
relmap-fixtures … tern-refs/shallow-refs-check                 # one scenario
relmap-fixtures … tern-refs/shallow-refs-check/shallow-refs-check-json   # one of its checks
relmap-fixtures … libs-go --only 'libs-go-build-*'              # some cases of a group
relmap-fixtures --list --names                                 # every case
```

Beside the cases, `tests/stress/signals.sh` runs many interrupted runs in
parallel and checks that no process outside relmap's own children
received a signal and that no child or scratch root survived; it is run
by hand (`sh tests/stress/signals.sh TARGET/release`), its header says
how.
