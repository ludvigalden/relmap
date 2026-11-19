# Tools and the store

The run verbs provision the tools they use on demand: nothing is
installed ahead of a run, and `relmap install` installs a project's
dependencies, not its tools. `relmap tools install` provisions ahead
of time, for CI images and offline work: with no tool named, the tools
the tasks of a whole-repository `check`, `fix`, `test` and `install`
would use, with the tools they need. A tool that only a `run` action
names, or only actions that select nothing in this tree or lack the
configuration they require, is installed when it is named or first
used; `tools list` says `used no` for it, and `tools doctor` leaves it
out. A tool is declared in the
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
  from the recipe's steps.

The first pin source that yields a value is the pin; a map's
`configure NS.T { pin … }` replaces the tool's own sources. A version
satisfies a pin it equals, or extends by a dot component (`1.94`
holds `1.94.1`). A pin that is no version (`latest`, `stable`, an
alias, a range) is resolved once, against the versions the tool lists,
and the result recorded; a host executable satisfies it only when its
version is the recorded one. `relmap tools install --refresh`
resolves such pins again.

A tool that cannot be had makes every task that needs it a prominent
skip (`tool-missing`, `tool-unusable` or `tool-pin-mismatch`, with the
`RELMAP-TOOL*` code of the failure), which withholds the verdict;
`relmap tools doctor` says, tool by tool, whether it can be had and
why not, installing nothing: a tool a recipe would install is
`installable`, which is no failure (a run installs it first), and only
a tool no provider has, or not at its pin, withholds its exit.

    $ relmap tools list
    tool demo.stub pin - from - version 1.2.3 provenance host:/usr/local/bin/stub used yes
    $ relmap tools doctor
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
(`tofu`).

## Offline, no-install and frozen

| Flag           | Does                                                                                                                                                                                                                                                                                                                                                         |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `--offline`    | nothing is fetched, and no recipe step or task that declares the network runs; a recipe is still built when every file it fetches is in the download cache under a digest already known; a pin the lock does not record falls back to `default-version` where the pin allows it, else `RELMAP-TOOL004`; a host tool of another version is never used instead |
| `--no-install` | recipes only adopt store entries that already exist                                                                                                                                                                                                                                                                                                          |
| `--frozen`     | the lock is not rewritten; a resolution that differs from what it records is `RELMAP-TOOL005`, found before anything is installed; a tool it does not record (a fresh checkout has no lock) resolves and installs as usual and stays unrecorded                                                                                                              |

`--offline` and `--frozen` apply to `relmap tools install` too. The
pre-commit hook's checks duty installs nothing.

## The store

Installed tools live in one store per user: `RELMAP_STORE`, else
`$XDG_CACHE_HOME/relmap/store`, else `~/.cache/relmap/store`
(`relmap store path`). An entry is keyed by a BLAKE3 hash over the
tool, the version, the platform (with the C library on Linux), the
recipe, the resolved versions of the tools it `requires` and the
content of its `inputs`. An installer holds the entry's lock while it
runs the steps in a staging directory, verifies the executables,
probes the version and only then marks the entry complete; an entry
without that mark does not exist, so an interrupted install is never
used. The mark records a hash of each executable: an entry that fails
it is rebuilt once, and a second failure is `RELMAP-TOOL007`.
Downloads are kept by digest, so a rebuild or another recipe fetching
the same file fetches nothing.

A tool's `cache NAME env=VAR scope=` is a directory set in VAR for its
tasks: `checkout` one per checkout and `user` one shared, both under
the store, and `run` one in the run's scratch directory, removed with
it. A `checkout` cache records the checkout it belongs to in a file
beside it (`co-KEY.checkout`, the checkout's path), as the work copies
of a checkout do (`$XDG_CACHE_HOME/relmap/work/KEY/checkout`). Once that
checkout is gone (its path no longer exists, or no longer holds `map/`,
as with a deleted worktree or a removed scratch clone), `store gc`
removes its caches and its work copies whatever their age, each one a
run holds excepted, and says so (`removed cache … checkout-gone=PATH`,
`removed work-copy … checkout-gone=PATH`; `busy work-copy …` for one
held).

| Command                                                                       | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `store path`                                                                  | print the store's directory                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `store ls`                                                                    | every installed entry: tool, version, platform, key, size and the day it was last used                                                                                                                                                                                                                                                                                                                                                                                                         |
| `store gc [--older-than DAYS] [--keep-built N] [--max-size SIZE] [--dry-run]` | remove entries, and downloads no entry is built from, not used for DAYS (30), all but the newest N entries built from a repository's own files (3), then the least recently used until the rest weigh at most SIZE (`500MB`, `2GB`); caches and work copies of checkouts that are gone, whatever their age; never an entry the local lock of the repository it runs in records, an entry an installer holds, or a cache or work copy a running task holds (`busy cache …`, `busy work-copy …`) |
| `store verify`                                                                | hash every installed executable again; exit 1 when an entry is no longer what was installed                                                                                                                                                                                                                                                                                                                                                                                                    |

    $ relmap store gc --dry-run
    store: would-remove=0 busy=0 downloads=0 leftovers=0 bytes=0 caches=0 busy-caches=0 work-copies=0 busy-work-copies=0

## A task's environment

With `--env inherit` (the default) a task starts from the caller's
environment, less the variables its tool's `env-drop` names; with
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
caller's are removed. An interactive task keeps the caller's terminal variables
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
