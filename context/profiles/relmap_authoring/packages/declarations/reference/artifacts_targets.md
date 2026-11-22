# Artifacts and targets

A component with an artifact is a buildable; one whose artifact has a
target is a releasable. Nothing here builds or publishes: the
declarations are what a pipeline reads to decide.

## Targets

```kdl
repo demo {
    target github kind=github-release repo="demo-org/demo"
    target npm kind=npm-registry access=public {
        dist-tag stable "latest"
        dist-tag rc "next"
    }
    target api-worker kind=cloudflare-worker {
        env production name="demo-api" channel=stable route="api.demo.dev/*"
        env staging name="demo-api-staging" channel=rc
    }
}
```

The target kinds: `github-release`, `homebrew-tap`, `npm-registry`,
`go-module-proxy`, `cloudflare-worker`.

- `repo`, `access public|restricted` — where the target lives and who
  may read it;
- `dist-tag CHANNEL TAG` — the registry tag a channel's releases
  publish under;
- `env NAME name=... channel=... route=... main=...` — a named deploy
  environment bound to a channel; `route` is the traffic route and
  `main` the entry module when it differs from the default.

## Artifacts

```kdl
repo demo {
    artifact cli-tarball component="tools/cli" kind=tarball {
        name "{binary}-{version}-{triple}.tar.gz"
        checksum sha256
        platforms "aarch64-apple-darwin" "x86_64-unknown-linux-gnu"
        to github
    }
    artifact console-dist component="apps/console" kind=static version-embedded=#false
    artifact runtime-package component="pkg/es/runtime" kind=npm-tarball {
        to npm
    }
    artifact api-bundle component="services/api" kind=worker-bundle {
        to api-worker
    }
}
```

The artifact kinds: `tarball`, `formula`, `npm-tarball`, `static`,
`worker-bundle`, `source-tag`, `binary`.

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
  that channel's releases to the target.
