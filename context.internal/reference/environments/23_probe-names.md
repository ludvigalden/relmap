# E2a. Names a probe does not claim — built 2026-11-25

Amends E2 (`22_tools.md`, "Which tool an executable name means"). The
question of core against ecosystem precedence stays with the owner
("What stays").

## Today (verified)

A tool provides the names its `provide host` nodes list; a `provide
host` that lists none, and a `provide env`, provide the first word of
the `version` probe, else the tool's short name (`Store::executables`).
So every host-provided tool provides at least one name, whether or not
it has an executable of its own.

JobSeek declares two Python packages, `jobseek.python-docx` and
`jobseek.pyyaml`, as host tools whose probes run `python3 -I -c
"import …"`. Both claim `python3`, beside `core.python3`. Nothing uses
any of the three in a run, so the declared step decides, finds three
candidates, and refuses a bare `python3` with `RELMAP-REQ019`; the shim
exits 3. JobSeek#11 and Rig#32 worked around it with `configure
core.python3 { outside-runs #true }`, which moves `core.python3` to the
in-use step where it stands alone. JobSeek#11 also declared `needs
core.python3` on both packages.

The packages have no `python3` of their own: the interpreter is the
program their probe runs, and their tasks get it from the tool they
need. The name was claimed by the default, not by anything the map
said.

## Design

Two parts, both built.

### A tool that needs the name's provider does not claim it

The default name (the probe's first word, else the short name) is left
out of a tool's names when a tool it `needs`, directly or through
others, provides that name. `jobseek.pyyaml` needs `core.python3`,
which provides `python3`, so `pyyaml` claims nothing, and a bare
`python3` means `core.python3` with no `outside-runs`.

- Only the default is dropped. A name the map lists (`provide host
"python3"`) or a recipe's `bin` stays claimed: the author said so, and
  a collision then is a real one.
- The needs are followed transitively, as they are for a task's PATH.
  The names compared are each needed tool's declared names, before this
  rule applies to it, so a chain of packages over one interpreter drops
  the name at every link, and a `needs` cycle cannot recurse.
- Nothing about resolution changes: the tool still finds and probes the
  program on PATH, and `tools path NS.TOOL` prints it under the tool.

This is the rule the declarations already imply. `needs` says "this
tool runs on top of that one", which is the reading under which the
probe's program belongs to the other tool.

### `names=#false`: a provider that gives no name

`provide host names=#false` (and `provide env "VAR" names=#false`) says
outright that the tool provides no executable outside a run. The rule
above cannot cover a tool that needs no other tool: a library probed
through `pkg-config --modversion`, a component probed through `sh -c`.
Without it, such a tool claims `pkg-config` or `sh` and collides with
`core.sh`, or takes the name where nothing else declares it.

Spelling. An empty argument list already means the default, so it
cannot also mean none. KDL v2 has no `#none`, and `#null` reads as
"unset". A boolean property matches `relocatable=#false` on the same
node and the `outside-runs #true` style of the tool. It is read by host
and env; on a recipe, whose names are its `bin` nodes, it is
`RELMAP-RUN018`, and so is `names=#false` beside listed names, which
would say two things at once.

### Why both

The rule fixes JobSeek's map as JobSeek#11 wrote it, with no new
syntax, and makes `needs` do what a reader of the map already assumes.
The property covers what `needs` cannot express. Neither replaces the
other, and neither keeps an old path: the default name is still the
default for a tool that needs nothing and says nothing.

## What stays

Two tools that each provide a name of their own still collide. In Rig,
`core.python3` and `python.python` both provide `python3`, neither
needs the other, and Rig#32's `outside-runs` line is still what settles
it there. Whether a core tool should win over an ecosystem tool for one
name is the open precedence question; this change does not answer it.

Once released, JobSeek#11's `outside-runs` line is no longer needed
for `python3` to resolve. It can stay, since it also has `tools
install` and `tools doctor` take the interpreter, or go.

## Verification

Fixture cases in `tests/fixtures/cases/run-exec.kdl` (the last in
`tests/fixtures/cases/tern-invalid-2.kdl`), over
`tests/fixtures/run/exec/variants/`:

- `env-tools-path-package-needs`: an interpreter and two packages that
  need it, nothing in use; a bare `interp` resolves to the interpreter
  (`REQ019` with the relmap before this change);
- `env-tools-path-package-by-tool`: the package, named by `NS.TOOL`,
  still resolves through the interpreter;
- `env-tools-path-package-unnamed`: a package with `names=#false` and
  no `needs` claims nothing;
- `env-tools-path-interpreters-ambiguous`: two interpreters still give
  `REQ019`, naming the two interpreters and not the package;
- `invalid-run-provider-shape`: `names=#false` beside names, and on a
  recipe, are `RUN018`.

On a copy of JobSeek's map without the `configure core.python3` block,
`relmap tools path python3 --no-install` printed `core.python3` and
exited 0; the released relmap 0.6.0 exited 2 with `REQ019`. With the
packages' `needs` replaced by `names=#false`, it also exited 0.
