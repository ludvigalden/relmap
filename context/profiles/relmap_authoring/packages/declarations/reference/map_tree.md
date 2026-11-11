# The map tree

A repository's map is the set of documents under `map/`, each with one
`repo NAME` root. The declared name is free-form: agreeing on one name
across documents and matching the repository's directory or git name
is a convention, not a check `relmap vet map` performs. Any document
shape can live in any file; the common split is one file per area
(units, lines, edges, inputs, artifacts, rules), but relmap imposes no
file names.

A document may instead root at `profile NAME`; profile documents are
the vocabulary of kinds and classes a map imports (see
`reference/profile_documents.md`).

```kdl
repo demo {
    import "$relmap/profiles/core/profile.kdl"
    import "$relmap/profiles/rust/profile.kdl"
    import "$relmap/profiles/node/profile.kdl"
    import "$relmap/profiles/terraform/profile.kdl"
    import "$relmap/profiles/content-site/profile.kdl"
    import "$relmap/profiles/go/profile.kdl"
    import "$relmap/profiles/rust/tools.kdl" as=rust
    import "$relmap/profiles/node/tools.kdl" as=node

    apply content-site {
        at "site"
    }
    enable rust.rustfmt node.biome

    policy {
        version-authority changelog
        unknown-unit error
        part-edges rust
    }

    facet role {
        tag library parent=code description="A crate or package other units link"
        tag internal-tool parent=code description="Built for this repository, never published"
    }

    class release-record {
        tags config generated
        glob "*.json" {
            in-dir ".config/generated/releases"
        }
        overrides json-config
        set linguist-generated #true
    }

    exclude "probe trees" {
        dir "probes"
        path "expected"
    }
    untracked "generator output is rebuilt, never committed" {
        under "gen"
    }
}
```

## Imports

`import "PATH"` pulls another document's declarations into the map.
Paths starting `$relmap/` reach the built-in profile library embedded in
the binary; every other path is relative to the repository root.

- `as=NAME` puts the import's declarations behind a namespace, the way
  the tools documents above land as `rust.rustfmt` and `node.biome`;
- `repeated=reject|coalesce|instantiate` decides what happens when the
  same document arrives more than once (several ecosystem profiles each
  import the core profile with `repeated=coalesce`).

References a document does not declare must resolve through an import:
a tag or inference named nowhere fails `relmap vet map` with
`KDLITH-REF001`.

## Applying a profile by directory

A structure profile selects the directories its component markers match.
`apply PROFILE { at PATH ... }` extends a profile to directories its
markers would not select.

## Enabling tools

`enable` names tools by their namespaced name, such as
`rust.rustfmt`. relmap records which files and units a tool covers; it
never runs the tool.

## Policy

`policy` holds repository-wide behaviour:

- `version-authority changelog|manifest` — whether release records set
  versions and manifests are checked against them (the default), or
  manifests set versions release records must agree with;
- `unknown-unit error|warn|ignore` — the severity when a declaration
  names a unit the map does not hold;
- `part-edges KIND...` — the part kinds whose edges cross component
  boundaries; by default edges are component-level only.

## Facets, tags and file classes

A `facet` groups tags; a tag may name a `parent` tag and carries a
`description`. Tags repeat across profiles and the map; a tag is
declared once and referenced everywhere by its name.

A `class` names a set of files. The files its globs match carry the
class's tags and attributes, and an `overrides` class gives way to it
on those files:

- `glob PATTERN...` — patterns expanded against the tree; a child
  `in-dir "DIR"` scopes them below one directory;
- `tags TAG...` — tags the matched files carry;
- `set KEY VALUE` — attributes, keyed and repeatable;
- `overrides CLASS` — the class displaced on matched files.

Every mapped file must be matched by a class: a file no class claims
fails `relmap vet map` with `RELMAP-MAP005`, naming the path to
declare a class for or exclude.

## Exclusions and untracked paths

`exclude "REASON" { dir DIR...; path PATH... }` leaves directories and
paths out of the map entirely. The two forms match differently:

- `dir` names one directory, and matches every directory of that name
  at any depth: `dir "node_modules"` leaves out `node_modules/` at the
  root and inside every package. A `dir` value is a single name; one
  holding `/` (or `.`, `..`) fails `relmap vet map` with
  `RELMAP-MAP013`, because no directory is named that way;
- `path` is a path from the repository root, and leaves out that file
  or directory and everything below it, at that place only:
  `path "examples"` leaves out the root `examples/` and keeps
  `docs/examples/`.

`untracked "REASON" { under PATH... }`
declares paths that are mapped but never committed, such as generator
output.

## Ignored files

The map describes the files git would show, so the walk leaves out
every path git's ignore rules exclude. Those files are never classified,
and a map never needs to name a local or ignored directory. The rules
are read from disk with git's semantics, and the walk works the same
without git installed and outside a repository:

- every `.gitignore` in the tree: a deeper file decides before a
  shallower one, the last matching line in a file wins, and `!PATTERN`
  re-includes a path an earlier line ignored;
- the repository's `.git/info/exclude`, including the one a linked
  worktree shares with its main repository;
- the global excludes file: `core.excludesFile` from git's system,
  global and repository config, or else `git/ignore` under
  `$XDG_CONFIG_HOME` (by default `~/.config`). Included configs are
  followed as git follows them: `include.path`, and
  `includeIf.<condition>.path` for the `gitdir:`, `gitdir/i:`,
  `onbranch:` and `hasconfig:remote.*.url:` conditions, read from disk;
  a missing included file is skipped, and includes nested more than 10
  deep (as a circular include is) stop the walk with an error.
  Only config files are read: a `core.excludesFile` given with
  `git -c`, or through the `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`
  and `GIT_CONFIG_VALUE_<n>` environment variables, is not seen.

A directory that is ignored is not entered, so nothing below it can be
re-included; the same is true in git. `.git` itself is never walked.
Because the global excludes file is per user, the same tree can give a
different file set on another machine. Keep committed content out of
it. An `exclude` in the map applies on top of the ignore rules, and is
the way to leave out files git does track.
