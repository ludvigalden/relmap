# Migration

## #54: merge as an interim — recommended

#54's library (`$relmap/profiles/webprobe/tools.kdl`) is **an interim,
not reworked to this design.** It is merged as it is, and retired when
serving and a webprobe that asks for it are both released.

Why not rework #54 into the design:

- The design is several changes to `tool-store`, the schema, the CLI
  and the records (`60_fit.md`), and it needs a webprobe release to be
  of use. #54 is two files and works with what relmap has, so a
  repository waiting for browsers can take them from the store now.
- #54 is the only branch for relmap work at present; holding it open
  through the whole design holds every other relmap change behind it.
- The interim costs little to retire: one built-in library, imported
  by one repository (Stadga).
- #54's library is the first draft of the carried library: the same
  recipes and digests, moved to webprobe with `versions recipes` and
  `bytes` added (`20_declaring.md`).

Retiring it: once serving ships, `vet map` warns on an import of
`$relmap/profiles/webprobe/tools.kdl`, naming the replacement; the
library is removed one minor version later, with a change record of
category `removed`. Its declaration of `webprobe.webprobe` (from the
host, with its build hint) stays, as the place a map pins webprobe, and
under A8 says `carries-library`.

This design is committed on #54's branch so that it lands with the
interim it replaces.

## The order of work

| Step | Repository | Work                                                                                                                       | Worth on its own                                                        |
| ---- | ---------- | -------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| 0    | relmap     | #54 merged: the interim                                                                                                    | Stadga's browsers from the store, wired by an action's `env`            |
| 1    | relmap     | A2, A4 and A5 (schema, integrity, content key), then A1, A3, A6 and A7 (serving), with their `context/` pages and fixtures | any program can be served a checked path, from any directory            |
| 2    | webprobe   | the carried library, the served source, doctor, install (below); released                                                  | `webprobe doctor`, runs and readiness probes all see the store's builds |
| 3    | Stadga     | adopts (below); #54's library is deprecated                                                                                | the browser wiring leaves Stadga's map                                  |
| 4    | relmap     | #54's library removed; A8 and A9 when their triggers come                                                                  | —                                                                       |

Step 1's verification, as fixtures (the suite's conventions):

- a carried library on standard input, a request with and without a
  range, outside any root and inside one: the path, the record, the
  lock written only inside;
- the rule's three steps: a locked version kept while a newer one is
  installed; the newest installed preferred to a newer listed; listed
  when nothing is installed; `--refresh` taking the newest;
- an empty intersection (`accept` against a request) refused before
  any fetch, exit 3, no path printed;
- two namespaces declaring the same download: one entry (A5);
- a carried library with a `run` step, a `provide host` or a fetch
  with no digest: refused at vet, exit 2;
- a byte changed in a served entry: rebuilt once and served; changed
  again in the download cache too: `TOOL007`, exit 3, no path;
- a wrong `bytes`: `TOOL006` before the hash;
- `--offline` with the entry, with only the download, with neither;
- `store gc` with the hold file held: `busy entry`, kept;
- a task given `{relmap}` under a moved store: one entry.

## What webprobe adds

1. **The carried library, from its manifest.** Its build generates the
   library from `browsers.manifest.json` (one recipe per entry, the
   entry's `url`, `sha256` and `size` as `fetch`, `sha256` and `bytes`)
   and embeds it; a fixture checks that every manifest entry is in it,
   byte for byte. `webprobe relmap-library` prints it, for debugging
   and for A8. The manifest stays the one place the pins live.
2. **A third source of a browser, `served`,** beside `override` and
   `managed`. With no override given, webprobe asks relmap
   (`RELMAP_BIN`, else `relmap` on `PATH`) as `50_serving.md` shows,
   checks the served download's SHA-256 against its manifest's entry
   for the platform (so the build's identity, and with it the
   capabilities webprobe recorded for that version, rest on the
   download's digest and not only on the `--version` the binary
   reports, as for an override today), holds the `hold`
   file shared for the run, and records `"source":"served"` with
   relmap's record in `run.json`.
3. **Its failure modes.** relmap not found: the managed install, as
   today. relmap's exit 3: a refusal that names relmap's cause (a new
   `browser-served-refused`), never the managed install in its place,
   as an invalid override is never replaced today. relmap's exit 2: an
   internal error.
4. **`doctor`** reports `served:light` and `served:full` with relmap's
   verdict and cause, from any directory, and the managed root as today.
5. **`browsers install`** asks relmap to install (`tools path`, its
   output discarded) when relmap is found, so a CI image prefetches
   through the same call; `--artifact` and the managed root remain for
   hosts without relmap.
6. **The variables** `WEBPROBE_LIGHT_BINARY` and `WEBPROBE_BROWSER_PATH`
   keep their meaning: an explicit override, first.

Whether served comes before managed when both are present, and whether
a served build may have what webprobe realises over its managed install
alone (a client certificate's or a forced extension's policy), are
webprobe's to rule (`90_open-questions.md`).

## What Stadga changes

At step 0 (the interim):

- `import "$relmap/profiles/webprobe/tools.kdl"`; pin `webprobe.webprobe`;
- the actions that run webprobe
  `needs-tool webprobe.lightpanda webprobe.chrome` and set `WEBPROBE_LIGHT_BINARY` and
  `WEBPROBE_BROWSER_PATH` from `{tool.lightpanda}` and `{tool.chrome}`;
  the readiness probe that runs `webprobe doctor` gets the same two
  variables;
- the manual download handed to `webprobe browsers install --artifact`
  goes.

At step 3:

- the two variables, the `needs-tool` and the browsers' import go; the
  actions that run webprobe declare `env RELMAP_BIN "{relmap}"`, so
  webprobe's request uses the run's relmap and store (A7);
- the pin of `webprobe.webprobe` is what fixes the browser builds, and
  moves with webprobe's releases;
- `webprobe doctor` from a shell sees what a run sees.

Stadga's Spectral is untouched by either step (`60_fit.md`).

## devenv

Nothing at step 1. An agent profile's lightpanda (0.3.3 today, another
version than webprobe's) can later be served the same way from a
carried library of its own; the two versions coexist in the store, and
a range both accept shares one entry (`30_resolving.md`).
