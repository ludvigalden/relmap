# Adapters

The first draft's generality principle said providers are map data,
never code, and that no provider vocabulary may sit in a binary. It
then planned to port one platform's readiness logic, command wrappers
and configuration generators into that binary. Both cannot hold.

The principle is kept and made structural. **Ruled.**

- **Kinds are data.** A platform's kinds — of target, artifact,
  binding and resource — are declared in a library, the way component
  kinds are today.
- **Behaviour is an adapter's.** Everything that knows what a
  platform's command prints lives in one adapter binary per platform.
- **The engine and relmap hold neither.** No platform's name, kind or
  command appears in the engine or in relmap's model crates.

relmap does not meet the third point today: its schema's target kinds
are a closed list that includes `cloudflare-worker`, and its model
carries a hand-written scan of Terraform text
(`72_prerequisites.md`, items 3 and 4).

## The protocol

An adapter is a program the engine starts with one operation name,
writes JSON lines to, and reads JSON lines from. relmap already uses
this pattern for test engines (its case protocol); the adapter
protocol follows it, down to the opening `hello` record that carries
the protocol version.

| Operation  | Input                                      | Output                                                                                              | Effect         |
| ---------- | ------------------------------------------ | --------------------------------------------------------------------------------------------------- | -------------- |
| `describe` | nothing                                    | the kinds it handles, the binding kinds it can check, and per effect class the secrets it reads     | `offline`      |
| `observe`  | deliveries and the resources they bind     | per delivery: the live build and version, what is staged, or `absent` or `unknown`; resource states | `observe`      |
| `check`    | a delivery, its bindings, the observations | findings                                                                                            | `offline`      |
| `steps`    | a delivery, its outcome, the observation   | steps, each with a phase, an effect class, the command as it would be shown, and a rehearsal form   | `offline`      |
| `run`      | one step                                   | its result                                                                                          | the step's own |

Rules the engine holds every adapter to:

- An operation never exceeds the effect class the table gives it. A
  step declares its own class, and the engine starts a `mutate` step
  only inside `apply`.
- An adapter receives only the secrets `describe` lists for the
  effect class of the operation being run.
- `check` is pure: the same inputs give the same findings. That is
  what lets a recorded observation stand in for an account in every
  fixture case, and what Skerry's tool already did when it filled one
  structure from either a snapshot or live probes.
- An observation's payload beyond the common members is the
  adapter's own. The account-layout and state-snapshot formats the
  two repositories already read become the Cloudflare adapter's
  payload, unchanged at first.

The protocol is not declared stable until a second real adapter
exists. Until then the engine and the one adapter are released
together.

## What an adapter owns

- Observation of deliveries and resources.
- The semantics of every readiness check for its binding kinds.
- The steps of each outcome, and running them.
- Its platform's command lines, wrapped as it sees fit.
- Packaging and rendering.
- Outside the protocol, generators over the graph document — a typed
  environment, a local stack — declared in its library as ordinary
  `generate` actions that `relmap check` and `relmap fix` run like
  any other.

What it does not own: order, version choice, the gate's fail-closed
rules, permission, the journal.

## Rendering has two halves

The repositories' generators mix two things that the run half treats
very differently.

- **Pure generation** is a function of the graph document alone: the
  typed environment file, the local emulation stack. These are
  `generate` actions with committed or drift-checked outputs. They
  run on every `relmap check`, so they must stay offline.
- **Deploy configuration** needs facts from the account, such as the
  resource identifiers Skerry reads from `terraform output`. That is
  a `render` step in a plan, with effect `observe`, and its output is
  never committed.

## The first adapter and the fixture adapter

The first real adapter is `deliver-cloudflare`: the readiness
semantics of Skerry's tool, the delivery legs of both, the command
wrapper, the generators.

The second adapter exists from the first day and is not real: a
platform no repository uses, with invented kinds, scripted entirely
by the stub tool. Every engine fixture case runs against it and only
against it. The engine's suite therefore cannot pass if the engine
has learned a real platform's vocabulary, which is how the
generality principle is enforced rather than stated
(`80_verification.md`).
