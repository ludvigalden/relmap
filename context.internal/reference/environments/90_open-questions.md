# Open questions

Each is the owner's to rule on. Each now has a recommendation and the
evidence for it; the design files are written as if the recommendation
stands, and say where a different ruling would change them.

## Settled by the verification

Asked in revision 1, answered by the code; listed so they are not
asked again.

- **Does a pattern follow symlinked directories?** Yes, and there was
  no choice to make: a root is canonicalised when opened and its caches
  are keyed by the canonical path, so a link and its target are one
  root (`20_roots.md`).
- **Does `vet changelog` report a misfiled record?** No
  (`10_verified.md`). The check is designed in `40_changelog.md`.

## Awaiting a ruling

1. **A `*` inside a segment (E1).** Recommended: allowed, one `*` in
   the whole pattern, matching within one segment (`/repos/rel*`). It
   costs nothing over a whole-segment `*`, and an environment that
   keeps unrelated directories beside its checkouts can name them
   apart. Ruling otherwise removes one sentence of `20_roots.md`.

2. **A shim outside a root (E2).** Recommended: run the next
   executable of that name on `PATH`; fail only inside a root whose
   map provides the name and cannot deliver it. Three of the five
   repositories this was verified against have no `map/`; failing
   there would break `cargo` and `go` wherever the shim directory
   leads `PATH`. Ruling for failure means the shim directory cannot be
   first on `PATH`, which defeats E2.

3. **Where E3's declaration lives.** Recommended: in the map, as a
   `repository` node. It is vetted by the pipeline that vets everything
   else, E1 finds roots by `map/` already, and Rig needs a map for E4
   in any case. The alternative is a document at the repository root
   beside `sources.kdl`, readable where there is no map; it would be a
   second declaration family with its own schema, for the benefit of
   repositories that have not adopted relmap. If other tools must read
   it without relmap, `list repositories --json` is the interface.

4. **Machine-level settings (E5 step 2).** relmap has none today: its
   only machine-level inputs are environment variables, and
   `map.local/` is per checkout. Recommended: keep it that way and
   defer E5 step 2 (`26_host-tools.md`). If a machine setting is ever
   needed, an environment variable (as `RELMAP_STORE` is) before a
   configuration file: devenv owns the environment of every shell
   already.

5. **Release visibility (E7).** Recommended: a public repository that
   holds releases only, written by relmap's release workflow, until
   relmap is public (`30_release.md`). A private location read with a
   token would put a credential into the bootstrap of a repository
   that is meant to be public and to hold none.

6. **The changelog commit subject (E8).** relmap's history uses
   `changelog: `; devenv instructs `docs(changelog): `. Both are
   exempt in the core layer: the first by the `changelog` exemption,
   the second because `docs: ` is declared `scoped=#true`.
   Recommended: `changelog: `. It is the exemption made for this, it
   holds in a repository that turns the `docs` exemption off or guards
   it, and it is what relmap's own history uses. ctxmod's history uses
   `docs(changelog): ` (eight commits); nothing there needs rewriting,
   since both stay exempt. devenv's snippet changes one line.

7. **`PATH005` as an error from the first release (E8).**
   Recommended: yes. No repository known to use relmap has a misfiled
   record after `9b8aa48`, and `relmap changes place --write` is the
   one-command migration for one that does. The alternative is a
   severity the changelog configuration sets, as `same-commit-code`
   has; it would have let relmap's 27 records through under `warn`.

8. **`refs check` exits 3 in a shallow checkout (E9).** Recommended:
   yes, with the line that says why. It changes an exit code a
   pipeline may read: today the same situation exits 1 with false
   findings. A pipeline that clones shallow and runs `refs check` is
   already failing; it would now fail with the reason.

9. **Does `tools exec` set the tool's caches (E2)?** Recommended: yes,
   so `cargo build` from a shell and `relmap check` share a build
   directory; `--plain` for the other behaviour. The cost is that
   `./target` stays empty for a developer who expects it there. Ruling
   otherwise swaps the default and the flag.
