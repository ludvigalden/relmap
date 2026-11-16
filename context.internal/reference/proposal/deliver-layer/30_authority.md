# Authority

The first draft posed one question — is the layer a planner or an
executor — called it the most consequential, left it open, and hung
the consent model, secret handling, dry-run semantics and the
verification burden from it.

The question was malformed. The fleet already holds both answers:
Skerry's tool lists commands and never runs one that changes the
account; Stadga's runs them, given a named operator. A design that
picks one regresses the other. Authority is not a property of the
tool. It is a property of each step and each environment.

With delivery inside relmap this matters more, not less. There is no
second binary to hold the dangerous half; the lines below are what
holds it.

## Effect classes

**Ruled.** Every observation, expectation program and step declares
one of three effect classes:

| Class     | May                                | Needs                 |
| --------- | ---------------------------------- | --------------------- |
| `offline` | read the repository and its inputs | nothing               |
| `observe` | also read the account              | read-only credentials |
| `mutate`  | also change the account            | write credentials     |

The verbs are bounded by class: `deliver status` and `deliver plan`
never start a `mutate` step; only `deliver apply` does. A step with
no declared class does not read: the declaration is refused by
`vet map`.

## The apply permission

**Ruled** as a mechanism; which environments get which value is
**recommended** below. Each environment declares, in the map, how its
plans are carried out:

- `apply listed` — the default. `deliver plan` lists every step with
  the command a person would run. `deliver apply` refuses. This is
  Skerry's posture.
- `apply executed` — `deliver apply` runs the steps. This is Stadga's
  posture.

The permission is declared state: changing it is a reviewed commit,
and relmap cannot be argued out of it by a flag.

**Recommended:** Stadga's production is `executed` from its
migration, because that is what its tool does today and anything less
is a regression. Skerry's environments stay `listed` until
observation has been exercised against its accounts, and move to
`executed` in a change of their own.

## Consent

No prompt, no `--yes`. An apply is consented to by four things that
must all hold:

1. the environment's declared permission;
2. the verb `deliver apply`, given a plan file — the same bytes a
   person could have read;
3. a named operator, recorded in the journal;
4. write credentials, which only a `mutate` step's declaration can
   ask for.

The fourth is the one a flag cannot fake, and relmap already provides
it.

## Credentials

**Ruled.** Delivery adds no credential mechanism. It uses the run
half's:

- An observation, a check program or a step declares the secrets it
  needs, as an action does. relmap resolves a secret when the first
  task that declares it is about to start, and withholds it from
  every task that does not. `deliver status` and `deliver plan` start
  no `mutate` step, so they never resolve a write secret.
- Sources, lifetimes and revocation are the repository's
  `secret-source` bindings. `cloudflare.cf-profile` already mints an
  account token under given policies and revokes it when the run
  ends, on interrupt too. Skerry's own minting code is deleted.
- Redaction of everything shown, and the refusal of a secret in an
  argument vector, are the run half's.

What the run half does not yet give a mutating task is tracked as
`72_prerequisites.md`, item 8: nothing marks a task as mutating, so
nothing today keeps one from being reused, run speculatively, or
killed five seconds into an interrupt. With delivery in the same
binary that runs every commit hook, that item and the hardening of
`74_debt.md` item 16 stop being optional.

## Before an apply

`deliver apply` refuses a dirty tree and a tree whose state it cannot
read. A repository adds what else must hold first — `relmap coverage`
passes, `vet` passes — as it gates any other action.

## What a plan proves

Stated so nobody reads more into a green plan than is there:

- the declarations are consistent;
- every artifact a step needs exists, with the desired build;
- readiness held when the account was observed;
- each step's rehearsal form, where it has one, succeeded.

It does not prove a `mutate` step will succeed. The first apply of
each kind of step against a real account is a deliberate act by an
operator and is recorded as such (`80_verification.md`).

## What changes about relmap's identity

This revision changes it, and says so. relmap's user documentation
states that relmap "never tags, publishes or deploys anything;
pipelines do that". The first half was already untrue of the run
half, whose libraries ship `wrangler-deploy` and `terraform-apply`;
after this proposal it is untrue by design. What replaces it:

- relmap decides from declarations and history, and every deciding
  verb runs with no network and no credential;
- relmap changes an account only under `deliver apply`, only for an
  environment whose map permits it, only by commands the map and its
  libraries declare;
- relmap still does not tag, commit or push.
