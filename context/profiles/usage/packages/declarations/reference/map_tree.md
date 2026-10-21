# The map tree (draft)

`map/*.kdl` declares the structure relmap reasons about.

- **Components** are versionable units that declare their own
  dependencies: Rust crates, npm packages, Go modules, apps, services.
  A component is either a published releasable or an internal
  buildable that is rebuilt but never published.
- **Parts** are the code and data a component is built from: Rust
  modules, Go packages, ES modules, data files, generated inputs. A
  part may belong to several components; a change to it reaches every
  one of them.
- **Identifiers** (crate names, npm package names, module paths) are
  extracted from manifests by per-ecosystem rules, with explicit
  overrides for any workspace, component, or path where the default is
  wrong. A component may carry identifiers in several registries.
- **Dependencies** are inferred from manifests and imports, or declared
  by hand — including dependencies on non-code inputs such as data
  files, contracts, and generated directories. Changes to a generator's
  inputs reach the components that consume its output.

`map/changelog.kdl` holds the changelog configuration: commit-coverage
exemptions, limits, and release channels.

Still being defined: the final node names and the exact identifier
rule grammar. Treat the vocabulary above as the model, not the syntax.
