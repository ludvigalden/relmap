# The contract

What a tool built on relmap may rely on. Everything else in relmap is
internal and moves freely.

## Three promises

**Ruled.**

1. **The subprocess.** A tool runs the relmap binary; it does not
   link relmap's model crates. Those crates are relmap's internals:
   they carry generated readers, git-pinned dependencies and types
   that change with every refactor in `../relmap/60_debt.md`. Linking
   them would make each of those refactors a breaking change for
   every tool.
2. **The documents.** `graph.json`, `delivery.json` and the changelog
   exports, each naming its schema and major, additive within a major
   (`../relmap/22_documents.md`).
3. **The exit codes.** 0 done, 1 findings, 2 usage or declarations
   that do not read, 3 incomplete. Uniform across verbs once
   `../relmap/60_debt.md` item 7 is done.

A tool that needs something none of the three gives asks for a
document to carry it. It does not reach around.

## Is a subprocess efficient enough

Yes, if it is one. Today's build scripts start relmap two or three
times, and each start re-reads the map and the changelog. The
contract is one `relmap export` per build or run, writing every
document the tool asked for, from one loaded session
(`../relmap/60_debt.md`, item 1). After that the tool reads files.

A tool that asks relmap a question per component, in a loop, is using
the contract wrongly, and the library does not offer that shape.

## The library

**Ruled** in shape. Illustrative, not an interface:

```rust
// in a build script, or in a tool's main
let relmap = relmap_client::locate()?;           // RELMAP_BIN, then PATH
let out = relmap.export(&root, Targets::all(), &scratch)?;
let delivery = out.delivery()?;                  // schema checked here
for item in delivery.in_order() {
    // item.component, item.environment, item.version, item.build …
}
out.emit_cargo_rerun();                          // build scripts only
```

What it holds:

- **Locating relmap**: the variable relmap hands a hosted tool
  (`20_programs.md`), then the path; a clear error, and an explicit
  way for a build to proceed without relmap where a repository wants
  that.
- **Running it once**, with the tool's root and scratch directory,
  and turning a non-zero exit into an error that carries relmap's own
  message.
- **Typed readers** for each document, which check the schema name
  and major before reading anything else.
- **What the answer depends on**: the list of paths whose change
  invalidates what was exported, so a build script declares its
  triggers from relmap's knowledge instead of from a guess.
- **The presented version**, for the commonest use of all: embedding
  it in a binary.

What it does not hold: any knowledge of a platform, any decision, any
logic relmap already ran. It is a reader.

## Where it lives and how it is versioned

**Recommended.** In relmap's repository, as a crate that depends on
no other crate of relmap's workspace — a rule in relmap's map says so
(`../relmap/50_changes.md`, item 2). It is released on relmap's line:
the reader and the documents it reads move together, and a tool pins
one revision for both the binary and the library, as relmap pins one
kdlith revision for the crates and the tool.

The alternative, a repository of its own, makes "the client for
relmap 0.6" a question with two answers.

## Other languages

A tool need not be Rust. MBK's deploy scripts are TypeScript.

**Recommended**: relmap exports a JSON Schema for each document, and
a tool in another language generates its types from it. relmap ships
one library, in the language every current consumer uses, and a
schema for the rest. A second library is written when a second
language has two consumers.

## What it replaces first

Before any delivery tool: the build scripts of kdlith, ctxmod,
webprobe and uiforge. That is the first test of the layering — four
real consumers, no credentials, no accounts — and the acceptance test
is deletion: each script shrinks to a few lines that call the
library.

## Verification

The library's cases read the documents relmap's own suite blesses
(`../relmap/80_verification.md`), so a document cannot change without
the library's cases seeing it. Controls: a document of another major
is refused before it is read; a relmap that exits non-zero surfaces
relmap's message; a missing relmap is the stated error and not a
panic.
