# The serving interface

## A6. `tools path` serves a request

`relmap tools path` already prints, per executable, the absolute path
of the tool the map resolves, installing it first (`tools_and_store.md`
in the usage profile). Serving is that verb with a carried library and
a range, and without the need for a map:

    relmap tools path --library FILE|- [--library …] NS.TOOL[@RANGE]...
                      [--root DIR | --no-root] [--refresh] [--offline] [--frozen]
                      [--no-install] [--verify full] [--json]

- `--library FILE` reads a carried library from a file; `-` from
  standard input (at most once). Repeatable; two libraries of one
  namespace are refused. A request names a tool of a library passed;
  with no `--library`, the verb is what it is today.
- `NS.TOOL@RANGE`: the range syntax of `30_resolving.md`. Every
  executable of the tool is printed; `NS.TOOL@RANGE:EXE` names one.
- **The root.** By default the nearest root at or above the current
  directory, as `tools exec` finds it; `--root DIR` names one; with no
  root found, or `--no-root`, the request is served from the store
  alone and nothing is locked. Inside a root, the map is read only for
  the lock's place and, under A8, its narrowing;
  a map that does not read refuses the request (exit 3), as
  `tools exec` does, since the lock it would write cannot be placed.
- `--refresh`, `--offline`, `--frozen`, `--no-install` mean what they
  mean for `tools install` (`30_resolving.md`).

It never probes the served tool's version to decide anything: the
version is the one resolved, and the bytes are the ones checked. A
probe is run only by `tools doctor`.

### Output

One line per executable, as `tools path` prints today, all requests
resolved before the first is printed:

    $ relmap tools path --library - webprobe-browsers.lightpanda <lib.kdl
    exe lightpanda tool webprobe-browsers.lightpanda version 1.0.4 provenance store:2f9a0c41d3e7b6a8c5f1e09d7b2a4c6e path /home/me/.cache/relmap/store/v1/entries/served/1.0.4/linux-x64-gnu/2f9a0c41d3e7b6a8c5f1e09d7b2a4c6e/bin/lightpanda

`--json` writes the `relmap-tools/1` stream: the header, then one
`tool` record per request, the fields of today with these added
(additive, so the schema stays `/1`):

| Field      | Type           | Meaning                                                                                                                          |
| ---------- | -------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `request`  | string or null | the request as written, `NS.TOOL@RANGE`; null for a tool the map resolves                                                        |
| `range`    | string or null | the effective range (`30_resolving.md`)                                                                                          |
| `chosen`   | string or null | `locked`, `installed` or `listed`: which step of the rule served it                                                              |
| `library`  | object or null | `{"name","digest"}`: the carried library's profile name and the SHA-256 of its bytes                                             |
| `prefix`   | string or null | the entry's directory                                                                                                            |
| `fetches`  | array          | `{"url","sha256","bytes","origin"}` per download the entry was built from; `origin` never `tofu` for a request                   |
| `verified` | object or null | `{"paths","files","bytes","seconds"}`: the paths rehashed, the files compared, the bytes hashed and the time (`40_integrity.md`) |
| `hold`     | string or null | the entry's hold file (below)                                                                                                    |

and each element of `bins` gains `"sha256"`. A consumer reads `bins`,
`fetches` and `hold`; `state` and `cause` say why when it is not `ok`.

```json
{"type":"header","schema":"relmap-tools/1","query":"tools path","root":"/home/me/stadga","platform":"linux-x64-gnu","store":"/home/me/.cache/relmap/store/v1","map_local":[]}
{"type":"tool","name":"webprobe-browsers.chrome","request":"webprobe-browsers.chrome","range":"*","chosen":"locked","library":{"name":"webprobe-browsers","digest":"sha256:5e0c…"},"used":false,"pin":null,"pin_source":null,"state":"ok","version":"156.0.8078.73","provenance":"store:047d…","key":"047d…","prefix":"/home/me/.cache/relmap/store/v1/entries/served/156.0.8078.73/linux-x64-gnu/047d…","bins":[{"name":"chrome","path":"/home/me/…/047d…/chrome","sha256":"…"}],"fetches":[{"url":"https://storage.googleapis.com/chrome-for-testing-public/156.0.8078.73/linux64/chrome-linux64.zip","sha256":"c51c24f0126534aaf6d21d1f85b8e243934b3951989dbb59a1f8aab8e32b20c1","bytes":201336602,"origin":"pinned"}],"verified":{"paths":1,"files":301,"bytes":302742856,"seconds":0.27},"hold":"/home/me/.cache/relmap/store/v1/entries/…/047d….hold","installed":false,"size":201336602,"seconds":0.48,"cause":null,"detail":null,"notes":[],"inputs":null,"hints":[],"outside_runs":false}
```

### Exit codes

| Code | When                                                                                                                                                                                                                                                                                                                                                                                                                                   | Prints a path |
| ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------- |
| 0    | every request served                                                                                                                                                                                                                                                                                                                                                                                                                   | yes, all      |
| 2    | the request is malformed: an unknown flag, a malformed range, a moving name as a range, a `--library` that cannot be read, does not vet as a carried library (A1), or does not declare the tool named, two libraries of one namespace                                                                                                                                                                                                  | no            |
| 3    | a request cannot be served: no version in the effective range (`RELMAP-TOOL017`), none for this platform (`TOOL001`), offline with nothing to serve (`TOOL004`), a lock that differs under `--frozen` (`TOOL005`), a digest or size mismatch (`TOOL006`), an entry that fails its check twice (`TOOL007`), an untrusted digest (`tool-digest-untrusted`), the store (`TOOL010`), a licence (`TOOL014`), a root whose map does not read | no            |

Never 1: serving judges nothing. Plain output under exit 3 prints no
line on stdout, and one `error[RELMAP-…]: NS.TOOL: CAUSE` diagnostic
per failed request on stderr; `--json` writes every record, served or
not, and the exit is still 3. **No path is printed unless every request
was served**, so a consumer that reads stdout on a non-zero exit finds
nothing to launch: under `--json` a served request's record then has
`state` `ok`, an empty `bins`, a null `prefix` and `hold`, and a note
that its path is withheld (settled when built). A root whose map does
not read is `RELMAP-TOOL011`, exit 3. The carried library's
restrictions are `RELMAP-RUN046` (`carried-library`) and an untrusted
digest `RELMAP-TOOL021` (`tool-digest-untrusted`), the numbers after
main's.

Every refusal carries a code, so a consumer never matches a message.
One refused before anything is served (exit 2, or 3 for a root whose
map or lock does not read and a store that cannot be opened) has no
`tool` record; under `--json` it is a header and one `refusal` record
per diagnostic: `{"type":"refusal","code","rule","message","request",
"tool","library","exit"}`. Its codes: `RELMAP-REQ040`
(`namespace-undeclared`: no library passed, nor a built-in one,
declares the namespace), `RELMAP-REQ041` (`tool-undeclared`: the
namespace's library does not declare the tool), `RELMAP-REQ042`
(`malformed-request`: no `NS.TOOL[@RANGE][:EXE]`, a moving name or no
range after `@`, no request, two libraries of one namespace, flags that
clash), `RELMAP-REQ043` (`library-unusable`: a library that does not
read, does not read as a carried library or holds no single profile)
and `RELMAP-RUN046` (a restriction broken), at exit 2;
`RELMAP-TOOL010`, `TOOL011` and `TOOL013` at exit 3. A request read and
not served is its `tool` record, whose `code` is the `RELMAP-TOOL*`
code stderr says it with, null when it was served.

What a consumer does with each, recommended to every consumer and
required of webprobe (`70_migration.md`):

- relmap not found (no `RELMAP_BIN`, no `relmap` on `PATH`): its own
  install, as without relmap;
- 0: the path;
- 3: refuse, naming relmap's cause; never another build silently;
- 2: its own fault (a library it built wrongly): an internal error.

### Concurrency

- **Installing.** As today: the installer holds the entry's lock while
  it fills a staging directory and completes the mark; a second request
  for the same entry waits for it (`waited for another installer`) and
  then serves it. A5's key makes that one lock for every declaration of
  the same bytes.
- **Choosing.** Step 2 reads completed marks only; two requests racing
  to install different versions in range each serve their own, both
  valid, and the next request prefers the newer.
- **The lock.** Written as today: read, merged by tool and platform,
  renamed into place under its guard, held only while it is written.
  So a request from inside a task, while the run that started the task
  goes on, writes it safely (`10_verified.md`, row 8).
- **Using.** A path stays valid after relmap exits, so the consumer,
  not relmap, holds the entry while it runs: it opens the `hold` file
  of the record and takes a shared `flock` on it until it no longer
  needs the path. This is webprobe's own `.inuse.lock` convention
  (`10_verified.md`, row 12), moved to the store.

### Garbage collection

Served entries are entries, collected by `store gc` by its rules (not
used for 30 days, then least recently used past `--max-size`), with two
additions:

- each serve stamps the entry used, as a run does, so `store ls` and
  `gc` see a browser used yesterday by a shell's `webprobe doctor`;
- `gc` takes the `hold` file exclusively without waiting, and leaves an
  entry it cannot take (`busy entry …`), as it leaves a busy cache.

It still never removes an entry the local lock of the root it runs in
records. An entry only an unrelated repository's lock records can be
collected, as today; the next request there installs it again, or under
`--offline` refuses.

## A7. A task that calls relmap uses the run's store

A task given relmap's executable by `env RELMAP_BIN "{relmap}"` gets
`RELMAP_STORE` set to the store of the run, unless the action or the map
sets it. Today a task loses the caller's `RELMAP_*` variables, so
webprobe, run by a task of a run whose store was moved
(`RELMAP_STORE=/scratch/store relmap test`), would ask a relmap that
opens the default store and install a second copy there. With A7 the
nested request and the run see one store.

## How a consumer asks, in full

webprobe, resolving its light class with no override given:

```sh
"${RELMAP_BIN:-relmap}" tools path --json --library - webprobe-browsers.lightpanda <<'EOF'
…the carried library webprobe embeds…
EOF
```

then, on exit 0: take `bins[0].path`; check `fetches[0].sha256`
against its manifest's entry for the platform (the identity of the
build, so its recorded capabilities apply); take a shared lock on
`hold` for the run; launch. `webprobe doctor` makes the same call and
reports the record, from any directory, inside a relmap run or not.
