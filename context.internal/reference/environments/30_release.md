# E7. Getting relmap onto a machine — recommended

## Today (verified)

relmap has no release pipeline. `.github/workflows/` holds `ci.yml`
only: it builds relmap and runs `relmap check` and the fixture suite.
A tag `v0.1.1` exists and nothing is published for it.

devenv builds relmap with `cargo install --path tools/relmap`, which
needs the private checkout and a rustup toolchain; devenv measured
about 2.5 minutes on four cores (not repeated here).

The platforms relmap itself provisions tools for are the ones it can
run on: Linux and macOS, x64 and arm64, glibc and musl
(`pkg/rs/tool-store/src/platform.rs`; the store refuses any other
system).

## Design

### What a release publishes

For a tag `vX.Y.Z`, a GitHub release of that tag with:

| Asset                                            | Platform id          |
| ------------------------------------------------ | -------------------- |
| `relmap-X.Y.Z-x86_64-unknown-linux-gnu.tar.gz`   | `linux-x64-gnu`      |
| `relmap-X.Y.Z-aarch64-unknown-linux-gnu.tar.gz`  | `linux-arm64-gnu`    |
| `relmap-X.Y.Z-x86_64-unknown-linux-musl.tar.gz`  | `linux-x64-musl`     |
| `relmap-X.Y.Z-aarch64-unknown-linux-musl.tar.gz` | `linux-arm64-musl`   |
| `relmap-X.Y.Z-x86_64-apple-darwin.tar.gz`        | `macos-x64`          |
| `relmap-X.Y.Z-aarch64-apple-darwin.tar.gz`       | `macos-arm64`        |
| `SHA256SUMS`                                     | one line per archive |

Each archive holds `relmap` at its top level and nothing else. The
names use the triples relmap's own recipes spell platforms with, and
`SHA256SUMS` is the list format a recipe's `sha256-from … format=list`
reads. So relmap can be declared as a tool like any other:

```kdl
tool relmap {
    version "relmap" "--version" match=#"relmap (?<version>\S+)"#
    versions git "https://github.com/ludvigalden/relmap" tag=#"^v(?<version>\d+\.\d+\.\d+)$"#
    provide host
    provide recipe {
        fetch "https://github.com/ludvigalden/relmap/releases/download/v{version}/relmap-{version}-{triple}.tar.gz" {
            sha256-from "https://github.com/ludvigalden/relmap/releases/download/v{version}/SHA256SUMS" format=list
        }
        unpack tar
        bin relmap "relmap"
    }
}
```

which gives a repository a pinned relmap for its own checks, and is
the test that the assets are consumable.

### The pipeline

A second workflow, on a pushed `v*` tag:

1. refuse unless the tag is the version the changelog's latest sealed
   release of the `relmap` line states (`relmap latest --json`), and
   `relmap versions` agrees with `Cargo.toml`: the tag never invents a
   version;
2. build `--release --locked -p relmap` per target (the two macOS
   targets on a macOS runner, the Linux gnu targets on Linux runners
   of each architecture, musl by cross-compiling);
3. run `relmap --version` from each archive on a runner of its
   platform;
4. write `SHA256SUMS`, create the release, upload.

`relmap decide` already answers "does CD release this version" for a
branch; wiring the tag to it is a later refinement, not needed for
binaries to exist.

### How a machine gets it

Without relmap there is no recipe to run, so the bootstrap does by
hand what the recipe above does:

1. the newest version is the highest `vX.Y.Z` tag of
   `git ls-remote --tags --refs`. This is deliberate: in a cloud
   session the proxy serves git and release downloads and blocks
   GitHub's web pages, `/releases/latest` among them (devenv,
   `20_targets.md`);
2. download the archive of the machine's triple and `SHA256SUMS`,
   check the digest, unpack `relmap` into the bin directory.

A machine may pin a version instead of taking the newest.

### Where the assets live

The owner's decision (`90_open-questions.md`, 5). The design above
works unchanged for a public repository. While relmap is private,
release assets of a private repository are served only to a caller
with access, which a public devenv bootstrap does not have. The
recommendation is a public repository that holds releases only
(`ludvigalden/relmap-releases`: tags, assets, the licence, no
source), written to by relmap's release workflow. The URLs in this
file then name that repository, and nothing else changes when relmap
itself becomes public.

## devenv

Downloads and verifies the binary; builds from source only where no
asset exists for the platform or the download fails.

## Verification

- each archive's `relmap --version` prints the tag's version on its
  platform (step 3);
- a tag that disagrees with the changelog fails step 1 and publishes
  nothing;
- the `tool relmap` declaration above installs from the release in the
  fixture suite's network-gated case;
- devenv bootstraps a fresh cloud session from the assets with no
  relmap checkout attached.
