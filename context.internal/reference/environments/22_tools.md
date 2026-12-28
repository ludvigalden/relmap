# E2. Using the resolved tools outside a run — ruled

## Today (verified)

A tool relmap resolves is used only inside relmap's runs: `tools` can
list, install and diagnose, and nothing prints a resolved path or runs
a tool. An agent or editor that calls `golangci-lint`, `biome` or
`cargo` directly gets whatever is on `PATH`. devenv installs those
tools a second time with mise, at `latest` (`bootstrap/macos.sh`),
where the map pins exact versions.

## Design

Three verbs under `relmap tools`, all new.

### Which tool an executable name means

A tool provides the names of its `provide host` node (or, with none
written, the first word of its `version` probe, else its short name)
and the `bin` names of its recipes. (Amended 2026-11-25 in
`23_probe-names.md`: that first word is not claimed under
`names=#false`, nor when a tool it `needs` provides it.) `rust.cargo` provides `cargo`,
`rustfmt`, `cargo-clippy` (host) and also `rustc`, `rustdoc`,
`clippy-driver` (recipe).

For a name, in order: the one tool a whole-repository `check`, `fix`,
`test` or `install` would use (`used yes` in `tools list`) that
provides it; else the one declared tool that provides it. Two
candidates at the same step is a new request error,
`RELMAP-REQ019` (`ambiguous-executable`), naming both; `NS.TOOL` in
place of the name always settles it. (Amended 2026-12-28: candidates that
all resolve to the same version are no error, the first by name runs; the
error names each one's version.) (`RELMAP-REQ007`,
`ambiguous-tool`, is something else: a tool several `run` actions
run.)

A tool resolved from the host has paths only for the names its
`provide host` lists. Another name it provides (`rustc`, when
`rust.cargo` came from the host) is looked up on the invoking `PATH`,
shim directories left out, and is an error naming the tool when it is
not there.

### `relmap tools path [NS.TOOL | EXE]... [--no-install] [--json]`

Resolves each named tool, or with none every used tool, exactly as a
run does (it installs what a recipe provides unless `--no-install`,
and writes the local lock), and prints one line per executable:

    exe cargo tool rust.cargo version 1.94.1 provenance store:784c9bc9… path /home/user/.cache/relmap/store/v1/entries/…/bin/cargo

`--json` writes the E6 tool record with `"bins"` (`28_contract.md`).

### `relmap tools exec [--plain] EXE [--] ARGS...`

Runs the executable the map resolves for `EXE`, from the nearest root
at or above the current directory, in the current directory, and exits
with its exit code. relmap replaces itself with the tool (`exec`), so
signals and the terminal are the tool's.

The tool gets what a task of that tool gets from the store
(`Store::task_env`, existing): `PATH` led by the tool's directories
and those of the tools it `needs`, the tool's `env` set, its
`env-drop` removed, and each `cache` variable pointing at the cache
directory relmap's runs use. For `rust.cargo` that is
`CARGO_TARGET_DIR` at the checkout's cache in the store, so `cargo
build` from a shell and `relmap check` share one build directory
instead of compiling twice. `--plain` sets none of it but `PATH`.

Nothing else of a task's environment applies: no credential
withholding, no `NO_COLOR`, no `TMPDIR`. This is the caller's own
command.

relmap's own failures exit 3 with one `relmap:` line on stderr, never
1 or 2, which belong to the tool.

### `relmap tools shims --out DIR [--root DIR]... [--roots PATTERN]...`

Writes into `DIR`, creating it:

- a marker file `.relmap-shims`;
- per executable name any tool of the named roots provides, an
  executable file `NAME`:

      #!/bin/sh
      exec '/abs/path/to/relmap' tools exec --shim 'NAME' -- "$@"

  with the absolute path of the relmap that wrote it;

- nothing else, and it removes shims of names no root provides any
  more. A file in `DIR` that is not a shim it wrote is left alone and
  reported, as `hook install` treats a foreign hook.

It refuses a `DIR` that exists, is not empty and holds no marker.

A host-only tool gets no shim. relmap's core library declares `grep`,
`find`, `sh`, `python3` and `npm` as tools with `provide host` alone;
a shim for them would route every `grep` on the machine through relmap
to hand back the host's own executable. A name gets a shim only when a
tool providing it has a provider relmap can deliver from (`provide
recipe` or `provide env`). `tools exec` and `tools path` still resolve
a host-only tool when asked by name. (Added while building: by the first design, the shim set of relmap's
own map would have held `sh`.)

Re-run it after a root is added or a map gains a tool; devenv runs it
after `tools install`.

### `--shim`: what a shim does when the map has no answer

`tools exec --shim NAME` differs from `tools exec NAME` in one case.
When the current directory is in no root, or the root's map provides
no executable of that name, it runs the next `NAME` on `PATH` after
the shim directories, and fails only when there is none:

    relmap: cargo: no map at or above /home/user/devenv provides it, and no other cargo is on PATH

Falling through is not a matter of taste here. Of the five repositories
attached to the session this was verified in, three have no `map/`
(Rig, toolkit-go, devenv). With the shim directory first on `PATH`, a
shim that failed outside a root would break `cargo` and `go` in all of
them.

Inside a root whose map does provide the name, a tool that cannot be
had is an error, never a fall-through: running another version
silently is what the shims exist to prevent.

### Keeping the host probe away from shims

`provide host` must never resolve to a shim, or a shim calls itself.
The store keeps the invoking `PATH` once (`Store::open`) and uses it
for every host lookup and probe. On opening, it drops every directory
that holds a `.relmap-shims` marker from that copy. `tools doctor`,
the lock's `host:` provenance and a recipe's installer `PATH` then
never see a shim, with no environment variable to forget.

The tool a shim starts keeps the shim directory on its own `PATH`:
what it starts by name still gets the pinned version.

### What a call costs

A shim adds a shell start (3 ms here) and relmap's own work. Resolving
through the map is too slow to pay on every call: loading relmap's own
map takes 0.17 s (`tools list`), and resolving every used tool with
its probes took 13.8 s (`tools doctor`).

So `tools exec` keeps a per-checkout answer file in the store, beside
the checkout's caches: `exec/co-<KEY>.json`, `KEY` the checkout key
the caches use. It holds, per executable name: the tool, the path, the
environment to set and drop, and the `PATH` directories; and a stamp:
relmap's version, the invoking `PATH` with shim directories removed,
and the path, size and modification time of every file the answer was
derived from (each document under `map/` and `map.local/`,
`sources.kdl`, every pin file a tool reads such as
`rust-toolchain.toml`, and the store marker of each entry).

- Stamp unchanged: `exec` straight from the file. Target: under 10 ms
  over a direct exec, measured in the fixture suite's stress script.
- Anything changed, or no file: resolve as a run does, rewrite the
  file, then `exec`.

The local lock cannot serve as this file: it records no executable
(`10_verified.md`, row 9). `store gc` removes the answer file of a
checkout that is gone, as it removes that checkout's caches.

## devenv

Puts the shim directory first on `PATH` in `env.sh` for every shell
and agent, and drops repository tools (biome, ruff, taplo, rumdl,
shellcheck, shfmt, hadolint, golangci-lint, …) from its mise list.
mise keeps the personal toolbox.

## Verification

- two roots pinning different versions of one tool: the shim runs the
  right one in each, and `--version` shows it;
- outside any root, and in a root without that tool: the next
  executable on `PATH` runs; with none, the message above, exit 3;
- a shim directory first on `PATH`: `tools doctor` reports the real
  host executable and `host:` provenance never names the shim
  directory;
- `tools exec cargo -- build` and a `check` task use the same
  `CARGO_TARGET_DIR`; `--plain` does not set it;
- a name two used tools provide at different versions: `RELMAP-REQ019`;
- editing a pin file invalidates the answer file; an untouched
  checkout does not resolve again (count the probes);
- the latency target.
