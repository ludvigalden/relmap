# Run declarations

What a repository checks, fixes, tests, builds and runs is declared in
the map, as data: a **tool** is an executable and how to get it, a
**parser** is how a tool's output is read, and an **action** is one way
of invoking a tool over files, directories, units or workspaces.
relmap's own code holds no tool name, flag or output format.

`relmap vet map` reads, links and checks every node on this page;
`relmap list actions` and `relmap list tools` show each declaration as
it stands once every `configure` is laid over it.

## Names and libraries

A run library is a profile document, by convention
`profiles/NAME/tools.kdl` beside the profile's `profile.kdl`. What a
document declares is named `NS.NAME`, where `NS` is the name of the
`profile` or `repo` root that declares it, and every reference spells
both parts, in the declaring document too: `tool=rust.cargo`,
`parse core.paths`, `needs demo.bins`.

- An import's `as=` changes no name: the built-in rust library's
  actions are `rust.NAME` however it is imported.
- A tool, an action and an owned file (`file`, see `owned_files.md`)
  of one namespace never share a name (`RELMAP-RUN006`; an action and a
  file sharing one is a duplicate declaration), so `configure NS.NAME`
  always means one declaration, and `enable`/`disable` name an action
  or a file alike. Tools, parsers and actions are otherwise separate: a
  parser may share a name with either.
- A repository is not named like a library it imports
  (`RELMAP-RUN014`).
- A class named in a declaration (`classes`, `covers`,
  `test-names class=`) names every class that `inherits` it as well
  (`map_tree.md`), so a map's class reaches a library's actions
  without restating them.
- Syntax throughout: a node with arguments for every field of several
  values (`classes rust-source markdown`), one value per property, a
  placeholder as `{name}`, a literal brace doubled (`{{`, `}}`).

```kdl
repo demo {
    import "$relmap/profiles/core/tools.kdl"
    import "$relmap/profiles/rust/tools.kdl"     // in effect: its actions apply
    area "pkg" "tools" "*.md" "*.toml"
    enable core.shell-lint                       // an action declared default=off
    disable rust.rustfmt
    configure rust { except "vendor/**" }        // every action of a library
    configure rust.rustfmt { timeout "5m" }      // one action, field by field
    configure rust.cargo { pin "1.100.0" }        // one tool
    env CI "1"
    fail-on warn
    // tool, parser, action, gate, fix-order: the repository's own, demo.NAME
}
```

Importing a library puts its actions in effect. `disable NS.A…` takes
actions out; `enable NS.A…` puts in the ones a library declares
`default=off`; `disable` wins where both name one action. Several map
documents may import one library when each import after the first
says `repeated=coalesce` (documents are read in byte order of their
paths, and a library's own imports say it already).

Repository-level nodes:

| Node                                            | Meaning                                                    |
| ----------------------------------------------- | ---------------------------------------------------------- |
| `enable NS.A…`                                  | put actions declared `default=off` in effect               |
| `disable NS.A…`                                 | take actions out of effect                                 |
| `configure TARGET { … }`                        | override an action, a library's actions, or a tool (below) |
| `env NAME "VALUE"`                              | a variable set for every task of the repository            |
| `accept-licence NS.T…`                          | the tools whose licence the repository accepts (below)     |
| `fail-on LEVEL`                                 | the lowest finding severity that fails a run; once per map |
| `tool`, `parser`, `action`, `gate`, `fix-order` | the repository's own declarations, as in a library         |
| `recipe-template`                               | a template recipes name with `from=` (below)               |

## Tool

```kdl
tool cargo {
    about "Cargo and the Rust toolchain"
    version "cargo" "--version" match=#"cargo (?<version>\S+)"#
    env RUSTUP_AUTO_INSTALL "0"
    env-drop RUSTC_WRAPPER
    pin toml "rust-toolchain.toml" "toolchain.channel"
    require "{fact.version}" at-least="1.85" why="edition 2024"
    needs demo.linker
    prune "target"
    cache target env=CARGO_TARGET_DIR scope=repository handover=cargo
    provide host
    hint "rustup toolchain install {version} --profile minimal"
    provide env "CARGO_BIN"
    provide recipe {
        fetch "https://example.org/{version}/tool-{os}-{arch}.tar.gz" {
            os linux="linux" macos="darwin"
            arch x64="x86_64" arm64="aarch64"
            sha256-from "https://example.org/{version}/SHA256SUMS"
        }
        unpack tar strip=1
        run "chmod" "+x" "{prefix}/bin/tool"
        bin tool "bin/tool"
    }
}
```

| Child                                                                                                                                 | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `about "TEXT"`                                                                                                                        | what the tool is                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `version "PROGRAM" "ARG"… match=REGEX`                                                                                                | the probe that prints the installed version; every named group of the expression is a fact, `{fact.NAME}`, and the group `version` is required (`RELMAP-RUN002`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `env NAME "VALUE"`                                                                                                                    | set for the probe and for every task of the tool                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `env-drop NAME…`                                                                                                                      | variables of the caller that would run another tool than the resolved one: no task of the tool sees them, nor the tool `tools exec` runs, nor the version probe                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `task-env-drop NAME…`                                                                                                                 | variables of the caller a task of the tool never sees, such as build flags and module paths; the tool `tools exec` (a shim) runs keeps them                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `pin "VERSION"`                                                                                                                       | the version itself, `latest`, an alias (`lts`, a dist-tag) or a range (`^1.2`, `~1.2`, `>=20 <22`, `1.x`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `pin toml\|json\|yaml "FILE" "KEY" [match=REGEX] [range=#true]`                                                                       | the version read from a file of the repository: a dotted TOML key, a JSON or YAML pointer; `match` takes its `version` group (else the whole match), `range=#true` reads it as a range (`20` is `20.x`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `versions git\|json "WHERE" [tag=REGEX] [path=] [keys=#true] [alias-path=] [require-asset=#true] { where …; alias NAME { where … } }` | where the tool's versions are listed (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `versions recipes`                                                                                                                    | the tool's versions are those its recipes name with `when="version = V"`: a closed set, listed with no network (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `accept "RANGE"`                                                                                                                      | the versions the declaring program accepts, in the range syntax pins use; a request is served only within it (a carried library, below), and where `latest` cannot be looked up, only what lies within it stands for the newest. Not a range: `RELMAP-RUN021`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `default-version "VERSION"`                                                                                                           | the version used when no pin source yields one, and where nothing is recorded and the pin cannot be looked up (offline, and for `latest` a listing that fails) or found in the store; a pin source the map writes falls back to a default version the map writes, never to a library's (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `licence "NAME" url="URL" accept=required`                                                                                            | installing the tool from a recipe needs the map's `accept-licence NS.T` (`RELMAP-TOOL014`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `pin line "FILE" REGEX [capture=GROUP]`                                                                                               | the version captured from a line of a file; the group is `version` unless `capture` names another. Pins are tried in order; the first that yields a value stands                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `require "VALUE" at-least= at-most= equals= why=`                                                                                     | a precondition on probed facts; at least one comparison (`RELMAP-RUN016`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `needs NS.T…`                                                                                                                         | tools put before this one on a task's PATH                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `prune "DIR"…`                                                                                                                        | directory names the tool creates: never walked, at any depth (`reference/map_tree.md`); a name, not a path (`RELMAP-AREA006`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `cache NAME env=VAR scope=checkout\|repository\|user\|run [handover=cargo]`                                                           | where a tool-native cache lives: per checkout, in a pool of directories per repository (the worktrees of one repository borrow its slots one at a time; `handover=cargo` makes a slot that passes to another checkout build that checkout's own units again), per user, or per run; `env=TMPDIR` replaces the private TMPDIR the tool's tasks and sources get                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `provide host ["EXE"…] [names=#false] [{ env NAME "VALUE" … }]`                                                                       | found on PATH; with names, every one of them must be on PATH and the ones after the first must answer `--version` (a shim for a missing component does not), else the next `provide` is tried; `names=#false` (with no names): the tool provides no executable outside a run; its `env` is set, after the tool's own, for every task of the tool and for the tool run in the caller's place, where the tool comes from the host, the value may name `{version}`, the version the probe answered. One the tool's `env-drop` names too steers the tool to a version: it is set for tasks alone, `{version}` then the pin as a file of the repository writes it, and only where the executables answer the same version under it; where they do not, it is left unset, which `relmap tools path` notes with the reason. It is also unset, without a note, where no file writes the pin, where the tool's own `env` sets the variable, and where the executables answer under any name and so do not read it. `env RUSTUP_TOOLCHAIN "{version}"` beside `env-drop RUSTUP_TOOLCHAIN` so holds the host's rustup proxies to the pinned toolchain wherever a task starts them, outside the repository included, where rustup's default would run |
| `provide env "VAR" [names=#false]`                                                                                                    | a path the named environment variable holds; `names=#false` as for `provide host`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `provide recipe [relocatable=#false] [when=COND] [from=NS.TEMPLATE] { … }`                                                            | declared steps that fill an empty directory; `provide` nodes are tried in the order written, one whose `when` does not hold is passed over                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `provide build NS.ACTION capture="KEY" [when=COND]`                                                                                   | the executable a build action of the map makes in the checkout, built each time the tool is resolved (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `hint "COMMAND" [when=COND]`                                                                                                          | a command that makes the host provide the tool, shown where the tool did not resolve from the host and never run (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `outside-runs #true`                                                                                                                  | the repository needs the tool outside its runs, whether or not an action uses it: `relmap tools install` and `relmap tools doctor` take it with the tools in use (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |

A YAML pointer is read in each document of the file in turn, and the
first document that holds it stands: pnpm's lockfile names the package
manager in a document of its own before the one that holds the
dependencies.

A pin source the map writes must yield a version. The pin sources of a
tool the map declares, and those a `configure` of the map (or of
`map.local/`) writes in place of a library's, are the version the
repository says it uses: where none of them yields one (the file is
missing, the key or pointer is absent from every document, `match`
does not capture, the value is empty), the pin is unresolved,
`RELMAP-TOOL018` (`tool-pin-unresolved`), naming each file, where it
was looked for and why it yielded nothing, and the tool is not used. A
library's `default-version` does not stand in for it: that is the
version the library would use, not the one the repository names. A
`default-version` the map writes itself, in the tool or in a
`configure` beside the pin, is the fallback the repository declares,
and is used as before. A library's own pin sources keep the library's
default version.

```kdl
configure core.prettier {
    pin yaml "pnpm-lock.yaml" "/importers/./devDependencies/prettier/version" \
            match=#"^(?<version>[0-9][^(]*)"#
}
```

The names a tool's `provide host` nodes list and the `bin` names of its
recipes are the executable names the tool provides outside a run:
`relmap tools path`, `relmap tools exec` and the shims of `relmap tools
shims` take them (`reference/tools_and_store.md` in the usage profile).
A `provide host` that lists none, and a `provide env`, provide the
program of the `version` probe, else the tool's short name, except in
two cases. With `names=#false` the provider provides no name: the
program is still what it finds and probes. And the program is no name
the tool provides when a tool it `needs`, directly or through another,
provides it. A name two tools in use provide runs while both resolve to
the same version; otherwise it must be asked for by the tool's `NS.TOOL`
(`RELMAP-REQ019`), so give each executable to one tool, or both one exact pin. Two that
follow one `latest` are listed again together; two of one range may part
over a release, until `relmap tools install --refresh`.
A directory of shims is never searched by `provide host`.

A tool probed through another program, such as a Python package whose
probe runs the interpreter, takes that program's name unless it says
otherwise. Declare the interpreter's tool as one it needs, which also
puts the interpreter first on the PATH of its tasks; or, where it needs
no tool, as for a library probed through `pkg-config`, write
`names=#false`:

```kdl
repo demo {
    import "$relmap/profiles/core/tools.kdl"
    tool pyyaml {
        about "PyYAML, read by the repository's scripts"
        needs core.python3
        version "python3" "-I" "-c" "import yaml; print(yaml.__version__)" \
                match=#"(?<version>\d+\.\d+(\.\d+)?)"#
        provide host
        outside-runs #true
    }
    tool libssl {
        about "OpenSSL's library and headers, for a build script"
        version "pkg-config" "--modversion" "openssl" \
                match=#"(?<version>\d+\.\d+\.\d+)"#
        provide host names=#false
        outside-runs #true
    }
}
```

`python3` then means `core.python3` alone, and `pkg-config` does not
mean `demo.libssl`. Two tools that each provide a name of their own,
such as two interpreters, still collide.

A recipe's steps run in the order written:

| Step                                                                                  | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `fetch "URL" [as="NAME"] { … }`, `fetch linux="URL" macos="URL" { … }`                | download one file (one URL, or one per system). Children: `os linux= macos=`, `arch x64= arm64=`, `triple linux-x64= linux-arm64= macos-x64= macos-arm64= linux-x64-musl= linux-arm64-musl=` and `libc gnu= musl=` say how the URL spells the platform (a `triple` spelling may hold `{libc}`); `sha256 "DIGEST"` (or `linux-x64=` … one per platform, or `"{resolved.NAME}"`), else `sha256-from`/`sha512-from "URL" [format=single\|list\|json] [name=] [column=N] [path=] [encoding=hex\|sri]`, and `signature minisign "URL" key="KEY"` or `signature pgp "URL" keyring="FILE"`. A digest is written or published, not both (`RELMAP-RUN018`) |
| `unpack gunzip\|tar\|unzip\|pkg\|deb\|auto [as="NAME"] [strip=N\|strip-prefix="DIR"]` | unpack the file fetched before it: `tar` tells gzip, xz, bzip2 and zstd apart by the content, `pkg` expands a macOS package with `pkgutil --expand-full`, `deb` reads a Debian package's files out with `dpkg-deb --fsys-tarfile` and unpacks them as `tar` does, `auto` goes by the file's name; `strip-prefix` unpacks one directory of the archive (placeholders allowed)                                                                                                                                                                                                                                                                      |
| `resolve json "URL" { value NAME "PATH" }`, `resolve text "URL" match=REGEX`          | look values up once per version, before anything is fetched: `{resolved.NAME}` for the steps after it, recorded in the local lock                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `run "PROGRAM" "ARG"… { env NAME "VALUE" }`                                           | any command                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |

and beside the steps:

- `bin NAME "PATH" [glob=#true] [via=NS.T]` — an executable the filled
  directory holds, by the name it is called by; at least one
  (`RELMAP-RUN018`). relmap makes it executable. With `glob=#true` the
  path is a pattern that must match exactly one file (else
  `RELMAP-TOOL008`); with `via` the file is run by that tool's
  executable through a launcher relmap writes into the entry
  (`exec TOOL FILE "$@"`), and the tool is a requirement of the recipe;
- `size "784MB"` — what the download weighs, shown by `relmap tools
list`; where it is not written, the lock records the bytes fetched. It
  checks nothing; `bytes`, a child of `fetch`, does;
- `bytes N` in a `fetch` (or `bytes linux-x64=N linux-arm64=N
macos-x64=N macos-arm64=N`, one per platform, as `sha256` takes them)
  — the exact size of the download: one of another size is
  `RELMAP-TOOL006`, found before the file is hashed. A larger body is
  a mismatch, never cut off;
- `arg NAME "VALUE"` — with `from=`, a value of the template's;
- `env NAME "VALUE"` — a variable set, after the tool's own `env`, for
  every task of the tool and for the tool run in the caller's place
  (`tools exec`, a shim), where the tool comes from this recipe and
  not from the host; the value may name `{prefix}`, the entry's
  directory, beside the recipe's placeholders. It is no part of the
  entry's key. The rust library's cargo recipe sets `RUSTUP_TOOLCHAIN`
  to the toolchain it installed, so the host's rustup proxies, which
  cargo finds for `cargo clippy` and `cargo fmt` in `CARGO_HOME/bin`
  before `PATH`, run that toolchain and not a pin the host lacks;
- `inputs "PATTERN"…` — repository files whose content keys the entry,
  for a tool built from the repository; matched against every file of
  the repository that git's ignore rules and the map's exclusions leave
  in, inside an area or not; a pattern that selects no file is
  `RELMAP-RUN024` in `vet map`;
- `inputs unit="KIND:ROOT"` — the files of a unit of the map, and of
  every unit and declared input it reaches by an edge of kind `build`,
  `generates`, `contract` or `data`, with the manifests of the
  workspaces they lie in (the classes a workspace kind names as its
  `manifests`: `Cargo.toml` and `Cargo.lock` of a Cargo workspace), and
  the files the recipe's required tools read their pins from
  (`rust-toolchain.toml`); patterns may be written beside it for what
  no edge names (a file an `include_str!` reads, a `.cargo/config.toml`).
  A unit the map does not have is `RELMAP-RUN028` in `vet map`, and the
  recipe is refused where it is resolved (`RELMAP-TOOL009`);
- `inputs-check depfile="PATH"` — the Makefile-style dep-info file the
  steps write (`TARGET: DEP DEP …`, as cargo writes beside a binary and
  `gcc -MD` and others write too), with `{prefix}`, `{work}` and
  `{repo}`. Once the steps ran, every file it names that is a file of
  the repository must be one the inputs select; where some are not, the
  install fails as `RELMAP-TOOL019` (`tool-input-undeclared`), naming
  each, and the entry is not completed. A file outside the repository,
  or one git ignores, is the build's own. A recipe that writes it is
  keyed apart from one that does not;
- `requires NS.T…` — tools whose resolved versions key the entry.

```kdl
tool runner {
    version "runner" "--version" match=#"^runner (?<version>\S+)"#
    provide recipe {
        run "cargo" "build" "--release" "--locked" "-p" "runner" {
            env CARGO_TARGET_DIR "{work}/target"
        }
        run "cp" "{work}/target/release/runner" "{prefix}/runner"
        bin runner "runner"
        inputs unit="rust-crate:tests/tools/runner"
        inputs "tests/tools/runner/assets/**"
        inputs-check depfile="{work}/target/release/runner.d"
        requires rust.cargo
    }
}
```

How many files key the entry, and the digest over them, are said by
`relmap tools path --json` and `relmap tools doctor` (`inputs` in the
usage profile's `reference/tools_and_store.md`).

Every program the store runs (a version or fact probe, the fetcher, a
signature check, `tar`, `unzip`, `gzip`, `pkgutil`, a `run` step) runs
in a process group of its own with a time limit: 60 seconds for a
probe, 2 minutes for listing versions, 30 for a download, 5 for a
signature, 20 for unpacking, 2 hours for a `run` step. At the limit the
whole group is ended, what it started in the background included, and
the step fails as `timed out`; at most 32 MiB of each output stream is
kept, with its last 64 KiB.

Placeholders in a recipe: `{prefix}` and `{work}` (in `run` steps;
`{prefix}` also in `env`),
`{version}` and its parts `{version.major}` `{version.minor}`
`{version.patch}` `{version.pre}` `{version.build}`, `{version.raw}`
(the version as published: the `raw` group of the `versions` tag
expression, else the whole tag), `{os}` `{arch}` `{triple}` `{libc}`
`{platform}`, `{host.distro}` (the os-release `ID` and `VERSION_ID`,
`ubuntu22.04`; also `.id`, `.version` and `.compact`, `ubuntu2204`),
`{resolved.NAME}`, `{repo}`, and `{tool.NAME}` for a required tool. A
digest source's URL, `name` and `path` also take `{url}` and `{file}`
(the fetched file's name). In a JSON path a placeholder is one key,
whatever it holds (`path="{version}.{arch}-linux.shasum"`).

A `run` step may also name `{option.NAME}`, an option an action of the
tool takes with a value or fixes (`RELMAP-RUN003` otherwise). The step
runs only where that option is given, and its value keys the entry:
`run "rustup" "target" "add" "--toolchain" "{version}"
"{option.target}"` adds a target's standard library to a toolchain
for `--option target=TRIPLE`, in an entry of its own, while the entry
of a request without the option is the same as before. Where the
request gives such an option, the tool comes from that recipe alone
(no `host` or `env` provider stands in, as nothing says what they
hold), for every task of the run, and the local lock neither records
that entry nor, `--frozen`, refuses it. An option an action fixes
(`option NAME fixed=VALUE`, Options, below) does the same for that
action's tasks alone: they have the tool from the entry of that value,
and every other task of the run has it as the request does.

A `when` condition joins with `and` any of `version OP V`, `os
linux|macos`, `arch x64|arm64`, `libc gnu|musl`, `distro VALUE` (the
os-release `ID`, or it and its version), `cpu FEATURE` (a flag of the
host CPU: on Linux the `flags` or `Features` line of /proc/cpuinfo, on
macOS what `sysctl` reports in `machdep.cpu.features`,
`machdep.cpu.leaf7_features` and the `hw.optional` keys set to 1,
lower case) and `file PATH`, each of which `not` negates:
`when="arch x64 and not cpu avx2"`.

`os macos` and `libc gnu` may compare the host's version: `os macos >=
15` its macOS release (the `ProductVersion` of SystemVersion.plist),
`libc gnu >= 2.39` its GNU C library (the `release version` its
`libc.so.6` names). A recipe built against one release states that
floor rather than a distribution, so it serves every system at or
above it and refuses the others before it fetches anything:
`when="os linux and arch x64 and libc gnu >= 2.39"`. Where the version
cannot be read, a comparison does not hold.

A `hint` is a command a person or a provisioner runs to make the host
provide the tool: a system package for a tool only the machine can
provide (`provide host` alone), or what makes a host toolchain
acceptable where a recipe would otherwise install a second copy.

```kdl
tool cc {
    about "A C compiler"
    version "cc" "--version" match=#"(?<version>\d+\.\d+(\.\d+)?)"#
    provide host
    hint "apt-get install -y build-essential" when="distro ubuntu"
    hint "xcode-select --install" when="os macos"
}
```

A hint is in effect where its `when` holds (the conditions above), or
it has none; several may be, as alternatives in the order written. The
command is text relmap neither parses nor runs. It takes `{version}`
(the pin) and `{exe}` (the program of the tool's `version` probe, else
the tool's name) and no other placeholder (`RELMAP-RUN003`); a literal
brace is doubled. A `configure` does not take a `hint`. Where the hints
appear is in `reference/tools_and_store.md` of the usage profile.

`outside-runs #true` says the repository needs a tool outside its runs:
something that builds or checks it without relmap (a build script,
another checker) runs the tool, and no action names it. With no tool
named, `relmap tools install` and `relmap tools doctor` take the tools
the actions use, with the tools they need; they take such a tool and
the tools it needs too, so it is installed, or reported with its
hints, like any tool in use. `relmap tools list` says `outside-runs
yes` for it beside `used no`. A tool of a library the map imports is
made one by a `configure`, whose value replaces the declaration's:

```kdl
repo demo {
    import "$relmap/profiles/zig/tools.kdl"
    configure zig.zig {
        pin "0.16.0"
        outside-runs #true
    }
    tool cc {
        about "A C compiler for the cgo builds"
        version "cc" "--version" match=#"(?<version>\d+\.\d+(\.\d+)?)"#
        provide host
        hint "apt-get install -y build-essential" when="distro ubuntu"
        hint "xcode-select --install" when="os macos"
        outside-runs #true
    }
}
```

`outside-runs` is a tool's alone: a `configure` of an action or a file
that writes it is `RELMAP-RUN008`.

### Built in the checkout

`provide build NS.ACTION capture="KEY"` gives a tool the executable a
build action of the map makes, as this checkout builds it: the
repository's own generators, checkers and test runners. Each time the
tool is resolved (by `relmap tools exec`, `tools path`, a shim, or
`{tool.NAME}` in an action), relmap plans and runs that action and its
prerequisites for the repository at hand, as `relmap run NS.ACTION`
would: in the checkout's own caches and under its `exclusive` keys, so
the tool's own up-to-date check keeps a build with nothing to do cheap.
The executable is the value the action's tasks captured under `KEY`
(`capture key=… value=…`, as `{capture.ACTION.KEY}` reads it), a path
from the root when it is relative.

```kdl
tool scenarios {
    about "The scenario runner, as this checkout builds it"
    provide build rust.build capture="scenarios-runner"
}
```

- A build that does not deliver (a task that fails or does not run, no
  value under `KEY`, or one that is no executable file) is
  `RELMAP-TOOL020` (`tool-build-failed`): the build's report, the
  compiler's words in it, goes to stderr, `tools exec` exits 3, and
  nothing built before is used. It ends the search: no later `provide`
  stands in.
- The tool's provenance is `build:NS.ACTION`. Its executable is the
  tool's own name (the program of its `version` probe, else its short
  name), which gets a shim; inside another checkout the shim builds and
  runs that checkout's, outside every root it runs the next of that
  name on PATH.
- Nothing of it is written to the local lock, and `tools exec` keeps no
  answer for it: it is built anew each time.
- A `version` probe and a pin are checked against what was built, as
  for `provide env`.

The action must be one of kind `build` the map imports, and `capture`
is required (`RELMAP-RUN018`); a build takes no recipe steps, `bin`,
`inputs` or `requires` (the schema refuses the nodes). An action that
runs the tool itself to build it is refused too.

A signature is checked by `minisign` or `gpg`, found where the
recipe's `run` steps look (the tools it `requires`, then the host's
PATH), when the file is first fetched (a missing checker is `RELMAP-TOOL016`, a bad
signature `RELMAP-TOOL015`); its digest is then recorded with the
origin `signed` and holds the file from then on. `keyring` names a file
of the repository, or `$relmap/PATH` one the built-in library embeds.

### Versions

`versions` says where the versions a pin is resolved against are
listed:

- `versions git "URL"`: the tags `git ls-remote --tags --refs` lists.
  Where git cannot list them and the URL names a repository of the
  GitHub server the environment names (`GITHUB_SERVER_URL`, default
  github.com), the store lists them through GitHub's API
  (`/repos/OWNER/REPO/tags`) with the token it fetches a private
  release with (`GH_TOKEN`, `GITHUB_TOKEN` or `gh auth token`), so a
  private repository's `latest` resolves with that token alone;
- `versions json "URL" path="[*].version" { where …; alias NAME { where … } }`:
  the values at the path of a JSON document (the part through the last
  `[*]` names the records, which every `where` must hold); an `alias`
  names the newest version whose record holds its conditions. With
  `keys=#true` the versions are the keys of the object at `path`
  (absent, the document itself) and each key's value is its record,
  as in an index keyed by version (`{"0.15.2": {…}, "master": {…}}`).
  `alias-path=` names an object whose keys are aliases and whose values
  are the versions they name. An npm registry package is such a
  document: `versions json "https://registry.npmjs.org/PACKAGE"
keys=#true path="versions" alias-path="dist-tags"` (a scoped name
  written `@scope%2Fname`) lists its versions with its dist-tags as
  aliases.

The engine owns no registry and no ecosystem's listing format. The
primitives it does own are standard protocols and formats, as SARIF
and JUnit are for parsers: `git ls-remote` for `versions git` (git's
own protocol, any host), JSON documents for `versions json` and
`*-from format=json`, and minisign and OpenPGP signatures
(`signature minisign|pgp`, checked by the `minisign` and `gpg`
programs).

`tag=REGEX` reads the version out of each tag or value (its `version`
group, else the whole match; absent, an optional `v` and a version).
Pre-releases are left out unless the pin names one. A name the listing knows neither as an
alias nor as `latest` or `stable` (a channel such as `nightly`) is not
resolved: it is installed as written, as for a tool that lists nothing. A pin that is one
version is used as written; `latest` or an alias resolves to the
newest listed version it allows (with `require-asset=#true`, the newest
whose first download answers, asked with HEAD, then for its first byte
where an address refuses HEAD; under `latest`, one that cannot be
asked, as at a rate limit, is a listing that failed, never a reason to
take an older one), and a range to the newest version in it
the store already holds an entry of, else the newest listed, once: the
local lock records the pin, what it resolved to (`listed`) and the tag
(`raw`), and later runs reuse that until `relmap tools install
--refresh`, which lists anew. A moving pin is also listed anew by
itself once `RELMAP_TOOLS_RECHECK` (default `1h`) has passed since its
last listing, and resolves to a newer version that is out; under
`latest`, a host executable at or above the recorded version stands
for it. Offline, a pin the lock does not record
is the newest version in range the store holds, else falls back to
`default-version` where the pin allows it, else `RELMAP-TOOL004`.
`latest` does the same where its listing fails, or lists no version
whose download answers, and the run notes which version stands for the
newest and why. Where that is the `default-version`, a host the tool's
`accept` allows is used before it, older or not; without an `accept`, only one
at or above it. `relmap tools versions NS.T` lists the
versions, `relmap tools outdated` compares the lock with the newest
each pin allows. A range pin of a tool without `versions` is
`RELMAP-RUN021`.

`versions recipes` lists the versions the tool's recipes name with
`version = V` in their `when`, newest first: what a program that pins
each build it verified declares, one recipe per version, each with its
digests. Nothing is fetched to list them, offline included, and a range
pin resolves among them. It takes no location, `tag` or
`require-asset`, and needs a recipe that names a version
(`RELMAP-RUN021`); `versions git` and `versions json` need their
location.

### Carried libraries

A program that launches a tool it does not build declares that tool in
a **carried library**: a run library (`profile NAME layer=ecosystem`)
built into the program's release, which the program passes to relmap
with each request (`relmap tools path --library`, in the usage
profile's `tools_and_store.md`). No map imports it; its tools are named
`NAME.TOOL` after its profile, which should be a name of its own
(`webprobe-browsers`, not `webprobe`). A served tool is fetched and
unpacked, nothing else, and every download is checked, so a carried
library is refused, `RELMAP-RUN046` and exit 2, when it declares:

- a `run` step, `inputs`, `inputs unit=`, `inputs-check` or `requires`
  in a recipe, or `bin … via=`: what is served is the same bytes for
  every caller;
- `provide host`, `provide env` or `provide build`: a served tool comes
  from the store, checked;
- a `fetch` with no `sha256`, `sha256-from`, `sha512-from` or
  `signature`: it would be trusted on first use;
- an `action`, a `parser`, a `gate`, a `fix-order`, an owned file, a
  `cache`, a `secret-name` or `login`, or `licence accept=required`.

```kdl
profile webprobe-browsers layer=ecosystem {
    tool lightpanda {
        version "lightpanda" "version" match=#"^(?<version>\d+\.\d+\.\d+)"#
        accept "^1.0"
        versions recipes
        provide recipe when="version = 1.0.7" {
            fetch "https://github.com/lightpanda-io/browser/releases/download/{version}/lightpanda-{arch}-{os}" \
                    as="bin/lightpanda" {
                os linux="linux" macos="macos"
                arch x64="x86_64" arm64="aarch64"
                sha256 linux-x64="955491863b0eec8c92a2093697205d331a8944174965ba3f772c67492e3a4d16"
                bytes linux-x64=77473096
            }
            bin lightpanda "bin/lightpanda"
        }
    }
}
```

A version probe stays, for `tools doctor`; serving never runs it. An
open range rests on the upstream's published digests instead: `versions
git|json`, `accept "^1.0"`, and a `fetch` with `sha256-from` (a digest
list the upstream publishes) or a `signature`.

A map reaches a program's carried library by
`carries-library "ARG"... profile=NAME` on the program's tool (or in a
`configure` of it): its executable, run with the arguments, prints the
library of the profile NAME. The profile must be no namespace the map's
own tools or the libraries it imports hold, and one tool carries it
(`RELMAP-RUN046`). A `configure NAME.TOOL` of a tool of that library
needs no declaration in the map and may write only `pin`, one version
or range (`RELMAP-RUN008` otherwise), which narrows what the library
accepts; the usage profile's `tools_and_store.md` says what the tools
verbs do with it.

```kdl
configure webprobe.webprobe {
    carries-library "relmap-library" profile="webprobe-browsers"
}
configure webprobe-browsers.chrome {
    pin "156.0.8078.73"
}
```

### Recipe templates

```kdl
recipe-template npm-tarball {
    arg package
    arg file
    fetch "https://registry.npmjs.org/{arg.package}/-/{arg.file}-{version}.tgz" {
        sha512-from "https://registry.npmjs.org/{arg.package}" format=json path="versions.{version}.dist.integrity" encoding=sri
    }
    unpack tar strip=1
}
tool upm {
    version "upm" "--version" match=#"(?<version>\d+\.\d+\.\d+)"#
    versions json "https://registry.npmjs.org/upm" keys=#true path="versions" alias-path="dist-tags"
    needs node.node
    provide host
    provide recipe from=node.npm-tarball {
        arg package "upm"
        arg file "upm"
        bin upm "dist/upm.mjs" via=node.node
    }
}
```

A library declares a template once (`arg NAME [default="VALUE"]`, then
steps, `bin`, `inputs` and `requires` as a recipe has them); a recipe
that names it with `from=` runs its steps first, then its own, with
`{arg.NAME}` replaced by the recipe's `arg` or the template's default. Its `bin`, `inputs`
and `requires` add to the recipe's. An argument the template does not
declare, or one without a default left out, is `RELMAP-RUN020`.

### Another repository's release asset

A file another repository releases, such as a data bundle, is taken as
a tool whose pin is a file of this repository. The pin file names the
version and the asset's digest. A recipe reads the digest with a
`resolve` of that file and fetches the asset through the release URL,
which goes through GitHub's API with the token relmap reads for private
releases:

```kdl
tool pd-bundle {
    about "The public-domain bundle data/pd/pin.json pins"
    pin json "data/pd/pin.json" "/version"
    provide recipe {
        resolve json "file://{repo}/data/pd/pin.json" {
            value sha256 "sha256"
        }
        fetch "https://github.com/OWNER/REPO/releases/download/v{version}/bundle.tar.gz" \
                as="pd-bundle" {
            sha256 "{resolved.sha256}"
        }
        bin pd-bundle "pd-bundle"
    }
}
action pd-sync kind=run tool=site.pd-bundle {
    on repo
    run "scripts/pd-import" "{tool.pd-bundle}"
}
```

The pin file is the one source of truth: bumping it is an edit to that
file alone. A `resolve` of a `file://` document is read on every
install, never taken from the local lock, so an edited digest is the
one checked: an asset that does not match it is refused before
anything is installed (`RELMAP-TOOL006`), by `tools install` or by the
first run that needs the tool. The digest keys the store entry, so a
changed digest is a new entry: `{tool.NAME}` names the new file, and a
kept verdict of a task that uses the tool is not taken again. The
asset is saved under the name `as` gives it, which its `bin` repeats.

## Parser

A parser is declared once and named by each action form that reads
output with it. Formats: `lines`, `json`, the standards `sarif` and
`junit`, `exit` (nothing is read: the exit class is the verdict and
the output's tail the detail), and `adapter`.

```kdl
parser diagnostics format=json framing=lines {
    where "reason" equals="compiler-message"
    where "message.spans[is_primary].file_name" exists=#true
    path "message.spans[is_primary].file_name"
    line "message.spans[is_primary].line_start"
    severity "message.level" default=info {
        map error error
        map warning warn
    }
    rule "message.code.code" default="rustc"
    message "message.message"
    fixable "message.children[*].spans[*].suggestion_applicability" contains="MachineApplicable"
}
parser unit-tests format=lines {
    test #"^test (?<name>\S+) \.\.\. (?<status>ok|FAILED|ignored)"# {
        map ok passed
        map FAILED failed
        map ignored skipped
    }
    total #"^test result: \w+\. (?<passed>\d+) passed; (?<failed>\d+) failed; (?<skipped>\d+) ignored"#
}
```

Header properties: `format=`; `framing=document|lines|stream` (json
only: the whole output is one document, one document per line, or
documents one after another with other text between them skipped);
`incomplete=#true` (every finding of the parser means the tool did not
see everything it was given: the findings are kept and the task is a
tool error); `tool=NS.T` (adapter only). A `sarif` or `junit` parser
takes no child: the standard says where everything is. A `junit`
parser reads every report of the output, several documents one after
another included (one per test class, as Surefire and Gradle write
them). A failed case is placed at its `file`, at the line its failure
text names in that file (`FILE:LINE:` or `FILE:LINE` closing a line),
else at its `line`; a case with no `file` (a JVM report) is placed by
the first stack frame of its own class, `at CLASS.method(FILE:LINE)`,
at the indexed source that the class's package path and that file
name name, the one under the task's directory where several do.

### lines

Each rule is tried on each line in the order written; the first that
matches decides the line. A `stop` rule instead ends the parser's
reading: the first line one matches, and every line after it, is read
by no rule, test or total of the parser.

| Node                                 | Meaning                                                                                                                                                                                                                                                                                                      |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `match REGEX`                        | a finding; its groups fill the fields. It captures `path` or `message`                                                                                                                                                                                                                                       |
| `header REGEX`                       | its groups fill the findings of the lines that follow                                                                                                                                                                                                                                                        |
| `amend REGEX`                        | its groups are added to the finding before it                                                                                                                                                                                                                                                                |
| `skip REGEX`                         | the line is dropped                                                                                                                                                                                                                                                                                          |
| `stop REGEX`                         | the line and every line after it are read by none of the parser's nodes: what a tool's own messages share a stream with from there on (a test binary's output on cargo's standard error) is no finding of the tool's                                                                                         |
| `test REGEX { map SPELLING STATUS }` | a test result: the groups `name` and `status`, the status mapped to `passed`, `failed` or `skipped`. With a `count` group instead of (or beside) `name`, the line is a tally: that many unnamed tests of the status; every tally rule that matches a line is read, and a line a named rule reads is one test |
| `total REGEX`                        | the tool's own count, cross-checked against the results read: any of the groups `passed`, `failed`, `skipped`, `total`                                                                                                                                                                                       |

Inside a `test`, `section REGEX [until=REGEX]` takes a test's output:
the lines from one the expression matches, whose group `name` names the
test, to the next line it matches, the next line `until` matches, or
the end of the output. Those lines are read by no other node. When the
latest test of that name read before the section failed, the section
is its finding's `detail`, and `locate REGEX` (groups `path`, `line`,
`column`) places the failure from it, a relative path read from the
task's directory. A `locate` is refused without a `section`, and a
`section` in a `json` parser (`RELMAP-RUN012`), where the output is
`output "PATH"`.

The groups a finding reads are `path`, `line`, `column`, `end_line`,
`end_column`, `severity`, `rule`, `message` and `detail`; a group of
any other name is an error (`RELMAP-RUN002`), as is an expression that
does not compile (`RELMAP-RUN001`). A field node without a path
rewrites the group of its name: `path strip-prefix="./"`,
`rule default="lint"`, `severity { map warning warn }`.

### json

| Node                                                                                                                  | Meaning                                                                                                                                                                                                                                        |
| --------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `records "PATH"`                                                                                                      | the records of a document; absent, the document itself, or each element of an array                                                                                                                                                            |
| `entries ["PATH"]`                                                                                                    | the records are the entries of an object, the document's or the one at the path: each a record `{key, value}`, one per element where the value is an array, so `path "key"` reads a report keyed by file; not with `records` (`RELMAP-RUN012`) |
| `where "PATH" equals="V"` / `differs="V"` / `exists=#true`                                                            | a record failing any condition yields nothing                                                                                                                                                                                                  |
| `path` `line` `column` `end-line` `end-column` `rule` `message` `detail` `"PATH"`                                     | where a finding field is read                                                                                                                                                                                                                  |
| `severity "PATH" default=LEVEL { map SPELLING LEVEL; like REGEX LEVEL }`                                              | the level, from the tool's own spelling                                                                                                                                                                                                        |
| `fixable "PATH" contains="V"` / `equals="V"` / `exists=#true`                                                         | whether the finding can be fixed                                                                                                                                                                                                               |
| `match "PATH" REGEX`                                                                                                  | a position inside a text field: the groups it captures replace the record's fields when the text matches                                                                                                                                       |
| `test { key "PATH"…; status "PATH"; map SPELLING STATUS; output "PATH"; dir "PATH"; locate REGEX }`                   | at most one; records sharing the values at `key` are one test: its status is the last mapped value, its output the values at `output` joined, its failure located by `locate` (groups `path`, `line`, `column`)                                |
| `total { where …; passed "PATH"; failed "PATH"; skipped "PATH"; total "PATH" }`                                       | the tool's own count, read from the records `where` keeps                                                                                                                                                                                      |
| `live "PATH" [absent-when-missing=#true] { state "PATH"; version "PATH"; build "PATH"; since "PATH"; detail "PATH" }` | a deploy probe's answer read from the tool's JSON: the value at `PATH` is the `relmap.deploy-live/1.x` document, or with field nodes each field is read below it (`reference/deployments.md`)                                                  |

A path is keys joined by dots; `[*]` takes every element, `[key]` the
elements whose key is truthy, `[key=value]` those whose key equals the
value. A field node also takes `default="VALUE"`, `prefix="TEXT"`,
`strip-prefix="TEXT"` (both may hold `{group.root}`, `{group.id}`,
`{repo}`), and the children `map SPELLING VALUE` and `like REGEX
VALUE`, which rewrite the value read: `map` by the exact value,
`like` by the first expression it matches.

### adapter

`parser P format=adapter tool=NS.T { run "PROGRAM" "ARG"… { env … } }`
hands the raw output to a declared program on its standard input; the
program writes relmap's finding and test records. The program is an
ordinary tool, provided like any other.

## Action

```kdl
action clippy kind=lint tool=rust.cargo {
    about "Lints Rust crates"
    on units { kinds rust-crate }
    group rust-workspace
    member "-p" "{unit.id}"
    config "clippy.toml" ".clippy.toml"
    exclusive "cargo:{group.root}"
    subsumes rust.check
    check "cargo" "clippy" "--message-format=json" "{members}" {
        ok 0
        findings 101
        parse rust.diagnostics
    }
    fix "cargo" "clippy" "--fix" "--allow-dirty" "{members}"
}
```

The header: `kind=` is one of `format`, `lint`, `typecheck`, `test`,
`build`, `generate`, `install`, `run`; `tool=NS.T` is optional;
`default=off` declares the action without putting it in effect.

| Child                                                                         | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `about "TEXT"`                                                                | what the action does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `on files\|dirs { classes; tags; not-tags; glob }`                            | members are files, or the directories holding them, selected by class, tag and pattern                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `on units { kinds; tags; not-tags; classes }`                                 | members are units of the kinds; with `classes`, only units nearest to a file of one of those classes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `on workspaces { kinds }`                                                     | members are workspaces of the kinds                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `on repo`                                                                     | the repository; no member. Exactly one `on`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `on commits { range "A..B" }`                                                 | each commit of the range (absent: `{base}..HEAD`) is one task, `{commit.sha}` and its message in a file, `{commit.message-file}`. `{base}` is `--base REF`, else the merge base with the branch's upstream, else with the default branch on `origin` the changelog's stable channel publishes from; a range from that default leaves out what the default branch already has (`git_files.md`); with none, or a range git cannot list, the action is skipped as `no-base`. Run on a whole-repository request, and by the commit-msg hook                                                    |
| `network #true`                                                               | the tasks need the network; under `--offline` they are a prominent `network-denied` skip (`RELMAP-EXE023`) unless `--allow-skip network-denied`. A form may say it alone (`check … { network #true }`)                                                                                                                                                                                                                                                                                                                                                                                     |
| `secret NAME [{ optional #true; as file }]`                                   | its tasks receive the value of `NAME`, from the sources the map binds it to; a required one no source yields is a prominent `credentials-missing` skip (`RELMAP-EXE030`). `reference/credentials.md`                                                                                                                                                                                                                                                                                                                                                                                       |
| `interactive #true`                                                           | (run actions) the task is a session on the terminal: `relmap run` gives it the terminal's standard streams and foreground process group, captures nothing, passes SIGINT, SIGTERM and SIGHUP on, and keeps the caller's `TERM`, `COLORTERM`, `TERMINFO`, `COLUMNS`, `LINES` and `TMPDIR`; it is refused (`RELMAP-EXE024`) under `--json` or where standard input or output is no terminal. Only a run action can be interactive (`RELMAP-RUN022`)                                                                                                                                          |
| `provision #true`                                                             | (install actions with a `check` and a `run` form) `relmap check`, `relmap test`, `relmap run` and the pre-commit hook install what a task needs where the probe does not hold, before the task, as they provision a tool, in place of the `needs-install` skip; for an install whose writes are checked against a pin and kept out of the tree's own files (`kdl.kdlith-sources`). Under `--no-install` it is only probed. Elsewhere it is refused (`RELMAP-RUN034`)                                                                                                                       |
| `cwd repo\|group\|unit\|"DIR"`                                                | where the tasks run (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `except "PATTERN"…`                                                           | paths the action never selects                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `accept file="PATH" sha256="HEX" reason="TEXT"`                               | what the action finds in the file is accepted while the SHA-256 of the file's bytes is HEX; the file is still selected (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `group KIND\|config`                                                          | one invocation per unit or workspace of the kind that holds the members, or per nearest configuration file. Absent: all members together for files, one invocation per member otherwise                                                                                                                                                                                                                                                                                                                                                                                                    |
| `member "ARG"…`                                                               | what each member becomes in `{members}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `batch N`                                                                     | at most N members per invocation                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `slots N`                                                                     | how many of the run's process slots one invocation takes; an action that declares none takes one, or, where its arguments or environment name `{slots}`, every slot the run allows (`--max-tools`)                                                                                                                                                                                                                                                                                                                                                                                         |
| `narrow widen\|skip`                                                          | under a request narrower than a group: run the group and keep what was asked for, or skip. An action on files is given only the files asked for unless it declares `narrow widen`: then every file of its group is a member (a check across the files, such as dependency versions agreeing between manifests). A form that hands its tool no member (no `{files}`, `{dirs}` or `{members}`) runs over whatever the tool finds where it runs, so its task is widened under a request that does not hold that directory; `vet map` warns of it (`RELMAP-RUN025`) unless `narrow` says which |
| `config "FILE"… [required=#true]`                                             | the nearest of these names at or above a member is its configuration, `{config}`; a name may be a directory (`.archgate`); `config-key "FILE" "POINTER"` adds a file that is one where it holds the key (Tool choice)                                                                                                                                                                                                                                                                                                                                                                      |
| `concern`, `covers`, `claim`                                                  | what the action serves in tool choice, and what of its selection the tool would touch (Tool choice)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `var NAME { read METHOD …; default "VALUE" }`                                 | a value read from a manifest at the group's directory, or at each member's root for units and workspaces not grouped by `config`, `{var.NAME}`: `read toml\|json\|yaml "FILE" "KEY"`, `read line "FILE" REGEX [capture=GROUP]` (without `capture`, the group `value` where the expression has one, else the whole match), `read inherit "KEY" from=workspace`; the first reader that yields a value stands. A pointer with `*` (`"/plugins/*/out"`) reads every value: an argument naming the variable becomes one argument per value, an `outputs` pattern one pattern per value          |
| `env NAME "VALUE" [when=COND\|unless=COND]`                                   | set for the action's tasks; with `when` only where the condition holds, with `unless` only where it does not (an option of the request: `env GOOS "{option.goos}" when="option goos"`)                                                                                                                                                                                                                                                                                                                                                                                                     |
| `env NAME append="VALUE"\|prepend="VALUE" [sep=":"] [when=COND\|unless=COND]` | extends what the task has of the variable (the caller's, or one set before it) with VALUE, `sep` between them (`:` unless written); just VALUE where the variable is unset or empty. A plain `env NAME "VALUE"` after it replaces; one line writes a value or an extension, not both. `relmap vet map` refuses `sep` without `append` or `prepend`, and an extension in a tool's environment                                                                                                                                                                                               |
| `timeout "90s"\|"10m"\|"1h"`                                                  | the time limit of one invocation                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `grace "2s"\|"1m"`                                                            | how long a task's processes get between the request to end (at the time limit, or when the run is interrupted) and the kill; absent, 5 seconds. An engine that needs longer than that to let go of what it holds declares it                                                                                                                                                                                                                                                                                                                                                               |
| `memory "SIZE" [advisory]`                                                    | the memory one task needs (`512MiB`, `2GiB`): the task starts only if the host has that much available, and beside other tasks that claim memory only while the host has room for all their claims; `advisory`: recorded unchecked on a host that cannot say what it has (`RELMAP-TST040` for a claim that is no size)                                                                                                                                                                                                                                                                     |
| `exclusive "KEY"…`                                                            | at most one task holding a key runs at a time                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `require "VALUE" at-least= at-most= equals= why= [when=COND]`                 | a precondition, as on a tool; may also name `{var.NAME}`; with `when`, it applies only where the condition holds                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `subsumes NS.A…`                                                              | the action reports everything those do, and replaces them where both would run                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `needs NS.A…`                                                                 | actions planned before this one: their tasks on the ancestry line of this one's group, or, for an action `on repo` with `attach`, on that of a unit it is attached to                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `needs-tool NS.T… [when=COND]`                                                | tools put on the task's PATH beside its own, and named by `{tool.NAME}`, where the condition holds for the task (always without one); one whose condition does not hold is neither resolved nor fetched                                                                                                                                                                                                                                                                                                                                                                                    |
| `attach "UNIT"… [deps=#false]`                                                | (on `repo`) the units the action speaks for                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `inputs "PATTERN"…`                                                           | paths that bring the action into scope; a requested path no area walks (a fixture corpus) is accepted when one of them reaches it. `{version-files}` stands for the files the map's `version-file` declarations name and the Cargo files a Cargo manifest's version reaches, and names nothing in a map that declares none; it is the one placeholder an input takes (`RELMAP-RUN009`)                                                                                                                                                                                                     |
| `references "KEY"…`                                                           | (on files) each member is read for these keys, in YAML and JSON alike: a value that names a file by a relative path (what precedes `#`, from the directory of the file holding the key) is a file the member reads, and so is what that file names in turn; a request for one of them selects the member                                                                                                                                                                                                                                                                                   |
| `outputs "PATTERN"…`                                                          | (generate) the committed files the action owns, from the root; `{var.NAME}` and `{unit.path}` (the unit or workspace the task runs for) expand in them; `./PATTERN` is read from each task's group directory                                                                                                                                                                                                                                                                                                                                                                               |
| `label NAME…`                                                                 | the action runs only when a label is asked for, or when it is named                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `platform linux                                                               | macos…`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | the platforms its tasks run on (default: every one). On a host of another, its tasks are not started and are the prominent skip `other-platform`; its tool is not resolved there. `--platform NAME` runs only the actions bound to `NAME` (usage profile, `verbs.md`) |
| `option NAME [value=#true\|fixed="VALUE"] about="TEXT"`                       | an option of the request the action takes: `relmap … --option NAME` for a switch, `--option NAME=VALUE` with `value=#true`; `relmap test --filter EXPR` gives the option `filter`; with `fixed="VALUE"` the action gives its own tasks that value instead, and takes no option of the request of that name (Options, below)                                                                                                                                                                                                                                                                |
| `scoped #true`                                                                | its tasks run only on a request that names its paths (Options, below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `args NAME "ARG"… when=COND` / `unless=COND`                                  | arguments expanded as `{NAME}` where the condition holds, as nothing where it does not                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `check`, `fix`, `run`                                                         | the forms (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `work { … }`                                                                  | (test) how a work test is placed for the action and named: `test-names`, `place`, work-only `var`, `env` and `args`; `reference/work_tests.md`                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `on units { kinds; tags; not-tags }`                                          | members are units of the kinds                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

Selection terms of different names all apply; the values of one term
are alternatives. A pattern without `/` names a file at any depth; one
with `/` is read from the repository root, where `*` matches within a
segment and `**` any number of segments.

An output pattern that starts with `./` is read from the directory of
each task's group instead (`outputs "./README.md"`, `outputs
"./{var.out}/**"`): a generator on directories or units then owns what
it writes beside each member and nothing elsewhere. Every other action
sees those files as generated, and a generator caught writing another's
outputs is an escape.

The conditions of `when` and `unless` are `config` (a configuration
file resolved), `fix` (the fix form is running), `narrowed` (the
request is narrower than the group), `work` (the task runs work tests,
`reference/work_tests.md`), `file PATH` (the file exists in
the group's root), `var NAME` (the action's variable yielded a value:
`args script "run" "typecheck" when="var script"` with `var script {
read json "package.json" "/scripts/typecheck" }`), `version OP N`
with `>=`, `>`, `<=`, `<` or `=` (the tool's probed version compared),
`claim FORM` (a claim of that form read a file for the task) and
`option NAME` (the request gives the action's option of that name),
`json|toml|yaml FILE POINTER [equals=VALUE]` (a value of FILE, from
the task's directory, or of the configuration as `{config}`, merged
with what it extends: present and neither false nor null, or equal to
`#true`, `#false`, a number or a string). Each may follow `not`, and
several are joined by `and`, all of which must hold: `when="version

> =14 and not json package.json /workspaces"`. A concern's `when`and`require … when=`take the same conditions; a requirement applies only
where its condition holds. A condition the action cannot decide —`config`or`{config}`without a`config`node,`fix`without a fix
form,`var`naming no variable of the action,`version`without a
probed tool,`claim`naming a form it does not declare,`option`naming an option it does not declare — is`RELMAP-RUN004`.

### Where a task runs

A task runs in its group's directory unless `cwd` says otherwise:
`repo` the repository root, `group` the group's directory, `unit` the
root of the unit holding the group's directory, `"DIR"` a directory
from the root. The group's directory is the root for `on files`
without `group`, `on repo` and `on commits`; each member for `on dirs`,
`on units` and `on workspaces` without `group`; the unit, workspace or
configuration directory a `group` names otherwise. Every path a form's
arguments carry — `{files}`, `{dirs}`, `{path}`, `{dir}`, `{config}`,
`{unit.root}`, `{workspace.root}` — is relative to the task's
directory; `{unit.path}` and `{workspace.path}` are from the root, and
`{repo}` and `{group.root}` absolute.

### Forms

```kdl
check "prettier" "--list-different" "{files}" {
    ok 0
    findings 1
    stream stderr
    outcome skip exit=2 reason="no-files-matched"
    outcome error match=#"^Failed to parse .* configuration"# stream=stdout
    parse core.paths rule="format" severity=error message="File is not formatted" fixable=#true
    capture key="target.name" value="executable" { where "reason" equals="compiler-artifact" }
}
```

A form is a command line: the program, then its arguments. A
placeholder in it is a lowercase name of letters, digits, `.` and `-`;
only a capture's KEY, which is what the needed action captured, may
also hold `_` and one prefix word and its colon before the name
(`{capture.build.cdylib:my_lib}`). Any other brace is doubled, and
`vet map` refuses an argument that breaks this.

| Child                                                                                   | Meaning                                                                                                                                                                      |
| --------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ok CODE…`                                                                              | exit codes that mean success; absent, 0                                                                                                                                      |
| `findings CODE…`                                                                        | exit codes that mean the tool reported findings. A code in neither list is a tool error                                                                                      |
| `stream stdout\|stderr\|both`                                                           | what parsers, captures and outcomes read unless they say otherwise; absent, stdout                                                                                           |
| `parse NS.P [stream=] [rule=] [severity=] [message=] [fixable=] [path=]`                | a parser reading the output, and what a finding carries where the output does not say; repeatable. `path=` is a template the finding's path is rewritten through             |
| `capture key="PATH" value="PATH" [prefix=] [stream=] { where … }`                       | named values read from JSON records, for the actions that need this one: `{capture.ACTION.KEY}`; `prefix` is written before each key read (`cdylib:` of `cdylib:NAME`)       |
| `outcome clean\|findings\|error\|skip [exit=N] [match=REGEX] [stream=] [reason="TEXT"]` | an exit that needs the output to classify; tried in order before the exit codes; at least one of `exit` and `match`. `outcome absent` is a deploy probe's "nothing deployed" |

Which forms an action has follows from its kind (`RELMAP-RUN009`):

| Kind                   | Forms                                                                                                |
| ---------------------- | ---------------------------------------------------------------------------------------------------- |
| `format`, `lint`       | `check`; optionally `fix`, the writing form                                                          |
| `typecheck`            | `check`                                                                                              |
| `test`, `build`, `run` | `run`                                                                                                |
| `install`              | `run`, which installs; optionally `check`, the probe that says whether it is needed                  |
| `generate`             | `run`, which writes `outputs`; optionally `check`, the generator's own compare mode                  |
| `deploy`               | `probe` and `apply`; optionally `plan` and `drift`; `destroy` is reserved, never run; on `repo` only |

A `deploy` action runs only from `relmap deploy`, once per deployment
and form; `relmap run` refuses it (`RELMAP-REQ035`). Its forms, what
its tasks receive and its probe's answer are in
`reference/deployments.md`.

A `fix` form needs a `check` form beside it. Only a `generate` action
declares `outputs`, only an action `on repo` is `attach`ed to units,
and an action `on repo` has no `member` (`RELMAP-RUN009` each).

A `run` action runs only when it is named: `relmap run NS.A -- ARGS`
appends the arguments after `--` to its `run` form, and a tool's name
stands for its one run action. What the tool prints is shown as it
prints it, its standard output on relmap's (on standard error under
`--json`, where standard output carries the records), and it reads
relmap's standard input where that is piped or redirected: `echo '{}' |
relmap run demo.jq -- .`. A terminal is never a non-interactive task's
input (it reads end of input instead); only an `interactive` action
gets the terminal. A
library gives each tool that is not a checker such an action, named
`TOOL-run`, since a tool and an action never share a name.

### Placeholders

| Place                                              | Expands                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| a form's arguments                                 | `{members}`; `{files}` (on files), `{dirs}` (on dirs); `{request}`, the request's paths under the task's group, one argument each, from the task's directory (none for a whole-repository request); each `args` group by its name; and everything a value expands                                                                                                                                                                                                                                               |
| `member`                                           | `{path}` `{dir}` `{schema}` (on files), `{dir}` (on dirs), `{unit.id}` `{unit.root}` `{unit.path}` (on units), `{workspace.root}` `{workspace.path}` (on workspaces), `{commit.sha}` `{commit.message-file}` (on commits); and everything a value expands                                                                                                                                                                                                                                                       |
| a value: `env`, `exclusive`, `require`, `args`     | `{scratch}` `{repo}` `{relmap}` `{group.root}` `{group.id}` `{base}` `{slots}`; `{option.NAME}` for an option the action takes with a value (under a condition that it is given: `when="option NAME"`) or fixes; `{config}` where the action has a `config` or `config-key` node; `{claim.FORM}` where it declares a claim of that form (each file the claim read, one argument each); `{var.NAME}`; `{tool.NAME}`; `{fact.NAME}`; `{capture.ACTION.KEY}`; on units and workspaces also the member's own values |
| `parse … path=`                                    | `{path}` `{name}` `{dir}` `{group.root}` `{group.id}`                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| a deploy action's forms, `env`, `exclusive`, `cwd` | beside a value's: `{deploy.id}` `{deploy.env}` `{deploy.deployment}` `{deploy.line}` `{deploy.channel}` `{deploy.version}` `{deploy.build}` `{deploy.built}` `{deploy.build-commit}` `{deploy.tag}` `{deploy.image}` `{deploy.previous-version}` `{deploy.setting.NAME}` `{deploy.file.NAME}` `{deploy.input}` `{deploy.vars}` `{deploy.plan}` (`reference/deployments.md`)                                                                                                                                     |

`{slots}` is the number of the run's process slots the task holds: its
`slots`, within `--max-tools`, the weight it runs under. A tool that
spreads its work over processes of its own (a test runner's workers) is
handed it so that its parallelism and the run's budget agree; an action
that names it and declares no `slots` takes every slot the run allows,
so `--max-tools 1` runs it in one process and the default as many as
the processors the run may use.

`{relmap}` is the absolute path of the relmap executable running the
task. relmap removes its own variables (`RELMAP_*`) from every task, so
a tool that calls relmap back (a build script that embeds what relmap
exports) is handed the same executable through a declared variable:
`env RELMAP_BIN "{relmap}"` in the map (for every task) or in the
action. It also expands in the repository's `env` and in an adapter's
command.

`{schema}` is the absolute path of the KDL schema the member's class
names (`schema` on a class, `reference/map_tree.md`), a `$relmap/`
one read from relmap's own documents written out for the run, and
empty for a file whose class names none: `core.kdl-format` hands
kdlith `--schema={schema}` before each file.

`{unit.id}` is the identity the unit's kind reads, its crate or
package name; a directory that is units of several kinds (a crate that
is also a node package) has one for each, and an action is given the
one of the kinds it selects (or groups by, for `{group.id}`).
`{tool.NAME}` is the path of an executable: NAME is the action's tool
or a tool it needs, by its name in its namespace, or a `bin` of one of
their recipes. `{fact.NAME}` is a group of the tool's version probe.
`{capture.ACTION.KEY}` names an action this one `needs`, by its name
in its namespace. A placeholder that names nothing its place expands
is `RELMAP-RUN003`; an `args` group may not take a name relmap expands
itself.

A member's path is relative to the task's working directory; one that
would start with `-` is handed over as `./NAME`, so that no tool reads
a file named `--version.txt` as an option. Parsers read `./` paths back
as the same file.

### Options

```kdl
action test kind=test tool=go.go {
    option filter value=#true about="The tests to run: go test -run's regular expression"
    option race about="Builds the tests with the race detector"
    option goos value=#true about="The GOOS to build for"
    args filter "-run" "{option.filter}" when="option filter and not work"
    args race "-race" when="option race"
    env GOOS "{option.goos}" when="option goos"
    require "{option.goos}" equals="{fact.goos}" when="option goos" why="the host cannot run tests built for {option.goos}"
    run "go" "test" "-json" "{race}" "{filter}" "{members}"
}
```

An option is a value of the request, `relmap check|fix|test|install|run|plan
--option NAME[=VALUE]`, that every action which declares it takes, in
its arguments (`args … when="option NAME"`, `{option.NAME}`), its
environment (`env … when=`) or its requirements; an action that does
not declare it runs as it would without it. An option is a switch
unless it is declared `value=#true`; `about` says what it does, and
`relmap list actions` lists each action's options. `relmap test
--filter EXPR` is the option `filter`, which a test action declares
with a value and maps to its tool's own filter; an action declares an
option once, and `filter` with a value (`RELMAP-RUN026`). The request
is refused where no action in effect takes an option it gives, or none
of those it plans (`RELMAP-REQ036`), and where it gives a switch a
value or an option that carries one none (`RELMAP-REQ037`). A tool's
`env-drop` or `task-env-drop` still keeps the caller's own variable
from its tasks: only what the action declares, on the option the
request names, reaches them. A `configure` of a tool writes no
conditional `env` (`RELMAP-RUN008`): a tool's environment holds for
each of its tasks.

An action can also fix an option for its own tasks, `option NAME
fixed="VALUE"`: they are given that value on every run, as if each
request gave it, and no request is needed to have it. Such an option
carries a value (`{option.NAME}`, `when="option NAME"` holds), its
tool is had as that value asks (a recipe step that names
`{option.NAME}` runs for that action's tasks alone, in an entry of its
own), and it is no option of the request: a request's `--option NAME`
neither changes it nor counts the action as one that takes it, and
reaches only the actions that take it. A fixed value wins. A fixed
option carries its value, so `value=#true` beside `fixed` is refused
(`RELMAP-RUN026`).

```kdl
action wasi kind=build tool=rust.cargo {
    on repo
    option target fixed="wasm32-wasip1" about="The target the build is for"
    run "cargo" "build" "--target" "{option.target}" "-p" "app"
}
```

Any run that plans it, without `--option`, builds for that target, the
cargo recipe adding the target's standard library, while rust.check in
the same run type-checks for the host.

An option changes what an action proves, so it bounds what the action
stands in for. An action given an option that the action subsuming it
is not given alike is not subsumed (rust.check for another target stays
beside rust.clippy, which lints for the host). A gating task blocks,
and orders before it, only a task that was given every option it was,
with the same value: a check for another target withholds no lint or
test for the host, while go.build with `goos=darwin` still gates
go.vet given the same.

`scoped #true` keeps an action off a request that names no path (a
whole repository): a mutation run re-runs a package's tests once per
mutant. Named there (`--only`), the request is refused
(`RELMAP-REQ038`); otherwise, opted in by its label (`--with heavy`, as
`relmap publish` gates a release) or not, the action is skipped
`unscoped`.

## Gates and fix order

```kdl
gate typecheck level=info { blocks format lint test }
fix-order generate lint format
```

A gate orders the kinds of its own namespace's actions: a member with
a finding of the gating kind, at `level` or above (`error` unless
written), does not run the blocked kinds. `speculative=#true` on the gate starts
the blocked kinds at once and discards their results for a member
whose gate fails. `fix-order` is the order the namespace's fixers
write in. One gate per kind and one `fix-order` per namespace
(`RELMAP-RUN015`).

### Accepting a finding

`except` is a selection: a path it names is never handed to the tool,
so nothing about the file is looked at again. To accept what an action
reports for one file, as it is, write `accept` on the action or on a
`configure` of it:

```kdl
configure core.large-files {
    accept file="vendor/pkg-linux-x64-0.2.1.tgz" \
            sha256="1bc3c8cc…" reason="vendored release tarball"
}
```

The file stays selected and checked. Where a task of the action
reports findings for it:

- and the SHA-256 of its bytes is the one written, they are left out of
  the task's verdict (a findings exit that only they made fails
  nothing), and the acceptance is said on every run with its reason,
  `RELMAP-EXE027` (`finding-accepted`, at the level `info`);
- and its bytes differ, the findings stand, and `RELMAP-EXE028`
  (`finding-accept-stale`) says the acceptance is stale, with the digest
  it accepts and the file's: an edit, a swap or a corruption is never
  taken for the file that was accepted.

A task that checked the file and found nothing there says the
acceptance accepts nothing, `RELMAP-EXE029` (`finding-accept-unused`,
a warning), so stale entries do not pile up. An acceptance names one
file: another file at another path is checked as any. Every field is
required, and the file must be one the repository holds: otherwise
`RELMAP-RUN027` (`finding-accept-shape`) in `vet map`. The acceptance
applies to any action whose findings name paths; a tool does not take
one (`RELMAP-RUN008`).

## configure

`configure TARGET { … }` overrides declarations without restating
them. The target is `NS.NAME`, an action or a tool, or `NS`, every
action of that library (`RELMAP-RUN007` when it names nothing).

- On an action: `except`, `accept`, `env` and `needs` add to the action's; any
  other field written (`group`, `member`, `batch`, `slots`, `narrow`,
  `config`, `var`, `timeout`, `exclusive`, `attach`, `inputs`,
  `outputs`, `label`, `args`, `require`, `network`, `cwd`, `config-key`)
  replaces the
  action's, a form (`check`, `fix`, `run`) as a whole. `on`, `kind`,
  `tool`, `default`, `subsumes` and `interactive` cannot be
  configured: narrow with `except`, or declare another action.
- On a library: `except`, `env`, `needs` and `timeout` only.
- On a tool: `env`, `prune` and `needs` add; `version`, `env-drop`,
  `task-env-drop`, `pin`, `require`, `cache`, `provide`, `versions`
  and `default-version` replace.

A field the target does not have is `RELMAP-RUN008`.

Configures apply lowest layer first, so the highest layer's word
stands: `core`, `ecosystem`, `structure`, then the map (`repo`), then
`map.local/` (`local`); within one layer a library-wide configure
before one of a single declaration. A configure in a library document
says its layer (`configure rust.rustfmt layer=structure { … }`); one in
a map or local document never does, because its place decides
(`RELMAP-RUN010`).

## Credentials

A tool's `secret-name NAME…` and `login PATH { hint … }`, an action's
`secret NAME`, a map's `secret NAME { from …; dotenv … }` bindings,
`secret-source` declarations and `withhold` patterns are the
credential vocabulary: `reference/credentials.md` is their reference.

## Tool choice

An action takes part in tool choice when it declares a concern; one
without (the hygiene checks, the security scanners) never competes.
Where two actions in effect that serve one concern claim the same
file, one of them serves it.

```kdl
action oxlint-lint kind=lint tool=node.oxlint {
    concern lint
    concern typecheck {
        when "json {config} /options/typeCheck equals=#true"
        rule #"^typescript\(TS\d+\)$"#
    }
}
action tsc kind=typecheck tool=node.pnpm {
    on units { kinds node-package }
    concern typecheck
    covers es-source
}
```

| Child                                    | Meaning                                                                                                                                                                                                                                                                        |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `concern NAME { when COND; rule REGEX }` | the action serves the concern (`format`, `lint`, `typecheck`, `imports`, `classes`, or any name) where the condition holds for the task (absent: always); findings whose rule matches a `rule` belong to the concern. An action may serve several, each with its own condition |
| `covers CLASS…`                          | (on units, workspaces or the repository) the classes of the files in its members it serves its concerns for; an action on files serves the files it selects. A concern on such an action without `covers`, or `covers` on an action on files, is `RELMAP-RUN045`               |
| `config-key "FILE" "POINTER"`            | a configuration form beside `config`: FILE is the action's configuration where it holds the key (`config-key "package.json" "/prettier"`); looked for in each directory after the names                                                                                        |

### Claims

An action selects files by class, then narrows them by claims read
from the tool's own configuration (the action's `config`, merged with
what it extends), so that a file the tool would not touch is no
member:

```kdl
action prettier-format kind=format tool=core.prettier {
    concern format
    claim ignore-file ".prettierignore" { at repo config }
    claim ignore-file ".gitignore" { at repo config }
    args ignore-path "--ignore-path={claim.ignore-file}" when="claim ignore-file"
}
action biome-format kind=format tool=node.biome {
    concern format
    claim extends "/extends"
    claim includes "/files/includes" { order last-match; dirs #true }
    claim switch "/formatter/enabled" { equals #false; then none }
    claim includes "/formatter/includes" { order last-match; outermost #true }
    claim switch "/graphql/formatter/enabled" { equals #false; then drop; classes graphql-source }
}
```

| Claim                                                                                                                             | Reads                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `claim ignore-file NAME { at repo\|config\|group… }`                                                                              | the ignore file NAME in each directory named (absent: `config`), in gitignore syntax relative to its own directory; a file any of them ignores, by itself or by a directory above it, is left out. `{claim.ignore-file}` is each file read for the task, relative to its working directory, one argument each; `when="claim ignore-file"` holds where it read one                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `claim includes POINTER { order last-match\|any; base config\|repo; file FILE; dirs #true; outermost #true; spare-config #true }` | a list of patterns at the pointer (from `/`; `*` every element; `~1` a slash), in the configuration or in FILE; patterns are read from the base (absent: `config`), `*` within a segment, `**` across segments. `last-match` (the default): a `!` entry excludes and the last entry that matches decides, no match leaving the file out; `any`: an entry must match and no `!` entry may. `dirs`: a `!` entry that matches a directory above the file leaves it out whatever follows. `outermost`: the outermost configuration's own list, from its directory, must admit the file too. `spare-config`: the outermost configuration file itself is never left out by the list (Biome reads its root configuration whatever its lists say). No list at the pointer leaves everything |
| `claim excludes POINTER { base …; file FILE }`                                                                                    | a list in gitignore syntax (`ignorePatterns`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `claim switch POINTER { equals V \| matches REGEX \| lacks REGEX; then none\|drop\|keep; classes …; glob "PATTERN"… }`            | where some value at the pointer equals V (a KDL value: `#false`, `"x"`, `2`), some string there matches, or none does (absent: the pointer holds a value), `none` claims nothing, or nothing of the classes and patterns named; `drop` none of them; `keep` only them                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `claim extends POINTER`                                                                                                           | the configuration extends the ones the pointer names: paths from its directory, or `"//"`, the nearest configuration above its own. The claims and `{config}` conditions read them merged: objects member by member, lists joined (what is extended first), anything else replaced                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `claim probe { run "PROGRAM" "ARG"…; parse NS.P… }`                                                                               | the tool lists what it would touch. Only `relmap vet map --probe` runs it, over everything the action selects before its claims: each finding names a file; a command with `{path}` runs once per file, and a file it reads any record for is one the tool would touch. Where that differs from what the claims keep it is `RELMAP-RUN044`                                                                                                                                                                                                                                                                                                                                                                                                                                          |

A configuration relmap cannot read (a `.ts` or `.js` module, or one
that does not parse) makes the action claim every file it selects
there, and `vet` says so with the `choose` that would settle it
(`RELMAP-RUN041`, info). A claim that writes what its form does not
read, or lacks what it does, is `RELMAP-RUN043`. `relmap plan
--explain` records, for each file of the request, which claim left
it out and which file that claim read.

### Choosing

For each file two actions serving one concern claim:

1. **The map's choice.** `choose CONCERN NS.A… { classes CLASS… }` or
   `choose CONCERN none { classes … }`, in a map or a `map.local/`
   document: the actions named serve the concern for files of those
   classes (every class without `classes`), all of them where several
   are named (a deliberate overlap), none for `none`. A choice applies
   even where one action alone claims a file. `map.local/` outweighs
   the map, a choice naming classes one naming none, a later one an
   earlier one. A choice that names an action not in effect, one that
   does not serve the concern, or a concern nothing serves is
   `RELMAP-RUN040`.
2. **Preferences.** `prefer CONCERN NS.A… { classes …; signal … }`,
   in a library or the map: the actions named are supported by the
   signals for files of those classes (every class without `classes`).
   `signal config` (its configuration resolves for the file) outweighs
   `signal dependency "NAME"` (a dependency source at or above the
   file names the package), which outweighs `signal script "REGEX"` (a
   script source holds a matching command), then `signal json|toml|yaml
"FILE" "POINTER" { equals V }` (FILE at or above the file;
   `{config}` the configuration), then `signal file "PATH"`. The
   action with the strongest signal that holds wins; candidates tied
   on it are ordered by the first preference that names them all.
   Where dependency and script signals look is declared too:
   `signal-source dependency|script json|toml|yaml "FILE" "POINTER"…`
   (dependencies: an object's keys, or the names a list of
   requirements starts with; scripts: the string values).
3. Otherwise it is `RELMAP-RUN005`, "two tools claim FILE for
   CONCERN; signals: …; add `choose CONCERN NS.A { classes CLASS }`".

The loser loses the file for that concern. Where it serves no other
concern there, the file leaves its members, and a task left with none
is a `superseded` skip whose evidence names the winner and what showed
for it (`superseded: node.biome-format formats this (biome.json,
dependency @biomejs/biome)`); a unit leaves a unit action when every
file it covers did. Where the loser keeps the file for another
concern, its findings whose rule matches the lost concern's `rule` are
withheld (oxlint's compiler diagnostics where tsc type-checks the
file). A class an action of a concern selects of which no action
claims a single file is noted once by `vet` (`RELMAP-RUN042`, info).
Ignore files take part only through the claims that read them; relmap
never writes one from a choice. `subsumes` still replaces a whole
action where both would run, before tool choice.

## The built-in run libraries

relmap embeds a run library per ecosystem: `core/tools.kdl` (file
hygiene, prettier, taplo, rumdl, yamllint, shellcheck, hadolint,
actionlint, dprint, shfmt), `rust/tools.kdl`, `go/tools.kdl`, `node/tools.kdl` and
`python/tools.kdl`, the libraries of further ecosystems and tools
(`zig`, `wasm`, `gleam`, `config`, `docs`, `git`, `cloudflare`, `kdl` and the others
`reference/run_libraries.md` lists), the infrastructure libraries
`terraform`, `cloud`, `kubernetes`, `containers`, `services`,
`security` and `sql`, which also declare every tool they know with a
`kind=run` action (`NS.TOOL-run`) that passes the arguments after `--`
through, and the shared parsers of `core/parsers.kdl`.
`reference/run_libraries.md` lists every action they declare: its
kind, what it selects, whether it is in effect by default, its labels.
