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

## Effect classes

**Ruled.** Every adapter operation and every step has one of three
effect classes:

| Class     | May                                | Needs                 |
| --------- | ---------------------------------- | --------------------- |
| `offline` | read the repository and its inputs | nothing               |
| `observe` | also read the account              | read-only credentials |
| `mutate`  | also change the account            | write credentials     |

The engine's verbs are bounded by class: `status`, `ready` and `plan`
never start a `mutate` step; only `apply` does.

## The apply permission

**Ruled** as a mechanism; which environments get which value is
**recommended** below. Each environment declares, in the map, how
its plans are carried out:

- `apply listed` — the default. `plan` lists every step with the
  command a person would run. `apply` refuses. This is Skerry's
  posture.
- `apply executed` — `apply` runs the steps. This is Stadga's
  posture.

The permission is declared state: changing it is a reviewed commit,
it appears in the manifest, and the engine cannot be argued out of it
by a flag.

**Recommended:** Stadga's production is `executed` from its
migration, because that is what its tool does today and anything
less is a regression. Skerry's environments stay `listed` until the
Cloudflare adapter's observation has been exercised against its
accounts, and move to `executed` in a change of their own.

## Consent

No prompt, no `--yes`. An apply is consented to by four things that
must all hold:

1. the environment's declared permission;
2. the verb `apply`, given a plan file — the same bytes a person
   could have read;
3. a named operator, recorded in the journal;
4. write credentials, which only the apply action receives.

The fourth is the one a flag cannot fake, and relmap already
provides it.

## Credentials

**Ruled.** The layer mints nothing and stores nothing. It is hosted
by `relmap run`, and relmap's run half already does all of it:

- The layer's library declares two actions. `deliver.plan` declares
  the read secrets; `deliver.apply` declares the write secrets and
  carries a label a plain run never selects. relmap withholds a
  secret from every task whose action does not declare it, so a plan
  cannot hold a write token.
- Sources, lifetimes and revocation are the repository's
  `secret-source` bindings. `cloudflare.cf-profile` already mints an
  account token under given policies and revokes it when the run
  ends, on interrupt too. Skerry's own minting code is deleted, not
  ported.
- Redaction of everything shown, and the refusal of a secret in an
  argument vector, are the run half's.

Inside the engine, each adapter invocation receives only the secrets
its `describe` lists for the operation's effect class.

What the run half does not yet give a mutating action is tracked as
`72_prerequisites.md`, item 8: nothing marks an action as mutating,
so nothing today keeps one from being reused, run speculatively, or
killed five seconds into an interrupt.

## Before an apply

The engine reads no git. The checks that do are relmap's, and the
apply action declares them as what it needs first: the tree is
clean, `relmap coverage` passes, `vet` passes. An apply therefore
starts from a tree relmap has judged, and the engine's own refusal
of a dirty or unknown tree is the second lock, not the first.

## What a plan proves

Stated so nobody reads more into a green plan than is there:

- the declarations are consistent and the manifest is complete;
- every artifact a step needs exists, with the build the manifest
  names;
- readiness held when the account was observed;
- each step's rehearsal form, where it has one, succeeded.

It does not prove a `mutate` step will succeed. The first apply of
each kind of step against a real account is a deliberate act by an
operator and is recorded as such (`80_verification.md`).

## What changes about relmap's identity

Nothing that was true stops being true. relmap's decision half reads
declarations and history and writes files. relmap's run half runs
what a map declares, when it is named. The layer adds a tool that
maps can declare. The one statement that has to go is the one that
was never accurate: that the ecosystem as a whole mutates nothing.
Stadga's tool already does.
