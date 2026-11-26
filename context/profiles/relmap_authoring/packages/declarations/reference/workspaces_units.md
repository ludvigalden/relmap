# Workspaces and units

Profiles infer identities, versions and edges from a repository's
manifests and imports. The map states a workspace or a unit only where
inference gives the wrong answer for one workspace or one unit.

## Workspace overrides

```kdl
repo demo {
    workspace "." kind=rust-workspace {
        part rust-module {
            id template="{component.id|snake}::{module-path}"
        }
    }
    workspace "." kind=node-workspace {
        default-scope "@demo" {
            members "apps/*"
        }
    }
}
```

A workspace is keyed by its root path and its ecosystem kind, and its
overrides apply to every member it contains:

- `part KIND { id template="..." }` — per-part-kind overrides. The
  example names Rust modules the way Rust code spells the crate: the
  template turns `tern-ledger` into `tern_ledger`, so a module's id
  reads `tern_ledger::module::path` instead of
  `tern-ledger::module::path`;
- `default-scope "@SCOPE" { members PATTERN... }` — the npm scope
  unscoped member packages publish under. Inference would give
  `console` for `apps/console`; with the default scope it gives
  `@demo/console`.

## Unit overrides

A unit is keyed by its path, or by a pattern over paths; every field
overrides what inference would give it.

```kdl
repo demo {
    unit "apps/console" {
        name "demo-console"
    }
    unit "site" {
        key site-docs
        id "docs.demo.dev"
    }
    unit "services/notify" {
        alias "demo-notify"
    }
    unit "tools/syncd" {
        tags internal-tool
        component kind=go-binary
        includes "tools/syncd" "pkg/go/internal/wire"
        binary "demo-syncd"
    }
}
```

- `key NAME` — the unit's key. A path like `.` makes a poor file key,
  so a root module is keyed by name;
- `id` — the public identifier. Inference reads the platform host from
  the site manifest; a custom domain overrides it;
- `name` — the display name;
- `alias NAME...` — further names the unit is deployed under, which a
  stack's bindings may name it by (`reference/profile_documents.md`),
  repeatable. An alias is not an identifier: the unit keeps its `id`,
  and a manifest naming the alias names no unit. An alias another unit
  is also known by, through an identifier or an alias, fails
  `relmap vet map` with `RELMAP-MAP023`;
- `binary NAME...` — the binary names a unit builds. Inference derives
  them from manifests; a unit that ships under another name overrides;
- `tags TAG...` — tags carried by every file of the unit;
- `component kind=KIND` — makes a part path a component without a
  manifest of its own;
- `includes PATH...` — the parts a component shares with others. A part
  may belong to several components: a main package of a module that
  builds its own binary is a component and a part of the module at
  once, so a change to a shared package reaches both, and every line
  either is in.

Patterns are plain strings relmap expands against the tree. A pattern
that matches no component fails `relmap vet map` with `RELMAP-MAP004`;
a declaration naming a unit the map does not hold fails with
`RELMAP-LINK001`.
