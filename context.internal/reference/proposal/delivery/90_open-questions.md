# Open questions

## Still open

1. **A shared tool.** `30_tools.md` sets the test and the time: after
   the first adoption, on what is left. If it is built: whose
   repository, what name, and does it start from Skerry's tool or
   Stadga's?
2. **The topology source.** `30_tools.md` recommends a JSON file that
   Terraform and the generators both read. It is each repository's
   decision. Does Skerry take it before adoption, so its edges are
   inferred, or after, with edges declared by hand meanwhile?
3. **Sealing.** What counts as "published" for a delivered line, and
   who writes the seal (`../relmap/90_open-questions.md`, question
   1)? The delivery tool knows when a release is live; relmap does
   not.
4. **The contract generators.** Two near copies of about four and
   six thousand lines. One shared tool on relmap, by the same test as
   the delivery tools, or two programs until a third repository needs
   one?
5. **MBK.** It is already mapped, deploys with three scripts, and
   stamps a git hash. It is the cheapest first user of the delivery
   document: one line of script to read a version. Before Skerry, as
   a rehearsal, or after?
6. **Registries.** relmap treats a delivery to a registry and to an
   environment alike, and `decide` already answers "should this
   branch publish" from tags. Does a pipeline that publishes read the
   delivery document as well, or is `decide` enough for it?

## The first draft's nineteen questions

Most asked how a shared layer should behave. With no shared layer in
relmap, most are answered by where the behaviour now lives.

| Old | Question                     | Now                                                                                            |
| --- | ---------------------------- | ---------------------------------------------------------------------------------------------- |
| 1   | Authority                    | each tool's own: Skerry's lists, Stadga's runs (`20_hand-off.md`)                              |
| 2   | Export schema versioning     | ruled: `../relmap/22_documents.md`                                                             |
| 3   | Repository placement         | directed: tools on top of relmap, in repositories of their own                                 |
| 4   | Core versus declared         | relmap decides; tools do; declarations state facts (`../relmap/20_declarations.md`)            |
| 5   | Channel generality           | ruled: relmap's channels suffice (`../relmap/24_desired-state.md`)                             |
| 6   | Mixed-language versioning    | deferred: its motivating case was misread                                                      |
| 7   | Infrastructure as deployable | Terraform's (`60_taxonomy.md`, kind 8)                                                         |
| 8   | Rollback                     | recommended: a withdrawal (`../relmap/24_desired-state.md`)                                    |
| 9   | Credential lifecycle         | relmap's run half, when it hosts a tool (`../client/20_programs.md`)                           |
| 10  | Ordering conflicts           | the document's order is the only order (`20_hand-off.md`)                                      |
| 11  | Naming and publication       | no layer to name                                                                               |
| 12  | The self-check pattern       | each tool's own tests stay with the tool                                                       |
| 13  | Execution records            | the tool's, and relmap's run record when it hosts one                                          |
| 14  | Partial failure and resume   | the tool's; nothing in git records what is deployed, so running again starts from what is live |
| 15  | Provider and target model    | relmap's existing `target` and `env`; a wider model is deferred                                |
| 16  | Managed-service dependencies | not relmap's: the tool that manages the resource                                               |
| 17  | Local substitutes and parity | the repository's generators and relmap's existing test-layer providers                         |
| 18  | Generality enforcement       | moot: nothing platform-specific is in relmap, and a shared tool is for one platform            |
| 19  | Cross-provider readiness     | the tool's                                                                                     |
