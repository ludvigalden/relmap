# Owned files

Everything relmap writes into the tree other than version files is an
**owned file**: `.gitignore`, `.gitattributes`, `.editorconfig`, a
tool's configuration (`biome.json`, `rustfmt.toml`, `.prettierrc`), a
`tsconfig.json` per package. One
declaration, one lifecycle (`relmap files`), one drift check (the
`files` task of `relmap check`), one diagnostic family
(`RELMAP-FILE0xx`).

## Declaring a file

```kdl
// library
file biome-config format=jsonc default=off {
    about "Biome's settings"
    path "biome.json" "biome.jsonc" ".biome.json" ".biome.jsonc"
    for node.biome
    content #"""
        {
          "$schema": "https://biomejs.dev/schemas/{tool.node.biome.version}/schema.json",
          "formatter": { "indentWidth": "{style.indent-width}", "lineWidth": "{style.line-width}" }
        }
        """#
}

// repository map
enable node.biome-config
configure node.biome-config {
    merge #"{ "linter": { "rules": { "style": { "noNonNullAssertion": "off" } } } }"#
    append "/files/includes" "!**/routeTree.gen.ts"
}
```

- A file is named in its document's namespace (`node.biome-config`).
  Its name shares one space with actions (a file and an action of one
  namespace cannot share a name) and with tools (`RELMAP-RUN006`).
  `enable`, `disable` and `configure` name a file as they name an
  action; a file declared `default=off` is in effect only where the map
  enables it.
- `path "P"…`: alternatives, in the order the tool reads them, relative
  to the repository root (or to the unit's root, below). The first that
  exists is the file; with none, the first is written. Two that exist
  together are `RELMAP-FILE013`: the tool reads one of them only.
- `each units|workspaces { kinds K… }`: one file per unit or workspace of
  the kinds; its paths are relative to that root, and `{unit.root}`,
  `{unit.id}`, `{unit.name}`, `{unit.kind}`, `{workspace.root}`,
  `{workspace.kind}` and `{to-root}` (the relative path from the unit to
  the repository root) expand in its content. Its `when` conditions are
  tested at each root; a configure's `unit` blocks give single units
  operations of their own, or no file (Per-unit operations, below).
- `for NS.T` or `for NS.A`: the tool or action the file configures. The
  file is in effect only while that tool or action is, unless the map
  enables the file itself; `relmap files explain` shows the link, and
  the action finds the file through its own `config` names.
- `commit #true` (default) or `#false`. An uncommitted file is written
  by every run verb, when missing or stale, before it plans, saying
  what the write removed and added (and, under `--json`, the whole
  diff in a `write` record); `relmap plan` lists the write as a task
  of its own with the same summary. `--no-owned-writes` leaves it as
  it is and reports it as not current (`RELMAP-FILE001`).
- `header "TEXT"`: comment lines at the top of a file rendered whole, in
  formats that have comments. The built-in libraries write none.
- `when "COND"` (repeatable; all must hold): `units KIND`, `workspaces
KIND` (one exists), `file PATH`, `var NAME` (a `var` of the file
  yields a value), `tool NS.T` (an action in effect runs it), `style`
  (the map declares a `style`), `json|toml|yaml FILE POINTER
[equals=VALUE]` (a missing file or member is false); each optionally
  after `not`. Conditions read declarations and named files, never the
  classified tree. A condition that does not read is `RELMAP-FILE008`.
- `var NAME { read …; default … }`: a value read as an action's `var` is,
  at the file's root.

## Formats

| `format=`                    | Written as                                                           | Current when                                           | Changed in place                                                                |
| ---------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------- |
| `json`, `jsonc`              | JSON, members in order                                               | the values are equal                                   | yes: members replaced, added after their neighbour, removed with their comments |
| `toml`                       | TOML, keys in order                                                  | the values are equal                                   | yes: values replaced with their comments, keys added to their table             |
| `yaml`                       | YAML block style after `---`                                         | the stream holds one document and its values are equal | no: rendered whole                                                              |
| `ini`                        | `key = value`, sections                                              | the values, as text, are equal                         | no                                                                              |
| `editorconfig`               | `.editorconfig` sections                                             | as `ini`                                               | no                                                                              |
| `lines`                      | one entry per line                                                   | the bytes are equal                                    | —                                                                               |
| `text`                       | a template                                                           | the bytes are equal                                    | —                                                                               |
| `gitignore`, `gitattributes` | computed from declarations (`git_files.md`), then the file's `lines` | the bytes are equal                                    | —                                                                               |

Structured files are compared by value: a formatter collapsing an array
onto one line, reordering keys or rewriting an inline object is not
drift. An integer and a float are different values (`90` is not `90.0`),
and every document of a YAML stream counts: a second document is drift. A file rendered whole is then formatted by the format action
that formats it today (its fix form, over that file alone), so it takes
the repository's layout.

## Layers and operations

A file's operations come from its declaration, then from every
`configure` that names it, lowest layer first: library (core <
ecosystem < structure) < `map/` < `map.local/`. Operations apply in the
order written.

| Operation                                         | Formats                               | Effect                                                                                                                                                                                       |
| ------------------------------------------------- | ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `content "TEXT"`                                  | all                                   | the base, in the file's format; replaces whatever came before                                                                                                                                |
| `merge "FRAGMENT"`                                | structured                            | an RFC 7386 merge patch in the file's format: objects merge, `null` deletes, any other value replaces                                                                                        |
| `set "/POINTER" VALUE`                            | structured                            | sets the value, making the objects on the way                                                                                                                                                |
| `delete "/POINTER"`                               | structured                            | removes the member (nothing to remove is no error)                                                                                                                                           |
| `append "/POINTER" VALUE… [{ item "FRAGMENT"… }]` | structured                            | adds each value the array does not hold; an `item` is one element written in the file's format (a JSON object, a TOML table's body as under `[[NAME]]`, or a value as written after `key =`) |
| `remove "/POINTER" VALUE… [{ item "FRAGMENT"… }]` | structured                            | removes every equal element                                                                                                                                                                  |
| `lines "TEXT"…`                                   | `lines`, `gitignore`, `gitattributes` | adds each entry the file does not hold                                                                                                                                                       |
| `drop-lines "TEXT"…`                              | `lines`, `gitignore`, `gitattributes` | removes each equal entry                                                                                                                                                                     |

### Per-unit operations

An `each` file renders every unit from the same operations; where the
units' files differ, a `configure` holds `unit` blocks:

```kdl
configure node.tsconfig {
    merge #"{ "include": ["src"] }"#
    unit "apps/web" "services/api" {
        append "/include" "gen"
    }
    unit "tests/tools/fixtures" {
        absent #true
    }
}
```

- `unit "ROOT"… { … }`: the roots of units (or workspaces) the file is
  written for, from the repository root (`.` the root itself; `./` and a
  trailing `/` are read away). Its operations apply to those units'
  files alone, after the configure's own; blocks and later configures
  apply in the order written, layer by layer.
- `absent #true`: the unit has no such file: relmap neither writes nor
  checks it there (`absent #false` in a later block undoes it).
- A `unit` block of a file written once, or naming a root that is no
  unit or workspace of the file's kinds, is `RELMAP-FILE021`.

An operation that does not fit the format, a pointer crossing a value
that is not an object, or `append`/`remove` on something not an array is
`RELMAP-FILE003`; a `content` or `merge` that does not read in the
file's format is `RELMAP-FILE006`. `configure` of a file may also set
`commit`, `header` and `var`, and hold `unit` blocks (above).

**`map.local/` may change only files declared `commit #false`**
(`RELMAP-FILE014`, also for a `style` there): a committed file renders
the same on every machine.

## Placeholders

In structured formats placeholders expand only inside string values, so
JSON and TOML braces need no escaping. A string that is exactly one
style placeholder expanding to a number or a boolean becomes that type
(`"{style.line-width}"` → `100`); every other placeholder expands to text
(an edition read by a `var` stays `"2024"`). In `text` and `lines`
files placeholders are written `{%NAME%}`, so code braces stay literal.

- `{style.NAME}`, `{style.CLASS.NAME}` — see Style below;
- `{var.NAME}` — the file's `var`;
- `{tool.NS.T.version}` — the tool's exact committed pin: a `pin
"X.Y.Z"`, or a pin source in a committed file that yields one
  `MAJOR.MINOR.PATCH` version. A range, `latest`, a partial version, a
  pin under `map.local/`, or a version only the local tool lock knows is
  `RELMAP-FILE015`;
- `{unit.*}`, `{workspace.*}`, `{to-root}` in `each` files; `{repo.name}`.

A placeholder that names nothing is `RELMAP-FILE007`.

## Style

```kdl
style {
    indent-style space
    indent-width 2
    line-width 80
    end-of-line lf
    final-newline #true
    trim-whitespace #true
    quote double
    for rust-source {
        indent-width 4
        line-width 100
    }
}
```

The core library's `style` holds the defaults the formatters agree on;
ecosystem libraries add their formatters' defaults per class (Rust
sources 4/100, Python sources 4/88). A map's `style` replaces values
field by field and per class. `{style.NAME}` is the default value,
`{style.CLASS.NAME}` a class's value (the default where the class sets
none). `core.editorconfig` (format `editorconfig`) is in effect only
when the map declares a `style`: it writes `root = true`, a `[*]`
section from the default style, and one section per class whose style
differs, globbed by the class's globs.

## Taking over and adopting

relmap writes a file only when it is absent (no such path), already
current, not committed, or adopted. A file in effect that exists and
differs is `RELMAP-FILE004 PATH holds content the map does not declare`
and is left alone until the map adopts it (`relmap files adopt PATH`),
disables it, or a write is forced (`--force`). Once the map says `adopt
NS.F`, relmap writes the file whenever it is not current. A file that
only lacks lines the map declares (every line it holds, blank lines
aside, is a line of the rendering, in its order, as after a new `track`
or a new output) holds nothing of its own: it is
`RELMAP-FILE001 PATH lacks N lines the map declares (…)`, and `relmap
files` and `relmap fix` write it without `--force`. Something at
the path that relmap cannot read as text (not UTF-8, unreadable, a pipe)
is never missing: it is `RELMAP-FILE004` too, and only `--force`
replaces it, adopted or not. A file declared `commit #false` that git
tracks is taken over as a committed one: the run verbs never write it
before they plan, and it is written only when absent, current, adopted
or forced. A write over any existing file git shows modified and
unstaged is refused (`RELMAP-FILE018`) unless forced. The `files` task
marks a finding fixable only where `relmap fix`, which never forces,
would write the file: not over unstaged changes, nor a committed file
the map has not adopted.
relmap writes, replaces (a temporary file and a rename in the same
directory) and removes only regular files in the repository: a path
that is a link, a device or a pipe, or that lies below a link, is
refused, even forced (`RELMAP-FILE020`).

`relmap files adopt PATH` compares the file with what the declarations
render without it and prints the `adopt` line and a `configure` block
that reproduces it: a merge patch in the file's format, `delete` for
members the file lacks, `append` for array elements it adds, `set … #null`
for null members. `--write FILE` adds them to a map document, and checks
that the file is then current (a block read before another `configure`
of the same file applies first; move it after); when it is not, the
document is put back as it was and the adoption fails. A file written per unit (`each`) is adopted as a
whole, whichever unit's path is named: the operations most units' files
need become the configure's own, each set of units whose files differ
from that alike gets a `unit` block with what turns it into theirs
(the operations relative to that unit's rendering with the shared
ones), and each unit without the file gets `unit "ROOT" { absent #true
}` (drop it to have relmap write one there); with `--write`, every
unit's file must then be current and none added. For `lines` files it
prints the `lines` the rendering lacks, or the file's text as `content`
where `lines` cannot reproduce its bytes, and lists rendered lines the
file lacks as comments to resolve by hand. Comments of a JSON(C) or
TOML file survive later changes, because those files are edited in
place.

`relmap map suggest` proposes `enable` and `adopt` (and the configure
block) for every library file not in effect whose path exists and whose
adoption reproduces it; an `each` file where most of its units have
it, with its `unit` blocks.

## Orphans

An `each` file that git tracks below a directory that is no longer a
unit of its kinds (no marker of the kinds is left there) is
`RELMAP-FILE005`; `relmap files --prune` removes it when git tracks it
unmodified. No other file is ever an orphan.

## The library's files

All are `default=off` except `core.gitignore` and `core.gitattributes`
(in effect by default, taken over only as above; see `git_files.md`)
and `core.editorconfig`; paths in the order the tool reads them.

| Library | Files                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| core    | `gitignore` (`.gitignore`), `gitattributes` (`.gitattributes`), `editorconfig` (`.editorconfig`), `prettier-config` (`.prettierrc` `.prettierrc.json`), `prettier-ignore` (`.prettierignore`, lines), `yamllint-config` (`.yamllint` `.yamllint.yaml` `.yamllint.yml`), `rumdl-config` (`.rumdl.toml` `rumdl.toml`), `taplo-config` (`.taplo.toml` `taplo.toml`), `hadolint-config` (`.hadolint.yaml` `.hadolint.yml`), `shellcheck-config` (`.shellcheckrc`, lines), `dprint-config` (`dprint.json` `.dprint.json` `dprint.jsonc` `.dprint.jsonc`) |
| node    | `biome-config` (`biome.json` `biome.jsonc` `.biome.json` `.biome.jsonc`), `oxlint-config` (`.oxlintrc.json` `.oxlintrc.jsonc`), `oxfmt-config` (`.oxfmtrc.json` `.oxfmtrc.jsonc`), `tsconfig-base` (`tsconfig.base.json`), `tsconfig` (`tsconfig.json` per `node-package`, extending `{to-root}/tsconfig.base.json`), `knip-config` (`knip.json` `knip.jsonc` `.knip.json` `.knip.jsonc`), `syncpack-config` (`.syncpackrc` `.syncpackrc.json`), `nvmrc` (`.nvmrc`: the root manifest's `engines.node`, else `lts/*`)                               |
| rust    | `rustfmt-config` (`rustfmt.toml` `.rustfmt.toml`; `style_edition` from the workspace's edition through a `var`), `clippy-config` (`clippy.toml` `.clippy.toml`)                                                                                                                                                                                                                                                                                                                                                                                     |
| python  | `ruff-config` (`.ruff.toml` `ruff.toml`; only where `pyproject.toml` holds no `[tool.ruff]`)                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| go      | `golangci-config` (`.golangci.yml` `.golangci.yaml`, version 2 format)                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

The style the core library declares lives in `core/style.kdl`, which
every library declaring files imports.
