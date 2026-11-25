# Alternatives considered

Each was weighed against the goals of `00_overview.md`; the reason it
lost is the one that decided.

## Who declares

**A library built into relmap per consumer (#54, generalised).** Every
consumer's pins copied into relmap's embedded library. Lost on the
first fault of the overview: the pins live twice, a consumer's release
needs a relmap release, and relmap's library knows the programs built
on it, which the layering forbids (`60_fit.md`). Kept only as the
interim.

**The map states what the consumer needs.** Each repository declares
the browsers and hands them over by `env`. Lost on the third fault:
only tasks relmap starts see them, every repository restates the same
pins, and none of them is the program that knows which builds it
verified. The map keeps the power to narrow (A8), which is the part of
this that is right.

**A map imports the consumer's declaration from its repository**
(kdlith's `origin git` sources, which relmap would learn to fetch into
a store). Lost because the declaration's revision is pinned apart from
the program the map runs (a map can import webprobe's declaration at
one revision and run another webprobe), every consuming repository
edits its `sources.kdl`, and nothing outside a map is served. Teaching
relmap to fetch origin sources may be worth doing for shared map
libraries; it is not this.

**relmap reads the consumer's own manifest format** (webprobe's JSON).
Lost: relmap would learn one format per consumer, the thing the
run-declaration grammar exists to avoid ("relmap's own code holds no
tool name, flag or output format").

## Version resolution

**Newest listed always, as range pins resolve today.** Lost on sharing:
two requests a month apart install two versions. Preferring what is
installed keeps one, and `--refresh` is the explicit way forward.

**Solving one version per tool across all consumers on a host**, as a
package manager solves a dependency graph. Lost: there is nothing to
solve. Paths, not names on `PATH`, are served, so disjoint ranges
coexist, and a global solution would make one repository's request
move another's build.

**A committed lock of served choices.** Lost on the standing decision
that the map holds the pins and the lock is the host's. Cross-host
reproducibility comes from pinning the consumer, and, for an open
range, from narrowing it (A8).

## Integrity

**Trust on first use, as a map's tool may.** Lost outright: the
requirement is that nothing unchecked is served, and the first use is
exactly the fetch that would be trusted blindly.

**A host copy (a `chrome` on `PATH`) when its version is in range.**
Lost: the consumer pins the download's digest; a host binary has no
download to check, and its version string is no identity (a channel
build and a Chrome for Testing build print versions alike).

**Hashing the whole entry on every serve.** Not lost, but not the
default here: 405 MB for Chrome for Testing on every launch, against a
threat the served-file check and `store verify` already cover
(`40_integrity.md`). The owner's question 5.

## The interface

**An environment or file protocol**: relmap writes the served paths to
`map.local/served.json`, or exports `WEBPROBE_*`-style variables
through its shims. Lost: a file is read later, unchecked, by whoever
reads it, and goes stale when the store changes; a variable reaches
only what relmap starts. A command checks at the moment of use, from
any entry point.

**A new verb, `relmap assets path NAME@RANGE`** (or `relmap serve`).
Lost narrowly: it would be a second noun for a store entry and a
second record shape, where `tools path` already prints absolute paths
of resolved tools with stable records. The spelling is still the
owner's (question 1).

**A library linked into the consumer instead of a subprocess.** Lost on
the proposal's settled shape: other tools use relmap by subprocess and
JSON documents (`../proposal/client/`), so a consumer needs no Rust and
no relmap version at build time.

## Delivery

**relmap fetches and checks, and hands the artifact to the consumer's
own installer** (`webprobe browsers install --artifact`). Lost: two
copies (the download in relmap's cache, the install in webprobe's
root), the consumer still keeps its root, its locks and its pruning,
and relmap cannot vouch for what the consumer unpacked.

**The consumer keeps its own root (today, with webprobe#12's trust
fix).** For webprobe alone this works: its root is per user already.
Lost as the general answer because every such program then repeats
the store, the digests, the proxy trust, the pruning and the offline
story, none of them recorded per repository, and a provisioner
(devenv, a CI image) prepares each one its own way. It stays the
fallback where relmap is absent.
