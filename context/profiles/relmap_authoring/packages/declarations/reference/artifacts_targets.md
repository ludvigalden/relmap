# Artifacts and targets

A component with an artifact is a buildable; one whose artifact has a
target is a releasable. Declaring them builds and publishes nothing:
the declarations are what a pipeline reads to decide, and `relmap
deploy` reads the deployment targets to deploy to them
(`reference/deployments.md`). A `tarball` or `binary` artifact's files
are made by relmap's own release build, `relmap release build` (the
release workflow's `release-build: core.release-build`), from what the
map declares beside it: the component's build action (`rust.build` for
a Rust crate) builds its binaries (its identity's, `relmap identity`)
for each platform, and each file holds them at its top level and is
kept once every one answers `--version` with the release's version.
Nothing more is declared for it; a file of another kind is made by a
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
`worker-bundle`, `source-tag`, `binary`, `oci-image`, `package`.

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
- `to TARGET formula=NAME channel=CHANNEL` — a delivery. A formula
  delivery names the formula file; a channel delivery publishes only
  that channel's releases to the target. A delivery to a
  `homebrew-tap` target must name its `formula=`; `vet map` refuses
  one that does not (`RELMAP-MAP022`).
