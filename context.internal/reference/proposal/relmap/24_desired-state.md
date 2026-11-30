# Desired state

How relmap decides what should be live. All of it is computed from
declarations relmap already reads; one concept, withdrawal, is added
to them.

## Five kinds of state, one owner each

| State    | The question it answers                                         | Owner             | Where it lives                       |
| -------- | --------------------------------------------------------------- | ----------------- | ------------------------------------ |
| Declared | what exists, how it is wired, where it goes                     | the map           | `map/*.kdl`                          |
| Decided  | which version each line is on, per channel; which are withdrawn | the changelog     | `changelog/releases/**`              |
| Desired  | for each delivery: which version and build, and in what order   | relmap            | computed; exported on request        |
| Observed | what is live                                                    | the platform      | the account, read by a platform tool |
| Executed | what a delivery did                                             | the delivery tool | that tool's own record               |

relmap owns the first three and touches neither of the last two.
**Ruled**: Desired is derived, never stored. `Desired = f(Declared,
Decided)`. No file in git says what is deployed.

**Superseded in part (2026-11-30, `40_decisions.md`, S6):** since
0.4.0 `relmap deploy` reads Observed state through a deploy action's
probe and reports what an apply did (`relmap.deploy-result/1.0`).
Desired is still derived. Withdrawal, recommended below where relmap
had no equivalent, is built as a release record's `yanked` node.

## Channels and environments

**Ruled.** A repository's promotion path is expressed with what the
changelog already has.

- Staging is a long-lived prerelease channel, such as `rc`.
  Production is `stable`. A repository that deploys only to
  production declares `stable` alone.
- Promotion is a stable release that `promotes` the prerelease. A
  line's version is declared by exactly one record, so the same
  `1.4.0` cannot be the state of two channels: staging runs
  `1.4.0-rc.2` and production runs `1.4.0`.
- A delivery's version is the current release of its line on its
  environment's channel: the newest by precedence that is not
  withdrawn.

The first draft mapped staging to "the preview channel". `preview` in
the fleet is an ephemeral per-branch channel; staging is neither.

## Builds

**Ruled.** "Already live" is equality of builds, not of version
labels. relmap already derives an identity per component and version
and already knows when a later version's artifact is the same build
(`reuse_from`). A stable release that promotes `1.4.0-rc.2` with no
further change has the same build, so an environment already running
it has nothing to do, whatever label it shows.

## Order

**Ruled.** One total order over deliveries: callee first over runtime
edges that order delivery, source artifact before derived artifact,
ties by identifier. The functions exist in `release-model`
(`line_order`, `delivery_order`) and today feed only `decide`.

The order comes from edges the map declares or infers from structured
files. relmap does not learn it from an account, and an account never
reorders it.

## One line per delivered component

**Ruled**, with its cost stated. Skerry's twelve Workers sit at three
different versions; they are twelve lines. A change to a shared
package that reaches all twelve needs twelve release records, where
Skerry's `increment --dependents-of` wrote twelve numbers. Lines must
not be merged to save the ceremony, because the versions genuinely
move apart. The ceremony is reduced by drafting (`50_changes.md`,
item 8).

## Withdrawal

**Recommended.** Both repositories' tools can roll a channel back by
writing a marker into a gate file. relmap has no equivalent: a
version is never reused, and a lower one after a higher fails
`vet changelog`.

A release record may be marked withdrawn, with a reason. Like
`sealed`, the mark is not content and leaves the release's identity
unchanged. The current release of the line on that channel becomes
the newest one not withdrawn; the delivery document names it and
lists the withdrawn versions. The fix that follows is a new, higher
release.

It is recommended rather than ruled because it adds a concept to the
changelog. The alternative is that each delivery tool keeps its own
rollback state, which is the gate file again under another name.

## Later: environments as declarations

**Deferred** until a first repository is delivering from the
document. Today an `env` is a child of one target with its channel
repeated per target; twelve delivered components and two environments
repeat the same two bindings twelve times. Hoisting the environment
to a declaration of the repository, and letting it follow more than
one channel so staging is never left behind a hotfix cut straight on
`stable`, is a clean breaking change to the map. It is not needed to
export desired state from the declarations that exist.

## SemVer only

**Deferred.** The first draft read a Stadga module as a need for
per-ecosystem version schemes; it is a dependency rule
(`../delivery/51_case-stadga.md`). Every version in the fleet is
SemVer. The question reopens when a repository must release under a
scheme SemVer cannot spell.
