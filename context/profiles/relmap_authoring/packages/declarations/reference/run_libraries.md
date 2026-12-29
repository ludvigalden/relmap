# Built-in run libraries

relmap embeds a run library for each ecosystem it maps, beside the
profiles: `profiles/NAME/tools.kdl`, imported as
`$relmap/profiles/NAME/tools.kdl`. Importing one puts its actions in
effect, except those declared `default=off`, which a map switches on
with `enable NS.NAME`; `disable`, `configure` and the rest of
`reference/run_declarations.md` apply to them as to a repository's
own. `relmap list actions` and `relmap list tools` show each as it
stands in a repository.

```kdl
repo demo {
    import "$relmap/profiles/core/tools.kdl"
    import "$relmap/profiles/rust/tools.kdl"
    area "pkg" "tools" "*.md"
    enable core.shell-lint core.prettier-format
    configure rust.cargo { pin "1.100.0" }
}
```

Every library records, in a comment, the versions its flags, exit
codes and output shapes were verified against; a tool is pinned where
its output decides the verdict, and the pin is what a recipe installs
into the tool store when the host has another version (see
`relmap tools`). A library with a `typecheck` action gates its own
actions: a member with an error of that kind is not linted or tested
(`gate typecheck { blocks lint test }`; go's gate is at `level=info`;
node's is speculative, its linters starting beside tsc). Formatting is
not gated: a formatter only parses, so a member that does not compile
is still formatted, save in dotnet, whose `dotnet format` builds the
project. The libraries with fixers or generators order them
`fix-order generate lint format`, core `fix-order lint format`; build,
bun, ctxmod, docs, git, github, interactive, jvm, playwright, relmap,
security, utilities and webprobe declare neither a gate nor an order, and apple, cloud, containers,
kubernetes, services, sql and terraform an order alone.

A tool that reads credentials names them (`secret-name`) and the login
it keeps (`login`, with the command that makes it); its `NS.TOOL-run`
action receives each of them as an optional secret, so that what the
caller holds still reaches the tool when it is named, while every
other task is kept from it. The actions that change something remote
(`cloudflare.wrangler-deploy`, `terraform.terraform-plan` and
`-apply`, `node.npm-publish`, `rust.cargo-publish`,
`python.uv-publish`) are `kind=run` and carry a label; the libraries
ship the secret sources `security.op`, `security.sops`,
`security.vault`, `cloud.gcloud-token` and `cloudflare.cf-profile`
(`reference/credentials.md`).

Every format action declares `concern format`, and the JavaScript and
TypeScript linters and type-checkers `concern lint` or `concern
typecheck` (`reference/run_declarations.md`, Tool choice): where two
of them in effect claim one file, the map's `choose`, else the
libraries' `prefer`, decides which serves it. Core prefers a formatter
whose configuration resolves; node ranks, for formatting, Biome, then
oxfmt, then prettier, then dprint by configuration, then by a
dependency (`@biomejs/biome`, `oxfmt`, `prettier`) or a script that runs
one; for linting sources oxlint, then ESLint, then Biome; for
type-checking oxlint (where its `options.typeCheck` is on) before tsc;
for import order Biome's assist, then oxfmt. node's dependency signals
read `package.json` (dependencies of every kind) and the pnpm catalogs,
its script signals `package.json` scripts.

## core

`core/parsers.kdl` holds the parsers every library reads output with:
`core.paths` (one path per line), `core.positions`
(`path:line[:column]: [severity:] message`), `core.matched-lines`
(`grep -nH`: a path and a line), `core.relmap-diagnostics` (relmap's
own `error[RELMAP-…]: message` and its `-->` line), `core.sarif`,
`core.junit` and `core.exit`. A map that wants the parsers alone imports that document.

`core/tools.kdl` adds checks for the file classes of every repository,
the tool `core.python3` (the host's CPython, which the recipes of
tools published on PyPI build a virtual environment with), and the
tool `core.minisign` (minisign 0.12, from its release archives,
their digests checked against the project's own signing key): a recipe
whose download carries a `signature minisign` may `requires
core.minisign` to have the store provide the checker.
The hygiene checks need nothing but POSIX tools from the host (`grep`,
`sh`, `find`) and are in effect wherever the document is imported, as
is `core.versions`, which runs the relmap running the check. The
others are opt-in, each with a pinned tool and a recipe: prettier
installs with the host's npm, yamllint into a virtual environment of
the host's Python, the rest from their release archives. The
formatters among them run only where their configuration file is
found at or above a file, which is also what makes them its owner.

| Action                              | Kind   | Selects                                                                                                                   | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ----------------------------------- | ------ | ------------------------------------------------------------------------------------------------------------------------- | ------- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core.trailing-whitespace`          | lint   | files tagged source, config, docs, test or manifest, not generated, not fixture, not code, but markdown                   | on      | -      | grep; fix form; code is its formatter's (a blank in a string literal is no whitespace to strip)                                                                                                                                                                                                                                                                                                                                                     |
| `core.code-trailing-whitespace`     | lint   | files tagged code, not generated, not fixture                                                                             | off     | -      | grep; no fix form: in a string literal the blank is part of the program                                                                                                                                                                                                                                                                                                                                                                             |
| `core.markdown-trailing-whitespace` | lint   | `*.md`, `*.mdx`, `*.markdown`, not generated, not fixture                                                                 | on      | -      | grep; two trailing spaces are a line break and stay; one, three or more, or a line of blanks are findings; where `core.markdown-lint` is configured for a file, rumdl judges its trailing whitespace instead (concern `trailing-whitespace`); fix form                                                                                                                                                                                              |
| `core.conflict-markers`             | lint   | files tagged source, config, docs, test or manifest                                                                       | on      | -      | grep                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `core.private-keys`                 | lint   | every file                                                                                                                | on      | -      | grep; PEM private key armour                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `core.final-newline`                | lint   | as trailing-whitespace, code included                                                                                     | on      | -      | one awk a batch; fix form                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `core.large-files`                  | lint   | every file                                                                                                                | on      | -      | find; over 1 MiB, a warning; `args size "-size" "+500k"` sets another                                                                                                                                                                                                                                                                                                                                                                               |
| `core.prettier-format`              | format | `markdown`, `yaml-config`, `json-config`, `github-workflow`, `stylesheet`, `graphql-source`, `html-markup`, not generated | off     | -      | prettier 3.8.1; one task per configuration, which is required: `.prettierrc*`, `prettier.config.*` (`.ts`, `.mts`, `.cts` too), or a `package.json` with a `prettier` key; claims what `.prettierignore` and `.gitignore` at the root and beside the configuration leave, and passes them with `--ignore-path`; probe `--file-info`; fix form                                                                                                       |
| `core.taplo-format`                 | format | `*.toml`, not generated                                                                                                   | off     | -      | taplo 0.10.0; `taplo.toml` or `.taplo.toml` required; fix form                                                                                                                                                                                                                                                                                                                                                                                      |
| `core.kdl-format`                   | format | `*.kdl`, not generated, not fixture                                                                                       | on      | -      | kdlith `fmt auto`, each file under the schema its class names (`schema` on a class; `relmap-map` and `relmap-changelog` name relmap's own); fix form; the newest kdlith; a kdlith a map pins without `fmt auto` skips it                                                                                                                                                                                                                            |
| `core.markdown-lint`                | lint   | `markdown`, not generated                                                                                                 | off     | -      | rumdl 0.3.4; `.rumdl.toml` or `rumdl.toml` required; its cache per checkout in the store; fix form                                                                                                                                                                                                                                                                                                                                                  |
| `core.yaml-lint`                    | lint   | `yaml-config`, `yamllint-config` (`.yamllint`), not generated                                                             | off     | -      | yamllint 1.38.0; its default rules where the repository has no configuration, with 120-column lines, the document-start marker not required, and truthy keys not flagged                                                                                                                                                                                                                                                                            |
| `core.shell-lint`                   | lint   | `shell-script`, `shell-executable`, not generated                                                                         | off     | -      | shellcheck 0.11.0                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `core.dockerfile-lint`              | lint   | `dockerfile`                                                                                                              | off     | -      | hadolint 2.14.0                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `core.workflow-lint`                | lint   | `github-workflow`                                                                                                         | off     | -      | actionlint 1.7.7; every finding an error                                                                                                                                                                                                                                                                                                                                                                                                            |
| `core.dprint-format`                | format | every file, not generated                                                                                                 | off     | -      | dprint 0.64.3; `dprint.json` (or `.dprint.json`, `.jsonc`) required; claims the file types of the plugins its configuration names (everything with the exec plugin), within its `includes` and `excludes`; needs the network; fix form                                                                                                                                                                                                              |
| `core.shell-format`                 | format | `shell-script`, `shell-executable`, not generated                                                                         | off     | -      | shfmt 3.14.1; reads `.editorconfig`; fix form                                                                                                                                                                                                                                                                                                                                                                                                       |
| `core.editorconfig-check`           | lint   | files tagged source, config, docs, test or manifest, not generated                                                        | off     | -      | editorconfig-checker 4.0.2; `.editorconfig` required, which the repository that enables it commits; indentation a multiple of `indent_size`, line endings, the final newline, trailing whitespace and line length where `max_line_length` is set; the baseline below the formatters, which own what a section `unset`s; its own exclusions still apply; fix form                                                                                    |
| `core.versions`                     | lint   | the repository                                                                                                            | on      | -      | `relmap versions`: each version file a line declares holds the changelog's latest release of its line, and each `Cargo.lock` entry of a package a Cargo manifest's version governs holds that version; fix form `relmap versions --write`; nothing to check in a map that declares no version file. A request that names paths runs it only for the changelog, the map, a version file, a `Cargo.lock`, or, for a workspace version, a `Cargo.toml` |

Every core tool with a recipe also says where its versions are listed
and the version it installs when no pin applies, so a repository can
pin another (`configure core.shfmt { pin "^3" }`). dprint fetches the
plugins its configuration names on first use, into a per-user cache;
its tasks need the network.

The core profile classifies what these select: `shell-script`
(`*.sh`, `*.bash`), `shell-executable` (a file whose first line runs a
POSIX shell), `dockerfile` (`Dockerfile`, `Dockerfile.*`,
`*.Dockerfile`, `Containerfile`) and `github-workflow` (YAML under
`.github/workflows`). It also gives the files a repository's tree
carries beside its sources a class, so none is left unclassified:
`vcs-config` (`.gitignore`, `.gitattributes`, `.gitmodules`,
`.mailmap`, `.git-blame-ignore-revs`), `editor-config`
(`.editorconfig`), `ignore-list` (`.dockerignore`, `.prettierignore`
and the other ignore lists tools read), `prettier-config`
(`.prettierrc`), `tool-versions`, `stylesheet` (`*.css`, `*.scss`,
`*.sass`, `*.less`), `graphql-source` (`*.graphql`, `*.gql`),
`yamllint-config` (`.yamllint`, which `core.yaml-lint` checks and no
formatter takes, knowing no parser by that name), `html-markup`,
`site-metadata` (`*.webmanifest`, `robots.txt`,
`humans.txt`, `security.txt`), `xml-config`, `keep-file` (`.gitkeep`,
`.keep`), and, under tags no hygiene check selects, `media` (images,
fonts, audio, video and PDF, tagged `asset`), `json-lines`
(`*.jsonl`, `*.ndjson`, tagged `data`) and `source-map` (`*.map`,
generated). The taplo formatter is handed the configuration it resolved
(`--config`), so a map may name one kept elsewhere:
`configure core.taplo-format { config ".config/taplo.toml" }`.

`core.kdl-format` writes every KDL document in kdlith's canonical
layout, and is the one core formatter in effect by default. A class
says which schema its files are read under (`schema
"schemas/shop.kdl"`, from the repository root), and the action hands
each file to `kdlith fmt auto` after `--schema=` and that schema's
absolute path (`member "--schema={schema}" "{path}"`): data follows
its schema's layout rules and field order, a schema definition the
meta-schema's, and any other document the layout alone. The core
library classifies `kdl-config` (`*.kdl`) and, at the root, the map's
own documents as `relmap-map` (`map/`, `map.local/`) and a changelog's
as `relmap-changelog` (`changelog/`), each under the schema relmap
carries (`$relmap/schemas/…`, written out from the binary for the
task). Fixture data is left as written, since a fixture may pin a
position or a spelling; a map leaves out more with `configure
core.kdl-format { except "PATTERN" }`. kdlith is the newest release
or newer (`pin "latest"`): the one `KDLITH_BIN` names, which must be at
or above the newest release (an older one is `RELMAP-TOOL002`), else the
host's where it is at or above it (a build of kdlith's main branch
included), else the release archive for the platform (Linux
with glibc 2.34 or later, macOS), else the release's tag built with
the host's cargo. Unless a map pins it, nothing older than 0.7.0 is
taken (`accept ">=0.7.0"`), which would refuse the schemas relmap
carries (`KDLITH-BND005`). A release of kdlith that lays documents out
anew shows as findings here in every repository that pins none, and
`relmap fix` applies it. A map that pins a version (`configure core.kdlith {
pin "…" }`) takes what that version binds, and writes its reason
beside the pin.
It also classifies `archive` (`*.zip`, `*.tar`, `*.gz` and the like)
and `ebook` (`*.epub`, `*.mobi`, `*.azw3`), both tagged `asset`,
tab-separated data as `csv-data`, and `rc-config`, a tool's run-control
file (`.*rc`, which `prettier-config` overrides for `.prettierrc`). The docs
profile classifies typeset documents: `typst-source` (`*.typ`),
`latex-source` (`*.tex`, `*.sty`, `*.cls`, `*.bib`) and
`lilypond-source` (`*.ly`, `*.ily`).

Every formatter and linter of the libraries passes by every file of
an area declared `role=fixture` (the `fixture` tag), so a fixer never
rewrites a test's input and a test's input is never held to the
repository's style; the security scanners (`core.private-keys`,
`core.large-files`, the secret scanners) still read it.

## rust

The tool `rust.cargo` is pinned by `rust-toolchain.toml`
(`toolchain.channel`) or a `rust-toolchain` file, which holds a bare
version or the same TOML, its `channel` on a line of its own
and a release channel or version; a toolchain the host
lacks is installed into the store with the host's rustup (`rust.rustup`),
and no probe installs one by itself. A store toolchain's tasks get
`RUSTUP_TOOLCHAIN` naming it by path, so `cargo clippy` and `cargo fmt`
run it even where cargo finds the host's rustup proxies first. A host toolchain counts only
where its rustfmt and cargo-clippy run. Where a file of the repository
pins it (a toolchain file, or one the map's own `pin` names), its tasks
get `RUSTUP_TOOLCHAIN` too, the pin as written: a task that starts cargo
or rustc outside the repository, where rustup's default would run, so
runs the pinned toolchain. Another `rust-toolchain.toml`, further down
the tree or in another checkout, and a directory override of rustup's
are then not read, as they are not with a store toolchain. The variable
is not set where the host's toolchain of that name is missing,
incomplete or of another version, where the host's cargo is no rustup
proxy, or where no file writes the pin: rustup picks its own then.
Where the host has no rustup,
`rust.rustup` is installed from its release (`rustup-init`, run by the
name rustup). Stable releases are listed from the Rust tags, so a
range or `latest` resolves to a release; a channel (`stable` is the
newest release, `beta`, `nightly`, `nightly-DATE`) is handed to rustup
as written. Each checkout has its own target
directory outside the tree, and `target` is never walked. cargo's
tasks share that directory, so they run one at a time (the exclusive
key `cargo-build-dir`). Every cargo command that resolves the
workspace runs with `--locked`, so no check, lint, test or build
rewrites `Cargo.lock`: a lock that no longer matches the manifests is
the `lockfile` finding (`fixable`, by `relmap fix`, whose
`rust.lockfile` lets cargo record the change), placed on the
workspace's directory so that a request inside the workspace keeps
it; what cargo says on standard error when it stops before the
compiler (a manifest it cannot read, a build script that failed) is a
`cargo` finding at the position it names.

`rust.check` takes the request's option `target=TRIPLE` (`--option`,
run verbs in the usage profile): it type-checks for that target triple
instead of the host's, `cargo check --target TRIPLE`, so code under
`#[cfg(target_os = "macos")]` gets a compile proof from Linux. The
caller's `CARGO_BUILD_TARGET` never reaches a task (`rust.cargo` drops
it): only a request that names the target checks for another one.
Such a request takes `rust.cargo` from the store alone, never from the
host: the recipe adds the target's standard library (`rustup target
add`) to the pinned toolchain, in an entry keyed by the triple that the
lock does not record, so a host without rustup checks for any target
rustup ships, and the plain toolchain stays as it was. One target per
request: a later `--option target=` replaces an earlier, so each
triple is a run of its own. A target-specific check does what
rust.clippy does not report, so clippy does not subsume it, and it
gates nothing that runs for the host (a finding of it withholds no
lint or test). A build script that compiles C, or a link, may need a
C toolchain for the target: the repository names it in a configure,
`configure rust.check { env CC_aarch64_apple_darwin "…" when="option
target" }` (or `CARGO_TARGET_<TRIPLE>_LINKER`). rust.check's time
limit is 30 minutes, as a cold check for another target builds the
whole dependency graph again (6 to 13 minutes for a darwin target of a
large workspace).

A repository's own action that builds for a second target fixes the
option for its tasks instead: `action wasi kind=build tool=rust.cargo {
option target fixed="wasm32-wasip1"; run "cargo" "build" "--target"
"{option.target}" … }` has the recipe add that target's standard
library on every run that plans it, with no `--option`, in the entry
of that triple, while rust.check and every other task of the run keep
the host's toolchain and target. A request's `--option target=` still
reaches rust.check alone; the fixed action keeps its own triple.

| Action               | Kind      | Selects                                                                                                      | Default | Labels    | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | --------- | ------------------------------------------------------------------------------------------------------------ | ------- | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rust.rustfmt`       | format    | `rust-source` files, not generated, every file of the crate (`narrow widen`), one task per crate             | on      | -         | the crate's edition; handed only the files no other member reaches through `mod NAME;`, as cargo fmt hands it the targets' roots; not gated by the typecheck; fix form                                                                                                                                                                                                                                                                                                                        |
| `rust.check`         | typecheck | `rust-crate` units, one task per workspace                                                                   | on      | -         | `--keep-going`, all targets; subsumed by clippy; option `target`, `--target`, which keeps it unsubsumed                                                                                                                                                                                                                                                                                                                                                                                       |
| `rust.clippy`        | lint      | `rust-crate` units, one task per workspace                                                                   | on      | -         | subsumes `rust.check` and gates in its place; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `rust.doc`           | lint      | `rust-crate` units, one task per workspace                                                                   | on      | `doc`     | runs with `--with doc` or when named                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `rust.lockfile`      | generate  | `rust-lock` files, beside their `Cargo.toml`                                                                 | on      | -         | check `cargo metadata --locked`; run `cargo update --workspace`; a manifest cargo cannot read is a `cargo` finding at its position                                                                                                                                                                                                                                                                                                                                                            |
| `rust.test`          | test      | `rust-crate` units, one task per workspace                                                                   | on      | -         | `--locked`; libtest's totals cross-checked; work tests in a work copy (`reference/work_tests.md`), one under `tests/` declared as a `[[test]]` target of its crate so a crate with `autotests = false` runs it too; option `filter`, libtest's filter after `--`                                                                                                                                                                                                                              |
| `rust.crate-tests`   | test      | standalone crates of a work-test directory (`project "Cargo.toml"`), one task per crate; nothing in the tree | on      | -         | runs only under `relmap test --work`, whether or not `rust.test` is in effect: `cargo test --locked --no-fail-fast --manifest-path CRATE/Cargo.toml` from the crate's directory, against its own `Cargo.lock`, in a build directory of its own; a crate that does not build is `work-not-compiled` (`reference/work_tests.md`); what a test binary or its children write to standard error is no error of cargo's; a failed test's finding is placed where it panicked, its output the detail |
| `rust.build`         | build     | `rust-crate` units, one task per workspace                                                                   | on      | -         | runs when named or needed; each executable as `{capture.build.NAME}`, and a `cdylib` crate's shared library as `{capture.build.cdylib:NAME}` (NAME its library's name; one of cargo's outputs for it, beside which the library lies)                                                                                                                                                                                                                                                          |
| `rust.cargo-publish` | run       | `rust-crate` units, from each unit's root                                                                    | on      | `publish` | `cargo publish`; needs the network and `CARGO_REGISTRY_TOKEN`, unless `~/.cargo/credentials.toml` holds a login                                                                                                                                                                                                                                                                                                                                                                               |
| `rust.cargo-run`     | run       | the repository                                                                                               | on      | -         | `relmap run rust.cargo-run -- ARGS`                                                                                                                                                                                                                                                                                                                                                                                                                                                           |

## go

The tool `go.go` is pinned by the `toolchain` line of `go.mod`, else
its `go` line, and runs with `GOTOOLCHAIN=local`, so the go that runs
is the one resolved; a missing toolchain is installed from the Go
module proxy's toolchain archive. A `go` line without a patch number
(`go 1.25`) stands for that line's first release, `1.25.0`, as go
itself reads it; any installed `1.25.x` satisfies it. `go.golangci-lint` needs `go.go`
first on its PATH, as do `go.mockery` and `go.staticcheck`. go, golangci-lint,
gofumpt, mockery and staticcheck list their versions from their tags
and install a default version where nothing pins one. A package directory is a target: tools are handed
explicit `./DIR` patterns. The go profile classifies generated sources
(`go-generated`) by their `// Code generated … DO NOT EDIT.` line,
generated test files such as mocks among them. The
go gate is at `level=info`: a package the toolchain cannot load is
withheld even when the reason is no error.

The go actions take the request's options (`--option`, run verbs in
the usage profile): `tags=LIST` is `-tags` to go.build, go.vet,
go.test, staticcheck and govulncheck, `--build-tags` to golangci-lint
and `--tags` to gremlins; `goos=OS` and `goarch=ARCH` set `GOOS` and
`GOARCH` for go.build, go.vet, golangci-lint, go.test, staticcheck and
govulncheck, which the caller's own never reach (`go.go` drops them,
so that nothing the caller happens to set builds for another platform
than the request names); `race` is go.test's `-race` (it needs cgo),
and `filter=EXPR`, `relmap test --filter EXPR`, its `-run`. `go.go`'s
version probe also reads the platform it runs on (`{fact.goos}`,
`{fact.goarch}`): go.test refuses tests built for another one
(`tool-unusable`, which withholds the verdict), while go.build, which a
test run's gate plans, compiles the packages and their tests for it,
so `relmap check --option goos=darwin` type-checks and vets a module
for macOS on a Linux host. govulncheck and gremlins are heavy: labelled
`heavy` (gremlins also `mutation`), they run only with `--with heavy`
or named. govulncheck is built from the Go module proxy's source with
`go install`, which checks it against the checksum database (no
release archives exist; 1.9.0 needs Go 1.26 to build, which go fetches
where the resolved one is older); gremlins installs from its release
archive, checked against the release's checksums.

| Action                | Kind      | Selects                                                                          | Default | Labels             | Notes                                                                                                                                                                                                                                                                             |
| --------------------- | --------- | -------------------------------------------------------------------------------- | ------- | ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `go.gofmt`            | format    | `go-source`, `go-test` files, not generated, outside `testdata`                  | on      | -                  | fix form                                                                                                                                                                                                                                                                          |
| `go.gofumpt-format`   | format    | as gofmt, one task per module                                                    | off     | -                  | gofumpt 0.9.1; subsumes `go.gofmt`; fix form                                                                                                                                                                                                                                      |
| `go.build`            | typecheck | directories of `go-source`, `go-test`, `go-generated` files, one task per module | on      | -                  | `go list -e -export -test`; a package whose dependency does not compile reported as information (`dependency-does-not-compile`), which withholds it, beside the error that is the cause; an import no requirement provides an error at its line                                   |
| `go.vet`              | lint      | as build                                                                         | on      | -                  |                                                                                                                                                                                                                                                                                   |
| `go.golangci`         | lint      | as build, at most 64 directories a task                                          | on      | -                  | golangci-lint 2.15.0; skipped where built with an older Go than the module's; fix form                                                                                                                                                                                            |
| `go.mod-tidy`         | generate  | directories of `go-module-manifest`, `go-lock` files, one task per module        | on      | -                  | check `go mod tidy -diff`, and a go.mod with no `go` line, which tidy adds; run `go mod tidy`, which may make go.sum; a generator, so `relmap fix` tidies a module that does not load before the typecheck gate runs                                                              |
| `go.test`             | test      | directories of `go-test` files, one task per module                              | on      | -                  | `go test -json -vet=off`; a package's own failure record is information beside the failures that cause it; work tests overlaid, vetted (`reference/work_tests.md`); options `filter` (`-run`), `race`, `tags`, `goos`, `goarch`; tests for a platform the host cannot run refused |
| `go.staticcheck-lint` | lint      | as build                                                                         | off     | -                  | staticcheck 2026.2.2; `staticcheck.conf` read by the tool                                                                                                                                                                                                                         |
| `go.govulncheck-lint` | lint      | as build                                                                         | on      | `heavy`            | govulncheck 1.9.0; each call into a known vulnerability at its call site in the module, the fixing version its detail; the summary of what is only imported or required is not read; exit 3 its findings exit; needs the network                                                  |
| `go.gremlins-test`    | test      | directories of `go-source` files, one task per package, from its module's root   | on      | `heavy` `mutation` | gremlins 0.6.0; scoped; each mutant a test of the package's tests (killed or timed out passed, lived failed and a finding at its position, not covered skipped); the packages below it excluded; `--workers {slots}`, `--timeout-coefficient 20`; a 2h limit                      |
| `go.mockery-generate` | generate  | `go-module` units with a mockery configuration, which is required                | on      | -                  | mockery 3.9.1; compared in a scratch copy; outputs are the configuration's `filename` (`mocks_test.go`)                                                                                                                                                                           |
| `go.go-run`           | run       | the repository                                                                   | on      | -                  | `relmap run go.go-run -- ARGS`: the resolved go with the arguments given                                                                                                                                                                                                          |

## node

`node.node` is pinned by `.nvmrc`, `.node-version` (a major or minor
version alone, `v24`, names its newest release) or an exact
`engines.node` (its versions from the Node.js release index, `lts` the
newest long-term release; a version file naming a major or minor
version, `24` or `v24`, is the newest release of it, and `lts/*` the
newest long-term one), `node.pnpm`, `node.npm`, `node.yarn` and
`node.nub` by `packageManager`, and `node.biome` by the version of
`@biomejs/biome` the lockfile resolved (`pnpm-lock.yaml`,
`package-lock.json`), else the version in `package.json` or the pnpm
catalog, else the schema version `biome.json` names
(`https://biomejs.dev/schemas/2.5.15/schema.json`, or `latest`);
`node.oxlint`, `node.oxfmt`, `node.oxlint-tsgolint`, `node.knip` and
`node.syncpack` by their dependency or catalog entry; each has a release recipe (knip and syncpack install
with npm into the store). npm, Yarn (1.x
from `yarn`, later from `@yarnpkg/cli-dist`) and upm install from the
npm registry, checked against its integrity, and run with the resolved
node; pnpm from 11 on comes as an archive. `node.oxlint-tsgolint`, the
type-aware linter oxlint runs, prints no version: the path
`OXLINT_TSGOLINT_PATH` holds or a `tsgolint` on PATH serves where no
version is pinned, else its platform package is fetched from the npm
registry; `node.oxlint-lint` puts it on PATH (`needs-tool`) only where
`options.typeAware` or `options.typeCheck` is on, so a plain lint
neither needs nor fetches it. `node.install` (pnpm) runs
only where `pnpm-lock.yaml` is, `node.npm-install` where
`package-lock.json` is (the `npm-lock` class), `node.yarn-install`
where `yarn.lock` is. A pnpm workspace that keeps its lockfile out of
git is installed with `--no-frozen-lockfile`, as its own `pnpm install`
resolves it. Whether a pnpm workspace is installed is read from what
its lockfile says, never from the files' times: an install that finds
nothing to do rewrites neither the lockfile nor pnpm's copy of it, and
a checkout gives the lockfile a new time whatever it holds. Dependencies
are a precondition: only `relmap install` runs `node.install`,
`node.npm-install` and `node.yarn-install`; the actions that need
dependencies name all three, whichever locks a package, and are
skipped (`needs-install`) until its probe holds. A package that does
not type-check is not linted or tested; its formatting needs no types
and runs. pnpm reads no `package.json` `workspaces`: a package inside a
pnpm workspace that declares them for another tool is a member, not a
workspace of its own. The node profile classifies `.nvmrc` and
`.node-version` (`node-version-file`), `.npmrc`, `.yarnrc` and
`.pnpmfile.cjs` (`npm-config`) and Biome's GritQL plugins (`*.grit`,
`biome-plugin`).

| Action               | Kind      | Selects                                                                                                                                                                                                     | Default | Labels             | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| -------------------- | --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `node.install`       | install   | `node-workspace` workspaces with a `pnpm-lock.yaml` or `pnpm-workspace.yaml`                                                                                                                                | on      | -                  | `pnpm install --frozen-lockfile`, `--no-frozen-lockfile` where no lockfile is; the probe holds when the lockfile says what pnpm's copy of it, `node_modules/.pnpm/lock.yaml`, says (read as YAML, its last document: quoting, style, comments and key order aside, never the times), each importer's direct dependencies but optional ones are in `node_modules`, and pnpm's own dependency check passes; it reads the block scalars and explicit keys pnpm writes, and takes a patch's `{hash, path}`, as pnpm 10 recorded it, for its hash; YAML it does not read (anchors, aliases, tags) fails it, and an install the probe still fails after says the probe's reason (`RELMAP-EXE013`) |
| `node.tsc`           | typecheck | `node-package` units, one task per `tsconfig.json`, which is required                                                                                                                                       | on      | -                  | `pnpm run typecheck` where the `package.json` beside the `tsconfig.json` has that script, else `tsc --noEmit`; incremental (`--incremental`, its build information in the store per checkout and project, never in the tree) for `tsc` itself and for a script that is one plain `tsc`, a script that does more running as written, a TypeScript that cannot (TS5053, TS5023, TS5094) run again without the flags; needs the install; type-checks its packages' `es-source` files for tool choice                                                                                                                                                                                           |
| `node.biome-format`  | format    | `es-source`, `package-manifest`, `json-config`, `stylesheet`, `graphql-source` files, not generated                                                                                                         | on      | -                  | Biome 2.2.4 unless pinned; `biome.json`, `biome.jsonc`, `.biome.json` or `.biome.jsonc` required; claims what `files.includes` and `formatter.includes` (the outermost configuration's too) admit, merged over what it `extends` (`"//"` the configuration above), less what `formatter.enabled` or a language's `formatter.enabled` turns off; probe `--verbose`; a configuration Biome refuses is a tool error; fix form                                                                                                                                                                                                                                                                  |
| `node.biome-lint`    | lint      | as biome-format                                                                                                                                                                                             | on      | -                  | `biome lint`, the linter alone; claims as biome-format by `linter.includes` and `linter.enabled`; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `node.biome-assist`  | lint      | as biome-format                                                                                                                                                                                             | on      | -                  | `biome check` with formatter and linter off: imports and keys out of order (concern `imports`); claims by `assist.includes` and `assist.enabled`; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `node.eslint`        | lint      | `es-source` files, not generated, one task per package                                                                                                                                                      | off     | -                  | the package's ESLint; a flat configuration required; needs the install; claims every file it selects; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `node.vitest`        | test      | `node-package` units, one task per `vitest.config.*`, which is required                                                                                                                                     | on      | -                  | from the configuration's directory; read as JUnit from a file of the task's (an `outputFile` among the options of a configured `junit` reporter sends the report elsewhere on Vitest 4 and 5, and the task is then an error); a run of no test file is no test; skipped where no package depends on vitest; needs the install; work specs under a rendered configuration (`reference/work_tests.md`); option `filter`, `--testNamePattern`                                                                                                                                                                                                                                                  |
| `node.stryker-test`  | test      | `node-package` units, one task per `stryker.config.*` or `stryker.conf.*`, which is required                                                                                                                | on      | `heavy` `mutation` | the package's StrykerJS, read from its clear-text report (verified against 10.1.1 with its Vitest runner); scoped; the request's files, and a directory's sources, are what it mutates; the counts for all files are the verdicts (killed and timed out passed, survived failed, no coverage and errors skipped), each survivor a finding at its position with the mutated code; its sandbox in the task's temporary directory; `--concurrency {slots}`; needs the install                                                                                                                                                                                                                  |
| `node.node-test`     | test      | `node-package` units                                                                                                                                                                                        | off     | -                  | `node --test`, read as TAP                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `node.oxlint-lint`   | lint      | `es-source` files, not generated, one task per configuration                                                                                                                                                | off     | -                  | oxlint 1.93.0; no `--config`, so nested configurations apply; `.oxlintrc.json`, `.oxlintrc.jsonc`, `oxlint.config.ts`, `oxlint.config.mts`; claims what `ignorePatterns` leaves; `--type-aware` where `options.typeAware` is on (needs TypeScript 7 or later, from the catalog or `package.json`), `--type-check` where `options.typeCheck` is, which makes it serve type-checking and its `typescript(TSNNNN)` findings that concern's; runs `node.oxlint-tsgolint`, on PATH only in those modes; probe `--debug=files`; fix form                                                                                                                                                          |
| `node.oxfmt-format`  | format    | `es-source`, `package-manifest`, `json-config`, `stylesheet`, `graphql-source`, `markdown`, `yaml-config`, `github-workflow`, `toml-config`, `html-markup` files, not generated, one task per configuration | off     | -                  | oxfmt 0.78.0 from npm, run by node; `.oxfmtrc.json`, `.oxfmtrc.jsonc`, `oxfmt.config.ts`, `oxfmt.config.mts`; `--list-different` (exit 1 differs, 2 a file that does not parse); claims what `.prettierignore` and `.gitignore` (root and beside the configuration, passed with `--ignore-path`) and `ignorePatterns` leave; serves import order where `sortImports` is set; fix form `--write`                                                                                                                                                                                                                                                                                             |
| `node.npm-install`   | install   | `node-package` units, one task per `package-lock.json`, which is required                                                                                                                                   | on      | -                  | `npm ci`; probed with `npm ls`; needs the network                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `node.yarn-install`  | install   | `node-package` units, one task per `yarn.lock`, which is required                                                                                                                                           | on      | -                  | `yarn install --immutable`; needs the network                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `node.knip-check`    | lint      | `package-manifest` files, one task per knip configuration, which is required                                                                                                                                | off     | -                  | knip 6.45.1; read as SARIF; the whole project however narrow the request; needs `node.install`; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `node.syncpack-lint` | lint      | `package-manifest` files, one task per syncpack configuration, which is required; the whole group under a narrower request                                                                                  | on      | -                  | syncpack 15.3.3 unless pinned (14 and 13 read too); its report read from both streams (15 writes standard error, 13 standard output); each instance out of line a finding, its notes warnings; where neither its configuration's `source`, the root manifest's `workspaces`, `pnpm-workspace.yaml` nor `lerna.json` names the packages, 14 and later are given each manifest of the group as `--source`; a run that read no manifest (13 and 14 say so and exit 1) is a skip, `no-packages`, never clean; fix form                                                                                                                                                                          |
| `node.npm-publish`   | run       | `node-package` units, from each unit's root                                                                                                                                                                 | on      | `publish`          | `npm publish`; needs the network and `NPM_TOKEN` (`NODE_AUTH_TOKEN` too where set), unless `~/.npmrc` holds a login                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `node.TOOL-run`      | run       | the repository                                                                                                                                                                                              | on      | -                  | `node-run`, `npm-run`, `pnpm-run`, `yarn-run`, `upm-run`, `nub-run`: the tool with the arguments given; npm, pnpm and yarn receive the registry tokens the caller holds                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

## python

The python profile maps a project by its `pyproject.toml`
(`python-project`), with `python-source`, `python-script` (an
executable without the extension whose first line runs Python, which
ruff reads as a source), `python-test`
(`test_*.py`, `*_test.py`, `conftest.py`), `python-manifest` and
`python-lock` (`uv.lock`), and `.python-version` (`python-version-file`). `python.ruff` is pinned with a release
recipe; `python.uv` comes from the host or its release.
`python.python` is CPython as python-build-standalone builds it (pinned
by `.python-version`, a minor version meaning its newest release), and
black, ty, pixi, poetry and rye each have a recipe; black and poetry
fall back to a virtual environment of that Python where no executable
is published. `poetry.lock` and `pixi.lock` are `python-lock` files. mypy and
pytest run in the project's own environment, which only
`relmap install` syncs.

| Action                  | Kind      | Selects                                                                | Default | Labels    | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------------- | --------- | ---------------------------------------------------------------------- | ------- | --------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `python.install`        | install   | `python-project` units holding a `python-lock` file, under a `uv.lock` | on      | -         | `uv sync --locked --all-packages`: a workspace's members are synced by its root's install; probed with `uv sync --check`; a project below a lockfile that is no member of its workspace is a `no-lockfile` skip                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `python.ruff-check`     | lint      | `python-source`, `python-test` files, not generated, not fixture       | on      | -         | ruff 0.16.9; `--no-fix`, so a configuration's `fix = true` writes only under `fix`; its cache per checkout in the store; severity by rule code; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `python.ruff-format`    | format    | as ruff-check, and `markdown`                                          | on      | -         | the Python blocks of markdown too, as `ruff format .` does; its cache per checkout in the store; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `python.mypy`           | typecheck | `python-project` units                                                 | off     | -         | in the project's environment; needs `python.install`; handed the project's directory unless its mypy configuration names `files`; a project without Python files is a `no-sources` skip                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `python.pytest`         | test      | `python-project` units holding a `python-test` file                    | on      | -         | in the project's environment, read as JUnit (xunit1: each failure at its file and the line its text names); needs `python.install`; a request narrower than the project made of test files alone hands pytest those files; a project where pytest collects no test is a `no-tests-collected` skip; which plugins are active is asked of pytest itself, after the project's configuration, addopts and `PYTEST_ADDOPTS`, so a plugin the project turns off (`-p no:randomly`, `-p no:xdist`) gets no flag; where pytest-randomly is active, its seed is `RELMAP_PYTEST_SEED` of the action's env (1; a `configure` sets another), so the order repeats; where pytest-xdist is, `-n {slots}`, every slot the run allows where pyproject.toml or uv.lock names the plugin, else `-n 0`, over the project's own addopts; work tests in a work copy (`reference/work_tests.md`) |
| `python.black-format`   | format    | as ruff-check                                                          | off     | -         | black 26.10.1; subsumes `python.ruff-format`; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `python.ty-check`       | typecheck | `python-project` units                                                 | off     | -         | ty 0.0.103                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `python.poetry-install` | install   | `python-project` units with a `poetry.lock`                            | on      | -         | `poetry sync`; probed with `poetry check --lock`; needs the network                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `python.pixi-install`   | install   | `pixi.toml`, `pixi.lock`, one task per `pixi.lock`                     | on      | -         | `pixi install --locked`; needs the network                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `python.uv-publish`     | run       | `python-project` units, from each unit's root                          | on      | `publish` | `uv build`, then `uv publish` with the arguments given; needs the network and `UV_PUBLISH_TOKEN` (or `UV_PUBLISH_PASSWORD`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `python.TOOL-run`       | run       | the repository                                                         | on      | -         | `python-run`, `uv-run`, `pixi-run`, `poetry-run`, `rye-run`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

## kdl

The kdl profile classifies what kdlith generates from a KDL schema:
each crate's `kdlith-manifest` and the Rust sources whose first line
says `// generated by kdlith; do not edit.`
(`kdlith-generated-rust`, in place of `rust-source`), both tagged
generated, so no formatter or linter rewrites them. `kdl.kdlith`
is the newest release or newer, declared as `core.kdlith` is:

- A repository that pins none has the executable `KDLITH_BIN` names,
  which must be at or above the newest release, else the host's where it
  is, else the release's archive of the host's platform
  (`kdlith-VERSION-TRIPLE.tar.gz` under the tag `vVERSION`, checked
  against the release's `SHA256SUMS`), unpacked whole into one
  directory of the store, so what the archive holds beside `kdlith`
  (the core library and its header) stays beside it. On macOS and on
  Linux with glibc 2.34 or later the archive runs; elsewhere the store
  builds the tag with the host's cargo. The recipe template
  `kdl.kdlith-release` takes the releases' location as `arg base`.
- A repository whose generated readers must match the kdlith crates or
  the core library it links pins that version, and has the same
  providers at that version alone, its reason beside it. The pin, the
  crates and the readers move together:

```kdl
configure kdl.kdlith {
    // The readers must match the kdlith crates Cargo.toml links.
    pin "0.14.0"
}
```

A repository that pins none and commits generated readers finds them
changed (`KDLITH-GEN002`) once a newer kdlith generates them otherwise:
`relmap fix` writes them anew, and the crates it links move with them.
relmap reads no version out of `Cargo.lock`. A repository whose crates
stand at a revision between two releases, and whose readers must match
it, names a build of that revision in `KDLITH_BIN`, or gives the tool a
recipe of its own that builds it.

`relmap tools path kdl.kdlith` names the `kdlith` executable inside
the entry, beside the archive's other files. `kdl.kdlith-run` runs it
with the arguments given.

`kdlith.lock`, which kdlith reads beside a schema's root to resolve a
`use`, is the class `kdlith-lock`. kdlith never fetches the trees the
lock pins; `kdl.kdlith-sources` places them (`relmap sources place`,
`reference/verbs.md` of the usage profile), each checked against its
pin, so that `relmap install` fetches them and `relmap check` withholds
the actions that need them until they are there. An action that runs
kdlith over a schema with a lock passes the same store and needs the
install:

```kdl
action vet-schema kind=lint tool=kdl.kdlith {
    on files { glob "schema/loam.kdl" }
    check "kdlith" "vet" "schema" "--store" "{repo}/map.local/kdlith-store" "{files}" {
        ok 0
        findings 1
        stream stderr
        parse kdl.diagnostics
    }
    needs kdl.kdlith-sources
}
```

Under `relmap check` and `relmap test` the probe (`relmap sources
verify`) runs first, and since the action provisions (`provision
#true`), a tree that is absent, or no longer what its pin names, is
placed before the vet runs, as a tool is installed: a fresh checkout
needs no `relmap install` first, nor does the pre-commit hook. Under
`--no-install` the vet is skipped as `needs-install` (exit 3) instead,
naming `relmap install --only kdl.kdlith-sources`, and once the tree is
placed the vet reads the schema `via=store`. The install form declares the network, so
`relmap install --offline` skips it as `network-denied`; place from the
fetch cache with `relmap sources place --offline` instead. A lock that
does not read, or a tree that is not what it pins, fails the install
(`RELMAP-SRC001`…`008`, `reference/exit_and_error_codes.md`); the
install never passes `--repair`, so over a tampered store run
`relmap sources place --repair`.

| Action               | Kind     | Selects                                  | Default | Labels | Notes                                                                                                                                                                                                                                                                                                             |
| -------------------- | -------- | ---------------------------------------- | ------- | ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kdl.kdlith-gen`     | generate | directories holding a `kdlith-manifest`  | off     | -      | the newest kdlith; `gen schema --check` from the root, the crate and definition read from the manifest; the schema `schemas/DEFINITION/DEFINITION.kdl` and `--kdlith-workspace` unless the map replaces the `schema` and `packaging` argument groups; each differing file a fixable finding; run form regenerates |
| `kdl.kdlith-sources` | install  | each `kdlith.lock` (class `kdlith-lock`) | on      | -      | no tool; probe `relmap sources verify`, install `relmap sources place`: the trees each lock pins, in kdlith's store at `map.local/kdlith-store`, each checked against its pin; a vet action that passes that store `needs` it                                                                                     |

## Runnable tools

Every tool of the libraries below has a `run` action, `NS.TOOL-run`,
that runs it with the arguments given after `--`, from the repository
root: `relmap run zig.zig -- version` names the tool, and `relmap run`
takes a tool's name for its one `run` action. Such a task's output is
shown as it comes (on stderr under `--json`) and it reads the caller's
input. Each tool lists its versions and has a `default-version`, the
version its recipe installs when nothing pins one; pins read from the
tool's own version files come first. The recipes cover Linux and macOS
on x64 and arm64 where the project publishes builds; a digest is
checked wherever one is published.

## zig

`zig.zig` lists its versions from the keys of ziglang.org's download
index, which also holds each archive's digest; it is pinned by
`.zig-version`, `.zigversion` or `minimum_zig_version` in
`build.zig.zon`. `zig.zls`, the language server, is runnable only. The
zig profile maps a package by its `build.zig` (`zig-package`), with
`zig-source` (`*.zig`) and `zig-manifest` (`build.zig.zon`).

| Action         | Kind   | Selects                                     | Default | Labels | Notes                                                                                                                                |
| -------------- | ------ | ------------------------------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| `zig.zig-fmt`  | format | `zig-source`, `zig-manifest`, not generated | on      | -      | zig 0.17.1; a file that does not parse is a `syntax` finding; fix form                                                               |
| `zig.zig-test` | test   | `zig-package` units                         | on      | -      | the build's `test` step; its cache in the task's scratch, so nothing replays; a package with no `test` step is a `no-test-step` skip |

## wasm

`wasm.wasmtime` (50.0.1) and `wasm.grain` (0.7.2, x64 builds only) are
runnable; the profile classifies `grain-source` (`*.gr`).

| Action              | Kind   | Selects        | Default | Labels | Notes                                                                           |
| ------------------- | ------ | -------------- | ------- | ------ | ------------------------------------------------------------------------------- |
| `wasm.grain-format` | format | `grain-source` | off     | -      | grain format has no check mode: each file is compared with its output; fix form |

## gleam

The gleam profile maps a project by its `gleam.toml` (`gleam-project`)
with `gleam-source` files. Checking and testing resolve the project's
Hex packages, so they need the network; for the Erlang target they also
need the host's Erlang (escript), which no library provides.

| Action               | Kind      | Selects               | Default | Labels | Notes                                                                                                                                                        |
| -------------------- | --------- | --------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `gleam.gleam-format` | format    | `gleam-source`        | on      | -      | gleam 1.19.2; fix form                                                                                                                                       |
| `gleam.gleam-check`  | typecheck | `gleam-project` units | on      | -      | network; the host's escript (`gleam.escript`) unless the target is javascript; gates the others                                                              |
| `gleam.gleam-test`   | test      | `gleam-project` units | off     | -      | network; the target's runtime, the host's Erlang (`gleam.escript`) unless the target is javascript; failed tests by name, passed ones from the closing tally |

## config

CUE (`cue-source`, `*.cue`) and Pkl (`pkl-source`, `*.pkl` and
`PklProject`; `pkl-test`, `*_test.pkl`).

| Action            | Kind   | Selects                           | Default | Labels | Notes                                    |
| ----------------- | ------ | --------------------------------- | ------- | ------ | ---------------------------------------- |
| `config.cue-vet`  | lint   | directories of `cue-source` files | on      | -      | cue 0.17.1; each package, unified        |
| `config.cue-fmt`  | format | `cue-source`                      | on      | -      | fix form                                 |
| `config.pkl-eval` | lint   | `pkl-source`                      | off     | -      | pkl 0.33.0; the errors evaluation raises |
| `config.pkl-test` | test   | `pkl-test`                        | off     | -      | read as JUnit                            |

## ctxmod

The ctxmod profile maps the context modules ctxmod reads. A directory
holding a `module.yaml` is a `ctxmod-module` component whose id is the
manifest's `path` (`github.com/OWNER/REPO/context`), private where it
declares `private: true`: a context root (`context/`,
`context.internal/`, `context.builtin/` or another `context.NAME/`),
or the repository's root where the repository is a module itself (a
state or private module). Its `requires` are `runtime` edges to the
modules the map holds. The marker puts the profile in effect with no
import, so `vet map` classifies a module repository whatever its map
imports, and `relmap map suggest` drafts the library's import for a
repository its marker finds; a map imports it like any other:

```kdl
repo writing {
    import "$relmap/profiles/core/tools.kdl"
    import "$relmap/profiles/ctxmod/tools.kdl"
    area "context" "context.internal"
}
```

The declarations take classes of their own, overriding `yaml-config`:
`ctxmod-manifest` (`module.yaml`), `ctxmod-profile`
(`profiles/NAME/profile.yaml`), `ctxmod-package`
(`packages/NAME/package.yaml`), `ctxmod-skill`, `ctxmod-command`,
`ctxmod-tool` (`tools/NAME.yaml` inside a context root,
`tools/NAME/tool.yaml`), `ctxmod-hook` (`hooks/*.yaml` inside a
context root) and `ctxmod-source` (`sources/NAME.yaml` inside a context
root, `sources/NAME/source.yaml`). The Markdown of a module (`rules/`,
`reference/`, `PACKAGE.md`, `PROMPT.md`, `SYSTEM_PROMPT.md`,
`SKILL.md`) stays `markdown`, which the formatters and Vale select; it
belongs to the module by its directory. The library's ignore set
`ctxmod.local` keeps the device-local overlay `context.local/` out of
the generated `.gitignore`; the core profile's `*.local` also covers
it.

ctxmod publishes no release artifacts, so `ctxmod.ctxmod` has no
recipe: it is the executable `CTXMOD_BINARY_PATH` names, else the
host's, and its hint installs one from source (`cargo install --locked
--git https://github.com/ctxmod/ctxmod ctxmod`). `ctxmod vet`
fetches a module's `requires` over the network unless
`CTXMOD_WORKSPACE_DIRS` names local checkouts holding them; a task
inherits it from the caller, and under `--env clean` it takes
`--env-allow CTXMOD_WORKSPACE_DIRS`. The parser `ctxmod.diagnostics`
reads the JSON of `--stdout-format json`: a finding at the file
`location` names, else at the path `source_path` names, with no file
for a diagnostic about a module by its path alone; error, warning and
note are error, warn and info. `ctxmod.admission`, which the vet reads
with, leaves out the CTX-VET005 notes a clean pass carries (a tool
declaration whose program is looked up only at `tool run`), so the
clean-admission gate is a clean task; a map that wants them configures
the check form with `parse ctxmod.diagnostics`.

The library also declares the map's work resolver, `ctxmod work tests
--resolve`: a work reference is a ctxmod work item, and `relmap test
--work ITEM` runs the work tests it and the items beneath it keep in
the work store, each item's under `tests/<repository>/`, mirroring the
repository (`reference/work_tests.md`, "ctxmod work items"). A map's
own `work` node replaces it.

| Action              | Kind | Selects                                                                                                                                                                         | Default | Labels | Notes                                                                                                     |
| ------------------- | ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ------ | --------------------------------------------------------------------------------------------------------- |
| `ctxmod.vet`        | lint | `module.yaml`, the files of `context/` and `context.*/` roots, and the profile, package, skill, source and tool entrypoints, not generated, not fixture, never `context.local/` | on      | -      | ctxmod 0.1.0; `ctxmod vet --root .`, one task a repository, `narrow widen`; exit 1 when it found an error |
| `ctxmod.ctxmod-run` | run  | the repository                                                                                                                                                                  | on      | -      | `relmap run ctxmod.ctxmod-run -- ARGS`                                                                    |

## docs

| Action           | Kind | Selects                                   | Default | Labels | Notes                                                                               |
| ---------------- | ---- | ----------------------------------------- | ------- | ------ | ----------------------------------------------------------------------------------- |
| `docs.vale-lint` | lint | `markdown`, `prose-markup`, not generated | on      | -      | Vale 3.27.0; one task per `.vale.ini`, `_vale.ini` or `vale.ini`, which is required |

## git

`git.commitlint`, `git.lefthook`, `git.hk` and `git.git-issue` are
runnable; relmap calls no hook manager.

| Action            | Kind | Selects                                                     | Default | Labels | Notes                                                                                           |
| ----------------- | ---- | ----------------------------------------------------------- | ------- | ------ | ----------------------------------------------------------------------------------------------- |
| `git.commit-lint` | lint | each commit of the range, and the commit-msg hook's message | on      | -      | commitlint 0.12.0; `.commitlint.yaml` (or `.yml`, `commitlint.yaml`, `commitlint.yml`) required |

## api

The api profile maps a buf module by its `buf.yaml` (`buf-module`) and
classifies `proto-source`, `buf-config`, OpenAPI documents by their
version key (`openapi-spec`, `openapi-spec-json`), `hurl-file` and
`k6-script` (a script that imports k6), and FlatBuffers schemas
(`flatbuffers-schema`, `*.fbs`). `api.wiretap` and `api.k6-load` are
runnable only, as are `api.flatc` (flatc, pinned by the
`github.com/google/flatbuffers` requirement of `go.mod`; Linux builds
are x64 only), `api.protoc-gen-go` (pinned by the
`google.golang.org/protobuf` requirement of `go.mod`; a buf.gen.yaml
that names it as a local plugin needs `configure api.buf { needs
api.protoc-gen-go }`) and `api.spectral` (Spectral's standalone build,
pinned by the `@stoplight/spectral-cli` version the lockfile resolved,
else the version the root manifest or the pnpm catalog names).
`api.spectral-lint` follows each document's `$ref`s: a requested file
a document reaches through them (a path file of a document split
across files) selects that document, which Spectral reads it through.

| Action                 | Kind     | Selects                                                                                                 | Default | Labels | Notes                                                                                                                                      |
| ---------------------- | -------- | ------------------------------------------------------------------------------------------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `api.buf-lint`         | lint     | `buf-module` units                                                                                      | on      | -      | buf 1.75.0; JSON annotations                                                                                                               |
| `api.buf-format`       | format   | `buf-module` units                                                                                      | on      | -      | the diff's files; fix form                                                                                                                 |
| `api.buf-breaking`     | lint     | `buf-module` units                                                                                      | off     | -      | against the repository's `main` branch                                                                                                     |
| `api.buf-generate`     | generate | `buf-module` units with a `buf.gen.yaml`                                                                | off     | -      | network; the plugins' `out` directories are its outputs                                                                                    |
| `api.protoc-compile`   | lint     | `proto-source`, not generated                                                                           | off     | -      | protoc 36.2; compiles to a descriptor set it discards                                                                                      |
| `api.hurlfmt`          | format   | `hurl-file`                                                                                             | off     | -      | hurl 8.1.0; fix form                                                                                                                       |
| `api.hurl-test`        | test     | `hurl-file`                                                                                             | off     | -      | network; read as JUnit                                                                                                                     |
| `api.k6-load`          | run      | `k6-script`, one a task                                                                                 | on      | -      | k6 2.4.0; network; by name only (a load run counts no test); a crossed threshold is a finding                                              |
| `api.openapi-breaking` | lint     | OpenAPI documents, one a task                                                                           | off     | -      | openapi-changes 0.4.1; breaking changes over the history                                                                                   |
| `api.spectral-lint`    | lint     | OpenAPI documents, not generated, one task per `.spectral.yaml` (or `.yml`, `.json`), which is required | off     | -      | Spectral 6.15.0 unless pinned; read as SARIF; the rulesets it bundles, so a repository that overrides them runs its own installed Spectral |

## build

Bazel (`bazel-build` files; a `bazel-workspace` unit per `MODULE.bazel`, `WORKSPACE` or `WORKSPACE.bazel`),
CMake (`cmake-source`), Conan (`conan-manifest`; a `conan-package` per
`conanfile.txt`), `justfile`, `taskfile` and `ninja-file`. cmake, ninja,
conan, just, task, mage, moon, rattler-build, sccache and wizer are
runnable; bazel's output base lives in the user's cache.

| Action                  | Kind    | Selects                      | Default | Labels | Notes                                                   |
| ----------------------- | ------- | ---------------------------- | ------- | ------ | ------------------------------------------------------- |
| `build.buildifier-lint` | lint    | `bazel-build`, not generated | on      | -      | buildifier 10.2.0; reformat and lint warnings; fix form |
| `build.bazel-build`     | build   | `bazel-workspace` units      | off     | -      | bazel 9.3.2; network; one at a time per workspace       |
| `build.bazel-test`      | test    | `bazel-workspace` units      | off     | -      | network; the test logs' JUnit                           |
| `build.conan-install`   | install | `conan-package` units        | off     | -      | conan 2.34.0; network; `--build=missing`                |

## php

A static PHP CLI build (`php.php`, pinned by `.php-version`), Composer
run by it through a launcher (`php.composer`), and Mago. The php
profile maps a package by its `composer.json` (`composer-package`) with
`php-source`. Mago runs only where a `mago.toml` is found.

| Action                 | Kind      | Selects                                                                                                    | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                                  |
| ---------------------- | --------- | ---------------------------------------------------------------------------------------------------------- | ------- | ------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `php.php-lint`         | lint      | `php-source`, not generated                                                                                | on      | -      | php 8.5.8; `php -l`                                                                                                                                                                                                                                                                                                                    |
| `php.mago-lint`        | lint      | `php-source`, per `mago.toml`                                                                              | on      | -      | mago 1.59.0; read as SARIF; fix form                                                                                                                                                                                                                                                                                                   |
| `php.mago-format`      | format    | `php-source`, per `mago.toml`                                                                              | on      | -      | fix form                                                                                                                                                                                                                                                                                                                               |
| `php.mago-analyze`     | typecheck | `composer-package` units                                                                                   | off     | -      | `mago.toml` required; read as SARIF; gates the others where enabled                                                                                                                                                                                                                                                                    |
| `php.composer-install` | install   | `composer-package` units with a `composer.lock`                                                            | on      | -      | network; the dry run says whether anything is missing                                                                                                                                                                                                                                                                                  |
| `php.phpunit`          | test      | `composer-package` units with a `phpunit.xml`, `phpunit.xml.dist` or `phpunit.dist.xml`, which is required | on      | -      | the package's own `vendor/bin/phpunit`, or Pest where it has `tests/Pest.php` and Pest installed, run by `php.php`; its JUnit log, each failure at the line its trace names; `--do-not-cache-result`, so no result cache is written in the tree; needs `php.composer-install`; a package with neither installed is a `no-phpunit` skip |

## ruby

A portable Ruby build with gem, bundle, irb and rake, pinned by
`.ruby-version`; the profile maps a bundle by its `Gemfile`
(`ruby-bundle`) with `ruby-source`. Its tests run through the bundle,
RSpec and Minitest each where the bundle's lockfile holds it.

| Action                | Kind    | Selects                                                             | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                 |
| --------------------- | ------- | ------------------------------------------------------------------- | ------- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ruby.ruby-syntax`    | lint    | `ruby-source`                                                       | off     | -      | ruby 4.0.9; every file of a batch compiled, and not run, by one ruby under `-w`, reported as `ruby -wc` reports it                                                                                                                                                                                                    |
| `ruby.bundle-install` | install | `ruby-bundle` units with a `Gemfile.lock`                           | on      | -      | network; probed with `bundle check`                                                                                                                                                                                                                                                                                   |
| `ruby.rspec`          | test    | `ruby-bundle` units with a `.rspec` or a `spec/`, which is required | on      | -      | `bundle exec rspec`; its JSON report turned into JUnit, a failure at the first frame of its backtrace in its own file; a spec file that does not load is a finding; needs `ruby.bundle-install`; a bundle whose lockfile holds no rspec-core is a `no-rspec` skip                                                     |
| `ruby.minitest`       | test    | `ruby-bundle` units with a `test/`, which is required               | on      | -      | the Rakefile's `test` task, else every `test/**/*_test.rb`, `test_*.rb`, `spec_*.rb`, through the bundle; a reporter relmap loads into the run (`RUBYOPT`) writes JUnit, a failure at the line Minitest locates it at; needs `ruby.bundle-install`; a bundle whose lockfile holds no minitest is a `no-minitest` skip |

## jvm

`jvm.java` (Temurin through the foojay discovery API, pinned by
`.java-version` or `.sdkmanrc`), `jvm.openjdk` (the same builds through
Adoptium's API), `jvm.kotlin` and `jvm.gradle`, which run on
`jvm.java`, and `jvm.maven` (from the Apache archive, pinned by the Maven
wrapper's distribution where a project has one), which does too. The
profile maps a Gradle build by its settings script (`gradle-project`,
`gradle-project-groovy`) and a Maven project by its `pom.xml`
(`maven-project`: a multi-module build's aggregator and each of its
modules), whose `target/` its ignore set `maven-artifacts` ignores.

| Action            | Kind | Selects               | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ----------------- | ---- | --------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `jvm.gradle-test` | test | Gradle builds         | off     | -      | gradle 9.9.1; network; read as JUnit                                                                                                                                                                                                                                                                                                                                                                                                             |
| `jvm.maven-test`  | test | `maven-project` units | on      | -      | maven 3.9.11; network; `mvn -B -ntp -fae test`: a whole request runs each reactor once from its root, its modules' tasks `reactor-module` skips, and a request inside a module runs it and what it is built from (`-pl MODULE -am`) from the reactor's root; the Surefire reports this run wrote, read as JUnit, a failure at its own class's stack frame; a compiler error at its position, a goal that failed otherwise a `maven-goal` finding |

## dart

The Dart SDK (versions listed from the release archive) and the Flutter
SDK (stable releases, Linux x64 and macOS). The profile maps a package
by its `pubspec.yaml` (`dart-package`); the Flutter actions run where a
Flutter project's `.metadata` is.

| Action                 | Kind    | Selects                                    | Default | Labels | Notes                                                    |
| ---------------------- | ------- | ------------------------------------------ | ------- | ------ | -------------------------------------------------------- |
| `dart.dart-format`     | format  | `dart-source`, `dart-test`                 | on      | -      | Dart 3.14.0; fix form                                    |
| `dart.dart-analyze`    | lint    | `dart-package` units                       | off     | -      | one JSON document; needs `dart.pub-get`                  |
| `dart.dart-test`       | test    | `dart-package` units                       | off     | -      | JSON events; needs `dart.pub-get`                        |
| `dart.flutter-analyze` | lint    | Flutter projects                           | off     | -      | `--no-pub`                                               |
| `dart.flutter-test`    | test    | Flutter projects                           | off     | -      | `--machine` events                                       |
| `dart.pub-get`         | install | `dart-package` units with a `pubspec.lock` | on      | -      | network; probed by the package configuration being newer |

## dotnet

The .NET SDK, pinned by `global.json`, its archive checked against the
SHA-512 of the release metadata. A project is its project file
(`dotnet-project-file`), handed to each command.

| Action                  | Kind    | Selects                   | Default | Labels | Notes                                                                                                   |
| ----------------------- | ------- | ------------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------- |
| `dotnet.dotnet-format`  | format  | project files, one a task | off     | -      | .NET SDK 10.0.404; MSBuild diagnostics; fix form                                                        |
| `dotnet.dotnet-test`    | test    | project files, one a task | off     | -      | network; failed tests by name, passed and skipped from the summary's tallies, checked against its total |
| `dotnet.dotnet-restore` | install | project files, one a task | on      | -      | network; `--locked-mode`                                                                                |

## ocaml

OCaml with dune, built by opam into the store (a C compiler and make
on the host; minutes), pinned by `.ocaml-version`. The profile maps a
project by its `dune-project` (`dune-project`). opam and dune are
runnable as `ocaml.opam-run` and `ocaml.dune-run`.

| Action            | Kind   | Selects              | Default | Labels | Notes                                      |
| ----------------- | ------ | -------------------- | ------- | ------ | ------------------------------------------ |
| `ocaml.dune-test` | test   | `dune-project` units | on      | -      | OCaml 5.5.2; `--force`, so nothing replays |
| `ocaml.dune-fmt`  | format | `dune-project` units | off     | -      | needs ocamlformat in the project; fix form |

## swift

The Swift toolchain, pinned by `.swift-version`: on Linux the host
distribution's build, its signature checked with the keys embedded as
`profiles/swift/keys.asc`; xcodes on macOS. The profile maps a package
by its `Package.swift` (`swift-package`).

| Action               | Kind   | Selects               | Default | Labels | Notes                                  |
| -------------------- | ------ | --------------------- | ------- | ------ | -------------------------------------- |
| `swift.swift-test`   | test   | `swift-package` units | on      | -      | the xUnit report, read as JUnit        |
| `swift.swift-format` | format | `swift-source`        | off     | -      | `swift format lint --strict`; fix form |

## apple

`apple/tools.kdl` imports the swift library, so a map that imports it
has the Swift package actions in effect too; one that also imports
`swift/tools.kdl` writes `repeated=coalesce` on the later import. The
profile classes what an app holds beside its Swift sources: Xcode
projects, workspaces and shared schemes (`xcode-project`), an XcodeGen
`project.yml` whose head reads as a spec (`xcodegen-spec`), Tuist's
manifests (`tuist-manifest`, over `swift-source`), property lists
(`apple-plist`, `.stringsdict` too), `apple-entitlements`,
`privacy-manifest`, `asset-catalog` (each `Contents.json` of an
`.xcassets`, over `json-config`; the images beside them binary for
git), `string-catalog`, `strings-file`, `xcconfig`, `interface-file`
(storyboards and xibs), `test-plan`, `fastlane-config` and
`.xcode-version`.

No marker selects an app: an `.xcodeproj` is a directory, and a marker
names a file. A map names each app as a unit of the kind `ios-app`,
`watchos-app`, `macos-app` or `app-extension` (built by its app's
scheme), at the directory its project lies in, with its bundle
identifier as `id` where that is to be its public identity:

```kdl
unit "apps/ios" {
    component kind=ios-app
    id "com.example.app"
}
```

The ignore set `artifacts` ignores archives, `.ipa` files, symbols,
result bundles and fastlane's reports; `xcodegen-project` and
`tuist-project`, off by default, ignore the projects those tools
generate where the repository keeps only the spec.

What runs where: SwiftLint, the property list, String Catalog and asset
catalog checks and XcodeGen run on Linux and macOS. Every xcodebuild
action is `platform macos`: on Linux its tasks are the prominent skip
`other-platform`, which withholds the verdict unless `--allow-skip
other-platform` asks for the Linux half's own, and `relmap plan test
--platform macos` lists what a Mac would run. Compiling an app's
targets needs macOS: SwiftUI, UIKit and WatchKit need the Darwin SDK,
which Xcode's licence keeps on Apple hardware.

Tools: `apple.xcode` (xcodebuild and xcrun from the host alone, pinned
by `.xcode-version`, hint `xcodes install`; a runner with several
Xcodes selects one with `DEVELOPER_DIR`), `apple.swiftlint` (0.65.1,
pinned by `swiftlint_version` in `.swiftlint.yml`; SwiftLint's artifact
bundle for Linux and macOS, checked against the checksum SwiftLint's
`Package.swift` publishes at the release's tag; on Linux it loads
SourceKit from the `swift.swift` toolchain through
`LINUX_SOURCEKIT_LIB_PATH`), `apple.xcodegen` (2.49.0, the macOS
release; on Linux the host's), `apple.xcbeautify` (3.2.1, macOS and
Linux x64) and `apple.python3` (the host's, for the file checks). The
providers `apple.simulator` (an installed simulator runtime) and
`apple.device` (what `xcrun devicectl list devices` reaches) are
`platform macos`, for suites whose cases require one; a repository that
needs a given runtime or device declares a probe of its own.

| Action                       | Kind     | Selects                                                      | Default | Labels    | Notes                                                                                                                                                                                                                                                                                                                 |
| ---------------------------- | -------- | ------------------------------------------------------------ | ------- | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `apple.swiftlint-lint`       | lint     | `swift-source`, not generated, one task per `.swiftlint.yml` | on      | -         | Linux and macOS; `.swiftlint.yml` required; `swiftlint lint --reporter json --force-exclude` from its directory; exit 2 for an error, warnings at `warn`; needs `swift.swift` for SourceKit; the `analyze` rules (an xcodebuild log) are not run; fix form `--fix`                                                    |
| `apple.plist-check`          | lint     | `apple-plist`, `apple-entitlements`, `privacy-manifest`      | on      | -         | Linux and macOS; each parses as a property list, XML or binary (a finding at the line the parser stopped at), and holds a dictionary; old-style text plists are not read                                                                                                                                              |
| `apple.string-catalog-check` | lint     | `string-catalog`                                             | on      | -         | Linux and macOS; valid JSON; each key to translate has a translated value in every language the catalog holds beside its source language (variations included), none `new` or empty; a stale key or translation is an error, `needs_review` a warning; a catalog is as current as the last Mac build                  |
| `apple.asset-catalog-check`  | lint     | `asset-catalog`                                              | on      | -         | Linux and macOS; each `Contents.json` parses and names files beside it; an iOS or watchOS app icon has a 1024x1024 image without alpha; compiling a catalog (actool) is the Mac's                                                                                                                                     |
| `apple.xcodegen-generate`    | generate | `xcodegen-spec`, one task per `project.yml`                  | off     | -         | the project beside each spec (`NAME.xcodeproj`); on Linux XcodeGen is the host's, built from source, and generating there is unverified                                                                                                                                                                               |
| `apple.xcodebuild-build`     | build    | `ios-app`, `watchos-app`, `macos-app` units                  | on      | -         | macOS only; options `scheme`, `destination`, `configuration`; without `scheme` the first `xcodebuild -list` names; unsigned (`CODE_SIGNING_ALLOWED=NO`); the compiler's errors and warnings are its findings                                                                                                          |
| `apple.xcodebuild-test`      | test     | `ios-app`, `watchos-app`, `macos-app` units                  | on      | -         | macOS only; options `scheme`, `destination`, `filter` (`-only-testing:`); without `destination` the first simulator `-showdestinations` offers (unsigned), else this Mac; the log read as JUnit through xcbeautify, the compiler's errors beside the failed cases                                                     |
| `apple.xcodebuild-archive`   | build    | `ios-app`, `watchos-app`, `macos-app` units                  | on      | `release` | macOS only; network; `.build/xcode/App.xcarchive` in the app's directory, by automatic signing with `-allowProvisioningUpdates`; with the App Store Connect API key (`APP_STORE_CONNECT_API_KEY`, an optional secret as a file) and the identifiers `APP_STORE_CONNECT_API_KEY_ID` and `_ISSUER_ID` (the map's `env`) |
| `apple.xcodebuild-export`    | build    | `ios-app`, `watchos-app`, `macos-app` units                  | on      | `release` | macOS only; network; needs `apple.xcodebuild-archive`; `.build/xcode/export/` by the app's `ExportOptions.plist`, else for App Store Connect; signed as the archive is                                                                                                                                                |
| `apple.xcode-run`            | run      | the repository                                               | on      | -         | macOS only; `relmap run apple.xcode-run -- ARGS` runs xcodebuild                                                                                                                                                                                                                                                      |
| `apple.swiftlint-run`        | run      | the repository                                               | on      | -         | `relmap run apple.swiftlint-run -- ARGS`, with SourceKit as for the lint                                                                                                                                                                                                                                              |
| `apple.xcodegen-run`         | run      | the repository                                               | on      | -         | `relmap run apple.xcodegen-run -- ARGS`                                                                                                                                                                                                                                                                               |
| `apple.xcbeautify-run`       | run      | the repository                                               | on      | -         | `relmap run apple.xcbeautify-run -- ARGS`                                                                                                                                                                                                                                                                             |

## github

`github/tools.kdl` declares act, which runs a repository's workflows
locally, and gh, GitHub's command line, each from its release with the
checksum list it publishes. Workflows are the core profile's
`github-workflow` class, and their linter is `core.workflow-lint`. gh
runs with its update notice and prompts off; it needs the network and
a token for anything beyond its version, and act a container runtime
to run a job.

| Action            | Kind | Selects                 | Default | Labels | Notes                                                             |
| ----------------- | ---- | ----------------------- | ------- | ------ | ----------------------------------------------------------------- |
| `github.act-list` | lint | `github-workflow` files | off     | -      | act 0.2.97; `act --list` reads every workflow, runs no job        |
| `github.act-run`  | run  | the repository          | on      | -      | `relmap run github.act-run -- ARGS`                               |
| `github.gh-run`   | run  | the repository          | on      | -      | gh 2.104.0; `relmap run github.gh-run -- ARGS`; needs the network |

## bun

`bun/tools.kdl` declares Bun, pinned by `.bun-version` or
`packageManager`, from its release with the checksum list it
publishes, over the node profile's packages. On an x64 CPU without
AVX2 the recipe takes Bun's baseline build (`when="arch x64 and not
cpu avx2"`).

| Action            | Kind    | Selects                                                 | Default | Labels | Notes                                              |
| ----------------- | ------- | ------------------------------------------------------- | ------- | ------ | -------------------------------------------------- |
| `bun.bun-test`    | test    | `node-package` units                                    | off     | -      | Bun 1.4.4; JUnit written to standard output        |
| `bun.bun-install` | install | `node-package` units, one task per `bun.lock`, required | on      | -      | `bun install --frozen-lockfile`; needs the network |
| `bun.bun-run`     | run     | the repository                                          | on      | -      | `relmap run bun.bun-run -- ARGS`                   |

## cloudflare

`cloudflare/tools.kdl` declares wrangler, the Workers command line,
pinned by its `wrangler` dependency or a pnpm catalog's entry for it,
installed with the host's npm into the store and run by the host's
node. wrangler, and the local Workers runtime a framework's tooling
starts through it, keep their state in `.wrangler` beside a worker's
configuration: the tool prunes that name, so it is never walked and
nothing a generator writes there is an escape. The profile classifies
`wrangler.jsonc` and `wrangler.toml` (`wrangler-config`), and
`_headers` and `_redirects` (`static-routing`).

The library also declares cf, the Cloudflare command line (an npm
package installed as wrangler is). Both read `CLOUDFLARE_API_TOKEN`
and `CLOUDFLARE_ACCOUNT_ID` (wrangler `CLOUDFLARE_API_KEY` and
`CLOUDFLARE_EMAIL` too), else a login of their own: `wrangler login`,
`cf auth login`. `cloudflare.cf-profile` is a secret source that mints
an account token through the cf login for one run (`arg account`, `arg
policies` the token's policies as JSON; vars `profile`, `lifetime` in
minutes, 15) and revokes it when the run ends.

`cloudflare.workerd` is the Workers runtime as a tool of its own, for
`workerd serve` and `workerd test` without wrangler: the per-platform
npm package (`@cloudflare/workerd-OS-ARCH`), checked against the
registry's integrity, pinned by a `workerd` dependency in
`package.json`. Its versions are the npm releases (1.20261210.1);
`workerd --version` prints the compatibility date instead, so the
probe reads the release from the package's `package.json`, and a bare
workerd on the host is not taken. No action runs it: a map declares
its own, or a script asks `relmap tools path --builtin
cloudflare.workerd`.

| Action                       | Kind   | Selects                          | Default | Labels   | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ---------------------------- | ------ | -------------------------------- | ------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cloudflare.wrangler-run`    | run    | the repository                   | on      | -        | wrangler 4.151.1; `relmap run cloudflare.wrangler-run -- dev --cwd DIR`; receives the Cloudflare credentials the caller holds                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `cloudflare.wrangler-deploy` | run    | the repository                   | on      | `remote` | `wrangler deploy` with the arguments given; needs the network and `CLOUDFLARE_API_TOKEN`, unless wrangler is logged in                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `cloudflare.worker-deploy`   | deploy | a `cloudflare-worker` deployment | on      | -        | the default action of a `cloudflare-worker` target: checks the bundle (`--files`, else downloaded from its first source; a private repository's release asset through the releases API with the optional `GITHUB_TOKEN`) against the sha256 the tag lists, then `wrangler deploy --no-bundle` of that file, as it is, as the environment's worker with the version message `relmap VERSION BUILD`; the optional settings `route` and `compatibility-date` (`--compatibility-date`, which wrangler needs without a configuration), from `RELMAP_DEPLOY_SETTING_ROUTE` and `_COMPATIBILITY_DATE`; `main` is not read, the released file is always what deploys; the probe reads the message of the active deployment's one version in full (from `wrangler versions list`, else `wrangler versions view`), as `deployments status` cuts messages short; a message still cut short (ending in `...`) reads `unknown`; needs `CLOUDFLARE_API_TOKEN` |
| `cloudflare.cf-run`          | run    | the repository                   | on      | -        | cf 1.0.0-beta.32; `relmap run cloudflare.cf-run -- ARGS`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |

## deno

The deno profile maps a project by its `deno.json` or `deno.jsonc`
(`deno-project`), over the node profile's sources, with `deno-config`
and `deno-lock`, and `deno-test`, the bare `test.ts` (and its other ES
extensions) `deno test` collects, read as `es-test` wherever that class
is named. `deno/tools.kdl` declares Deno, pinned by `.dvmrc`, from its
release with the digest beside it (from 2.0.1), and its tools;
the formatter and linter run only where a `deno.json` is, which is
what makes Deno the owner of a project's sources. Deno runs with its
update check and prompts off; the type checker gates the rest.

| Action            | Kind      | Selects                                                     | Default | Labels | Notes                                                                          |
| ----------------- | --------- | ----------------------------------------------------------- | ------- | ------ | ------------------------------------------------------------------------------ |
| `deno.deno-fmt`   | format    | `es-source`, `markdown`, `json-config` files, not generated | on      | -      | Deno 2.9.8; `deno.json` required; fix form                                     |
| `deno.deno-lint`  | lint      | `es-source` files, not generated                            | on      | -      | `deno.json` required; concern `lint`; fix form                                 |
| `deno.deno-check` | typecheck | `deno-project` units                                        | off     | -      | needs the network; type-checks its projects' `es-source` files for tool choice |
| `deno.deno-test`  | test      | `deno-project` units                                        | on      | -      | JUnit on standard output; needs the network                                    |
| `deno.deno-run`   | run       | the repository                                              | on      | -      | `relmap run deno.deno-run -- ARGS`                                             |

## utilities

`utilities/tools.kdl` declares command-line tools a repository uses
beside its build, each from its release, at a default version and with
the checksums its project publishes (the first download is recorded
where it publishes none): direnv, dotenvx, fzf, geoipupdate, gojq,
gum, hyperfine, jira, jq, mise, sp, watchexec, xurl and yq. Each has
one action, `utilities.TOOL-run`, which runs it with the arguments
given (`echo '{"a":1}' | relmap run utilities.jq-run -- .a`); the
runners of geoipupdate, jira, sp and xurl need the network, and those
tools an account. fzf and gum read the terminal, so their runners are
`interactive #true`.

## relmap

`relmap/tools.kdl` declares relmap itself as a tool, `relmap.relmap`,
so that a repository can pin the relmap its checks run with:

```kdl
repo demo {
    import "$relmap/profiles/relmap/tools.kdl"
    configure relmap.relmap {
        pin "0.2.0"
    }
}
```

The host's relmap is taken when it is at the pin; otherwise the release
of that version is installed into the store. A release of relmap is one
archive per platform, `relmap-VERSION-TRIPLE.tar.gz` holding `relmap`
at its top level, and a `SHA256SUMS` list of the archives, published
under `BASE/vVERSION/` by the gate workflow of relmap's repository
(`.github/workflows/ci.yml`) once the release record of `VERSION`
lands on main:

| Triple                       | Platform           |
| ---------------------------- | ------------------ |
| `x86_64-unknown-linux-gnu`   | `linux-x64-gnu`    |
| `aarch64-unknown-linux-gnu`  | `linux-arm64-gnu`  |
| `x86_64-unknown-linux-musl`  | `linux-x64-musl`   |
| `aarch64-unknown-linux-musl` | `linux-arm64-musl` |
| `x86_64-apple-darwin`        | `macos-x64`        |
| `aarch64-apple-darwin`       | `macos-arm64`      |

The recipe is the template `relmap.release`, whose `base` argument is
`BASE`: by default
`https://github.com/ludvigalden/relmap/releases/download`, the releases
of relmap's own repository. The versions are the `vX.Y.Z` tags of that
repository. While that repository is private, GitHub serves its
release assets only through its API, which the store reaches with a
read-only token where the host has one (`GH_TOKEN`, `GITHUB_TOKEN`, or
`gh` signed in; the usage profile's tools page, Installing relmap from
a release); without one, install the release by hand and the host's
relmap is taken at the pin. Until the pin is met, a shim of `relmap`
still runs the verbs that only read with the relmap it calls, warning
that the pin is not met, and refuses the others (the usage profile's
tools page). A map that takes relmap from somewhere else sets both:

```kdl
configure relmap.relmap {
    versions git "https://git.example/mirror/relmap" tag=#"^v(?<version>\d+\.\d+\.\d+)$"#
    provide host
    provide recipe from=relmap.release {
        arg base "https://git.example/mirror/relmap/releases/download"
        bin relmap "relmap"
    }
}
```

The library declares no default version and no action: a repository
names the tool in the actions that run relmap (`tool=relmap.relmap`).
A repository named `relmap` cannot import a library of its own name;
relmap's own repository runs the relmap it builds.

## playwright

`playwright/tools.kdl` declares Playwright's WebKit build
(`playwright.webkit`), the MiniBrowser playwright-core drives, as a tool
of the store, for a repository whose tests must run in WebKit, the
engine of every browser on an iPhone. The build is named by Playwright's
revision, not a WebKit version, and is not taken from the host.

| Tool                | Default version | Recipe                                                                                                                                                                                                           |
| ------------------- | --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `playwright.webkit` | 2359            | from `cdn.playwright.dev`: on Linux x64 with GNU libc 2.39 or later, `webkit-ubuntu-24.04.zip` with the Ubuntu 24.04 libraries it loads; on macOS 15 and later, x64 or arm64, `webkit-mac-15` or `webkit-mac-26` |

Revision 2359 is WebKit 26.6, the build playwright-core 1.63 expects.
The Linux build is Ubuntu 24.04's, and a host need not have the
libraries it loads: a CI runner lacks most of them. The recipe fetches every package
it loads from that is not part of every Ubuntu 24.04 system (99, all but
glibc, libstdc++ and what apt itself needs) from Ubuntu's archive, each
with its digest written, and unpacks their libraries into the build's
own library directory (`unpack deb`). Mesa's EGL and drivers
come the same way; the entry's `webkit` launcher names them inside the
entry and runs Playwright's launch script. Those libraries need the GNU
C library of Ubuntu 24.04 or later, so the recipe holds only where
`libc gnu >= 2.39` does; older systems, Ubuntu 22.04 among them, are
refused before anything is fetched. On macOS, Playwright's build for
the host's release needs nothing the system lacks, and its launch
script is the tool. Another revision, platform or architecture has no
recipe and the tool is missing.

```kdl
repo demo {
    import "$relmap/profiles/playwright/tools.kdl"
    action scenarios kind=test tool=node.pnpm {
        needs-tool playwright.webkit
        env PLAYWRIGHT_WEBKIT "{tool.webkit}"
        …
    }
}
```

The test launches it by that path (`webkit.launch({ executablePath:
process.env.PLAYWRIGHT_WEBKIT })`).

## webprobe

`webprobe/tools.kdl` declares webprobe (`webprobe.webprobe`, taken from
the host, or on Linux from a release at a pinned version) and the two browser builds webprobe launches by an override,
as tools of the store: lightpanda (`webprobe.lightpanda`) and Chrome for
Testing (`webprobe.chrome`). Each is installed once into the store,
shared by every repository on the host, and checked against the
digests webprobe's own manifest pins, which the declaration writes; the
local lock records the file and its digest (`origin=pinned`). Neither
is taken from the host: a lightpanda or chrome on PATH is not the
checked build.

| Tool                  | Default version | Recipe                                                                           |
| --------------------- | --------------- | -------------------------------------------------------------------------------- |
| `webprobe.lightpanda` | 1.0.7           | the release binary of lightpanda-io/browser, one per platform                    |
| `webprobe.chrome`     | 156.0.8078.73   | the Chrome for Testing zip of `storage.googleapis.com/chrome-for-testing-public` |

These are the builds webprobe 0.10.0 pins. A recipe is written for those
two builds alone: webprobe verified no other, so another pin has no
recipe and the tool is missing. The headless shell, firefox and webkit
are left out, since webprobe takes none of them by an override. Take
webprobe 0.10.0 or newer: before 0.9.5 it could print secrets, or parts
of them, in its logs.

webprobe takes a browser it did not install through `--light-binary`
(`WEBPROBE_LIGHT_BINARY`) and `--browser-path` (`WEBPROBE_BROWSER_PATH`),
so an action that runs it names the browsers it needs and hands their
paths over:

```kdl
repo demo {
    import "$relmap/profiles/webprobe/tools.kdl"
    action e2e kind=run tool=webprobe.webprobe {
        on repo
        needs-tool webprobe.lightpanda webprobe.chrome
        env WEBPROBE_LIGHT_BINARY "{tool.lightpanda}"
        env WEBPROBE_BROWSER_PATH "{tool.chrome}"
        run "sh" "-c" #"exec "$0" run --root tests/e2e <tests/e2e/home.kdl"# "{tool.webprobe}" {
            ok 0
        }
    }
}
```

webprobe names a build it verified by its version and runs it on that
build's recorded capabilities. What webprobe realizes over its own
managed install alone, a client certificate's or a forced extension's
policy, is refused under an override, as it is for any override. The
library declares no action.

## interactive

`interactive/tools.kdl` declares terminal tools at a default version:
claude-code (`claude`, from its per-platform npm package; it needs an
account beyond its version), bottom (`btm`), gitui, hunk, jnv, neovim
(`nvim`), nu and zellij, each with an `interactive.TOOL-run` runner.
The full-screen tools' runners are `interactive #true`: run from a
terminal, the tool owns it until it ends. nu's runner is not, so a
script can run `nu -c` through it.

## terraform

The terraform profile classifies `tf-source` (`*.tf`), OpenTofu's own
`tofu-source` (`*.tofu`), `tf-vars` (`*.tfvars`, `*.tftest.hcl`),
`tofu-test` (`*.tofutest.hcl`), `terragrunt-config` (`terragrunt.hcl`,
`terragrunt.stack.hcl`, `*.terragrunt.hcl`), `tf-tool-config` (the
version files and `.tflint.hcl`) and `tf-lock`; a directory holding a
`.terraform.lock.hcl` is a `tf-stack`, and its `.tf` and `.tofu` files
are its sources; every other directory of `.tf` or `.tofu` files is a
`tf-module`. A stack's or a module's literal local module source
(`module "app" { source = "../modules/app" }`) is a build edge to the
module it names, so a change to a module reaches every stack that
calls it, directly or through other modules, and `relmap check
--dependents` validates those stacks. `terraform.terraform` is pinned
by `.terraform-version` and `terraform.tofu` by `.opentofu-version`;
every tool lists its versions from its git tags and has a release
recipe whose digest is read from the published sums. `.terraform` and
`.terragrunt-cache` are never walked. Each tool is also runnable as it
is, `relmap run terraform.TOOL-run -- ARGS`, for terraform, tofu,
tflint, terraform-docs, terragrunt and atmos.

| Action                              | Kind      | Selects                                                | Default | Labels   | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ----------------------------------- | --------- | ------------------------------------------------------ | ------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `terraform.terraform-fmt`           | format    | `tf-source`, `tf-vars` files, not generated            | on      | -        | terraform 1.17.2; a file that does not parse is a finding and the task incomplete; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `terraform.tofu-fmt`                | format    | as terraform-fmt, and `tofu-source`, `tofu-test` files | off     | -        | tofu 1.13.10; enabled in place of terraform-fmt; also formats OpenTofu's own files, which terraform fmt refuses; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `terraform.terragrunt-hclfmt`       | format    | `terragrunt-config` files, one per task                | off     | -        | terragrunt 1.2.2; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `terraform.tflint-check`            | lint      | directories of `tf-source` files                       | off     | -        | tflint 0.66.0 and its bundled rules; the nearest `.tflint.hcl`; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `terraform.terraform-validate`      | typecheck | `tf-stack` units                                       | off     | -        | needs the network: initialised without a backend into the task's scratch directory, the lock read-only                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `terraform.tofu-validate`           | typecheck | `tf-stack` units                                       | off     | -        | tofu 1.13.10; as terraform-validate, enabled in its place: tofu also reads the stack's `.tofu` files, which terraform ignores                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `terraform.terraform-docs-generate` | generate  | directories of `tf-source` files                       | on      | -        | terraform-docs 0.25.1; only below a `.terraform-docs.yml` (or `.config/`), which is required; owns the file its `output.file` names, `README.md` by default, beside each module                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `terraform.terraform-plan`          | run       | `tf-stack` units, from each stack                      | on      | `remote` | `terraform init`, then `terraform plan` with the arguments given; needs the network and the credentials the providers and the backend read, which a map declares (`configure terraform.terraform-plan { secret NAME }`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `terraform.terraform-apply`         | run       | as terraform-plan                                      | on      | `remote` | interactive: `terraform apply` asks before it changes anything; its credentials declared as the plan's                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `terraform.tofu-deploy`             | deploy    | a deployment, from the stack its `stack` setting names | on      | -        | tofu 1.13.10; probe `tofu output -json` (the stack's `relmap` output, read by `terraform.deploy-live`), plan `-out`, apply the saved plan, drift `plan -detailed-exitcode`; one state per deployment through `RELMAP_DEPLOY_BACKEND` (`-backend-config`), and one data directory per deployment (`TF_DATA_DIR=.terraform/relmap/<id>`), so environments that share the stack each init their own backend; receives the credentials the official login actions export, by name and each optional (`reference/credentials.md`): AWS's three, `GOOGLE_APPLICATION_CREDENTIALS`, `GOOGLE_CREDENTIALS`, `GOOGLE_OAUTH_ACCESS_TOKEN`, `CLOUDSDK_AUTH_ACCESS_TOKEN`, the azurerm provider's `ARM_CLIENT_SECRET`, `ARM_CLIENT_CERTIFICATE`, `ARM_CLIENT_CERTIFICATE_PASSWORD`, `ARM_OIDC_TOKEN`, `ARM_ACCESS_KEY`, `ARM_SAS_TOKEN`, and `ACTIONS_ID_TOKEN_REQUEST_*`; the region, project and ids are settings and pass as they are |
| `terraform.terraform-deploy`        | deploy    | as tofu-deploy                                         | on      | -        | terraform 1.17.2; as tofu-deploy                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |

`TF_TOKEN_*` (a registry's or Terraform Cloud's token) is withheld by
pattern; `terraform login` keeps one in `~/.terraform.d`.

## kubernetes

The kubernetes profile marks a Helm chart by its `Chart.yaml`
(`helm-chart`) and a kustomize directory by its `kustomization.yaml`,
`kustomization.yml` or `Kustomization` (`kustomize-dir`). A local entry
of a kustomization's `resources`, `components` or `bases`, and a
chart's `file://` dependency, is a build edge, so a base, a component
or a library chart reaches what is built from it. YAML whose head
declares a top-level `apiVersion` and `kind` is a `k8s-manifest`, a
kustomization a `kustomization`, both still `yaml-config` to the
tools that name it; a chart template holding `{{` is
`helm-template-yaml`, and a `.tpl` under `templates/` (`_helpers.tpl`)
`helm-template`, neither read as YAML. The library declares kubectl, helm, helmfile
(which needs helm), kustomize, kubeconform, argo, argocd, flux, k3d, k9s, kompose,
kubeseal, stern, tilt and timoni, each with its versions, a default
version and release recipes with published digests; each is runnable
as `relmap run kubernetes.TOOL-run -- ARGS`, k9s's as an `interactive`
session on the terminal; kubeconform validates manifests against
their schemas. Only the checks below read the repository alone (the
kubeconform ones fetch the schemas once, into the tool's cache); the
rest talk to a cluster.
Every cluster client's run action (all but `kustomize-run` and
`kompose-run`, which work offline) declares `KUBECONFIG`, optional: an
exported one reaches the cluster it names, and without one the tool
reads its default kubeconfig under `HOME` (`reference/credentials.md`).

| Action                             | Kind   | Selects                                                                                          | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ---------------------------------- | ------ | ------------------------------------------------------------------------------------------------ | ------- | ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kubernetes.helm-lint`             | lint   | `helm-chart` units                                                                               | on      | -      | helm 4.3.2, `--strict`; `[INFO]` advice is no finding                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `kubernetes.kustomize-build`       | lint   | `kustomize-dir` units                                                                            | on      | -      | kustomize 5.8.3; what does not build is the finding; a remote base needs the network; a Component (`kind: Component`) is built through the overlays that include it, never alone                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `kubernetes.kubeconform-check`     | lint   | `k8s-manifest` files, not generated                                                              | off     | -      | kubeconform 0.8.0, `-strict`, needs the network for the schemas; the Kubernetes version, custom resources' schema locations (after the default, braces relmap would expand doubled) and kinds to skip come from `configure kubernetes.kubeconform-check { env KUBECONFORM_KUBERNETES_VERSION "1.33.0"; env KUBECONFORM_SCHEMA_LOCATIONS "…"; env KUBECONFORM_SKIP "Kind,…" }`; kubeconform's `master` schemas when no version is stated; the rule is the resource's kind, the detail its name                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `kubernetes.kustomize-kubeconform` | lint   | `kustomize-dir` units                                                                            | off     | -      | what `kustomize build` renders, validated as kubeconform-check validates a manifest and configured as it is; a Component is validated through its overlays; a finding is the unit's                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `kubernetes.helm-kubeconform`      | lint   | `helm-chart` units                                                                               | off     | -      | what `helm template` renders with the chart's default values, its dependencies as vendored, validated as kubeconform-check validates a manifest; a library chart is validated through the charts that depend on it; a finding is the unit's                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `kubernetes.helm-deploy`           | deploy | a deployment: the release its name names, from its `chart` setting, in its `namespace` setting   | on      | -      | `helm upgrade --install --create-namespace --rollback-on-failure --wait` (helm 4's name for `--atomic`), creating the namespace when it does not exist yet, with `$RELMAP_DEPLOY_VARS` as values (`.Values.relmap.image` is the digest); declares the cloud logins' credentials the exec plugins of EKS, GKE and AKS kubeconfigs read (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `CLOUDSDK_AUTH_ACCESS_TOKEN`, `GOOGLE_APPLICATION_CREDENTIALS`, `AZURE_CLIENT_SECRET`, `AZURE_CLIENT_CERTIFICATE_PASSWORD`, `AAD_SERVICE_PRINCIPAL_CLIENT_SECRET`, `ARM_CLIENT_SECRET`, `ACTIONS_ID_TOKEN_REQUEST_*`) and `KUBECONFIG`, all optional; the region, project and ids beside them are settings and pass as they are; probe `helm get values` and `helm status` of the latest revision, since `.info.last_deployed`, the detail its description: live only when `deployed`; `failed` or `uninstalled` reads as absent and is deployed again; `pending-*`, `uninstalling` or `unknown` reads as unknown (`RELMAP-DEP014`), since helm refuses another operation until someone looks; a release with no relmap stamp (installed before relmap) reads as absent and is adopted. Optional settings: `values` (the environment's values files, comma-separated, from the repository root, before relmap's, which win), `context` (the kube context of probe and apply), `chart-version` (`--version` of a repository or `oci://` chart), `timeout` (of `--wait`, helm's 5m when unset), `dependencies "build"` (`helm dependency build` of a local chart from its lock before the upgrade; unset, dependencies are as vendored) |
| `kubernetes.gitops-commit`         | deploy | a deployment: the file its `path` setting names in the repository its `repository` setting names | on      | -      | commits the deployment's stamp, a `relmap.deploy-live/1.0` document carrying the image, and with the `kustomization` setting (a directory) also `kustomize edit set image NAME=REF@DIGEST` there, so the controller deploys the image; pushes with `GITHUB_TOKEN` handed to git through its configuration, never a command line; its tool is kustomize; the optional `branch` (default `main`) and `kustomization` settings arrive as `RELMAP_DEPLOY_SETTING_BRANCH` and `_KUSTOMIZATION`, unset when not given; the probe reads the file back: what is declared, not what the cluster runs                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

## security

The security profile classifies files SOPS encrypted
(`sops-encrypted-yaml`, `sops-encrypted-json`: `*.enc.yaml`,
`*.sops.yaml` and the like, tagged generated, so no formatter rewrites
them) and the scanners' ignore lists (`scanner-ignore`: `.gitleaksignore`,
`.betterleaksignore`, `.trivyignore`). The library
declares archgate, betterleaks (gitleaks' successor; its 2.x command
line, release candidates for now), cosign, gitleaks, infisical
(released from the platform's repository until 0.41) and
infisical-cli, mkcert, op (the 1Password command line), sops, trivy,
trufflehog and vault (HashiCorp Vault's command line), each with its
versions, a default version and release recipes (mkcert and op publish
no digest: the first download is recorded); each is runnable as
`relmap run security.TOOL-run -- ARGS`. Three secret sources read a
store, each naming its one arg `positional`, so that a binding gives
it right after the source's name: `security.op` (`op read --no-newline`
of `ref`, an `op://` reference: `from security.op "op://vault/item/field"`),
`security.sops` (`sops --decrypt --output-type dotenv` of `file`:
every name the file holds, from one decryption) and `security.vault`
(`vault kv get` of `key`, vars `mount`, `secret`, and `field`,
`value`).

| Action                       | Kind | Selects                                             | Default | Labels | Notes                                                                                                                                                                                       |
| ---------------------------- | ---- | --------------------------------------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `security.archgate-check`    | lint | files, not generated, below a `.archgate` directory | on      | -      | archgate 0.61.0; one task per `.archgate`, which is required; read as SARIF                                                                                                                 |
| `security.gitleaks-check`    | lint | every file                                          | off     | -      | gitleaks 8.30.1; redacted; the nearest `.gitleaks.toml`                                                                                                                                     |
| `security.betterleaks-check` | lint | every file                                          | off     | -      | betterleaks 2.0.0-rc.7; redacted, no provider asked; the files copied into the task's scratch and scanned there as one directory; the nearest `.betterleaks.toml`, or the one the map names |
| `security.trufflehog-check`  | lint | every file                                          | off     | -      | trufflehog 3.99.9; nothing verified with a provider; an unverified secret is a warning                                                                                                      |
| `security.trivy-fs`          | lint | the repository                                      | off     | -      | trivy 0.76.2; vulnerabilities, misconfigurations and secrets; needs the network; SARIF                                                                                                      |

## sql

The sql profile marks a sqlc project by its `sqlc.yaml`, `sqlc.yml` or
`sqlc.json` (`sqlc-project`) and an Atlas project by its `atlas.hcl`
(`atlas-project`), and classifies `atlas-config`, `atlas-sum` and
`sqruff-config` (`.sqruff`); SQL sources are the core `sql-source`. The
library declares atlas (the community build), dbmate, migrate, sqlc and
sqruff, each with its versions, a default version and release recipes
(dbmate and sqlc publish no digest: the first download is recorded);
each is runnable as `relmap run sql.TOOL-run -- ARGS`.

| Action                   | Kind     | Selects                           | Default | Labels | Notes                                                                                                                      |
| ------------------------ | -------- | --------------------------------- | ------- | ------ | -------------------------------------------------------------------------------------------------------------------------- |
| `sql.sqlc-generate`      | generate | `sqlc-project` units              | on      | -      | sqlc 1.31.1; check `sqlc diff`, run `sqlc generate`; owns the output directories its configuration names, beside it        |
| `sql.sqlc-vet`           | lint     | `sqlc-project` units              | on      | -      | queries compiled against the schema, and the configuration's vet rules                                                     |
| `sql.sqruff-lint`        | lint     | `sql-source` files, not generated | on      | -      | sqruff 0.44.0; one task per `.sqruff`, which is required; its JSON report read by entries; parse errors reported; fix form |
| `sql.atlas-migrate-lint` | lint     | `atlas-project` units             | off     | -      | atlas 1.3.0; the newest migration on the first environment `atlas.hcl` declares; its dev database must be at hand          |

## services

The services profile classifies `caddyfile` (`Caddyfile`,
`Caddyfile.*`, `*.caddyfile`) and air's `.air.toml` (`air-config`). The
library declares air, caddy, dekit, openfga, restate, restate-server,
restatectl and traefik, each with its versions, a default version and
release recipes with published digests (Caddy's are SHA-512); each is
runnable as `relmap run services.TOOL-run -- ARGS`, which is how a
server is started.

| Action               | Kind   | Selects                                        | Default | Labels | Notes                  |
| -------------------- | ------ | ---------------------------------------------- | ------- | ------ | ---------------------- |
| `services.caddy-fmt` | format | `caddyfile` files, not generated, one per task | on      | -      | caddy 2.11.9; fix form |

## cloud

The cloud profile classifies Packer templates and variable files
(`packer-template`: `*.pkr.hcl`, `*.pkrvars.hcl`; `packer-template-json`:
`*.pkr.json`). The library declares awscli (version 2, its archive's
PGP signature checked against the key the library carries; laid out by
the archive's own installer), azure-cli (a virtual environment of the
host's Python 3.10 or later, `cloud.python3`), flyctl, gcloud (the
current release of its channel; it runs on the host's Python), octopus
and packer, each with its versions and a default version; each is
runnable as `relmap run cloud.TOOL-run -- ARGS`, the CLIs needing
credentials for anything past their version: each receives the ones
the caller holds, and its login (`aws configure` or `aws sso login`,
`az login`, `fly auth login`, `gcloud auth login`) stands in for them.
`cloud.gcloud-token` is a secret source of an access token of the
gcloud login (`gcloud auth print-access-token`).

| Action                       | Kind      | Selects                                                                         | Default | Labels | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ---------------------------- | --------- | ------------------------------------------------------------------------------- | ------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cloud.packer-fmt`           | format    | `packer-template` files, not generated                                          | on      | -      | packer 1.16.2; a template that does not parse makes the task incomplete; fix form                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `cloud.packer-validate`      | typecheck | directories of Packer templates                                                 | off     | -      | `-syntax-only`: a full validation needs the plugins `packer init` fetches                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `cloud.cloud-run-deploy`     | deploy    | a deployment: the Cloud Run service its name names, in its `region` setting     | on      | -      | `gcloud run deploy --image` by digest with `RELMAP_VERSION` and `RELMAP_BUILD` in the revision's environment (a label holds no colon); probe `gcloud run services describe` (`Cannot find service` reads as absent), `unknown` unless the newest revision is the ready one and serves all of the traffic, since the Ready condition's time; a service no deploy has stamped reads as absent (`absent-when-unstamped`); receives `CLOUDSDK_AUTH_ACCESS_TOKEN` and `GOOGLE_APPLICATION_CREDENTIALS`, each an optional secret, so a token login and a key-file login both reach gcloud; gcloud's other credential variables (`CLOUDSDK_AUTH_ACCESS_TOKEN_FILE`, `CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE`) match no withhold pattern and pass as they are; the project and region (`CLOUDSDK_CORE_PROJECT`, `CLOUDSDK_COMPUTE_REGION`) are settings and pass the same way, beside the terraform and kubernetes libraries too, whose deploys declare credentials by name |
| `cloud.lambda-deploy`        | deploy    | a deployment: the Lambda function its name names                                | on      | -      | `aws lambda update-function-code --image-uri` by digest (the image must be in ECR, in the function's region, and the repository's policy must let `lambda.amazonaws.com` pull it), then the tags `relmap-version` and `relmap-build`, which the probe reads from `get-function`, since `Configuration.LastModified`; a function no deploy has stamped reads as absent (`absent-when-unstamped`); receives `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN` and `ACTIONS_ID_TOKEN_REQUEST_*`, each an optional secret; `AWS_REGION`, `AWS_PROFILE` and the like are settings and pass as they are                                                                                                                                                                                                                                                                                                                                                   |
| `cloud.ecs-deploy`           | deploy    | a deployment: the ECS service its name names, in its `cluster` setting          | on      | -      | a revision of the service's task definition with the image of the container its `container` setting names (default: the only one; several and none named fails) set to the digest, every other field and the definition's tags kept (`cloud.python3` rewrites it), the service moved to it; it fails, untagged, when a circuit-breaker rollback fails the `services-stable` waiter or leaves the service stable on another task definition, else tags it; probe `describe-services --include TAGS`; an untagged service reads as absent; receives the same credentials as `cloud.lambda-deploy`                                                                                                                                                                                                                                                                                                                                                                     |
| `cloud.container-app-deploy` | deploy    | a deployment: the Container App its name names, in its `resource-group` setting | on      | -      | `az containerapp update --image` by digest, then the tags `relmap-version` and `relmap-build` merged through `az tag update --operation Merge` (no other tag replaced); probe `az containerapp show`, since `systemData.lastModifiedAt` (a time printed without a zone is read as UTC); an untagged app reads as absent; receives `ARM_CLIENT_SECRET`, `AZURE_CLIENT_SECRET` and `AZURE_CLIENT_CERTIFICATE_PASSWORD`, each an optional secret, beside the login `az` keeps under `HOME`; the subscription, tenant and client ids are settings and pass as they are                                                                                                                                                                                                                                                                                                                                                                                                  |

## containers

The containers profile classifies `Earthfile` (`earthfile`) and marks
a Dagger module by its `dagger.json` (`dagger-module`). The library
declares dagger and earthly, each with its versions, a default version
and release recipes with published digests (Earthly's are a
clearsigned list, whose lines are read); neither has a check, and each
is runnable as `relmap run containers.TOOL-run -- ARGS`, which needs a
container runtime on the host.

`containers.podman` is that runtime as a tool of its own, for programs
that run tools in containers (ctxmod's container effects run as `exec`
of it): the static podman-static build (podman with runc, crun, conmon,
fuse-overlayfs, netavark, pasta and catatonit), Linux only, pinned by
digest at 5.8.11, the last line that starts on a host with cgroups v1
or a hybrid hierarchy. It is served as the archive lays it out, its bin
`usr/local/bin/podman`, so a caller points podman at the rest of the
entry, three directories up: `CONTAINERS_HELPER_BINARY_DIR` at
`usr/local/lib/podman`, `usr/local/bin` first on `PATH`, the global
flags `--runtime` (`usr/local/bin/runc`) and `--conmon`
(`usr/local/lib/podman/conmon`), and `--signature-policy`
(`etc/containers/policy.json`) to a pull or import where the host has
no policy file. Rootless runs need user namespaces and a subordinate id
range (`/etc/subuid`, `/etc/subgid`, `newuidmap`); as root, neither. No
action runs it: a program resolves it with
`relmap tools path --builtin containers.podman`. The fixture
`run-podman/podman-runs-a-container` runs a container with it.
