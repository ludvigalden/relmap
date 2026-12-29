# Tools and the store

The run verbs provision the tools they use on demand: nothing is
installed ahead of a run, and `relmap install` installs a project's
dependencies, not its tools. `relmap tools install` provisions ahead
of time, for CI images and offline work: with no tool named, the tools
in use. Those are the tools the tasks of a whole-repository `check`,
`fix`, `test` and `install` would use, and the tools the map declares
`outside-runs #true` (needed by what builds or checks the repository
without relmap), each with the tools it needs. A tool that only a `run`
action names, or only actions that select nothing in this tree or lack
the configuration they require, and that is not declared
`outside-runs`, is installed when it is named or first used; `tools
list` says `used no` for it, and `tools doctor` leaves it out unless
it is named. `tools path`, `tools exec` and `tools shims` use the
resolved tools outside a run (below). A tool is declared in the
map or a library (`reference/run_declarations.md` in the authoring
profile); this page is what relmap does with the declaration.

## How a tool is had

The tool's `provide` nodes are tried in the order written:

- `provide host` takes the executable on the caller's PATH when its
  probed version satisfies the pin; it never installs;
- `provide env "VAR"` takes the executable the variable names; an
  unset variable passes to the next provider, and one set to something
  that is no executable or misses the pin ends the search;
- `provide recipe` takes an entry of the tool store, built on demand
  from the recipe's steps;
- `provide build NS.ACTION capture="KEY"` runs that build action of the
  map in the checkout, as `relmap run NS.ACTION` would, every time the
  tool is resolved, and takes the executable it captured under `KEY`;
  its provenance is `build:NS.ACTION`, the lock records nothing of it,
  and a build that fails is `tool-build-failed` (`RELMAP-TOOL020`),
  the build's report on stderr, with no earlier build in its place.

The first pin source that yields a value is the pin; a map's
`configure NS.T { pin … }` replaces the tool's own sources. A pin
source the map writes must yield one: where none does, and the map
writes no `default-version` of its own, the tool is
`tool-pin-unresolved` (`RELMAP-TOOL018`), each file named with where
it was looked for and why it yielded nothing, and `tools list` says
`pin - from -` for it; a library's default version never stands in
for the repository's pin. A version
satisfies a pin it equals, or extends by a dot component (`1.94`
holds `1.94.1`). A pin that is no version (`latest`, `stable`, an
alias, a range) is resolved once and the result recorded; a host
executable satisfies it only when its version is the recorded one,
except under `latest`, which a host at or above the recorded version
satisfies (SemVer precedence, build metadata ignored); the lock then
records the host's version and path. A
moving pin resolves against the versions the tool lists, and once its
re-check interval has passed (`RELMAP_TOOLS_RECHECK`: `1h` by default,
`30m`, `1d`, `0` for every call, `off` for never) it is listed again
and moves to a newer version that is out; the last listing is kept in
the store, so a call inside the interval needs no network. Offline and
`--frozen`, it stays where the lock records it. Where the lock records
nothing and `latest` cannot be looked up (offline, or the listing
fails), something else stands for the newest version, first the newest
the store holds, or the tool's default version where a run online finds
the store's older. What an older relmap installed counts only where the
tool's recipe is still the same: after an upgrade that changes it, a
host without the tool needs one run online (as for kdlith from relmap
0.40.0 to 0.40.1). A host at or above the stand-in goes before it as ever, and
before the default version so does any host the tool's `accept` allows.
The same stands in where the newest version is out and its download
fails, and there the version the lock records comes first. The run says
so: `note: core.kdlith: the pin latest was not looked up (offline):
using 0.14.0 from the store, which may not be the newest`; a shim says
it when it resolves the tool, not at each start. What stood in is not
recorded in the lock, and the lookup is made again after five minutes
(or the re-check interval, where that is shorter). A question to git or
to a release's address is given up after 15 seconds. `relmap tools
install --refresh` passes over nothing: online, a lookup that fails
fails it. A range the
lock does not record resolves to the newest version in it the store
holds a complete entry of, so repositories that allow the same range
share one copy, and only when the store holds none to the newest
listed (the note says `resolved to V, the newest the store holds in
it`); this needs no network. `relmap tools install --refresh` resolves
such pins again against the listing, and `--frozen` holds what the
lock records. A pin that is one version resolves to that version, as
always.

A tool that cannot be had makes every task that needs it a prominent
skip (`tool-missing`, `tool-unusable` or `tool-pin-mismatch`, with the
`RELMAP-TOOL*` code of the failure), which withholds the verdict;
`relmap tools doctor` says, tool by tool, whether it can be had and
why not, installing nothing (the named tools, or every tool in use): a
tool a recipe would install is
`installable`, which is no failure (a run installs it first), and only
a tool no provider has, or not at its pin, withholds its exit.

    $ relmap tools list
    tool demo.cc pin - from - version - provenance - used no outside-runs yes
    tool demo.stub pin - from - version 1.2.3 provenance host:/usr/local/bin/stub used yes
    $ relmap tools doctor demo.stub
    store /home/me/.cache/relmap/store/v1
    platform linux-x64-gnu
    tool demo.stub ok version 1.2.3 provenance host:/usr/local/bin/stub

### Hints

A tool may declare hints: commands a person or a provisioner runs to
make the host provide it (`hint "COMMAND" [when=COND]`,
`reference/run_declarations.md` of the authoring profile). relmap shows
them and never runs one. The hints in effect are those whose `when`
holds on this host and those that have none, in the order written; they
are alternatives. They are shown only for a tool that did not resolve
from the host:

- `relmap tools doctor` and `relmap tools install` print one
  `hint: NS.TOOL: COMMAND` line on stderr per hint, after the tool's
  line. That includes a tool a recipe installed, or would install, once
  the host's copy was refused: the `note:` line says why the host was
  refused, and the hint what would make it acceptable, after which the
  store's entry is no longer used and `relmap store gc` collects it;
- a run's `tool-missing`, `tool-pin-mismatch` or `tool-unusable` skip
  ends its evidence with `; hint: NS.TOOL: COMMAND` per hint, in the
  table, the error line and the task record's `detail`.

```
$ relmap tools doctor
tool rust.cargo ok version 1.94.1 provenance store:784c9bc9c7afa7b999ee2df862d7abe3
note: rust.cargo: pin 1.94.1 from rust-toolchain.toml
note: rust.cargo: not host: rustfmt does not run: exit 1: …
hint: rust.cargo: rustup toolchain install 1.94.1 --profile minimal --component rustfmt --component clippy
```

`{version}` in a hint is the tool's pin: the version as pinned, or, for
a pin that is no version (`stable`, a range), the version the local
lock recorded for it. A hint that names `{version}` is left out while
neither says one.

## Records (`--json`)

`tools list`, `tools install`, `tools doctor` and `tools path` write
one stream under `--json`, schema `relmap-tools/1`. The lines stderr
prints (`note: NS.TOOL: …`, a failure's diagnostic and the `  | …`
lines of an installer's output) are printed as without `--json`: the
records repeat them, they do not replace them.

The first line is a header:

    {"type":"header","schema":"relmap-tools/1","query":"tools doctor","root":"/home/me/demo","repository":"/home/me/demo/.git","platform":"linux-x64-gnu","store":"/home/me/.cache/relmap/store/v1","map_local":[]}

`query` is the verb, `root` the repository root, `repository` the git
common directory of the checkout the root lies in (the same for every
work tree of one repository; null outside git), `platform` the
platform entries are built for, `store` the store's directory and
`map_local` the local documents that applied. Then one record per
tool, the same shape for every verb and every state:

| Field          | Type            | Meaning                                                                                                                                                                                                   |
| -------------- | --------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`         | `"tool"`        |                                                                                                                                                                                                           |
| `name`         | string          | `NS.TOOL`                                                                                                                                                                                                 |
| `used`         | bool            | a whole-repository `check`, `fix`, `test` or `install` uses it                                                                                                                                            |
| `pin`          | string or null  | the pin as declared                                                                                                                                                                                       |
| `pin_source`   | string or null  | `declared`, `default`, or the file it was read from                                                                                                                                                       |
| `state`        | string          | `ok`, `installable`, a failure code (`tool-missing`, …), or `recorded` for `tools list`, which resolves nothing                                                                                           |
| `version`      | string or null  | the resolved version; for `recorded`, the lock's                                                                                                                                                          |
| `provenance`   | string or null  | `host:PATH`, `env:VAR`, `store:KEY`, `build:NS.ACTION`; for `recorded`, the lock's                                                                                                                        |
| `key`          | string or null  | the store key, for a store entry                                                                                                                                                                          |
| `bins`         | array           | `{"name","path"}` per executable; empty unless resolved                                                                                                                                                   |
| `installed`    | bool            | this invocation ran the recipe                                                                                                                                                                            |
| `size`         | number or null  | bytes of the download                                                                                                                                                                                     |
| `seconds`      | number or null  | how long resolving took                                                                                                                                                                                   |
| `cause`        | string or null  | one line, for a state other than `ok` and `recorded`                                                                                                                                                      |
| `detail`       | string or null  | the end of an installer's output, or what a `require` saw, where there is one                                                                                                                             |
| `notes`        | array of string | what stderr prints as `note:` lines (`not host: …`, `pin 1.94.1 from rust-toolchain.toml`, `waited for …`)                                                                                                |
| `inputs`       | object or null  | for a store entry a recipe keys by repository files: `{"files","digest"}`, how many files its `inputs` select and the BLAKE3 digest over their paths and content, the tree state the entry was built from |
| `hints`        | array of string | the hints in effect for the tool, when it did not resolve from the host                                                                                                                                   |
| `outside_runs` | bool            | the map declares it `outside-runs #true`, or a tool so declared needs it; a relmap that predates the field writes none, which reads as `false`                                                            |
| `repository`   | string or null  | the git common directory of the root's checkout, as in the header; null outside git or with no root; a relmap that predates the field writes none                                                         |

Every field is always present. The failure codes are the ones the
skips of a run carry: `tool-missing`, `tool-pin-mismatch`,
`tool-unusable`, `tool-offline-refused`, `tool-lock-mismatch`,
`tool-checksum-mismatch`, `tool-store-corrupt`, `tool-install-failed`,
`tool-declaration`, `tool-licence-refused`, `tool-signature-invalid`,
`tool-verifier-missing`, `tool-no-version`, `tool-pin-unresolved`,
`tool-input-undeclared`, `tool-build-failed` and, for a served
request, `tool-digest-untrusted`.

A record of a request a carried library serves (`tools path
--library`, below) has these fields besides; each is null, or empty, in
every other record, and a reader that predates them ignores them:

| Field      | Type           | Meaning                                                                                                                               |
| ---------- | -------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `request`  | string         | the request as written, `NS.TOOL@RANGE`                                                                                               |
| `range`    | string or null | the effective range: what the carried library accepts and what the request asks, as one range                                         |
| `chosen`   | string or null | `locked`, `installed` or `listed`: which step of the rule served it; `host` for an executable `--prefer-host` took                    |
| `library`  | object         | `{"name","digest","builtin"}`: the library's profile name, the SHA-256 of its bytes, and whether it is relmap's own (`--builtin`)     |
| `prefix`   | string or null | the entry's directory                                                                                                                 |
| `fetches`  | array          | `{"url","sha256","bytes","origin"}` per download the entry was built from; `origin` is `pinned`, `upstream` or `signed`, never `tofu` |
| `verified` | object or null | `{"paths","files","bytes","seconds"}`: the paths rehashed, the files compared, the bytes hashed and the time the check took           |
| `hold`     | string or null | the entry's hold file                                                                                                                 |
| `code`     | string or null | the code stderr says a request not served with (`RELMAP-TOOL021`, …); null when it was served                                         |

and each element of `bins` has `"sha256"`, the executable's digest as
the entry's mark records it. Where another request of the same call
was not served, a served request's record has `state` `ok`, an empty
`bins`, a null `prefix` and `hold`, and a note saying its path is
withheld.

A request refused before anything is served (exit 2, or 3 where the
root's map or the store cannot be read) has no tool record. Under
`--json` it is written as a header (`root` and `repository` null when
the refusal came before the root was found) and one `refusal` record
per diagnostic said on stderr, every field always present:

    {"type":"refusal","code":"RELMAP-REQ041","rule":"tool-undeclared","message":"browsers.chrome@^1: the carried library browsers declares no tool browsers.chrome","request":"browsers.chrome@^1","tool":"browsers.chrome","library":"libraries/browsers.kdl","exit":2}

| Field     | Type           | Meaning                                                                                                        |
| --------- | -------------- | -------------------------------------------------------------------------------------------------------------- |
| `type`    | `"refusal"`    |                                                                                                                |
| `code`    | string         | the `RELMAP-*` code (below)                                                                                    |
| `rule`    | string         | the code's kebab-case name                                                                                     |
| `message` | string         | what stderr says, one line                                                                                     |
| `request` | string or null | the request as written, where the refusal is of one                                                            |
| `tool`    | string or null | the `NS.TOOL` it names, where it names one                                                                     |
| `library` | string or null | the library concerned: the `--library` argument (`standard input` for `-`), or `$relmap/profiles/NS/tools.kdl` |
| `exit`    | number         | the exit the call ends in                                                                                      |

A reader tells the cases apart by `code` alone, never by `message`:

| Code             | The request                                                                                                  | Exit |
| ---------------- | ------------------------------------------------------------------------------------------------------------ | ---- |
| `RELMAP-REQ040`  | names a namespace no library passed declares, nor (with `--builtin`) a built-in library: not declared        | 2    |
| `RELMAP-REQ041`  | names a tool its namespace's library does not declare: not declared                                          | 2    |
| `RELMAP-REQ042`  | is malformed: no `NS.TOOL[@RANGE][:EXE]`, a moving name or no range after `@`, no request, flags that clash  | 2    |
| `RELMAP-REQ043`  | passes a library that does not read, does not read as a carried library, or holds no single profile of tools | 2    |
| `RELMAP-RUN046`  | passes a carried library that breaks its restrictions, one record per breach                                 | 2    |
| `RELMAP-TOOL011` | is made inside a root whose map or local lock does not read                                                  | 3    |
| `RELMAP-TOOL010` | cannot open the store (`TOOL013` for tools that need each other in a circle)                                 | 3    |

A request that was read and could not be served is its `tool` record,
whose `state` names the failure and `code` its `RELMAP-TOOL*` code:
`TOOL001` (none for this platform, or only the host has it), `TOOL003`
(it needs another tool on `PATH`), `TOOL004`, `TOOL005`, `TOOL006`,
`TOOL007`, `TOOL014` (a licence to accept), `TOOL017` and `TOOL021`
(no trusted digest). A command line the parser refuses (an unknown
flag) writes no record.

`tools doctor` and `tools install` end the line of a tool so keyed with
`inputs N digest HEX`, and a `note:` line says the same (`7 input
file(s) hashed, digest …`).

What is stable:

- within `relmap-tools/1`, fields are only added; a field's type and
  meaning never change, and no value of `state` is renamed. A reader
  ignores fields it does not know;
- any other change is `relmap-tools/2`, and the header says so first,
  so a reader can refuse a stream before it misreads one.

`tools versions` and `tools outdated` write records of their own
(`"type":"version"`, `"type":"outdated"`) and no header.

## Outside a run

Three verbs use the tools the map resolves where no run is under way:
from a shell, an editor or an agent.

### Which tool an executable name means

A tool provides the names its `provide host` nodes list (one that
lists none, as a tool with no `provide` node and a `provide env`,
means the first word of the `version` probe, else the tool's short
name) and the `bin` names of its recipes. That first word is no name
the tool provides when its provider says `names=#false`, or when a tool
it `needs`, directly or through another, provides the same name: a
Python package that needs `core.python3` and probes with `python3 -c
"import …"` leaves `python3` to `core.python3`. Named by its `NS.TOOL`,
such a tool still resolves, and prints the executable it was found
as. For a name, the one tool in
use (`used yes` or `outside-runs yes` in `tools list`) that provides
it is meant; else the one declared tool that does. Several candidates at the
same step are all resolved: where every one comes to the same version,
the first by name that has the executable is meant (`core.kdlith` before
`kdl.kdlith`), with its environment. Where they differ, or one cannot be had or has no known
version, the request is refused with `RELMAP-REQ019`
(`ambiguous-executable`), naming each with its version; a tool's
`NS.TOOL` in place of the name always settles it, and then means the
tool's own executable.

A tool resolved from the host has paths only for the names its
`provide host` lists. Another name it provides through a recipe is
looked up on the caller's PATH, directories of shims left out, and is
an error naming the tool when it is not there.

### `tools path [NS.TOOL|EXE]... [--no-install] [--json]`

Resolves each named tool, or with no name every tool in use, exactly
as a run does: it installs what a recipe provides unless
`--no-install`, and writes the local lock. It prints one line per
executable: the one named, or all of a tool named by its `NS.TOOL`.

    $ relmap tools path
    exe rt tool demo.rt version 3.1.4 provenance store:e020b393ed93bfb417e6784b0d6e3460 path /home/me/.cache/relmap/store/v1/entries/demo.rt/3.1.4/linux-x64-gnu/e020b393ed93bfb417e6784b0d6e3460/bin/rt
    exe stub tool demo.stub version 1.2.3 provenance host:/usr/local/bin/stub path /usr/local/bin/stub

A name nothing provides is a usage error (`relmap: no tool or
executable is named NAME`, exit 2); a tool that cannot be had is said
as `tools install` says it, and the exit is 3. `--json` writes the
records above, one per tool.

### `tools path --library FILE|- NS.TOOL[@RANGE][:EXE]...`

A program that needs a tool it does not build (a browser it launches,
say) declares it in a **carried library** and passes that to relmap
with each request: relmap holds no copy of the declaration, and no map
is needed. relmap serves the program a checked path from the store,
from any directory, inside a relmap run or not.

    relmap tools path --library FILE|- [--library …] NS.TOOL[@RANGE][:EXE]...
                      [--root DIR | --no-root] [--refresh] [--offline] [--frozen]
                      [--no-install] [--verify full] [--json]

- `--library FILE` reads a carried library from a file, `-` from
  standard input (at most once). Repeatable, one per namespace. A
  carried library is a run library of tools (`run_declarations.md` of
  the authoring profile, "Carried libraries"): it may only fetch and
  unpack, with a digest on every download.
- `NS.TOOL@RANGE` asks for a range in the syntax pins use (`1.0.4`,
  `^1.0`, `>=1.0.4 <2`, `1.x`, `*`); absent, every version. A moving
  name (`latest`, `stable`) is no range and is refused. `:EXE` names
  one executable of the tool; without it every one is printed.
- **The root**: the nearest directory at or above the current one that
  holds `map/`, or `--root DIR`. Inside a root the choice is recorded
  in its local lock; with no root, or `--no-root`, the request is
  served from the store alone and nothing is recorded. A root whose
  map does not read refuses the request (exit 3).

Each request is resolved by the first of these that yields a version:

1. **locked**: inside a root, the version the local lock records, when
   it is in the effective range, the carried library still serves it
   with the digests recorded, and the store holds it complete;
2. **installed**: the newest version in range the store holds a
   complete entry of, the entry confirmed against this declaration;
3. **listed**: the newest version the tool lists (`versions recipes`:
   the versions its recipes name) in range with a recipe for this
   platform, installed now; with `require-asset=#true`, the newest of
   those whose download (and the digest list beside it) exists, so a
   tag published without its assets is passed over.

The **effective range** is the tool's `accept` and the request's range
together. When no version can be in both, the request is refused with
`RELMAP-TOOL017` before anything is listed or fetched. No version in
range is `RELMAP-TOOL017`; versions in range with no recipe for this
platform are `RELMAP-TOOL001`. `--refresh` skips the first two steps,
so the newest version listed is served and, inside a root, recorded.
`--frozen` refuses a resolution that differs from what the lock records
(`RELMAP-TOOL005`) before anything is fetched. `--offline` serves what
the store holds, or builds from the download cache. `--no-install`
serves only what the store holds.

What is served is checked:

- every download has a digest the carried library writes (`sha256`),
  one its upstream publishes (`sha256-from`, `sha512-from`, the list's
  address named by the library and kept in the download cache) or a
  verified signature. One with none is refused, at the library
  (`RELMAP-RUN046`) or at the request (`RELMAP-TOOL021`,
  `tool-digest-untrusted`); none is trusted on first use, and a lock
  record trusted so is ignored. A download of another size than a
  written `bytes`, or of another digest, is `RELMAP-TOOL006`; a digest
  the library writes that differs from the one the lock recorded for
  the same address is `RELMAP-TOOL006` too, naming both;
- the entry's mark records every regular file it holds, with its size,
  SHA-256, inode, and modification and change times. At each serve
  every executable served is rehashed in full; every other file is
  compared by size, inode and both times, and rehashed in full when any
  of them differs, so an edit that puts the size and modification time
  back is still found by its change time, which no ordinary process can
  set; no file may be missing or added. `--verify full` rehashes every
  file, and `relmap store verify` rehashes whole copies on demand. An
  entry that fails is rebuilt once; failing again is `RELMAP-TOOL007`.
  The record's `verified.rehashed` counts the files rehashed because
  their metadata moved.

A served entry is keyed by what it holds: the platform, the version,
and each step's download digest or unpacking, not the tool's name, its
address or its executables. Two programs whose libraries declare the
same download share one entry. It lies under
`entries/served/VERSION/PLATFORM/KEY` in the store, beside its mark
(`KEY.ok`) and its hold file (`KEY.hold`). Serving never runs the tool
to probe its version: the version is the one resolved, the bytes the
ones checked.

    $ relmap tools path --library - webprobe-browsers.lightpanda < lib.kdl
    exe lightpanda tool webprobe-browsers.lightpanda version 1.0.4 provenance store:2f9a0c41d3e7b6a8c5f1e09d7b2a4c6e path /home/me/.cache/relmap/store/v1/entries/served/1.0.4/linux-x64-gnu/2f9a0c41d3e7b6a8c5f1e09d7b2a4c6e/bin/lightpanda

Every request is resolved before anything is printed, and **no path is
printed unless every request was served**:

| Exit | When                                                                                                                                                                                                                                                                                                                     |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 0    | every request served; one line per executable, or the records under `--json`                                                                                                                                                                                                                                             |
| 2    | malformed: an unknown flag, a malformed range or a moving name, a `--library` that cannot be read, does not read as a carried library or breaks its restrictions (`RELMAP-RUN046`), two libraries of one namespace, a tool no library passed declares                                                                    |
| 3    | not served: no version (`RELMAP-TOOL017`), none for this platform (`TOOL001`), offline with nothing to serve (`TOOL004`), the frozen lock differs (`TOOL005`), a digest or size mismatch (`TOOL006`), a check failed twice (`TOOL007`), an untrusted digest (`TOOL021`), the store (`TOOL010`), a map that does not read |

Under exit 3 stdout holds no line; stderr holds the diagnostic of each
request not served. `--json` writes every record, served or not; a
served record then withholds its path (above). Every refusal, at exit 2
or 3, carries a `RELMAP-*` code on stderr and, under `--json`, in its
record (`Records`, above).

A program holds an entry while it uses a path: it takes a shared lock
(`flock`) on the record's `hold` file until it no longer needs the
path. `store gc` takes it exclusively without waiting and leaves an
entry it cannot take (`busy entry …`). Each serve marks the entry
used, as a run does.

A program that relmap runs as a task asks the same relmap by
`env RELMAP_BIN "{relmap}"`, and is given the run's store with it
(`A task's environment`, below).

### `tools path --builtin NS.TOOL[@RANGE][:EXE]...`

`--builtin` serves a tool of relmap's own built-in libraries (the
`$relmap/profiles/NS/tools.kdl` a map imports) by the same rules, for a
program that needs a common tool (`utilities.jq`, `core.actionlint`)
and carries no library of its own. It takes the other flags of
`--library` and goes with it: a request whose namespace no `--library`
declares is served from the built-in library of that namespace.

    relmap tools path --builtin utilities.jq@^1.7 core.actionlint --json

Only what a carried library may do is served. Of a tool's recipes,
the ones that fetch and unpack, with a digest on every download, are
kept; a recipe that runs commands, builds from inputs or takes the
tool from elsewhere is left out. A tool with no such recipe for the
platform is refused: `RELMAP-TOOL001` for one relmap only finds on the
host (`core.grep`), `RELMAP-TOOL021` for one whose downloads carry no
digest (`node.pnpm`), `RELMAP-TOOL014` for one whose licence must be
accepted. A tool that `needs` another on `PATH` to run
(`go.golangci-lint` needs `go.go`) is refused with `RELMAP-TOOL003`
before anything is fetched: a served path is one executable, and what
it needs would not be there. Serve the needed tool too and put it on
`PATH`, or have the tool through a map. A tool's hints and caches are
dropped. An unknown namespace (`RELMAP-REQ040`) or tool
(`RELMAP-REQ041`) exits 2. The map does not narrow
a built-in tool. Inside a root whose map declares the same tool, the
choice is not recorded in the local lock, whose entry for that name is
the map's own; a note says so.

### `--prefer-host`

With `--library` or `--builtin`, `--prefer-host` takes the executable
on `PATH` when the tool's version probe reports a version in the
effective range: its record has `chosen` `host`, `provenance`
`host:PATH`, `verified` null, no `prefix`, `hold` or `fetches`, and
nothing is recorded in the lock. Nothing of a host executable is
checked against a digest, so it is a choice a caller makes knowingly. A
tool with no probe, or a host version out of range, is served from the
store as without the flag, with a `not host: …` note; where the store
cannot serve it either, the refusal names both.

### `tools exec [--plain] EXE [--] ARGS...`

Runs the executable the map resolves for `EXE`, from the nearest root
at or above the current directory, in the current directory. relmap
replaces itself with the tool, so the exit code, the signals and the
terminal are the tool's. Write `--` before the tool's arguments.

The tool runs the caller's own command with what makes it the tool the
map resolves: `PATH` led by the directories of the tool and of the
tools it needs, the tool's `env` set and its `env-drop` removed. Each
`cache` variable the caller does not set points at the directory
relmap's runs use, held against `store gc` while the tool runs, so
`relmap tools exec cargo -- build` and `relmap check` share one build
directory; one the caller sets, such as `CARGO_TARGET_DIR=target`
for a build another program reads back from `target/`, keeps the
caller's value. A cache scoped to a run is left unset: there is no
run. A `task-env-drop` is not applied: the caller's build flags,
target and module paths (`RUSTFLAGS`, `GOOS`, `NODE_PATH`) reach the
tool, where a task of it never sees them. `--plain` sets `PATH` and
nothing else. Nothing more of a task's environment applies:
credentials are not withheld, and `NO_COLOR` and `TMPDIR` are the
caller's. The shim directory stays on the tool's `PATH`, so what the
tool starts by name is resolved the same way, with one exception. The
tool is started with `RELMAP_SHIM_ROOT` and `RELMAP_SHIM_TOOL` naming
the root and the tool. A shim it reaches for an executable of that same
tool runs it for that root, in the environment the tool hands it, from
whatever directory. cargo runs `rustc` from each dependency's checkout:
another map there must not choose another compiler for the one build,
and the `RUSTUP_TOOLCHAIN` rustup set for it must not be dropped again.
A task's tools are started the same way: the task's environment names
its repository's root and its tools (`RELMAP_SHIM_TOOL` holds them,
separated by spaces), so a `rustc` the task's cargo reaches through a
shim in a git dependency's checkout is the one the task resolved.
Where nothing names a root, a shim run in cargo's fetched sources
(`$CARGO_HOME/git/checkouts` and `$CARGO_HOME/registry/src`,
`CARGO_HOME` defaulting to `~/.cargo`) takes no map there: those are a
dependency's files, not a repository, and the shim runs the next
executable of its name on `PATH`. Any other name a shim reaches
resolves where it is run.

relmap's own failures exit 3 with one `relmap: EXE: …` line on stderr
(a name several tools provide at different versions: the
`RELMAP-REQ019` diagnostic), never
1 or 2, which are the tool's: no map at or above the directory, a name
the map does not provide, a map that does not read, a tool that cannot
be had. The one exception is relmap's own tool, `relmap.relmap`: where
the relmap the map pins cannot be had, a verb that only reads runs with
the relmap `tools exec` is, after a warning (Installing relmap from a
release, below).

### `tools shims --out DIR [--root DIR]...`

Writes into `DIR`, creating it, the marker file `.relmap-shims` and
one executable file per executable name the tools of the roots provide
(default: the nearest root):

    #!/bin/bash -p
    RELMAP_SHIM_DEPTH=$((${RELMAP_SHIM_DEPTH:-0} + 1))
    export RELMAP_SHIM_DEPTH
    exec '/usr/local/bin/relmap' tools exec --shim 'rt' -- "$@"

with the absolute path of the relmap that wrote it. Bash keeps variables
whose names are no shell identifiers, which dash drops; where there is
no `/bin/bash` the first line is `#!/bin/sh`. Each shim counts
itself in `RELMAP_SHIM_DEPTH`. A tool may run itself through its shim,
as recursive make does. But when more than 16 shims run inside each
other, `tools exec --shim` refuses at once (exit 3), because only a
tool that resolves back to a shim gets that deep. A shim written before
shims counted their depth is still relmap's, and is rewritten. A name gets a
shim only when a tool that provides it has a `provide recipe`, a
`provide env` or a `provide build`: for a name only host tools provide (`sh`, `grep`),
relmap could only hand back the host's own executable, and a shim
would put relmap between the caller and every such call for nothing.
`tools exec` and `tools path` still take such a name. The summary
counts them as `host-only`. It prints `shim
NAME` for each one written and a summary; a shim of a name no root
provides any more, or only a host tool provides now, is removed
(`removed NAME`); a file it did not write
is left alone and said (`foreign NAME`, and a line on stderr), and when
that file has a name a shim is needed for, the exit is 1. A `DIR` that
exists, is not empty and holds no marker is refused (exit 2). Run it
again after a root is added or a map gains a tool. Put `DIR` first on
`PATH`.

`tools exec --shim NAME`, what a shim runs, differs from `tools exec
NAME` in one case: where the current directory is in no root, the
root's map provides no executable of that name, or the map does not
read, it runs the next `NAME` on `PATH`, directories of shims left
out, in the caller's own environment, and fails only when there is
none:

    relmap: cargo: no map at or above /home/me/notes provides it, and no other cargo is on PATH

Whether a map reads is decided by its documents: one that reads but
is refused over the repository's files (an identifier a manifest does
not hold) still says what it pins, and the shim runs that. Only where
the files have to say which tool the name is, or key the tool by a
unit, does such a map count as one that does not read.

A map that does not read cannot say what it pins, so the shim prints
its diagnostics and a line saying it runs the next one: the tools that
would fix the map (`git`, an editor's formatter, `cargo` itself) still
run. `tools exec NAME` without `--shim` refuses, exit 3.

    relmap: cargo: the map at /home/me/app does not read, so the cargo it pins is unknown; running the next cargo on PATH

A shim run inside another shim (`RELMAP_SHIM_DEPTH` above 1) or by cargo
for a crate (`CARGO_PKG_NAME` or `CARGO_CRATE_NAME` set) prints nothing
of this: cargo keeps a compiler's stderr in each unit's fingerprint and
replays it on every later build, long after the map is fixed. The
diagnostics go to `shim-diagnostics.log` under `$XDG_STATE_HOME/relmap`
(else `~/.local/state/relmap`), replaced at each reading, and the shim
the person ran says it as above. Cargo output cached before this stays
until its target directory is removed: `cargo clean`, or the target slot
under `<store>/cache/rust.cargo/target`.

Inside a root whose map provides the name, a tool that cannot be had
is an error, never a fall-through to another version. The shim of a
`provide build` tool builds and runs the binary of the checkout it is
run in: each checkout its own, in its own cache.

A directory holding `.relmap-shims` is never searched for a tool: the
store drops it from the `PATH` it looks tools up on, probes with and
gives a recipe's installer, and a task's program is looked up past it.
So `provide host` never resolves to a shim, `tools doctor` reports the
host's own executable, and a `host:` provenance never names a shim
directory.

Nor does `provide host` resolve to a store entry: where an entry's
directory leads `PATH`, as it leads a task's, the host lookup passes it
by, and the tool resolves to the entry by its key (`store:KEY`). A
`host:` provenance never names a store entry.

No tool resolves to a shim by any other route either. A shim is any
file of a directory holding the marker, as written or as its links
resolve. A `provide env` variable that names one fails the tool, with a
message saying it is a relmap shim; so does a host executable linked
to one. `tools exec` refuses (exit 3) to become an executable that is a
shim. The only candidate being a shim is therefore an immediate error
naming it, never relmap running relmap again.

relmap opens its own lock files close-on-exec, so no tool it runs holds
one. A lock a caller takes with `flock FILE COMMAND` is inherited by
every process below, tools and shims included, for as long as any of
them lives. Use `flock --close` (`-o`) so that the lock stays with
`flock` alone.

### The answer file

Reading the map and resolving a tool on every call would cost tenths
of a second, and seconds in a large repository. `tools exec` keeps, per
checkout and per `PATH` it is called with, an answer file in the store,
`exec/co-KEY-LOOKUP.json` (`KEY` as the checkout's caches have it,
`LOOKUP` a key of the `PATH` without directories of shims): what each
name means, and for each name it has run the executable, the `PATH`
directories, the variables set and dropped and the caches. A `PATH`
has a file of its own because a package manager gives each package's
scripts one of their own (pnpm puts the package's `node_modules/.bin`
first): callers with different `PATH`s keep their answers side by side
rather than voiding one file in turn. At most 256 files are kept per
checkout, the oldest going first.
While the file's stamp holds, a call reads nothing else. The stamp is
relmap's version and executable, the `PATH` without directories of
shims, the variables a `provide env` names, and the size and
modification time of every file and directory under `map/` and
`map.local/`, of `sources.kdl` and of each pin file a tool reads; an
answer also needs its executable to be the file it was when resolved
(the file its path leads to, links followed, with the same inode, size
and modification time: a host binary replaced or relinked since is
probed and checked against the pin again), and the completion marker
of each store entry it uses and its caches to be there still. Anything else, or no
file: the tool is resolved as a run resolves it, the file rewritten,
and the tool run. That reads the documents of the map and not the
repository's files, so it costs the same in a repository of any size,
with three exceptions, each paid when such a tool has no answer that
holds: a name several tools declare, where the files say which of them
is in use (an answer once kept stands when files that come or go put
another in use, until the stamp changes; `tools path` asks the files
each time); a recipe with `inputs`, which looks only in the directories
its globs name (`Cargo.lock` in one, `tools/gen/**` below that one,
`**/*.go` in all), after an edit of its inputs too; and a recipe with
`inputs unit=`, whose units the files make, likewise.
The answer of a tool built from the repository's
own files by a recipe with `inputs` also holds the size and
modification time, taken before the inputs were hashed, of each file
its inputs select, of every directory looked in for them (a file added
or removed there changes it) and of the `.gitignore` files there and
`.git/info/exclude`: while none of them changed, the entry keyed by those inputs is the one run, and
an edit makes the next call key the recipe anew. A tool a
`provide build` builds is resolved every time: its build action runs.
`store gc` removes the answer files of a checkout that is gone.

### A map that reaches a carried library

A tool of the map can say that its program carries a library:

```kdl
configure webprobe.webprobe {
    pin "0.3.0"
    carries-library "relmap-library" profile="webprobe-browsers"
}
configure webprobe-browsers.lightpanda {
    pin "1.0.4"
}
```

`relmap tools install`, `tools doctor` and `tools list` then resolve
the tool, run its executable with the arguments (`webprobe
relmap-library`) and read the carried library it prints. The library is
held to the restrictions above (`RELMAP-RUN046`) and must be of the
profile named; it is kept in the store under `libraries/`, by the
executable's SHA-256 and the arguments, so it is read once per build of
the program. Its tools are then the map's for those verbs: in use
outside the map's runs, installed as a request is served (the rule,
the checks and the entry above) and recorded in the local lock, so
`tools install` prefetches what a later request is served. A
`configure` of one of them may write only `pin`, one version or range,
which narrows what the library accepts and never widens it: it is
intersected with `accept` and any request's range, for the map's verbs
and for a `tools path --library` request made inside the root, and an
empty intersection is `RELMAP-TOOL017`, naming the pin and where it is
written. A program that does not run, or prints no library of that
profile, is `RELMAP-RUN046` and withholds the verb's exit (3).

## The local lock

`map.local/tools.lock.kdl` records what this host resolved, per tool
and platform: the version, the pin it was resolved from, the
provenance (`host:PATH`, `env:VAR` or `store:KEY`), the hash of the
recipe, what a moving pin resolved to among the listed versions
(`listed`) and as the upstream spells it (`raw`), the download's size,
the values a recipe looked up, and each file fetched with its digest
and the digest's origin. It is never committed and never read as a map
document; later runs reuse what it records. Each fetched file is
checked against, in order, a digest the declaration writes (`pinned`),
the one the lock recorded for its URL, the digests the upstream
publishes (`upstream`), or a verified signature (`signed`); a file
with none of them is trusted on first use and its digest recorded
(`tofu`), except for a served tool, which is never trusted so. A
download whose declaration writes `bytes` is held to that size before
it is hashed. A served tool's record adds `accept`, the range its
carried library accepts, `library`, the SHA-256 of that library, and
`chosen`, the step of the rule that first chose the version.

A lock an earlier relmap wrote may name a store entry by the host path
into it (`host:STORE/entries/…/KEY/bin/NAME`), where the entry's
directory led `PATH`. That is the same entry as `store:KEY`: with
`--frozen` it holds at the same version and pin, with a note saying
so; without, the lock is rewritten to `store:KEY`.

## Offline, no-install and frozen

| Flag           | Does                                                                                                                                                                                                                                                                                                                                                                                            |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--offline`    | nothing is fetched, and no recipe step or task that declares the network runs; a recipe is still built when every file it fetches is in the download cache under a digest already known; a pin the lock does not record falls back to `default-version` where the pin allows it, else `RELMAP-TOOL004`; a host tool of another version is not used instead, but for one `latest` allows (above) |
| `--no-install` | recipes only adopt store entries that already exist; a `latest` whose newest version is out and not yet installed is missing, with no older one in its place                                                                                                                                                                                                                                    |
| `--frozen`     | the lock is not rewritten; a resolution that differs from what it records is `RELMAP-TOOL005`, found before anything is installed; a tool it does not record (a fresh checkout has no lock) resolves and installs as usual and stays unrecorded                                                                                                                                                 |

`--offline` and `--frozen` apply to `relmap tools install` too. The
pre-commit and commit-msg hooks run with none of the three: they install
a tool they lack as `relmap check` does.

An installer inherits the caller's environment without the variables
that name the caller's repository (`GIT_DIR`, `GIT_INDEX_FILE` and their
kin, which git sets for a hook), so a recipe that runs git works in its
own directory and never in the repository being committed to. The same
holds for every install and build action. An installer has no terminal
either: one that asks for a password there fails and says so. An
interrupt (Ctrl-C) ends it, and a wait for another process's install.

## The store

Installed tools live in one store per user: `RELMAP_STORE`, else
`$XDG_CACHE_HOME/relmap/store`, else `~/.cache/relmap/store`
(`relmap store path`). An entry of a recipe that only fetches and
unpacks, each download with a digest known before it is fetched (one
the declaration writes, one its upstream publishes, or a signature), is
keyed by what it holds: a BLAKE3 hash over the platform, the version,
each download's digest and each unpacking, the executables and the
version probe, and not the tool's name or the download's address. Two
declarations of the same bytes, in one map or in two repositories,
share that entry, which lies under `entries/shared/VERSION/PLATFORM/`
and records every file it holds. A published digest is the one the
local lock recorded, else the list kept in the download cache, which is
read the first time the entry is installed. Every other entry (a
recipe that runs a step, requires a tool, is keyed by inputs, or
trusts a download on first use) is keyed by a BLAKE3 hash over the
tool, the version, the platform (with the C library on Linux), the
recipe, the resolved versions of the tools it `requires` and the
content of its `inputs`. An entry installed under that key by an
earlier relmap is still used while it is intact, and a local lock that
records it by that key still holds under `--frozen`; a rebuild
installs the entry under its content key. An installer holds the entry's lock while it
runs the steps in a staging directory, verifies the executables,
probes the version and only then marks the entry complete; an entry
without that mark does not exist, so an interrupted install is never
used. The mark records a hash of each executable: an entry that fails
it is rebuilt once, and a second failure is `RELMAP-TOOL007`.
Downloads are kept by digest, so a rebuild or another recipe fetching
the same file fetches nothing.

A tool's `cache NAME env=VAR scope=` is a directory set in VAR for its
tasks: `checkout` one per checkout, `repository` a slot of a pool per
repository and `user` one shared, all under the store, and `run` one
in the run's scratch directory, removed with it. A `checkout` cache
records the checkout it belongs to in a file beside it
(`co-KEY.checkout`, the checkout's path and its repository's git
directory), as the work copies of a checkout do
(`$XDG_CACHE_HOME/relmap/work/KEY/checkout`). Once that checkout is
gone (its path no longer exists, no longer holds `map/`, or is now a
checkout of another repository, as with a deleted worktree or a
removed scratch clone), `store gc` removes its caches, its work copies
and its answer files of `tools exec` whatever their age, each one a
run holds excepted, and says so (`removed cache … checkout-gone=PATH`,
`removed work-copy … checkout-gone=PATH`, `removed exec co-KEY.json
checkout-gone=PATH`; `busy work-copy …` for one held).

A `repository` cache (cargo's build directory, `rust.cargo`'s `target`)
is a pool of slots per repository and tool build: the repository is
the git directory every worktree of it shares, the build the tool's
version and executable. A task is lent a slot and holds it while it
runs, and the relmap process that ran it holds it until it ends, so a
later task of the same run can still run what was built there by a
path it captured: no other process's upkeep collects such a slot, and
no other checkout is lent it. A slot is lent: the one its checkout has, which the checkout's tasks share;
else the most recently used free slot of a checkout that is gone; else
the least recently used free slot another checkout has not used for 15
minutes; else a new one while the pool has fewer than
`RELMAP_CACHE_SLOTS` (half the processors, two to four); else the
least recently used free slot of another checkout. When every slot is busy it waits up to 20 seconds
for one, then makes one past the pool's size. A new worktree thus
starts from what another built, and the checkouts in use keep their
own. A slot that passes to another checkout is handed over: with
`handover=cargo`, every unit built from a checkout's own sources (a
dep-info that names a relative path, or one outside cargo's registry,
its git checkouts and the build directory) loses its fingerprint, so
cargo builds it again from the new checkout's sources; cargo would
otherwise take it as fresh by its files' times and replay its warnings.
What came from registries and git stays. A slot with
`handover=cargo` is also scrubbed of cached compiler output that holds a
map diagnostic of relmap's own (a line that starts with `relmap:`, or
carries `error[KDLITH-…]` or `error[RELMAP-…]`, which a shim wrote to the
stderr of rustc while it could not read the map): cargo replays each
unit's `output-*` file under `fingerprint` for every unit it takes as
fresh, so such a line kept failing tasks after the map was fixed. The
scrub removes those files, once per relmap version for each slot (the
version is recorded in `rp-REPO-BUILD-N.scrubbed`), when the slot is
lent and no other task holds it; cargo takes a unit without the file as
having printed nothing. Beside each slot
`rp-REPO-BUILD-N` lie its lock, its owner (`.owner`) and its measured
size (`.size`); `relmap tools exec` lends a slot the same way, and is
lent another when its checkout lost the one it had. The store's event
log (`log/events.log`) has a `cache-lend` line for each slot made or
taken over.

relmap keeps the store by itself: after each run, and before `tools
exec` starts a tool it had to resolve, at most once per five minutes
per store, it collects what `store gc` collects by default (caches,
work copies and answer files of checkouts and repositories that are
gone, slots past their pool's size, what was not used for 30 days, all
but the newest three entries per tool built from a repository's
files), then removes the least recently used caches (entries too,
where they alone weigh more) until the store weighs at most `RELMAP_STORE_MAX_SIZE`
(`20GB` by default, `off` for no bound). It never removes a cache a
task holds, the caches the tool about to run uses, an entry a task or
`tools exec` runs from (each holds the entry's hold file, `PREFIX.hold`,
shared while it runs, as a program a served path is handed to does), a
checkout's `relmap` caches (discovery, results) while a relmap process
uses them, or an entry the local lock records, and it leaves alone the caches every checkout
shares (`scope=user`: `go`'s build cache, which trims itself, the
`pnpm` store, which `pnpm store prune` trims, and a consumer's own,
such as a world store), whose tools keep them. A cache's size counts each file once, however many links it has (cargo links each artifact it hands out to the copy it built). A size is read from the `.size`
beside a cache, measured again only for one used since. Each removal
is a `gc-cache NAME bytes=N reason=checkout-gone|repository-gone|pool|age|size`
line in the event log. Size eviction takes the caches idle longest first, and one used within the last 15 minutes (the pool's idle grace) only when nothing idler is left: such a line ends with `used-ago=Ns`. A cache counts as used when a task or run takes its lock and again when it lets it go. Where what it would have to remove to reach the
bound is in use, it stays over the bound and logs an `over-limit store
left=N max-size=N busy-caches=N busy-entries=N` line, and each pass that removed anything a
`maintain store freed=N total-before=N … max-size=N` line, `total-before`
being what the entries and caches weighed when it began (size evictions
happen only while that is above the bound), which upkeep keeps to its last half megabyte
once it passes one.

What each task of a run verb printed is kept in the store after the
run, so it can be read once the run has ended: under
`log/runs/<run-id>/` (the run id as the evidence tree names its runs),
one directory per task, named by its id, holding `FORM.stdout` and
`FORM.stderr` for each process it ran (`run` for most; `probe`,
`guardN` and the like for the others): all that was read back of each
stream (`--output-limit`), redacted as the run's own output is. An
interactive task's output went to the terminal and is not kept. The
directory is made when the first process ends, so a run that starts
none keeps nothing; its `run.json` holds the verb, the repository and
relmap's version, and the summary record once the run ends. The run
says where in a note of its human view on stderr, under `--json` too
(`note: each task's output is kept in DIR; \`relmap store log RUN-ID\`
lists it`). As a run makes its directory it
removes each run past the newest twenty that has finished or that
nothing was written to for a day; one past them that has not finished
and was written to lately may still be going, and stays. `store log`
reads them back.

| Command                                                                       | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ----------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `store path`                                                                  | print the store's directory                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `store ls`                                                                    | every installed entry: tool, version, platform, key, size and the day it was last used                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `store gc [--older-than DAYS] [--keep-built N] [--max-size SIZE] [--dry-run]` | remove entries, and downloads no entry is built from, not used for DAYS (30), all but the newest N entries built from a repository's own files (3), then the least recently used until the rest weigh at most SIZE (`500MB`, `2GB`); caches, work copies and `tools exec` answer files of checkouts (and pools of repositories) that are gone, whatever their age, and the slots past a pool's size, each removed cache with its reason (`reason=age`, `pool`, `size`; `checkout-gone=PATH`, `repository-gone=PATH`); never an entry the local lock of the repository it runs in records, an entry an installer holds, a served entry whose hold file a program holds (`busy entry …`), or a cache or work copy a running task or relmap process holds (`busy cache …`, `busy work-copy …`), and with `--max-size` a store those keep over it says so (`store: over the bound: bytes=N max-size=N`) |
| `store verify`                                                                | hash every entry again: the whole copy of an entry whose mark records every file (`checked whole files=N`), the executables of any other (`checked executables`); exit 1 when an entry is no longer what was installed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `store log [RUN-ID [TASK]] [--stream stdout\|stderr] [--json]`                | list the runs whose output is kept, newest first (`RUN-ID verb=VERB exit=N tasks=N repository=PATH`, `unfinished` for one without its summary); with `RUN-ID` (`last` for the newest), each file it kept (`TASK FORM.STREAM bytes=N PATH`); with a task, what it printed, each file under a `==> FORM.STREAM <==` header where there is more than one; an id no run kept, or a task it kept nothing of, exits 2                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

    $ relmap store gc --dry-run
    store: would-remove=0 busy=0 downloads=0 leftovers=0 bytes=0 caches=0 busy-caches=0 work-copies=0 busy-work-copies=0 exec=0

### Source trees

`relmap sources place` (`reference/verbs.md`, "Sources kdlith reads")
keeps two things beside the tools, neither of them a store entry:

- **kdlith's store**, the directory kdlith reads the trees a
  `kdlith.lock` pins from (`kdlith vet --store DIR`): `map.local/kdlith-store`
  below the repository root unless `--store` names another, one per
  checkout, holding `sha256/HEX` and `origin/KEY` trees. `map.local/` is
  git-ignored, and reading the map leaves this directory out. A path
  fixed from the root is what a map's vet action and the placing action
  both can spell: `{repo}/map.local/kdlith-store`. The store is read by
  kdlith and written only by `relmap sources place`.
- **the fetch cache**, `v1/sources/git/` under the tool store (one bare
  repository per `git=` URL, named by a hash of the URL as written, and
  a `.lock` file beside it), shared by every checkout of the user.
  `place` fetches into it, and an `--offline` placement, or a second
  checkout, takes the commit from it without the network. Each fetch is
  recorded under `refs/relmap/`, so nothing in it is lost to git's own
  garbage collection, which is off.

Nothing in either is collected: `store gc` touches neither, and a tree
no lock names any more stays until it is removed by hand (kdlith's
contract leaves that to the provisioner, and only when no kdlith run can
be reading it). Under `relmap install --offline`, the install form of
the action `kdl.kdlith-sources` declares the network and is skipped as
`network-denied`, as every form that fetches is, even where the cache
holds the tree; run `relmap sources place --offline` for that. The
form does not repair: over a store whose tree is not its pin the install
fails, and `relmap sources place --repair` replaces the tree.

## A task's environment

With `--env inherit` (the default) a task starts from the caller's
environment, less the variables its tool's `env-drop` and
`task-env-drop` name; with
`--env clean`, from `HOME`, `USER`, `LANG` and `PATH` and the proxy
and certificate variables alone. Then, in both modes: relmap's own
variables (`RELMAP_*`) and those that force colour on are removed; the
tools' `env` and cache variables are set; `PATH` is led by the
directories of the task's tools, then of the tools they need; colour
is off (`NO_COLOR=1`, `CLICOLOR=0`, `TERM=dumb`); `TMPDIR` is the
task's own directory in the run's scratch; and last the map's `env`
and the action's `env` are set, the action's winning, then the task's
own secrets. A task that must call relmap itself is given the running
executable by a declared variable, `env RELMAP_BIN "{relmap}"`: a
`RELMAP_*` variable the map or the action declares is set, only the
caller's are removed. A task given relmap's executable (`{relmap}` in
its arguments or its `env`) is also given `RELMAP_STORE`, the store of
the run, unless the map or the action sets it: what it asks relmap for
is served from the store the run uses. An interactive task keeps the caller's terminal variables
(`reference/run_verdicts.md`).

Credentials are withheld. Under `--env inherit` a task does not see a
secret any action declares, a variable a tool names as `secret-name`,
or a name a `withhold` pattern matches (the core library's are
`*_TOKEN`, `*_SECRET`, `*_API_KEY`, `*_PASSWORD` and their kin) unless
its action declares it; the run's notes say how many variables it
withheld, and which. A task receives the secrets its action declares in
both modes, from the sources the map binds them to (by default the
caller's environment). `--env-allow NAME` (repeatable, or
comma-separated) passes a variable anyway, in both modes: under
`--env clean` one the allowlist leaves out, under `--env inherit` a
credential such as the `NPM_TOKEN` an `.npmrc` reads. Tool probes and
recipes see no withheld variable either. A version probe runs with
`RUST_BACKTRACE=0`, so that one that panics (a `rustup` shim for a
component not installed) says why in a line: a probe's failure is
quoted on one line, what it printed up to any backtrace.

Isolation covers the credentials the environment carries, nothing
more: `HOME` passes in both modes, so the files under it (`~/.aws`,
`~/.npmrc`, a command line's own login) stay readable by every task.
Every value relmap knows is replaced by `***` in what it shows. The
authoring reference `reference/credentials.md` describes secrets,
sources and redaction.

## Installing relmap from a release

Each `vX.Y.Z` tag of relmap's repository (`github.com/ludvigalden/relmap`)
has a release holding one archive per platform,
`relmap-X.Y.Z-TRIPLE.tar.gz` with `relmap` at its top level (the
triples are listed in the authoring reference
`reference/run_libraries.md`, under relmap), and `SHA256SUMS`, the
`sha256sum` list of the archives. To install a pinned version, download
the archive of the host's triple and the list, check the archive
against the list, and put `relmap` on PATH:

    $ gh release download v0.2.0 --repo ludvigalden/relmap \
        --pattern relmap-0.2.0-x86_64-unknown-linux-gnu.tar.gz --pattern SHA256SUMS
    $ sha256sum --check --ignore-missing SHA256SUMS
    relmap-0.2.0-x86_64-unknown-linux-gnu.tar.gz: OK
    $ tar -xzf relmap-0.2.0-x86_64-unknown-linux-gnu.tar.gz
    $ install -m 0755 relmap ~/.local/bin/relmap
    $ relmap --version
    relmap 0.2.0

The repository is private, so its release assets are served only to a
caller with read access to it. A pipeline or host that holds no
account of its own downloads them with a read-only token: a
fine-grained personal access token restricted to this repository with
the Contents permission set to read-only. `gh` reads the token from
the `GH_TOKEN` environment variable (or `GITHUB_TOKEN`); give it from
the pipeline's secret store, never in a committed file. The token is
needed only for the download.

relmap's tool store installs the `relmap.relmap` recipe with the same
token. A download of a GitHub release URL
(`SERVER/OWNER/REPO/releases/download/TAG/NAME`, `SERVER`
`https://github.com` unless `GITHUB_SERVER_URL` names another) that
fails is fetched again through GitHub's API (`https://api.github.com`,
or `GITHUB_API_URL`): the release by its tag, then the asset by its
id. The token is relmap's own `GH_TOKEN`, else its `GITHUB_TOKEN`,
else what `gh auth token` prints for the server's host; it goes to the
API alone, in a header curl reads from a file only its owner can read,
and is never an argument or a variable of anything the store runs (a
`*_TOKEN` variable is withheld from recipes and probes in any case, A
task's environment, above). A failed download says what the fetcher
said (`curl: (22) The requested URL returned error: 404`), then what
the API answered, or, with no token where the URL answered 404, that
a private repository's release assets need one. Once the pinned version is on PATH, a map that
pins it (`configure relmap.relmap { pin "0.2.0" }`) takes the host's
relmap and installs nothing.

Where the pinned relmap cannot be had, a shim of `relmap` (`tools exec
relmap`) still runs a verb that only reads (`vet`, `list`, `plan`,
`classify`, `identity`, `reach`, `affected`, `fingerprint`, `config`,
`latest`, `pending`, `versions`, `version`, `coverage`, `decide`,
`explain`, `refs check`, `commit check`, `commit policy`, `tools list`,
`tools doctor`) with the relmap it calls, after a warning that the pin
is not met and how to meet it, so that the map can be read and its pin
corrected with relmap's own checks. Any other verb is refused (exit 3)
with the same ways out: pin the host's relmap, give the store a token
for a private repository's release or put the pinned release on PATH
by hand, or give the recipe a base the host can read.
