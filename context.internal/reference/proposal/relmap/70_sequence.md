# The order of work

Across all three parts. Each stage names what it is worth if the work
stops there. Item numbers are those of `50_changes.md` (C) and
`60_debt.md` (D).

| Stage | Work                                                                                                                                               | Part | Worth on its own                                                         |
| ----- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ---- | ------------------------------------------------------------------------ |
| 0     | relmap maps and releases itself (C4); a pipeline (D14)                                                                                             | 1    | consumers can pin relmap                                                 |
| 1     | One definition of release state (C1); rule evaluation (C2); one JSON writer (D5); one loaded session (D1)                                          | 1    | one answer to "what is latest"; a documented feature works; faster verbs |
| 2     | The graph and delivery documents (C3)                                                                                                              | 1    | a machine-readable graph and desired versions, for any consumer          |
| 3     | The client library; the four copied build scripts replaced by it                                                                                   | 2    | every existing consumer gets simpler                                     |
| 4     | Skerry adopts: a map, a changelog, its own release tool reading the delivery document; gate files deleted. Needs withdrawal (C5) and drafting (C8) | 3    | one repository's version state has one home                              |
| 5     | Look at what stage 4 left in Skerry's tool, and at Stadga's copy of it, and decide whether a shared tool is built                                  | 3    | a decision made on evidence                                              |

Beside the stages, in any order: shell out of the declarations (C6),
verbs by concern (C7), mutating tasks (C9), and the rest of the debt.

## What the order says

- **Stages 0 to 2 are relmap's own.** They touch no delivery tool and
  each is worth doing if nothing is ever built on relmap.
- **The first thing built on relmap is not a delivery tool.** It is
  the client library, and its first users are the four repositories
  that already consume relmap by copied build script. That exercises
  the layering — a tool standing on relmap by subprocess and document
  — on the easiest case before the hardest.
- **The first delivery tool is one that already exists.** Skerry's
  release tool keeps everything it does to an account and loses only
  what relmap decides. Nothing new is designed for stage 4.
- **Stage 5 is a decision, not a build.** After stage 4 it is known,
  in lines of code, what a repository's tool still holds and how much
  of it Stadga duplicates. Until then a shared tool is a guess, and
  this proposal has guessed at its shape three times.

## What blocks what

| To start                       | Needs                                           |
| ------------------------------ | ----------------------------------------------- |
| The documents                  | C1                                              |
| The client library             | the documents; C4, so the library has a version |
| Skerry's adoption              | the client library; rulings C6 (withdrawal); C8 |
| Stadga's adoption              | Skerry's, for whatever is shared by then        |
| A repository on a new platform | the target-kind list opened (D19)               |

## Debt that can trail

D2 and D7 are best taken with stage 1, because C1 already moves logic
out of the binary crate and D5 already touches every printing site.
Everything else in `60_debt.md` blocks nothing above.
