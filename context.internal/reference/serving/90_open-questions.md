# Rulings and open questions

Revision 2 put nine questions to the owner, each with a recommendation.
On 2026-11-25 the owner ruled them: the recommendation, except where an
exception is named. Questions 5 and 9 the owner left open ("not sure"),
and they were settled as below: 5 for a balance of speed and safety, 9
as the strictest choice that keeps webprobe one path. They are kept here
with the reason for each, so the choice is not made again without its
evidence. `75_built.md` says how each is built.

## Ruled

1. **The verb: `relmap tools path --library … NS.TOOL@RANGE`**, as
   recommended. One noun, one record shape, and a verb that already
   prints absolute paths. Built as A6.

2. **#54's retirement, as recommended.** `vet map` warns on an import
   of `$relmap/profiles/webprobe/tools.kdl` once serving and a webprobe
   that asks for it are released, and the library is removed one minor
   version later. No such webprobe is released yet, so no warning is
   given (`70_migration.md`).

3. **Content keys wherever they are useful: every download-only recipe
   of a map's tools,** not only served ones (an exception to the
   recommendation). A recipe that only fetches and unpacks, each
   download with a digest known before it is fetched, is keyed by those
   digests and its unpacking, so two declarations of the same bytes
   share one copy. Recipes with `run` steps, a required tool or inputs,
   and a download trusted on first use, stay keyed by their
   declaration, because their output is not determined by the digests
   alone; a host provide has no entry. Entries and locks written before
   are read too (`30_resolving.md`, A5).

4. **Preferring what is installed applies to maps too** (an
   exception). A map tool's range pin resolves to the lock's version,
   else the newest version in range the store holds, else the newest
   listed; `--refresh` lists anew and `--frozen` holds the lock. A pin
   that is one version resolves as it always did (`30_resolving.md`).

5. **The per-serve check, for speed and safety together** (left open
   by the owner, settled so). At install the mark records
   every file's SHA-256, size, inode, modification and change time. At
   every serve each path handed out is rehashed in full (Chrome for
   Testing's 303 MB binary took 0.26 s); every other file is compared
   by size, inode and both times, and a difference in any of them
   rehashes that file in full. An ordinary process cannot set a change
   time, so an edit that puts the size and modification time back is
   still found. A mismatch rebuilds the copy once, then refuses.
   `relmap store verify` rehashes whole copies on demand
   (`40_integrity.md`).

6. **Upstream checksum lists are a trust source for open ranges,** as
   recommended, recorded with the list's address.

7. **A request outside every root is recorded nowhere,** as
   recommended: the store alone decides, and step 2 keeps the choice
   stable on that host.

8. **`carries-library` is built now** (an exception): a map fetches a
   program's carried library and narrows its range, so a CI image or
   an offline laptop prefetches what a request is later served
   (`20_declaring.md`, A8).

9. **For webprobe** (left open by the owner, settled as the strictest
   choice that keeps one path). Served comes before managed; no
   variable chooses the source, the existing explicit override being
   the one escape; and a served build gets no client-certificate or
   forced-extension policy (refused, as for an override), because
   webprobe cannot write a policy into a store it does not own. This is
   webprobe's to build; revisit it if served builds need policies,
   which needs a policy hook on relmap's side.

## Still open

- **A9, `file` beside `bin`,** stays deferred until a consumer needs a
  named file that is not executable.
- **An inline pgp keyring and a `relmap vet` of a carried library on
  its own** stay unbuilt, with the triggers `75_built.md` gives.
