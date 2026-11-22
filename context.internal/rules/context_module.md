---
paths:
  - context/*.yaml
  - context/profiles/*/*.yaml
  - context/profiles/*/packages/*/*.md
  - context/profiles/*/packages/*/reference/*.md
---

`context/` is the committed ctxmod module `relmap` that consumers
fetch. It stays in the public vocabulary, describes only what the
built CLI and schemas do, and never refers to local overlays or
development-only context. Re-run `ctxmod vet --root .` unpiped after
each edit and record its literal exit code; the design behind it is
`reference/design/00_architecture.md` and
`reference/design/10_decisions.md` in this module.
