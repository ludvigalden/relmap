# Resolving a request

## Today (verified)

A tool's pin is one version, a moving name or a range. A range resolves
against the versions the tool lists to the newest it allows, once; the
local lock records the pin, the result (`listed`) and the upstream's
spelling (`raw`), and later runs reuse that until
`relmap tools install --refresh`. Nothing looks at what the store
already holds, so two repositories with the same range can install two
versions, and the entry key includes the tool's name, so two
declarations of one download install it twice (`10_verified.md`,
rows 4 and 5).

## The range

A served request is `NS.TOOL[@RANGE]`. The range syntax is the one pins
take today (`versions.rs`, `pin_kind`): one version (`1.0.4`, and a
prefix of versions, `1.24`), `^1.2`, `~1.2`, comparisons joined by a
space (`>=1.0.4 <2`), alternatives joined by `||`, and `1.x`, `1.*` or
`*`. Pre-releases are left out unless the range names one. A moving
name (`latest`, `stable`, a dist-tag) is refused in a request: `latest`
is what an absent range already means, and a channel names no set of
versions the store can be searched for.

The **effective range** of a request is the intersection of:

1. the tool's `accept` in the carried library (absent: `*`);
2. the request's `@RANGE` (absent: `*`);
3. inside a root whose map narrows the tool (A8), the map's
   pin.

An empty intersection is refused before anything is listed or fetched:
`RELMAP-TOOL017`, its cause naming each range and where it came from
(`no version is in both accept "^1.0" (carried library
webprobe-browsers) and the request 0.3.3`). The intersection is judged
over versions read as a continuum: `>1.0.0 <1.0.1` is not empty, and
then refused at step 3 as nothing listed. The effective range the
record shows is the two ranges written as one (`^1.0 1.0.4`; `*` and
repeats left out, alternatives distributed).

## The rule

For each request, in order, the first step that yields a version
serves it:

1. **Locked.** Inside a root, the local lock records the tool for this
   platform, at a version in the effective range, and the carried
   library still accepts that version with the digests the lock
   recorded, and the store holds the entry complete. That version.
2. **Installed.** The store holds a complete entry of this tool's
   downloads (A5) at a version in the effective range. The newest such
   version.
3. **Listed.** The newest version the tool lists (its recipes, under
   `versions recipes`; else its `versions` listing) that is in the
   effective range, for which a recipe holds on this platform, and
   whose downloads have a digest that is not trusted on first use
   (`40_integrity.md`). That version, installed now.

Nothing in range at step 3 is `RELMAP-TOOL017`; a version in range with
no recipe for the platform is passed over, and with none left is
`RELMAP-TOOL001` (`tool-missing`), naming the platform.

`--refresh` skips steps 1 and 2: the tool is listed anew and the newest
version in range is installed and, inside a root, recorded. That is how
a host moves to a newer release in an open range; nothing moves it
otherwise.

Inside a root the choice is written to the local lock as any tool's is,
with three fields more (`accept`, `chosen`, and the carried library's
digest as `library`); `chosen` keeps the step that first chose the
version, so a later serve from the lock does not rewrite it:

```kdl
tool "webprobe-browsers.lightpanda" platform="linux-x64-gnu" version="1.0.4" pin="*" \
        accept="*" library="sha256:5e0c…" chosen=installed provenance="store:2f9a…" size=77649224 {
    fetch "https://github.com/lightpanda-io/browser/releases/download/1.0.4/lightpanda-x86_64-linux" \
            digest="sha256:7d22651129901203abdb95c64f49069c49e88f5211f4d8c4c6828c123c4adab4" \
            origin=pinned bytes=77649224
}
```

Outside every root there is no lock, and nothing is written: steps 2
and 3 decide. The choice is still stable on that host, because step 2
keeps choosing the installed version until something newer in range is
installed.

### Why prefer what is installed

The user asked for it, and it is what makes one copy per version hold
in practice. With the rule today, two repositories asking `^1.0` a
month apart install two versions; with step 2 the second takes the
first's. A program that needs the newest asks with `--refresh` (or
narrows its range); a program that needs one build pins it.

Step 1 before step 2 makes a repository reproducible against the store:
another repository installing a newer version in range does not move
this one.

### Reproducible where

- **Inside a repository, on one host:** the local lock, as for every
  tool. `--frozen` refuses a resolution that differs from it
  (`RELMAP-TOOL005`) before anything is fetched.
- **Across hosts:** the map pins the consumer
  (`configure webprobe.webprobe { pin "0.3.0" }`); that release's carried library
  fixes what it accepts. For a closed set of one version per tool, as
  webprobe's, that is exact on every host. For an open range it is
  not, and the repository narrows the range when it must be (A8).
- **Not across hosts by a committed lock.** The local lock stays
  uncommitted, as the standing decisions have it: the map holds the
  pins, a host holds what it resolved.

### Offline

`--offline` takes steps 1 and 2 as they are. Step 3 is taken only among
the versions the tool lists without the network (`versions recipes`, or
a version the lock records), and only when every download is in the
download cache under a digest already known; else `RELMAP-TOOL004`. A
version the store does not hold is never served in its place, and a
host copy never is.

## Two programs, overlapping or disjoint ranges

There is nothing to solve. A request yields a path, not a name on
`PATH`, so two versions of one tool coexist in the store as two
entries, each served to whoever asks for it:

| webprobe accepts | an agent profile accepts | The store holds                                                                          |
| ---------------- | ------------------------ | ---------------------------------------------------------------------------------------- |
| `1.0.4`          | `0.3.3`                  | two entries, one each                                                                    |
| `^1.0`           | `>=1.0.2 <2`             | one entry: whichever was installed first is in both ranges, and step 2 serves it to both |
| `1.0.4`          | `^1.0`                   | one entry when 1.0.4 came first; two when the agent installed 1.0.6 first                |

A conflict is possible only inside one request, where the carried
library, the request and the map intersect to nothing: refused, as
above.

## A5. Entries keyed by what they hold

"One copy per version" needs entries shared across declarations: the
lightpanda 1.0.4 webprobe serves and the lightpanda 1.0.4 an agent
profile serves are one file. Today they would be two entries, because
the key includes `NS.TOOL` and the recipe's text.

A served tool's recipe is downloads and unpacking only (A1), and every
download has a digest known before it is fetched. So its entry is
keyed by what it will hold:

    BLAKE3( schema, "served", platform, version,
            for each step in order: ("fetch", digest) | ("unpack", kind, as, strip, strip-prefix) )

with no tool name, no URL, no `bin` (a `bin` names a file of the
entry and changes none of it) and no `bytes`, which the digest already
fixes: a declaration that writes the size and one that does not share
the entry (settled when built; a fetch's `as` is the unpack step that
places it). A download trusted by a signature alone has no digest
before it is fetched, and is keyed by the signature's address and key
in its place. Two declarations that fetch the same
bytes and unpack them alike share the entry; the first declaration's
name is what `store ls` shows. A mirror with another URL for the same
bytes shares it too, which is correct: the bytes are the identity.

Served entries lie under `entries/served/VERSION/PLATFORM/KEY` in the
store, under no tool's name, since one entry serves every declaration of
what it holds; the mark's `tool` (what `store ls` shows) is the first
declaration's name (settled when built).

Step 2 finds candidates by version among entries of this key shape,
and confirms one by recomputing the key from the declaration's own
steps for that version, so an entry is never taken for a declaration
whose digests differ. Where the declaration's digest is published
rather than written, recomputing it means reading the published list
for that version (a small file, kept in the download cache by its
URL, under `downloads/lists/`); offline, the kept list is read again, so
an entry is confirmed only against the list it was keyed by.

Revision 2 limited this to served tools. The owner ruled it for every
download-only recipe of a map too (`90_open-questions.md`, 3): a
recipe that only fetches and unpacks, each download with a digest
known before it is fetched, is keyed by those digests, its unpacking,
its bins and its version probe, under `entries/shared/`; a recipe that
runs a step, requires a tool, reads inputs or trusts a download on
first use keeps its declaration's key. Entries and locks written under
the old key are read too, and an entry moves to its content key when
it is next installed (`75_built.md`).

## A map's range prefers what is installed

The owner ruled the rule above for a map's own tools too
(`90_open-questions.md`, 4): a range pin the local lock does not
record resolves to the newest version in range of which the store
holds a complete entry the declaration would make, and only then to
the newest listed. `--refresh` lists anew, `--frozen` holds the lock,
and a pin that is one version resolves to that version as before. Two
repositories that allow `^1.2` a month apart then share one entry.
