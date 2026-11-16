# Adoption, per repository

A sequence of reviewed changes, each leaving the repository working.
The repository's release tool is never replaced: it changes where it
reads from.

## The sequence

1. **Map the repository.** Components and parts from the manifests;
   edges inferred, and declared where inference cannot see them;
   dependency rules as `rule` nodes. This alone replaces the
   workspace-graph crates and the rule code, and is useful with no
   delivery at all.
2. **Adopt the changelog.** One line per delivered component; the
   channels the repository promotes through. A first release record
   per line **at the version that is live**, so the delivery document
   says what is already there.
3. **Declare delivery.** Targets, their environments and the channel
   each takes; artifacts and where each goes. All of it existing map
   vocabulary. From here `relmap export --target delivery` answers.
4. **Compare.** For every component and environment, the document's
   version equals the gate file's. Until it does, nothing switches.
5. **Switch the input.** The release tool reads the delivery document
   through the client library instead of the gate files. The gate
   files, the code that reads and writes them, the workspace graph
   and the ordering code are deleted in the same change. Everything
   the tool does to an account is untouched.
6. **Host it, if wanted.** Declare the tool in the map so that
   `relmap run` provisions it and supplies its credentials; the
   tool's own token minting goes.
7. **Delete with a record.** Every deleted piece is listed against
   what replaced it, in a record committed with the deletion.

Each adoption also records the repository's lint warnings at cutover,
so the result is judged against a recorded starting point.

## Per repository

| Step | Skerry                                                                       | Stadga                                                                          |
| ---- | ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| 1    | pnpm graph and import rules become map edges and rules                       | the same, plus the Go module rule and the event-import rule                     |
| 2    | 12 lines on `rc` and `stable`, first records at 0.2.0–0.2.2                  | 18 lines on `stable`; nothing is live, so the first release is the first record |
| 3    | 12 targets, each with a staging and a production environment                 | 18 targets, each with a production environment                                  |
| 4    | 24 versions to match                                                         | nothing to match                                                                |
| 5    | `increment`, `promote`, `rollback` and the graph go; `deliver`, `ready` stay | `increment`, `rollback` and the graph go; `deliver` stays, and still executes   |
| 6    | its credential code goes                                                     | optional                                                                        |

## What stops where

A library fleet stops after step 1. A repository that only publishes
to registries stops after step 2 and keeps its pipeline. A single
service does every step with one line and one target.

## What an adoption must not do

- Deliver anything. If step 4 shows a difference for a repository
  whose state did not change, the declarations are wrong.
- Change what the release tool does to an account in the same change
  that changes where it reads from.
- Delete a gate file before the document has matched it.
