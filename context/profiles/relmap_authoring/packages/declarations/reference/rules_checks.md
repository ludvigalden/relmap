# Dependency rules and checks

A rule names the units it governs with `from` and the units they must
not reach with `forbid`. `relmap vet map` evaluates every rule over the
dependency graph: inferred and declared edges, input edges and artifact
edges, with suppressed edges left out. The terms are the selector
language, applied to units.

```kdl
repo demo {
    rule libraries-below-apps {
        reason "library crates never depend on deployable apps"
        from {
            under "pkg/rs"
        }
        forbid {
            under "apps"
        }
    }
    rule apps-via-client {
        reason "apps reach services only through the generated client"
        from {
            under "apps"
        }
        forbid {
            under "services"
        }
        via "pkg/es/client"
        edges build runtime
    }

    check cycles edges="build contract generates ships"
}
```

- `reason` is required — a rule carries why it exists, and its
  violations quote it;
- a selector's `under PATH...` terms all apply; an `any` child holds
  alternatives, nestable;
- a rule is broken by any path, not only a direct edge, from a unit
  `from` selects to a unit `forbid` selects that passes through no
  `via` unit. `forbid B via V` means a unit may reach B only along
  paths through V, so a direct edge to B is always a violation;
- `allow` takes units out of what `forbid` selects; a rule with `allow`
  and no `forbid` forbids every unit `allow` does not select;
- `edges KIND...` scopes a rule to the paths over those edge kinds;
  without it every kind counts;
- `outside PATTERN...` in a `forbid`, an `allow` or an `any` selects
  the dependencies a manifest names that no unit of the map is known
  by: a registry package, a module, a crate. With no pattern it
  selects every one; with patterns, each name one matches, `*` standing
  for any run of characters. It selects no unit, and an `under` term
  selects no such dependency. Only a rule whose `forbid` holds an
  `outside` term judges them, so every other rule, an `allow`-only one
  included, judges units alone;
- `subpath PATTERN...` in an `allow` limits it to the entry points an
  import names, and `names PATTERN...` to the names it takes (below);
- inputs are passed through on a path and never selected;
- a violation is an error, `RELMAP-RULE001`, reported once per pair of
  units with the shortest such path, each edge written with its kind:

```text
error[RELMAP-RULE001]: rule apps-via-client: apps/console reaches services/notify along apps/console -runtime-> services/notify, which the rule forbids (apps reach services only through the generated client)
```

A dependency outside the map is judged as a unit is: the rule is
broken when the `from` unit, or a unit it reaches along a path the rule
allows, names one its `forbid` selects and its `allow` does not, over
the edge kind the manifest's inference gives it. It is reported once
per pair, at the unit nearest the `from` unit whose manifest names it:

```kdl
repo demo {
    rule containers-in-repository {
        reason "a container depends only on pkg/go and the standard library"
        from {
            under "containers"
        }
        forbid {
            outside
        }
        allow {
            outside "golang.org/x/*"
        }
    }
}
```

```text
error[RELMAP-RULE001]: rule containers-in-repository: containers/render reaches github.com/acme/queue, which is outside the map, along containers/render -build-> github.com/acme/queue, which the rule forbids (a container depends only on pkg/go and the standard library)
```

## Rules over the entry points an import names

`subpath PATTERN...` in a rule's `allow` makes the allow hold for a
unit only while every import of that unit names one of its entry
points a pattern matches, `*` standing for any run of characters. It
limits an allow by where the allowed names live rather than by what
they are called: a package that keeps its event types at their own
entry point is allowed for them alone, and an event type added there
needs no edit of the map. It is a term of the `allow` itself, never of
a `forbid`, a `from` or an `any`, and at most one:

```kdl
repo demo {
    rule meetings-notify-events {
        reason "a service takes another service's -common only for its events"
        from {
            under "services/meetings"
        }
        forbid {
            under "pkg/es/contracts/notify/common"
        }
        allow {
            subpath "events" "events/*"
        }
    }
}
```

- An import's subpath is its specifier past the package name in
  TypeScript and JavaScript (`@demo/notify-common/events` is at
  `events`), and its import path past the module's in Go
  (`github.com/demo/billing/events` in the module
  `github.com/demo/billing` is at `events`). An import of the package
  or module itself is at `.`. Patterns are written without a leading
  `./`.
- A relative import into the package's files, a Rust `use` (only its
  crate is read) and a file that cannot be read name no subpath, and
  the allow does not hold for them.
- Whatever names an import takes, its subpath alone decides: a
  namespace import of an allowed entry point passes. relmap does not
  read which files an entry point exports, so the subpath is only as
  strict as the package's own `exports` or package layout.
- The imports judged, and the units that cannot be judged, are as for
  `names` below. With `names` beside it, every import must pass both.
- `subpath` with no pattern is an error, `RELMAP-MAP025`, and allows no
  import.

Each import at a subpath the list does not allow is a violation,
`RELMAP-RULE001`, at the rule:

```text
error[RELMAP-RULE001]: rule meetings-notify-events: services/meetings reaches pkg/es/contracts/notify/common along services/meetings -build-> pkg/es/contracts/notify/common, and services/meetings/src/send.ts:2:34 imports it at subpath operations, which the rule allows only for the subpaths events events/* (a service takes another service's -common only for its events)
```

## Rules over the names an import takes

`names PATTERN...` in a rule's `allow` makes the allow hold for a unit
only while every import of that unit takes names a pattern matches,
`*` standing for any run of characters. With `type-only=#true`, each
name must also be imported as a type. It is a term of the `allow`
itself, never of a `forbid`, a `from` or an `any`, and at most one;
with no `under` term the allow selects every unit `forbid` selects.
Where the package can keep the allowed names at an entry point of
their own, `subpath` says the same without a list to keep in step with
the package; `names` is for a package that cannot be split:

```kdl
repo demo {
    rule meetings-notify-events {
        reason "a service takes another service's -common only for its event types"
        from {
            under "services/meetings"
        }
        forbid {
            under "pkg/es/contracts/notify/common"
        }
        allow {
            names "MessageDelivered" "MessageBounced" type-only=#true
        }
    }
}
```

- The imports judged are those of every unit with an edge, over the
  rule's edge kinds, into the allowed unit: the `from` unit, and each
  unit it reaches along a path the rule allows. So a unit that
  re-exports the allowed unit's names passes them on only within the
  list. A path to the allowed unit with no import behind its last edge
  takes no name.
- The imports are read as `check undeclared-import` reads them, from
  the files of each kind that declares `infer imports lang=...`,
  whether or not the map enables that check. An import names the unit
  of its specifier.
- TypeScript and JavaScript: a named import or re-export takes each
  name as the package exports it (`{ a as b }` takes `a`, and a name
  may be a string); a default import takes `default`. `import type`,
  `export type` and `{ type a }` import as a type. A namespace import
  (`* as ns`), `export *` and `export * as ns`, a bare `import "…"`,
  `import(…)`, `require(…)` and any form not read as a list of names
  take every name.
- Rust `use` and Go imports have no names read: each takes every name.
- Only a pattern of `*` alone matches every name, so it is the only one
  a namespace import passes.
- A unit with an edge into the allowed unit and no file whose imports
  are read cannot show the names it takes, and the allow does not
  hold for it. A file that cannot be read takes every name.
- `names` with no pattern is an error, `RELMAP-MAP024`, and allows no
  import.
- Names are read for units only: beside an `outside` term, which
  selects no unit, `names` limits nothing.

Each name an import takes that the list does not allow is a
violation, `RELMAP-RULE001`, at the rule, naming the file and the
position of the specifier:

```text
error[RELMAP-RULE001]: rule meetings-notify-events: services/meetings reaches pkg/es/contracts/notify/common along services/meetings -build-> pkg/es/contracts/notify/common, and services/meetings/src/send.ts:2:42 takes SendMessage from it, which the rule allows only for the names MessageDelivered MessageBounced, as types (a service takes another service's -common only for its event types)
```

## Built-in checks

`check NAME` enables a built-in check; `relmap vet map` evaluates
both:

- `cycles` — no dependency cycle over the listed edge kinds, given as
  one space-separated `edges=` value (every kind when it is omitted). A
  cycle is an error, `RELMAP-RULE002`, reported once for each set of
  units that all reach one another, in name order, as the shortest
  cycle through the set's first unit:

```text
error[RELMAP-RULE002]: dependency cycle over build contract generates ships: pkg/rs/ledger -build-> pkg/rs/report -build-> pkg/rs/ledger
```

- `undeclared-import` — no source file imports a unit of another
  component unless a manifest of the file's component depends on that
  unit. It reads the files of every kind that declares
  `infer imports lang=...` (the rust, node and go profiles' crates,
  packages and modules), by extension, outside fixture areas:
  - Rust: each `use` and `extern crate`, wherever it stands, the first
    segment of each path, also of each in `use {a::x, b::y}`, a crate's
    package name with hyphens as underscores (`r#` aside; `crate`,
    `self`, `super` and the standard crates name none). A path written
    in the code without a `use` is not read, and a `use` in the body of
    a macro is, though the code it writes may belong to another crate;
  - TypeScript and JavaScript: each `import … from`, bare `import`,
    `export … from`, `require(…)` and `import(…)` with a string
    specifier in quotes, not in backticks; `import(…)` may give options
    after it, and `import.defer(…)` and `import.source(…)` are read as
    it is. A bare specifier names the package of that name, a
    relative one the package holding the file it reaches;
  - Go: each path an `import` declaration names, alone or in a block,
    belongs to the module with the longest path that is the import
    path or a directory of it.

  Comments and the contents of strings, templates and regular
  expressions are not read as imports; the code in a template's
  `${…}` is. TypeScript and JavaScript are not parsed in full, so an
  import can stay unseen. The text between JSX tags is read as if it
  were code: a quote, a `//` or a `/` in it can hide the imports on the
  rest of its line, and a lone backtick, a `/*`, an unpaired `a="`, or a
  template that opens on such a line those below it too. A regular
  expression is read as a division in a few places where one hardly
  stands: right after a `>`, a label's block, a body whose `{` follows a
  `>`, or a `break` or `continue`. A quote, a backtick or a `/*` in it
  hides as much. A name no unit of the map is known by (a registry
  package, the standard library) is outside the map. A manifest edge
  backs an import even where the map suppresses it. Each unit a file
  imports undeclared is an error, `RELMAP-RULE004`, once, at its first
  import:

```text
error[RELMAP-RULE004]: check undeclared-import: pkg/rs/ledger/src/total.rs imports tern_report from pkg/rs/report, and no manifest of pkg/rs/ledger depends on it
```

When no file of the map belongs to such a kind, the check has nothing
to read and `vet map` warns that it is not evaluated
(`RELMAP-RULE003`) instead of passing it; a file it cannot read is
the same warning, sited at that file. Imports are read only for this
check and for a rule whose `allow` lists `names`: they add no edge to
the graph.
