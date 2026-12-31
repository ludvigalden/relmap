# Profile documents

A profile document declares kinds: what makes a directory a workspace,
a component, or a part, which manifest fields yield a unit's public
identity, and which manifest entries and imports become dependency
edges. Extractors are declarative and never run code.

A profile roots at `profile NAME layer=CORE|ECOSYSTEM|STRUCTURE` and
may sit anywhere the map imports it from, including under `map/` and
the built-in `$relmap` library.

```kdl
profile demo-tools layer=structure {
    about "Repositories that carry a demo.toml manifest"
    import "$relmap/profiles/core/profile.kdl"

    facet ecosystem {
        tag demo description="The demo toolchain"
    }

    class demo-manifest {
        tags demo manifest
        glob "demo.toml"
        overrides toml-config
    }
    class demo-source {
        tags demo code source
        glob "*.rs"
    }

    component demo-tool {
        tags demo
        marker "demo.toml"
        contains demo-source
        manifests demo-manifest
        identity {
            id toml "demo.toml" "name"
            version toml "demo.toml" "version" default="0.0.0"
        }
        infer manifest toml "demo.toml" "dependencies.*" kind=build
    }
}
```

## Kinds

Workspaces, components and parts share one kind vocabulary: `workspace
KIND`, `component KIND` and `part KIND` each bind only the fields that
apply to them.

- `marker "FILE" toml=KEY | json=POINTER unless=KIND members=POINTER` — a file whose
  presence selects the kind; a name written with `*` is a pattern any
  file of the directory may match (`marker "*.tf"`); with a key, the
  file must also define it; with `unless`, a component marker selects
  no directory a workspace of that kind is marked at, or, naming a
  component kind, no directory a marker of that kind selects: the
  terraform profile's `tf-module` markers `*.tf` and `*.tofu` are
  `unless=tf-stack`, so a stack is a stack and every other directory
  of Terraform files a module. The node profile's
  `node-package` marker is `unless=node-workspace`, so a pnpm
  workspace root's `package.json` is the workspace's manifest, not a
  package, as a virtual Cargo workspace is no crate. On a workspace,
  a marker with `unless` selects no directory at or below one that a
  marker of the named kind without `unless` selects: the node
  profile's `package.json json="/workspaces"` marker is
  `unless=node-workspace`, so a package inside a pnpm workspace that
  declares `workspaces` for another tool is a member of the pnpm
  workspace, not a workspace of its own. With `members`, on a
  workspace, a JSON Pointer into the YAML file to the list of member
  directories: where there is no list, an empty one or one that names
  `.`, the root is a member too, so an `unless` naming the kind does
  not hold there. The node profile's `pnpm-workspace.yaml` marker is
  `members="/packages"`: a file of pnpm's settings alone leaves the
  root's `package.json` a package;
- `within KIND` — the enclosing kind a member must sit in;
- `contains CLASS...` — the file classes a member's files belong to
  (with every class that inherits one);
- `manifests CLASS...` — the manifests that carry the unit's identity;
- `identity { ... }` — the extractors that yield it;
- `envs METHOD OPERANDS` — a component's deploy environments, one per
  matched key;
- `infer MODE OPERANDS kind=... lang=... prefix=...` — the edge
  inference for the kind.

Fixture data marks no unit. A marker file that a map input covers, or
that a class carrying the `test` tag (directly or through a tag's
`parent`) claims, selects no workspace and no component, whatever its
kind. So a Cargo crate inside a declared fixture corpus is data of the
input, not a crate of the map; the same crate elsewhere is one. A
component the map declares by path stays one. An input covers a marker
file as data only for other units: where one of its `consumers` lies at
or below the directory the file would mark, the file is that unit's
own and marks it, as a pnpm workspace's `pnpm-workspace.yaml` and root
`package.json`, named in an input its packages consume, still mark the
workspace.

## Identity extractors

Each identity attribute lists its extractors in order; the first that
yields a value wins. The attributes: `id`, `name`, `version`, `binary`,
`private`.

An extractor's first argument is its method:

- `toml "FILE" "KEY.PATH"` — a key path into a TOML file;
- `json "FILE" "/POINTER"` — a JSON pointer into a JSON file;
- `yaml "FILE" "POINTER"` — a pointer into a YAML file;
- `line "FILE" "REGEX" capture=NAME` — a regular expression over a
  file's lines;
- `inherit "KEY" from=workspace` — a key the enclosing workspace
  defines, as `version.workspace = true` resolves against
  `[workspace.package]`.

Properties refine the match: `template` composes the extracted value
(`{component.id|snake}`), `keys=#true` yields each key of a mapping,
`equals=#VALUE` makes the extractor a predicate, and `default`
supplies a value when nothing matched.

## Import inference and named inferences

`infer manifest METHOD OPERANDS kind=...` reads manifest entries as
edges. `infer paths METHOD "FILE" "POINTER" kind=... [prefix="TEXT"]`
reads every string the pointer selects in the manifest as a path from
the component's directory, a `*` segment standing for each item of a
list or value of an object; with `prefix`, only a string that starts
with it, read past it. A path to a file or directory of the
repository is an edge to the component holding it (none to the
component itself); a URL, a remote reference (`git::…`,
`github.com/org/repo//dir`) or a path the tree does not hold makes
none. The kubernetes profile reads a kustomization's `resources`,
`components` and `bases` so, and a chart's `file://` dependencies
(`infer paths yaml "Chart.yaml" "/dependencies/*/repository"
prefix="file://"`). `infer terraform-modules kind=...` reads the
literal `source` of each top-level `module` block in the component's
own `.tf` and `.tofu` files, parsed as HCL and never evaluated: a local
one (`./…`, `../…`) is an edge to the module directory; a registry,
git or URL source makes none. A source an expression gives, which
`terraform init` refuses, makes none and is `RELMAP-MAP027`; a file that
does not parse is `RELMAP-MAP026`, at the position where it stops, and
yields no edge. The binding inference parses its stack files the same
way. A path either form reads that
leaves the repository is a dependency the map declares a checkout for
(`RELMAP-MAP014`), as a manifest's path is. `infer imports lang=rust|ts|go kind=...` names the language a
kind's source files import in; `check undeclared-import` reads them
(`reference/rules_checks.md`), and they add no edge.

A profile may also declare a named inference a map input invokes. The
terraform profile's binding inference turns a stack's literal bindings
into edges — service bindings become runtime edges, storage and queue
bindings become data and runtime edges — never evaluating HCL:

```kdl
infer terraform-bindings {
    binding service kind=runtime ordering=callee-first
    binding d1 kind=data
    binding kv kind=data
    binding queue kind=runtime
}
```

A binding belongs to a top-level block of a stack file, a resource or a
module call, whose literal `name` (else `script_name`) is the calling
worker. It is a nested block named `<kind>_…binding`, or an entry of the
block's `bindings` attribute: a map or a list of object literals, each
naming its kind in a literal `type`. A kind is the first word of the
block's name or of the `type` (`kv_namespace` is `kv`). `target=ATTR`
names the literal attribute that holds the bound worker, `service` when
unset, as the provider writes it. A module that wraps the provider and
names what it binds in another attribute is read by an inference of
the map's own profile:

```kdl
profile stack layer=structure {
    infer worker-bindings {
        binding service kind=runtime ordering=callee-first target=ref
    }
}
```

The calling and the bound worker are each the unit known by that
name: by an identifier a kind reads (a wrangler config's `name`), by
the `id` the map declares for the unit, or by an `alias` the map
declares for it (`reference/workspaces_units.md`), which names the
worker a unit is deployed as without changing its public `id`. A
binding that names no unit makes no edge.

## License texts

The core profile's `license-text` class claims the license files a
repository carries, at any depth: `LICENSE`, `LICENCE` and `COPYING`,
each also with an extension or a dash suffix (`LICENSE.MIT`,
`LICENSE-APACHE`, `COPYING.txt`), and the SIL font license a font
ships beside it (`OFL.txt`, `OFL-1.1.txt`). It overrides `markdown`, so
`LICENSE.md` is license text. A file that only starts with the word,
such as `LICENSING.txt`, is not claimed.

## Generated kdlith manifests

The core profile's `kdlith-manifest` class claims the `kdlith-manifest`
file kdlith writes into each crate it generates, at any depth, tagged
`generated` and `config`. The crate's other files are claimed by the
ecosystem profile's classes, so a map needs no class of its own for a
generated reader crate.

## Run libraries

A profile's `tools.kdl` declares the tools, parsers and actions of its
ecosystem, each named `PROFILE.NAME`; a map that imports the document
has its actions in effect:

```kdl
profile rust layer=ecosystem {
    import "profile.kdl" repeated=coalesce
    import "../core/parsers.kdl" repeated=coalesce

    tool cargo {
        about "Cargo and the Rust toolchain"
        version "cargo" "--version" match=#"cargo (?<version>\S+)"#
        prune "target"
        provide host
    }
    action rustfmt kind=format tool=rust.cargo {
        on files {
            classes rust-source
            not-tags generated
        }
        check "rustfmt" "--check" "--files-with-diff" "{files}" {
            ok 0
            findings 1
            parse core.paths rule="format" severity=error fixable=#true
        }
        fix "rustfmt" "{files}"
    }
}
```

A library imports the profile documents whose classes, tags and kinds
its actions select by, and the libraries it refers to, each with
`repeated=coalesce`. `reference/run_declarations.md` is the reference
of every node.

## The built-in library

The `$relmap` library the binary embeds holds the profiles a
repository's map documents lean on:

| Document                                                               | Declares                                                                                                                                                                                                                                                                                                                                                                         |
| ---------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core/profile.kdl`                                                     | the content tags (code, source, test, config, manifest, docs, generated), the generic configuration classes, including `kdl-config`, `license-text`, `shell-script`, `shell-executable`, `dockerfile` and `github-workflow`                                                                                                                                                      |
| `core/changelog.kdl`                                                   | the built-in changelog configuration layer (see `reference/changelog_config.md`)                                                                                                                                                                                                                                                                                                 |
| `rust/profile.kdl`                                                     | `rust-workspace`, `rust-crate`, `rust-module`                                                                                                                                                                                                                                                                                                                                    |
| `node/profile.kdl`                                                     | `node-workspace`, `node-package`                                                                                                                                                                                                                                                                                                                                                 |
| `go/profile.kdl`                                                       | `go-workspace`, `go-module`, `go-package`, `go-binary`, and `go-generated` sources                                                                                                                                                                                                                                                                                               |
| `python/profile.kdl`                                                   | `python-project` and its sources, tests, manifest and lock                                                                                                                                                                                                                                                                                                                       |
| `terraform/profile.kdl`                                                | `tf-stack`, `tf-module` and their module edges, `tofu-source`, `tofu-test`, `tf-vars`, `terragrunt-config`, `tf-tool-config` and the `terraform-bindings` inference                                                                                                                                                                                                              |
| `kubernetes/profile.kdl`                                               | `helm-chart` and `kustomize-dir` with the edges their local references make, `k8s-manifest`, `kustomization`, `helm-template` and `helm-template-yaml`                                                                                                                                                                                                                           |
| `cloud/profile.kdl`                                                    | `packer-template` and `packer-template-json`                                                                                                                                                                                                                                                                                                                                     |
| `containers/profile.kdl`                                               | `earthfile` and `dagger-module`                                                                                                                                                                                                                                                                                                                                                  |
| `services/profile.kdl`                                                 | `caddyfile` and `air-config`                                                                                                                                                                                                                                                                                                                                                     |
| `security/profile.kdl`                                                 | files SOPS encrypted (`sops-encrypted-yaml`, `sops-encrypted-json`) and `scanner-ignore`                                                                                                                                                                                                                                                                                         |
| `sql/profile.kdl`                                                      | `sqlc-project`, `atlas-project`, `atlas-config`, `atlas-sum` and `sqruff-config`                                                                                                                                                                                                                                                                                                 |
| `cloudflare/profile.kdl`                                               | `cf-worker` with environments and the assets ships edge; `_headers` and `_redirects` as `static-routing`                                                                                                                                                                                                                                                                         |
| `content-site/profile.kdl`                                             | `content-site`, a versioned site keyed by its domain                                                                                                                                                                                                                                                                                                                             |
| `api/profile.kdl`                                                      | `buf-module`, and `proto-source`, `buf-config`, OpenAPI documents, `hurl-file` and `k6-script`                                                                                                                                                                                                                                                                                   |
| `build/profile.kdl`                                                    | `bazel-workspace`, `conan-package`, and Bazel, CMake, Conan, just, Task and Ninja files                                                                                                                                                                                                                                                                                          |
| `config/profile.kdl`                                                   | `cue-source`, `pkl-source`, `pkl-test`                                                                                                                                                                                                                                                                                                                                           |
| `dart/profile.kdl`                                                     | `dart-package` and its sources, tests, pubspec and lock                                                                                                                                                                                                                                                                                                                          |
| `deno/profile.kdl`                                                     | `deno-project`, `deno-config`, `deno-lock`, `deno-test`                                                                                                                                                                                                                                                                                                                          |
| `ctxmod/profile.kdl`                                                   | `ctxmod-module`, a context module keyed by its `path`, and the classes of its declarations                                                                                                                                                                                                                                                                                       |
| `docs/profile.kdl`                                                     | `vale-config` and `prose-markup`                                                                                                                                                                                                                                                                                                                                                 |
| `dotnet/profile.kdl`                                                   | .NET sources, project files, solutions and locks                                                                                                                                                                                                                                                                                                                                 |
| `git/profile.kdl`                                                      | `commitlint-config` and `git-hooks-config`                                                                                                                                                                                                                                                                                                                                       |
| `gleam/profile.kdl`                                                    | `gleam-project` and its sources and manifest                                                                                                                                                                                                                                                                                                                                     |
| `jvm/profile.kdl`                                                      | `gradle-project`, `gradle-project-groovy`, `maven-project`, Java and Kotlin sources, Gradle builds, `pom.xml`                                                                                                                                                                                                                                                                    |
| `ocaml/profile.kdl`                                                    | `dune-project`, OCaml sources and dune files                                                                                                                                                                                                                                                                                                                                     |
| `php/profile.kdl`                                                      | `composer-package` and its sources, manifest and lock                                                                                                                                                                                                                                                                                                                            |
| `ruby/profile.kdl`                                                     | `ruby-bundle` and its sources, manifest, lock and version file                                                                                                                                                                                                                                                                                                                   |
| `swift/profile.kdl`                                                    | `swift-package` and its sources and manifest                                                                                                                                                                                                                                                                                                                                     |
| `apple/profile.kdl`                                                    | the apps a map names (`ios-app`, `watchos-app`, `macos-app`, `app-extension`), Xcode projects, XcodeGen specs, Tuist manifests, property lists, entitlements, privacy manifests, asset and String Catalogs, xcconfigs, interface files, test plans and fastlane's files                                                                                                          |
| `wasm/profile.kdl`                                                     | `grain-source`                                                                                                                                                                                                                                                                                                                                                                   |
| `zig/profile.kdl`                                                      | `zig-package`, `zig-source`, `zig-manifest`                                                                                                                                                                                                                                                                                                                                      |
| `core/parsers.kdl`                                                     | the parsers every run library reads tool output with (`core.paths`, `core.positions`, `core.matched-lines`, `core.relmap-diagnostics`, `core.sarif`, `core.junit`, `core.exit`)                                                                                                                                                                                                  |
| `core/tools.kdl`                                                       | file hygiene checks and the formatters and linters of the generic file classes                                                                                                                                                                                                                                                                                                   |
| `rust/tools.kdl`, `go/tools.kdl`, `node/tools.kdl`, `python/tools.kdl` | each ecosystem's tools and actions, in effect in a map that imports the document; `reference/run_libraries.md` lists them                                                                                                                                                                                                                                                        |
| `terraform/tools.kdl` and the other infrastructure libraries           | the same for `terraform`, `cloud`, `kubernetes`, `containers`, `services`, `security` and `sql`, each tool also runnable as `NS.TOOL-run`                                                                                                                                                                                                                                        |
| the other `tools.kdl` documents                                        | the libraries of further ecosystems and tools (`zig`, `wasm`, `gleam`, `config`, `ctxmod`, `docs`, `git`, `api`, `build`, `php`, `ruby`, `jvm`, `dart`, `dotnet`, `ocaml`, `swift`, `apple`, `github`, `bun`, `deno`, `utilities`, `interactive`, `relmap`, `webprobe`); `bun`, `github`, `utilities`, `interactive`, `relmap` and `webprobe` have no `profile.kdl` of their own |
| `cloud/awscli.asc`, `swift/keys.asc`                                   | public keys a recipe checks a signature with, named `$relmap/profiles/…` in `keyring=`                                                                                                                                                                                                                                                                                           |

`relmap library check DIR` compares a directory holding `profiles/`
and `schemas/` trees with the embedded library; any difference fails
with the drifted file named.
