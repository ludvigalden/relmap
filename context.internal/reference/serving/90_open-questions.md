# Open questions

For the owner, each with a recommendation. Until ruled, the design
assumes the recommendation.

1. **The verb.** Serve through
   `relmap tools path --library … NS.TOOL@RANGE` (recommended: one noun, one record shape, one verb
   that already prints absolute paths), or add `relmap assets path` /
   `relmap serve`?

2. **#54's retirement.** #54 merged as the interim. Deprecate it with a
   `vet map` warning once serving and a webprobe that asks for it are
   released, and remove it one minor version later (recommended,
   `70_migration.md`), or keep it beside serving for maps that pin an
   older webprobe?

3. **Content keys beyond serving.** A5 keys served entries by their
   downloads' digests. Apply the same key to every fetch-and-unpack
   recipe of a map's tools (shared copies everywhere, each such entry
   installed once more after the upgrade), or keep it to served entries
   (recommended for step 1; revisit with the first report of a
   duplicate)?

4. **Preferring what is installed beyond serving.** Should a map's own
   range pin also take the newest installed entry in range before
   listing (the same rule, one behaviour), or keep today's
   newest-listed rule for maps (recommended: no change to how a map's
   tools resolve in this work)?

5. **How much each serve checks.** The served paths rehashed in full
   and every other file of the entry compared by size (recommended), or
   the whole entry rehashed on every serve (405 MB for Chrome for
   Testing)?

6. **Open ranges on published digests.** Is an upstream's published
   checksum list, fetched over TLS from the URL the consumer names, a
   trusted source for a version the consumer has not seen
   (recommended: yes, recorded with its list's URL), or must a served
   version be pinned by the consumer or signed?

7. **A request outside every root** is served from the store alone and
   recorded nowhere (recommended). Or should a per-user record (in the
   store) remember the last choice per tool, so that outside a root the
   choice is as sticky as inside one?

8. **A8's trigger.** Build `carries-library` now, so a map's
   `tools install` prefetches served tools, or when a consumer with an open
   range needs a repository to narrow it (recommended)?

9. **For webprobe's owner.** Does `served` come before `managed` when
   both are present (recommended: yes, so a host with relmap has one
   copy), and is it chosen by a variable
   (`WEBPROBE_BROWSERS=served|managed`)? Does a served build, identified by its download's digest,
   get what webprobe realises today over its managed install alone (a
   client certificate's or a forced extension's policy)?
