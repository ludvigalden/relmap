# Tools built on relmap

How a program that uses the client library is declared, provisioned
and run. Nothing here is new machinery: it is what a map can already
say about any tool.

## Two kinds, one arrangement

- A **repository program** lives in the repository it serves. Its
  logic is that repository's: a contract generator, a readiness
  check, a release tool.
- A **shared tool** lives in a repository of its own because several
  repositories need the same logic. It is released, and consumers pin
  it.

Both stand on relmap the same way: they run it and read its
documents. Neither is relmap code, and relmap's embedded libraries
never name either.

## Declared like any tool

```kdl
// illustrative: a repository's own release tool, built from its tree
tool release {
    about "This repository's delivery tool"
    provide recipe {
        requires rust.cargo
        inputs "tools/release/**" "Cargo.lock"
        run "cargo" "install" "--locked" \
            "--path" "{repo}/tools/release" \
            "--root" "{prefix}"
        bin release "bin/release"
    }
}
action deliver-staging kind=run tool=repo.release {
    label remote
    network #true
    secret PLATFORM_TOKEN
    env RELMAP_BIN "{relmap}"
    run "release" "deliver" "--environment" "staging"
}
```

Every line of that is existing vocabulary:

- **Provisioning.** A recipe builds the tool from the repository's
  own files, keyed by their content, or fetches a pinned release of a
  shared one.
- **Finding relmap.** relmap removes its own variables from every
  task, so a tool that calls relmap back is handed the running
  executable through a declared variable: `env RELMAP_BIN
"{relmap}"`. kdlith's and ctxmod's maps already do this. The client
  library reads that variable first, so a hosted tool always talks to
  the relmap that started it.
- **Credentials.** The action names its secrets; relmap resolves
  them from the repository's bindings, withholds them from every
  other task, redacts them from everything it shows, and revokes what
  a source minted when the run ends.
- **Running it.** `relmap run repo.deliver-staging`. A `kind=run`
  action runs only when named.
- **Reading its output.** A declared parser turns what the tool
  prints into findings, as for any tool. A tool that wants its
  findings in relmap's report prints a format a parser reads.

## What hosting gives a tool, and what it does not

A tool run this way gets provisioning, credentials, redaction, a
record of the run, and the same relmap. It gets no special standing:
relmap does not know the tool delivers, does not order its work, and
does not interpret its exit beyond the classes the action declares.

A tool run outside relmap — in a pipeline step, by hand — works the
same as long as it can find relmap and its credentials are in its
environment. Hosting is a convenience, never a requirement.

## What a tool on relmap must not do

- **Re-derive what a document states.** Order, versions and builds
  are relmap's. A tool that sorts the graph again will one day
  disagree with relmap, and nothing will say which is right.
- **Write the map or the changelog.** Declared and Decided state
  change by reviewed commits. A tool proposes a change as a file a
  person commits; it does not commit.
- **Assume it is the only one.** Several tools may read the same
  documents in one run.

## Mutating tools

A tool that changes an account is the case
`../relmap/50_changes.md` item 9 exists for: its action is marked as
mutating, so relmap never reuses it, never starts it speculatively,
and waits for it on interrupt instead of killing it.
