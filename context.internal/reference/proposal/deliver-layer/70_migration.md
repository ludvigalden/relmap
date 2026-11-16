# Migration, per repository

A migration is a sequence of reviewed changes, each leaving the
repository working. The old tools keep running until the step that
deletes them, and relmap's plan is compared with theirs before that
step.

## The sequence

1. **Map the repository.** Components and parts from the manifests;
   edges inferred; dependency rules as `rule` nodes. This alone
   replaces the workspace-graph crates and the rule code, and is
   useful with no delivery at all.
2. **Declare the topology.** Bindings and resources in the map; the
   Terraform stack reading the file relmap writes from them
   (`62_platforms.md`). The repository's own generators still run and
   their output must not change: that is the check that the
   declarations say what the literals said.
3. **Adopt the changelog.** One line per delivered component; the
   channels the repository promotes through. A first release record
   per line **at the version that is live**. Nothing is redelivered:
   Desired equals Observed.
4. **Declare delivery.** Environments, targets, artifacts and their
   deliveries. From here `relmap deliver status` answers.
5. **Plan beside the old tool, with the old checks.** The
   repository's existing check code runs as an `expect` program
   (decision D8), so readiness means exactly what it meant. `relmap
deliver plan`, against recorded observations and against the
   account, is compared with the old tool's plan for the same state.
6. **Switch.** The gate files are deleted in the same change that
   makes relmap's plan the one operators follow. Environments are
   `apply listed` unless the repository's old tool already executed.
7. **Move checks to data, one at a time.** Each check leaves the
   program when its data form gives the same verdicts on the
   repository's own cases. The program is deleted when it is empty.
8. **Delete with a record.** Every deleted piece is listed against
   where its job went — relmap's engine, a library, or a repository
   program — in a record committed with the deletion.

Each migration also records the repository's lint warnings at
cutover, so the migrated tree is judged against a recorded starting
point.

Step 7 after step 6 is deliberate. The switch does not wait on the
expectation vocabulary proving itself, and the vocabulary is proved
against a repository that is already live on relmap, where a wrong
data form shows up as a difference from a program still running
beside it.

## Per repository

| Step | Skerry                                                                                 | Stadga                                                                                                  |
| ---- | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| 1    | pnpm graph and import rules become map edges and rules                                 | the same, plus the Go module rule and the event-import rule                                             |
| 2    | eight binding kinds; `consumes` and `crons` as attributes                              | more kinds (`var`, `rate_limit`, `jurisdiction`); the issuer map as attributes, its rule kept in Stadga |
| 3    | 12 lines on `rc` and `stable`, first records at 0.2.0–0.2.2                            | 18 lines on `stable`; nothing is live, so no first record is needed before the first release            |
| 4    | two environments on two accounts; production `proven-in` staging only once it is live  | one environment                                                                                         |
| 5    | its `ready` code as one `expect` program; its 8 credential cases dropped with the code | no checks of its own; the library's steps, which Skerry's migration wrote                               |
| 6    | `apply listed`                                                                         | `apply executed`                                                                                        |
| 7    | six checks, judged by 29 cases                                                         | nothing to move                                                                                         |
| 8    | contract generator and bootstrap stay as repository programs                           | the same                                                                                                |

## What stops where

Per kind (`60_taxonomy.md`): a library fleet stops after step 1 and
never declares a delivery. A single service does every step with one
line, one target, one environment and no binding. A repository that
only publishes to registries stops after step 3 and keeps its
pipeline.

## What a migration must not do

- Change a file format and its reader in the same step.
- Deliver anything as a side effect of adoption. If the first plan
  after step 4 is not empty for a repository whose state did not
  change, the declarations are wrong.
- Delete a tool before its plan has been matched.
- Move a check to data and change what it checks in the same step.
