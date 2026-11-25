# Integrity

## The rule

**No file is served that relmap has not checked, and no check rests on
trust on first use.** A refusal is always preferred to a guess: the
consumer is told why and can fall back to its own install, or stop.

## Today (verified)

Each fetched file is checked against, in order, a digest the
declaration writes (`pinned`), the one the local lock recorded for its
URL, the digests the upstream publishes (`upstream`), or a verified
signature (`signed`). A file with none is trusted on first use and its
digest recorded (`tofu`); relmap's own lock records one so
(`10_verified.md`, row 6). An entry's completion mark records a hash of
each executable; `store verify` rehashes them, and a run rebuilds an
entry that fails once.

## A4. What changes for served tools

### Where a trusted digest comes from

In order of preference, for a version not pinned in advance as for one
that is:

1. **The consumer's own digests** (`sha256`, written per platform in
   the carried library). The program that will run the file vouches for
   these bytes; for webprobe they are the bytes whose capabilities it
   verified. Always available, and the only source for Chrome for
   Testing, which publishes no digest (`10_verified.md`, row 13).
2. **The upstream's published digests** (`sha256-from`,
   `sha512-from`): a checksum list or a registry document, fetched over
   TLS from the URL the carried library names. This is what an open
   range rests on: the consumer trusts the upstream's release process
   for versions it has not seen. The list's URL is recorded with the
   digest.
3. **A signature** (`signature minisign|pgp`) with a key the carried
   library names. minisign's one-line key is written inline already
   (`signature minisign "URL" key="KEY"`), so no new spelling was
   needed (settled when built). A pgp `keyring=` names a file relative
   to the directory the request is made in, so a carried library on
   standard input that is checked by pgp has no file of its own to
   name: an inline pgp keyring is left until a consumer needs one.

A download with none of the three is never fetched for serving: the
carried library is refused at vet (A1), and a request is refused with a
new `RELMAP-TOOL` code, `tool-digest-untrusted`, if one gets that far
(a published list that does not name the file, say). `tofu` is not an
origin a served entry can have.

The local lock's recorded digest remains a source, as today, but only
for a digest first recorded from one of the three. A lock record whose
origin is `tofu` is ignored for serving.

A digest the carried library writes and a digest the lock recorded
that differ for one URL are a conflict, not a choice: the request is
refused with `RELMAP-TOOL006`, naming both, and nothing is served until
the lock is refreshed (`--refresh`) or the consumer is corrected. This
is the case of a consumer that republishes a version with other bytes.

### Size

A `bytes` the carried library writes is checked before the download is
hashed (`RELMAP-TOOL006`, cause `size`). Where none is written, the
size the first verified fetch saw is recorded in the lock and the mark
and held from then on. A download is never cut off at the written
size: a larger body is a mismatch, not a truncation.

### The mark of a served entry

When a served entry is completed, its mark records, for **every**
regular file under the entry: the path, the size, the SHA-256, the
inode, and the modification and change times; and
for each download, the URL, its digest, its size and the digest's
origin. A served entry holding a symlink that leaves the entry, or a
special file, is not completed (`RELMAP-TOOL008`).

### At every serve

Before a path is printed:

- each served path (each `bin` of the request) is rehashed in full and
  compared with the mark, size and SHA-256;
- every other file of the entry is compared with the mark by size,
  inode, modification time and change time, and rehashed in full when
  any of them differs (ruled, `90_open-questions.md`, 5: an ordinary
  process cannot set a change time, so an edit that puts the size and
  the modification time back is still found); no file is missing or
  added;
- a failure rebuilds the entry once from the download cache (or the
  network, unless `--offline`), as a run does; a second failure is
  `RELMAP-TOOL007`, and nothing is served.

Where `bytes` is not written, a size the lock recorded for the URL is
held in its place. The served tool's version probe runs neither at the
install nor at a serve (built: a served entry's mark records no
facts).

The served path's SHA-256 is in the record (`50_serving.md`), so a
consumer that keeps its own record of the binary, as webprobe does,
compares it without hashing again.

What this guards against is a store changed by accident: an interrupted
copy, a disk fault, a person editing a file, a second tool writing into
a directory it should not. It does not guard against an attacker who
can write to the user's store: that user can as well replace relmap or
the consumer. The full rehash of what is served is affordable: the
largest, Chrome for Testing 156's `chrome` in #54's store entry, is
302,742,856 bytes, and its SHA-256 took 0.26 s here with the file in
the page cache and the CPU's SHA extensions (1.3 s cold, through
`sha256sum`), beside a browser launch of seconds. That entry holds 301
files and 405 MB; hashing all of it on every serve is `--verify full`,
and on demand `store verify`, which rehashes whole copies. The owner
ruled the default as above: the served paths in full, the rest by
their metadata (`90_open-questions.md`, 5).

### What relmap never does

- serve a host's copy, or a store entry not completed;
- serve a different version than the request's effective range allows,
  or a different build than the lock records under `--frozen`;
- print a path together with a refusal: a refused request prints no
  path at all (`50_serving.md`, Exit codes).
