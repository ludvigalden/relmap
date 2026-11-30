# relmap and what is built on it

Status: **design draft, revision 4**. Nothing here specifies shipped
behaviour.

**Superseded in part (2026-11-30): relmap deploys.** `relmap deploy
plan|probe|apply`, shipped in 0.4.0, judges what each deployment
should run, probes what is live, plans, applies and checks drift
through the `kind=deploy` actions a map declares, and deployment stays
(`relmap/40_decisions.md`, S6). Where these pages say that relmap
observes or applies nothing, or stops at a document, they record the
design as it stood before. The delivery engine of revision 3 is still
cut. `context/` is the reference for what is shipped.

This proposal began as "the deliver layer": one bundle about a
delivery tool. Three revisions later it is three parts, because the
review kept arriving at the same answer from different sides: relmap
should do less about delivery than every draft asked of it, and what
is built on relmap should be built **on top of** it, the way relmap
is built on top of kdlith.

| Part        | Directory   | What it is                                                                                                |
| ----------- | ----------- | --------------------------------------------------------------------------------------------------------- |
| 1. relmap   | `relmap/`   | Changes to relmap itself: its scope, its declaration language, what it exports, its debt                  |
| 2. Client   | `client/`   | The layer other tools stand on: a client library that runs relmap as a subprocess and reads its documents |
| 3. Delivery | `delivery/` | Tools on top: repository programs first, a shared delivery tool only if one earns its place               |

```text
 kdlith                    schema tool and crates
   ▲
 relmap                    describes, decides, runs declared tools, exports
   ▲   documents (JSON), by subprocess
 client library            Part 2
   ▲
 repository programs,      Part 3
 shared tools
   │   desired versions, in the tool's own input format
   ▼
 Terraform, wrangler,      established tools: never replaced
 kubectl, …
```

Each layer knows the one below it and nothing above. relmap knows no
tool built on it. Part 1 is worth doing if Parts 2 and 3 never
happen; Part 2 is worth doing if Part 3 never happens.

## How it got here

- The **first draft** proposed a second binary that would absorb the
  two motivating repositories' delivery tooling.
- **Revision 2** read the code. It found that relmap already models
  delivery, that the proposed seam could not carry it, and that half
  the "port" was not delivery at all. It kept the second binary and
  added compiled adapters per platform.
- **Revision 3** followed the owner's rejection of both and put
  delivery inside relmap as a declarative verb, with an engine, kinds
  that declare behaviour, and a closed vocabulary of readiness
  expectations.
- **Revision 4**, this one, follows the owner's next question: are we
  replacing Terraform and Kubernetes, and is relmap becoming a
  programming language? Measured against the code, the answer to both
  was "beginning to". The engine, the plan files, the expectation
  vocabulary and relmap's ownership of bindings are cut. What remains
  for relmap is small and is its own: say what should be live, in
  what order, and hand that off.

## Marks

- **directed** — the owner's direction, taken as given and worked
  out.
- **ruled** — settled on evidence read in the code; reopened only by
  new evidence.
- **recommended** — a position awaiting the owner's ruling.
- **deferred** — no repository in the fleet needs it; the trigger
  that reopens it is stated.

## Reading order

`relmap/10_scope.md`, `relmap/20_declarations.md` and
`relmap/22_documents.md` carry the argument. `relmap/70_sequence.md`
is the order of work across all three parts.

## What this proposal does not do

It specifies no syntax as final: every fragment is illustrative. It
does not re-measure the case studies' line counts; they are the first
draft's, confirmed to sum. And it has changed its architecture three
times in three revisions, which is a reason to build the smallest
slice of it (`relmap/70_sequence.md`, stages 1 to 3) before designing
any further.
