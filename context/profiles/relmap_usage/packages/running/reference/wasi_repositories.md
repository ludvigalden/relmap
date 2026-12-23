# A WASI-first Rust repository's map

A repository that ships Rust as WebAssembly for the WASI preview 1
target declares four things in its map: the build, a fixture lane run
under Node, a lane under a real runtime, and a check that its
`Cargo.lock` takes kdlith from one revision. Two maps are worked
examples of the first two: kdlith's (`map/run.kdl`, actions `wasi`,
`wasi-fixtures` and `wasi-closure`) and ctxmod's (`map/run.kdl`,
actions `wasi`, `wasi-library`, `wasi-fixtures` and
`wasi-library-fixtures`). Read them beside this page.

## The `wasm32-wasip1` build

A `kind=build` action on `rust.cargo` that fixes its target as an
option, so `rust.check` and the native builds keep theirs. Both
examples have this shape:

    action wasi kind=build tool=rust.cargo {
        on repo
        exclusive "cargo-build-dir"
        label "wasi"
        option target about="The target the build is for" fixed="wasm32-wasip1"
        run "cargo" "build" "--locked" "--release" "--message-format=json" \
                "--target" "{option.target}" "-p" "ctxmod" {
            ok 0
            findings 101
            parse rust.diagnostics
            capture key="target.name" value="executable" {
                where "reason" equals="compiler-artifact"
                where "executable" exists=#true
            }
        }
    }

The `wasi` label keeps the build out of a plain `relmap check`; it runs
on request, `relmap run kdlith.wasi --with wasi`. The `capture` names
the built `.wasm`, which the lanes below receive as
`{capture.wasi.NAME}`. kdlith's `wasi` also sets
`CARGO_PROFILE_RELEASE_*` variables through `env` lines (opt level
`z`, LTO, stripped symbols, one codegen unit, `panic=abort`), so the
size profile is the WASI build's alone. ctxmod's `wasi-library` is the
same action for a reactor, a module a host instantiates once and calls
many times.

kdlith's `wasi-closure` is a `kind=lint` action with no tool: code
that compiles for `wasm32-wasip1` but fails only when run is flagged
unless it is gated or carries a `// wasi-closure: gated` marker. A
repository with such code may declare its own.

## The `node:wasi` fixture lane

A `kind=test` action on `node.node`, `needs` the build and the native
fixture harness, which a launcher script runs against the module.
kdlith's `wasi-fixtures`:

    action wasi-fixtures kind=test tool=node.node {
        on repo
        label "wasi"
        attach "tools/kdlith-wasi" "tests/tools/kdlith-wasi"
        run "sh" "tests/tools/kdlith-wasi/fixtures.sh" \
                "{capture.wasi.kdlith-wasi}" "{capture.bins.kdlith-fixtures}" \
                "tests/fixtures" ... {
            ok 0
            findings 1 101
            parse rust.libtest-json path="tests/fixtures/{name}"
        }
        needs kdlith.bins kdlith.wasi
    }

The launcher, `tests/tools/kdlith-wasi/kdlith-wasi.mjs`, builds a
`WASI` from `node:wasi` (`version: "preview1"`), preopens the host
filesystem whole (`preopens: { "/": "/" }`), passes the working
directory as `PWD` and lets the standard streams through, so the
harness reads them from the module itself. A module that cannot be
loaded exits 2; a trap while it runs exits 101, as a native panic
does. ctxmod's `wasi-fixtures` is the same lane over its own scenario
suite (`tests/tools/ctxmod-wasi`). Run it with the build:
`relmap run kdlith.wasi-fixtures --with wasi`.

## The real-wasmtime lane

Not provided yet. relmap serves the runtime, as the tool
`wasm.wasmtime` (profile `wasm`, pinned at 51.0.1, with `wasm.wasm-opt`
beside it for size work) and an action `wasm.wasmtime-run`, which runs
`wasmtime` with the arguments given after `--`. No library action runs
a fixture suite under it, and neither example map has such a lane:
ctxmod's scenarios use a Node stand-in for wasmtime. A map that wants
one declares a `kind=test` action of its own, as above, over
`wasm.wasmtime`. Two limits come from the tool's recipe notes:
`--dir HOST[::GUEST]` has no read-only form (a `::ro` suffix is
accepted and restricts nothing; checked against 51.0.1, the newest
release, and wasmtime's main on 2026-12-12), so a read-only preopen is
the embedding API's or the host's to enforce; and a trap, a timeout or
exhausted fuel exits 134.

On Linux the host can enforce it without privileges: run wasmtime in a
new user and mount namespace, with the input directory bind-mounted
onto itself and remounted read-only, so the kernel refuses every write
the guest makes there, whatever wasmtime grants:

```sh
unshare -rm sh -c '
    mount --bind "$1" "$1" && mount -o remount,bind,ro "$1" &&
    exec wasmtime run --dir "$1::/input" guest.wasm
' sh "$PWD/input"
```

The fixture case `wasi-read-only-preopen` (`tests/fixtures/cases/run-wasi.kdl`)
runs the served wasmtime on a guest that creates a file in its preopen:
created under a plain `--dir` and under `::ro`, refused under the
read-only bind mount. Where unprivileged user namespaces are off, or
off Linux, a host that needs a read-only input copies it into a scratch
directory, preopens that, and copies the results out.

## Placing sources: `relmap sources place`

When a schema's `kdlith.lock` pins trees, kdlith never fetches them.
The action `kdl.kdlith-sources` (kind `install`, on in the `kdl`
profile, selecting each `kdlith.lock`) probes with `relmap sources
verify` and installs with `relmap sources place`, which writes each
tree into `map.local/kdlith-store`, checked against its pin. An action
that reads the store says `needs kdl.kdlith-sources`. The action
provisions: `relmap check`, `relmap test` and `relmap install` place
the trees where the probe does not hold, and so does the pre-commit
hook, so a fresh checkout's check needs no install step. Under
`--no-install` the action that needs them is withheld instead (skipped
as `needs-install`, exit 3), naming `relmap install --only
kdl.kdlith-sources`. `relmap install
--offline` skips the install as `network-denied`; `relmap sources place
--offline` places from the fetch cache, and `--repair` replaces a
store tree that is not its pin. `verbs.md` ("Sources kdlith reads")
has the flags and exits.

## The shared-pin check

Cargo takes two git revisions of one repository as two sources and
never refuses them, so a repository that links crates built against
kdlith must see to it that its own lock holds one kdlith revision.
relmap has no cross-repository check; the lock states it. This
`kind=lint` action on `core.sh` reads the committed `Cargo.lock` and
reports each kdlith source line when more than one revision appears:

    repo fx {
        area "Cargo.lock"
        import "$relmap/profiles/core/tools.kdl"
        import "$relmap/profiles/rust/profile.kdl"

        action kdlith-one-rev kind=lint tool=core.sh {
            about "Holds Cargo.lock to one kdlith revision"
            on files {
                classes rust-lock
            }
            check "sh" "-c" #"st=0; p='^source = "git+https://github.com/ludvigalden/kdlith?'; for f; do n=$(grep "$p" "$f" | sed 's/.*#//' | sort -u | wc -l); if [ "$n" -gt 1 ]; then grep -n "$p" "$f" | sed "s|^|$f:|"; st=1; fi; done; exit $st"# \
                    "sh" "{files}" {
                ok 0
                findings 1
                parse core.matched-lines rule="kdlith-one-rev" severity=error \
                        message="Cargo.lock takes kdlith from more than one revision"
            }
        }
    }

On a lock with two kdlith revisions, `relmap check --only
fx.kdlith-one-rev` exits 1 with an error on each source line
(`Cargo.lock`, lines 6 and 11); on a lock with one it reports the task
`clean` and exits 0. Change the URL in `p` for another git dependency.
`rust.lockfile` keeps the lock true to the manifests, so the check
reads the manifests' truth.
