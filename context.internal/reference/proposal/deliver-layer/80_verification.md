# Verification

The workspace's verification policy is deliberate and applies to the
layer unchanged: **no unit tests** — only the fixture suite and work
tests.

- **Local modes over snapshots.** Every layer verb that can run
  offline does: readiness, status and planning run against committed
  account-state snapshots; delivery runs as a dry-run listing with
  offline checks. The migrated tools' existing snapshot self-check
  cases become fixture cases directly.
- **Stubbed inputs.** Fixture cases run the layer against stub
  `relmap export` output, one stub set per supported export schema
  version, and scripted platform CLI replies. This is what makes the
  export-contract pinning testable at all.
- **The guard gate** (the structural guard in `20_layer.md`) lives in
  the same tiers and is proven with a planted mutant.
- **Work tests** run the real binary pair — relmap plus the layer —
  over synthetic account snapshots, including the case where a
  readiness failure must block a traffic shift, and its mutant.
- **Substitute parity.** Environment-parity declarations
  (`62_providers.md`) are checked offline like any other
  declaration: every managed-service dependency carries a declared
  local substitute, and a dev or test environment that would reach
  a real external service without an explicit opt-in is a loud
  failure. Work tests run delivery legs against the substitutes;
  no automated gate ever provisions real cloud resources.
- **No automated gate ever touches a live platform account.**
  Live-account evidence is deliberately performed verification by the
  operator, especially — doubly so — if executor authority
  (`30_authority.md`) is confirmed: the first execution of each
  delivery path against a real account is a working-behaviour smoke,
  never a green build.
