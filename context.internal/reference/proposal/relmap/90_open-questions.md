# Open questions

**Noted 2026-11-30 (`40_decisions.md`, S6):** C6, listed below as
awaiting a ruling, is built: a release record's `yanked` node withdraws
a version. Question 1's "relmap observes nothing" no longer holds,
since `relmap deploy` probes what is live.

## Awaiting the owner

| Ruling | Recommended                                                  | Alternative, and what it costs                                                                  |
| ------ | ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------- |
| C6     | A rollback is a withdrawal recorded on the release           | Each delivery tool keeps its own rollback state: the gate file again, under another name        |
| V1     | Verbs grouped by concern, old names accepted for one release | Leave the list flat: no breakage, and the ambiguity stays                                       |
| X4     | No writer per platform tool in relmap                        | relmap writes tfvars, values files and the like: convenient, and the start of knowing platforms |

## Still open

1. **Sealing.** A release record gains `sealed at=HASH` "once the
   release is published", by hand or hook, and the newest sealed
   release is the floor coverage starts from. For a delivered line,
   what counts as published, and who writes the seal? relmap observes
   nothing, so it cannot know.
2. **Desired versions in owned files.** `22_documents.md` leaves
   tool-native files to programs, with one alternative: a placeholder
   in owned files that expands to a delivery's version. It passes the
   three tests of `20_declarations.md` — it is a fact, not a
   procedure — but it is one more thing owned files do. Wait for a
   repository to ask.
3. **Verb names.** `30_verbs.md` proposes a grouping and a first cut
   of names. `changes` or `log`? `release write` or `release
generate`? The grouping is the proposal; the names want the owner's
   ear.
4. **How large the run schema may grow.** It is 2,002 of 7,385 schema
   lines. `20_declarations.md` proposes watching, not capping. Is
   there a point at which a family of nodes should leave the schema
   for a tool on top, as delivery did?
5. **The lockfile.** relmap's map declares that the workspace commits
   none. With git-pinned dependencies beneath exact pins, two builds
   of one commit can differ. A tool others pin should build the same
   twice; is that reason enough to reverse the choice?
6. **Which remote actions are marked mutating.** Item 9 of
   `50_changes.md` adds the mark. Should the built-in
   `wrangler-deploy` and `terraform-apply` carry it from the first
   release that has it, changing how they are interrupted?
7. **What `via` means in a rule.** Implementing rule evaluation
   (`50_changes.md`, item 2) needs one sentence the reference does
   not have. It says a dependency matching `forbid` is a violation
   "unless the edge passes through `via`". For a direct edge from A
   to B, does `via V` mean that A may reach B only along a path
   through V, so the direct edge is always a violation, or that an
   edge is exempt when V is one of its ends? The tern fixture's rules
   have never been evaluated, so no case settles it.
