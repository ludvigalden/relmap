# Artifacts and targets

A component with an artifact is a buildable; one whose artifact has a
target is a releasable. Declaring them builds and publishes nothing:
the declarations are what a pipeline reads to decide, and `relmap
deploy` reads the deployment targets to deploy to them
(`reference/deployments.md`). A `tarball`, `binary` or `file`
artifact's files are made by relmap's own release build, `relmap
release build` (the release workflow's `release-build:
core.release-build`), from what the map declares beside it: the
component's build action (`rust.build` for a Rust crate) builds its
binaries (its identity's, `relmap identity`) for each platform, and
each file holds them at its top level, beside the shared libraries and
files a tarball names (below), and is kept once every binary answers
`--version` with the release's version. A `file` artifact is the one
file its `build` makes. A file of another kind is made by a
`release-build` action of the repository's own (the usage profile's
`reference/verbs.md`).

## Targets

```kdl
repo demo {
    target github kind=github-release repo="demo-org/demo"
    target npm kind=npm-registry access=public {
        channel-tag stable "latest"
        channel-tag rc "next"
    }
    target ghcr kind=oci-registry registry="ghcr.io" repository="demo-org/demo" {
        channel-tag stable "latest" "1"
        channel-tag rc "rc"
    }
    target downloads kind=object-store url="s3://demo-downloads/cli" {
        key "{line}/{channel}/{version}/{file}"
    }
    target api-worker kind=cloudflare-worker {
        env production name="demo-api" channel=stable route="api.demo.dev/*"
        env staging name="demo-api-staging" channel=rc
    }
}
```

The target kinds: `github-release`, `homebrew-tap`, `npm-registry`,
`go-module-proxy`, `cloudflare-worker`, `oci-registry`,
`object-store` and `deployment`. `deployment` and `cloudflare-worker`
are the deployment targets: their environments are probed and applied
by a `kind=deploy` action (`reference/deployments.md`).

- `repo`, `access public|restricted` — where the target lives and who
  may read it;
- `channel-tag CHANNEL TAG...` — the registry tags a channel's
  releases publish under, one or more (`channel-tag stable "latest"
"1"`); only `npm-registry` and `oci-registry` targets take it;
- `registry="HOST"`, `repository="OWNER/NAME"` — an `oci-registry`
  target's registry host, which it must name, and the repository in
  it. Without `repository`, an image goes to the repository its
  artifact's package names (the component's declared `id`; see
  below), and to none when nothing names it;
- `url="BUCKET-URL"`, `key "TEMPLATE"` — an `object-store` target's
  bucket, which it must name, as `s3://BUCKET/PREFIX`,
  `gs://BUCKET/PREFIX` or
  `https://ACCOUNT.blob.core.windows.net/CONTAINER/PREFIX` (the prefix
  is optional), and the key each file of a release is stored under,
  below the prefix. The template expands `{line}`, `{version}`,
  `{channel}`, `{file}` (the file's name) and `{component}` (the last
  segment of the component's path), and must name `{file}`, so each
  file gets its own key; without `key` it is
  `"{line}/{version}/{file}"`. Any other placeholder is refused;
- `env NAME name=... channel=... route=... main=...` — a named deploy
  environment bound to a channel, on a deployment target only; `route`
  (the traffic route) and `main` (the entry module when it differs
  from the default) are a `cloudflare-worker` env's settings;
- `deploy NS.ACTION`, `setting NAME "VALUE"`, and an env's `promote`,
  `setting` and `drift` — a deployment target's deploy action, its
  settings and its promotion rules (`reference/deployments.md`).

A setting the target's kind does not take (`env`, `setting` and
`deploy` on a kind that deploys nothing among them), an `oci-registry` without
`registry`, an `object-store` without a bucket `url`, and a `key` that
names an unknown placeholder or no `{file}` fail `vet map`
(`RELMAP-MAP016`).

## Artifacts

```kdl
repo demo {
    artifact cli-tarball component="tools/cli" kind=tarball {
        name "{binary}-{version}-{triple}.tar.gz"
        checksum sha256
        platforms "aarch64-apple-darwin" "x86_64-unknown-linux-gnu"
        to github
        to downloads
    }
    artifact console-dist component="apps/console" kind=static version-embedded=#false
    artifact runtime-package component="pkg/es/runtime" kind=npm-tarball {
        to npm
    }
    artifact api-image component="services/api" kind=oci-image {
        to ghcr
    }
    artifact api-bundle component="services/api" kind=worker-bundle {
        to api-worker
    }
}
```

The artifact kinds: `tarball`, `formula`, `npm-tarball`, `static`,
`worker-bundle`, `source-tag`, `binary`, `oci-image`, `package`,
`file`.

A `package` is a platform package file uploaded somewhere to be
installed: an app bundle for a store, an `.apk` or `.aab`, an `.msix`,
a `.dmg`, a `.deb`. It is a file like a tarball (its `name` names it,
per platform with `platforms`, and a release tag lists its sha256), and
it goes to a `deployment` target, whose deploy action uploads it, to a
`github-release` or to an `object-store`:

```kdl
target app-store kind=deployment {
    deploy acme.store-upload
    env beta name="internal" channel=rc
    env store name="public" channel=stable {
        promote from=beta soak="48h"
    }
}
artifact app-package component="apps/mobile" kind=package {
    name "app-{version}.pkg"
    to app-store
    to github
}
```

A `package` with no `name`, or delivered to any other kind of target
(an `npm-registry`, an `oci-registry`, a `homebrew-tap`, a
`go-module-proxy` or a `cloudflare-worker`), fails `vet map`
(`RELMAP-MAP028`).

An artifact's package is the public identifier `relmap decide` names
it by (`relmap identity` shows where each comes from): for an
`npm-tarball`, the component's declared `id`, else its id in the node
dimension (the `package.json` name); for an `oci-image`, the
component's declared `id` only, since no kind reads an image name. Any
other kind has none.

- `component` or `part` — what the artifact is built from, exactly one
  of the two;
- `from ARTIFACT` — the source artifact a derived one builds on. `from`
  is also a dependency: it implies a build edge to the source
  artifact's component, so staleness reaches what a payload ships;
- `version-embedded=#BOOL` — whether the artifact's file names embed
  the version; a static bundle that deploys in place does not (default
  `#true`);
- `name "TEMPLATE"` — the file name template. `relmap decide` expands
  it per platform: `{version}` is the release version, `{triple}` the
  platform, and `{binary}` and `{component}` the last segment of the
  component's path, so `"{binary}-{version}-{triple}.tar.gz"` of
  `tools/cli` 0.2.0 names `cli-0.2.0-x86_64-unknown-linux-gnu.tar.gz`;
  any other placeholder stays as written;
- `checksum sha256` — the checksum recorded beside the artifact;
- `platforms NAME...` — the platform triples one artifact per platform
  is built for;
- `library "PATH"...`, `include "PATH"...` — what a tarball holds
  beside the binaries (below);
- `build NS.ACTION capture="KEY"` — what makes a `file` artifact
  (below);
- `to TARGET formula=NAME channel=CHANNEL` — a delivery. A formula
  delivery names the formula file; a channel delivery publishes only
  that channel's releases to the target. A delivery to a
  `homebrew-tap` target must name its `formula=`; `vet map` refuses
  one that does not (`RELMAP-MAP022`).

### A tarball's libraries and files

A `tarball` holds the component's binaries at its top level, and beside
them the shared library of each `library` and each file of the
repository an `include` names:

```kdl
artifact cli-archive component="tools/cli" kind=tarball {
    name "cli-{version}-{triple}.tar.gz"
    checksum sha256
    platforms "x86_64-unknown-linux-gnu" "aarch64-apple-darwin"
    library "tools/libcli"
    include "tools/libcli/include/cli.h"
    to github
}
```

- `library "PATH"...` — a unit of the map whose crate builds a shared
  library (a Rust crate of `crate-type = ["cdylib"]`). The release
  build runs the one `kind=build` action that builds the unit (the
  component's own, where several do) over it, for the file's target
  and in the release profile as it builds the binaries; the action
  names the library by the capture `cdylib:NAME`, NAME its library's
  name, as `rust.build` does. The archive holds it under its
  platform's file name, `libNAME.so` on Linux and `libNAME.dylib` on
  macOS, and is kept only once its header says it is a shared object
  of the target's machine: an ELF shared object (`ET_DYN`) of the
  target's word size and machine, or on macOS a Mach-O dynamic library
  (`MH_DYLIB`) of its CPU. The component builds on each library (a
  build edge, so a change to the library reaches the archive);
- `include "PATH"...` — a file of the repository, from the root,
  packed under its file name and kept only as the repository holds it.

Every name in the archive is its own: a binary, a library and an
included file that would share one are refused.

### A file

A `file` artifact is one file a named build action makes, the same for
every platform, such as a WebAssembly module:

```kdl
artifact core-module component="tools/libcli" kind=file {
    name "cli-core-{version}.wasm"
    build cli.core-wasm capture="cli_core"
    checksum sha256
    to github
}
```

`build NS.ACTION capture="KEY"` names the `kind=build` action and the
key of its capture that names the file it made; the release build runs
it once, on the first of the release's build runners, and ships the
file under the artifact's name, listed in the release's `SHA256SUMS`
as every file is. A file artifact names `name` and `build`, takes no
`platforms`, `library` or `include`, and goes to a `deployment`,
`github-release` or `object-store` target; `build` on another kind,
`library` or `include` on anything but a tarball, and an `include`
that names no file of the repository fail `vet map` (`RELMAP-MAP031`),
and a `library` that names no unit fails as any unit reference does
(`RELMAP-LINK001`).
