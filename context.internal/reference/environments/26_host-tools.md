# E4 and E5. Tools relmap finds but never installs

## E4. A hint for a tool only the machine can provide — ruled

### Today (verified)

Some dependencies are the machine's: a C compiler, `git`, `docker`.
relmap can say `provide host` and stop; a missing one is then
`RELMAP-TOOL001` (`tool-missing`) with the cause `host: cc is not on
PATH`, a prominent skip in a run, and no remedy anywhere.

Rig declares such dependencies in its `.config/deps.toml`, each
with a `check` and an `install` command per system (`cc`:
`apt-get install -y build-essential` on Linux; `zig`: a tarball on
Linux, `brew install zig` on macOS; also cargo, ripgrep, fd, ast-grep,
…), and its installer runs them.

A `hint` child exists already, on a tool's `login` node: the command
that logs in, said when a secret is missing
(`pkg/kdl/schemas/map/secrets.kdl`). E4 is the same idea for a missing
tool.

### Design

A tool may carry hints: commands a person or a provisioner runs to
make the host provide it. relmap shows them and never runs them.

```kdl
tool cc {
    about "A C compiler"
    version "cc" "--version" match=#"(?<version>\d+\.\d+(\.\d+)?)"#
    provide host
    hint "apt-get install -y build-essential" when="distro ubuntu"
    hint "xcode-select --install" when="os macos"
}
```

- `hint "COMMAND" [when=COND]` is a new child of `tool`, repeatable.
  `when` takes the conditions a `provide` node's `when` takes (`os`,
  `arch`, `libc`, `distro`, and their `not`), so `apt-get` and `dnf`
  can be told apart, which a `linux=` property could not do.
- A hint is in effect where its `when` holds, or it has none. Several
  may be: they are alternatives, in the order written.
- The command is text. It takes the placeholders `{version}` (the pin)
  and `{exe}` and nothing else; relmap does not parse or run it.

Where the hints of a tool appear, and only when the tool did not
resolve from the host:

- `tools doctor`: one `hint: NS.TOOL: COMMAND` line on stderr per hint
  in effect, after the tool's line;
- a run's `tool-missing`, `tool-pin-mismatch` or `tool-unusable` skip:
  the same lines in the skip's evidence;
- the E6 tool record: `"hints": ["…"]`, always present, empty when
  none applies.

A tool that resolved from a recipe while a host provider was refused
shows its hints in `tools doctor` too (that is E5, below), since they
say how to stop using the store's copy.

### What moves out of the installer

With a map for Rig, each `deps.toml` entry becomes a tool declaration:
those a recipe can install without root (zig from its tarball,
ripgrep, fd, ast-grep) as ordinary tools with `provide host` and
`provide recipe`, and those only the system can install (`cc`) as host
tools with hints. The installer's `ensure` for repositories is then retired;
running system package managers moves to devenv.

### devenv

Reads `hints` from `tools doctor --json` and acts per target: it may
run `xcode-select --install` on macOS, installs system packages on a
VM, and in a cloud container, where it must not fail the setup,
reports them in its generated agent instructions.

### Verification

- a host-only tool absent: `tools doctor`, the skip and the record
  carry the hint whose `when` holds, and not the other;
- present: provenance `host:`, `hints` empty;
- a `when` naming an unknown condition fails `vet map` as a provider's
  does.

## E5. Reusing a toolchain the machine already has — step 1 ruled, step 2 deferred

### Today (verified)

`rust.cargo` declares `provide host "cargo" "rustfmt" "cargo-clippy"`:
the host toolchain is taken only when `cargo` is at the pin and the
other two answer `--version`. A rustup that has the pinned toolchain
without the `rustfmt` component is refused, and the recipe installs a
second copy of the toolchain into the store entry (`RUSTUP_HOME` is
`{prefix}/rustup`).

Measured in this session: the store's `rust.cargo` 1.94.1 entry is
627 MB, and the host's rustup already holds the 1.94.1 toolchain at
570 MB. One missing component costs a second toolchain.

The remedy is already printed, by accident and in one place: rustup's
own error is quoted in the note of `tools doctor`,

    note: rust.cargo: not host: rustfmt does not run: exit 1: error: 'rustfmt' is not installed for the toolchain '1.94.1-x86_64-unknown-linux-gnu'.; To install, run `rustup component add --toolchain 1.94.1-x86_64-unknown-linux-gnu rustfmt`

It is on stderr only, absent from `--json`, and it depends on rustup's
wording.

### Step 1: say what would make the host acceptable

Uses E4's node, in the rust library:

```kdl
tool cargo {
    provide host "cargo" "rustfmt" "cargo-clippy"
    hint "rustup toolchain install {version} --profile minimal --component rustfmt --component clippy"
}
```

and puts a tool's notes into its record (`"notes"`, `28_contract.md`),
so a consumer sees `not host: …` without reading stderr. devenv runs
the hint on long-lived targets, after which `rust.cargo` resolves
`host:` and the store entry is collected by `store gc`.

No new mechanism: this ships with E4.

### Step 2: install into the host's toolchain manager — deferred

A recipe variant that installs into the host's `RUSTUP_HOME`, so the
toolchain exists once even when relmap installs it.

Deferred, with the trigger: step 1 is in use and a long-lived machine
still holds duplicate toolchains. The reasons to wait:

- step 1 removes the duplicate wherever devenv may run a hint, which
  is every long-lived target;
- it needs the machine-level setting relmap does not have
  (`90_open-questions.md`, 4), and it gives up what the store
  guarantees: an entry that is complete or absent, verified by hash,
  removable by `store gc`. A toolchain in the host's rustup is none of
  those.

The same question exists for node (the store's `node.node` entry is
196 MB here) and go. Rust first; the others only if the measurement
on a real machine says so.

### Verification

Step 1: on a host toolchain missing a component, `tools doctor --json`
carries the hint and the `not host` note; after running the hint, the
tool resolves `host:` and nothing is installed.
