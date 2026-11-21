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
- inputs are passed through on a path and never selected;
- a violation is an error, `RELMAP-RULE001`, reported once per pair of
  units with the shortest such path, each edge written with its kind:

```text
error[RELMAP-RULE001]: rule apps-via-client: apps/console reaches services/notify along apps/console -runtime-> services/notify, which the rule forbids (apps reach services only through the generated client)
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
  - Rust: each `use` and `extern crate` at the start of a line, its
    first segment a crate's package name with hyphens as underscores
    (`crate`, `self`, `super` and the standard crates name none);
  - TypeScript and JavaScript: each `import … from`, bare `import`,
    `export … from`, `require(…)` and `import(…)` with a string
    specifier; a bare specifier names the package of that name, a
    relative one the package holding the file it reaches;
  - Go: each path an `import` declaration names, alone or in a block,
    belongs to the module with the longest path that is the import
    path or a directory of it.

  Comments and string contents are not read as imports, and a name no
  unit of the map is known by (a registry package, the standard
  library) is outside the map. A manifest edge backs an import even
  where the map suppresses it. Each unit a file imports undeclared is
  an error, `RELMAP-RULE004`, once, at its first import:

```text
error[RELMAP-RULE004]: check undeclared-import: pkg/rs/ledger/src/total.rs imports tern_report from pkg/rs/report, and no manifest of pkg/rs/ledger depends on it
```

When no file of the map belongs to such a kind, the check has nothing
to read and `vet map` warns that it is not evaluated
(`RELMAP-RULE003`) instead of passing it; a file it cannot read is
the same warning, sited at that file. Imports are read only for this
check: they add no edge to the graph.
