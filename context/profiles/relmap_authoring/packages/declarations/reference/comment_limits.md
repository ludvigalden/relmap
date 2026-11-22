# Comment limits: how long a block of comments may grow

The `comments` task of `relmap check` reads the comments of each mapped
file whose extension it knows and fails on each block longer than its
kind allows. A map turns the check on with a `comments` block; one with
no `comments` block has no check.

```kdl
repo demo {
    comments {
        kind script chars=250 lines=5
        kind prose chars=400
        extension "py" lines=3
        extension "txt" kind=prose delimiter="#"

        disable code "src/vendored/**" reason="kept as upstream wrote it"
    }
}
```

## Blocks

A block is a run of line comments. A blank line does not end it, nor
does a change of delimiter (`//` to `///` or `//!`); a code line or a
machine directive does. Its size is counted two ways:

- **lines**: the comment lines it holds, blank lines aside;
- **characters**: each comment line from its delimiter on, leading and
  trailing whitespace trimmed, counted in Unicode code points, plus one
  for each break between its lines.

A block over either limit of its kind is a finding (`RELMAP-POL008`,
`comment-block`), at the block's first line, with both sizes and the
limits. A limit is inclusive: a block of exactly 250 characters is
within a limit of 250.

A machine directive is a comment that speaks to a tool, by what its
text begins with: `go:`, `nolint`, `lint:`, `fmt:`, `eslint-`, `@ts-`,
`prettier-ignore`, `biome-ignore`, `oxlint-`, `rustfmt:`, `noqa`,
`type:`, `pylint:`, `pyright:`, `mypy:`, `shellcheck `, `yamllint `,
`taplo:`, `-*-` and `SPDX-`. It is not counted, and it ends the block
before it.

Not held to the limits:

- a file's first block when it names a licence or a copyright: its
  header;
- in Rust, a block of `///` lines alone directly before a `pub` item
  (attributes and blank lines between them aside): the item's
  documentation. A block
  that mixes in `//` lines, or that documents an item that is not
  `pub`, is held to them;
- a script's interpreter line (`#!`), which is no comment.

Not read at all: fixture data (an area with `role=fixture`), files of a
class tagged `generated`, and files whose first five lines say
`@generated`, or `generated` and `do not edit`.

## Kinds and their limits

Every comment is of a kind, by its file's extension. Three kinds are
built in:

| Kind     | Limits                          | Extensions                                                                                                            |
| -------- | ------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `code`   | 250 characters, 5 lines a block | `rs`, `go`, `js`, `jsx`, `mjs`, `cjs`, `ts`, `tsx`, `mts`, `cts`, `c`, `h`, `cpp`, `java`, `swift` (`//`); `py` (`#`) |
| `script` | none                            | `sh`, `bash`, `zsh` (`#`)                                                                                             |
| `data`   | none                            | `kdl` (`//`); `toml`, `yaml`, `yml` (`#`)                                                                             |

A kind with no limit is not checked. A file whose extension no kind
takes is not read.

`kind NAME chars=N lines=N` sets a kind's limits, built in or the map's
own; a limit not written keeps the one it had, and a new kind starts
with none. `extension "EXT" kind=KIND delimiter="DELIM" chars=N
lines=N` maps the files ending `.EXT` to a kind, read with the
delimiter that opens their comments; a limit written there is the
extension's own and stands over its kind's. A built-in extension may
leave out `kind=` and `delimiter=`, keeping its own; a new one names
both.

Only line comments are read. A line of a block comment (`/* … */`)
or a docstring is not counted; like code, it ends the block before it.

## Disabling a kind

`disable KIND reason="…"` turns a kind's check off everywhere;
`disable KIND "GLOB"… reason="…"` turns it off for the files the
patterns match. Each disable is said with its reason on every run
(`RELMAP-POL009`, `comment-excused`, at the line that declares it), and
the task's row counts the blocks it excused.

## The committed map only

The limits are the repository's, so only committed map documents
declare them. A `comments` block in `map.local/` is refused by
`vet map` and changes nothing.

## What `vet map` refuses

`RELMAP-POL010` (`comment-declaration`):

- a `comments` block in `map.local/`;
- a kind or an extension written twice in one document;
- an extension or a disable naming a kind no document declares and
  none is built in;
- a new extension without both its `kind=` and its `delimiter=`.

The schema refuses a limit below 1, an extension with a dot or a
space, and a delimiter longer than four characters or holding a space.

## Running it

The task runs with the whole check, with `check --kind lint`, and
alone with `check --only comments`. With paths, `check PATH…` reads the
mapped files under them only, so a change's own files can be checked
without the rest of the tree. The row reports how many files it read
and how many blocks were over their limits and excused.
