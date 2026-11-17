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

## Building

relmap builds from the committed `Cargo.lock` and the toolchain
`rust-toolchain.toml` pins:

```sh
cargo build --release --locked -p relmap
```

The `kdlith-*` crates resolve from the git revision the root
`Cargo.toml` pins. To build against a local kdlith checkout instead,
write a `[patch."https://github.com/ludvigalden/kdlith"]` table naming
the path of each `kdlith-*` crate into an uncommitted file and pass it
per command, for example `cargo build --config .cargo/kdlith-local.toml`.
Nothing patches the build unless a command asks for it. A patched
build rewrites the kdlith entries of `Cargo.lock`, so it runs without
`--locked`; restore the file before committing.

The map's build action, which `relmap check` and `relmap test` run
before the checks and the fixture suite, is the pipeline's build step:

```sh
cargo build --release --locked -p relmap -p relmap-fixtures -p relmap-stub
```

It never takes the local patch, and with `--locked` it refuses a lock
a patched build has rewritten, so restore `Cargo.lock` before running
either verb.
