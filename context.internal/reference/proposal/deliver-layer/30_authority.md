# Authority: planner/checker or executor — open

The single most consequential question, and it is **not settled**.

The prior art is cautious. Skerry's `deliver` command plans the
platform commands, offline-checks everything it can, and gates any
traffic shift behind its readiness checks — but never mutates the
account itself. An operator reads the plan and executes it. Under that
posture, "nothing in the relmap ecosystem mutates a deploy target; a
human does" holds end to end, and the layer is best described as a
planner, checker and gate, plus an executor of offline dry-runs (which
are checks).

The current leaning — a working decision, revisitable, and the design
pass should challenge it rather than inherit it — is that the layer is
a **true executor**: it runs delivery commands against real platform
accounts under explicit consent. The argument is operational: a plan
that a human transcribes by hand reintroduces the exact class of error
the tooling exists to remove, and the fleet's delivery steps are
mechanical enough to execute safely behind the readiness gates.

The consequences of executor authority, spelled out honestly:

- The "never deploys" boundary moves from the ecosystem to the core
  binary. The deliver layer becomes the one place in the ecosystem
  that mutates deploy targets, by design, and the structural guard of
  `20_layer.md` becomes load-bearing for trust rather than a tidy
  architectural note.
- Credential handling stops being read-only. Secrets must flow through
  the run-secrets discipline already established for declared actions,
  with minted credentials scoped to the delivery and revoked after.
- A bug's blast radius changes from "a wrong listing" to "a mutated
  account". Every execution path needs deliberate verification against
  a real or faithfully emulated platform — working-behaviour smoke —
  not a green build and offline checks alone.
- Consent must be modelled: which commands run unprompted, which
  demand an explicit flag, and what a dry-run proves.

The design pass should settle this first; the consent model, secret
handling, dry-run semantics and verification burden all hang off it.
