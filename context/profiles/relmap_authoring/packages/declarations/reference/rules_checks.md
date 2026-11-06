# Dependency rules and checks

A rule tests every edge whose consumer matches `from`; a dependency
matching `forbid` is a violation unless the edge passes through `via`.
An `allow` selector holds the exceptions directly. The terms are the
selector language, applied to units.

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

    check undeclared-import
    check cycles edges="build contract generates ships"
}
```

- `reason` is required — a rule carries why it exists;
- a selector's `under PATH...` terms all apply; an `any` child holds
  alternatives, nestable;
- `via UNIT...` names the intermediaries a forbidden edge may pass
  through;
- `edges KIND...` scopes a rule to edge kinds;
- a violation is an error.

## Built-in checks

`check NAME` enables a built-in check:

- `undeclared-import` — a part edge across components needs a manifest
  edge behind it;
- `cycles` — no dependency cycle over the listed edge kinds; the edge
  kinds are one space-separated `edges=` value.
