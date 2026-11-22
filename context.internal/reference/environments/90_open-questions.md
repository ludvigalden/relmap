# Rulings and open questions

Revision 2 put nine questions to the owner, each with a recommendation.
On 2026-11-19 the owner ruled all nine as recommended. They are kept
here with the reason for each, so the choice is not made again without
its evidence.

## Settled by the verification

Asked in revision 1, answered by the code.

- **Does a pattern follow symlinked directories?** Yes, and there was
  no choice to make: a root is canonicalised when opened and its caches
  are keyed by the canonical path, so a link and its target are one
  root (`20_roots.md`).
- **Does `vet changelog` report a misfiled record?** No
  (`10_verified.md`). The check is designed in `40_changelog.md`.

## Ruled

1. **A `*` inside a segment (E1): allowed.** One `*` in the whole
   pattern, matching within one segment (`/repos/rel*`). It costs
   nothing over a whole-segment `*`, and an environment that keeps
   unrelated directories beside its checkouts can name them apart.

2. **A shim outside a root (E2): it falls through.** It runs the next
   executable of that name on `PATH`, and fails only inside a root
   whose map provides the name and cannot deliver it. Three of the five
   repositories this was verified against have no `map/`; failing there
   would break `cargo` and `go` wherever the shim directory leads
   `PATH`, and the shim directory could then not lead it.

3. **E3's declaration lives in the map,** as a `repository` node. It is
   vetted by the pipeline that vets everything else, and E1 finds roots
   by `map/` already. Other tools read it through `list repositories
--json`. A repository without a map declares nothing; that is what
   remains open for Rig, below.

4. **No machine-level settings (E5 step 2 deferred).** relmap's only
   machine-level inputs stay environment variables, and `map.local/`
   stays per checkout. Should a machine setting ever be needed, it is
   an environment variable (as `RELMAP_STORE` is) before a
   configuration file.

5. **Release assets (E7): a public repository that holds releases
   only,** `ludvigalden/relmap-releases`, written by relmap's release
   workflow, until relmap itself is public. A private location read
   with a token would put a credential into the bootstrap of a
   repository meant to be public and to hold none.

6. **The changelog commit subject (E8): `changelog: `.** It is the
   exemption the core layer makes for this, it holds in a repository
   that turns the `docs` exemption off or guards it, and it is what
   relmap's own history uses. `docs(changelog): ` stays exempt (the
   `docs` exemption is scoped), so ctxmod's eight such commits need no
   rewriting. devenv's snippet changes to match.

7. **`RELMAP-PATH005` is an error from its first release (E8).** No
   repository known to use relmap has a misfiled record after
   `9b8aa48`, and `relmap changes place --write` is the one-command
   migration for one that does. Under `warn` relmap's 27 records would
   have passed again.

8. **`refs check` exits 3 in a shallow checkout (E9),** with the line
   that says why. A pipeline that clones shallow and runs `refs check`
   is failing today with false findings; it now fails with the reason.

9. **`tools exec` sets the tool's caches (E2),** so `cargo build` from
   a shell and `relmap check` share a build directory; `--plain` gives
   the other behaviour.

## Still open

These are not relmap design questions; they are actions only the owner
can take, and work the plan does not include.

1. **Creating `ludvigalden/relmap-releases`** and giving relmap's
   release workflow a token that may publish there (ruling 5). Until it
   exists the workflow has nowhere to publish and devenv builds relmap
   from source.
2. **A map for Rig.** E3 and E4 reach a repository only through its
   map, and Rig has none. Until it has, Rig's `go.mod` replace of
   toolkit-go and its `.config/deps.toml` stay with devenv and its installer.
   Giving Rig a map is adopting relmap in Rig, which is Rig's decision
   and belongs with the migration devenv describes
   (`ludvigalden/devenv`, `context.internal/reference/migration/`).
3. **ctxmod's 26 uncovered commits on `main`** (`10_verified.md`, row
   24). They are missing records, not wrong ones; writing them takes
   knowing which of those commits changed something a ctxmod user
   would notice.
