# relmap

relmap is a tool for describing and tracking the structure of a
multi-repository software system, and for driving releases from it.

It maintains two related declarations:

- **Maps** — declarative descriptions of repositories and the components
  inside them: tools, applications, services, and packages, the parts
  they are built from, and the dependencies between them. Public
  identifiers (package names, module paths) are extracted from the
  declarations, with per-workspace overrides for anything that cannot
  be derived.
- **Changelogs and releases** — change records gathered per component
  as work lands, composed into releases with a short summary and
  structured change categories, and consumed to drive the release and
  distribution of Rust tools and JavaScript/TypeScript packages.

From the same maps it provisions each repository's tools and runs its
checks, fixers and tests (`relmap check`, `relmap fix`, `relmap test`),
with the tools, their output formats and their actions declared as
data in run libraries.

The user documentation is under `context/`: `relmap_usage` for running
the CLI, `relmap_authoring` for writing declarations.
