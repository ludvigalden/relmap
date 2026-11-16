# Part 3: delivery, on top of relmap

Nothing in this part changes relmap. It is about the tools that take
relmap's delivery document and do something with it: first the tools
two repositories already have, later perhaps a shared one.

It depends on Part 1 for the delivery document and on Part 2 for the
library that reads it.

| File                    | Contents                                                          |
| ----------------------- | ----------------------------------------------------------------- |
| `10_problem.md`         | The problem: version state and graphs re-derived per repository   |
| `12_repositories.md`    | What Skerry, Stadga and relmap's existing consumers do today      |
| `20_hand-off.md`        | Where relmap stops and an established tool takes over             |
| `30_tools.md`           | Repository programs first; when a shared tool earns its place     |
| `50_case-skerry.md`     | Case study: Skerry, with what each piece of its tooling becomes   |
| `51_case-stadga.md`     | Case study: Stadga, with three corrections to the first draft     |
| `52_cases-keel-spar.md` | Retired examples kept as paper test cases                         |
| `60_taxonomy.md`        | Repository kinds, and what each needs                             |
| `70_migration.md`       | The adoption sequence per repository                              |
| `90_open-questions.md`  | What is still open, and what became of the first draft's nineteen |

## The size of the thing

Stated plainly, because three revisions of design ran ahead of it:

- Skerry runs twelve Workers, every one with staging equal to
  production.
- Stadga has deployed nothing: every gate reads `0.0.0`.
- MBK deploys three Workers with three scripts.
- No repository publishes or deploys anything through relmap today.

The durable problem is narrow. Each delivering repository keeps
version state in files of its own and re-derives a dependency graph
relmap already holds. This part fixes that and deliberately little
else.
