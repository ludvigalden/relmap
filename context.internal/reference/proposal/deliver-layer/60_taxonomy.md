# Repository kinds

Delivery must serve more than two repositories. The first draft
listed eight kinds and what each "needs"; it did not say which the
first version covers. This revision does, and separates two things
the draft ran together: what the **model** must be able to express,
because the shape of desired state depends on it, and what the first
version must **do**, which only has to cover repositories that
exist.

| #   | Kind                                     | Fleet example      | Model expresses it                                                       | First version does it                    |
| --- | ---------------------------------------- | ------------------ | ------------------------------------------------------------------------ | ---------------------------------------- |
| 1   | Single delivered service                 | MBK, nearly        | one line, one target, one environment                                    | yes                                      |
| 2   | Multi-service platform, two environments | Skerry             | many lines, runtime edges, bindings, a prerelease channel                | yes                                      |
| 3   | Policy-heavy platform, production only   | Stadga             | one channel, attributes on bindings, `apply executed`                    | yes                                      |
| 4   | Library fleet                            | kdlith, ctxmod     | nothing: no delivery is declared                                         | yes, by doing nothing                    |
| 5   | Static front with edge functions         | MBK's web front    | an artifact of one component shipped by another's target (`ships` edges) | yes, where the library's steps cover it  |
| 6   | Data- and schema-heavy                   | none               | `migrations` inputs with `ordering before=code`; contracts as inputs     | migrations only                          |
| 7   | Mixed-language monorepo                  | webprobe, uiforge  | several lines over different ecosystems, all SemVer                      | nothing to do: these publish, not deploy |
| 8   | Infrastructure-defined                   | Skerry's Terraform | a `topology` input and named-only actions                                | no                                       |

Notes on the rows that changed:

- **Kind 1 must stay cheap.** A single service declares one line, one
  target, one environment and no binding. If its first plan needs
  anything beyond that, delivery has grown teeth for the wrong
  repository. MBK is the test: three Workers, deployed today by
  scripts that take nothing from relmap.
- **Kind 4 is a negative requirement** and is checked as one: a
  repository whose map declares no delivery imports no platform
  library, provisions nothing for delivery, and every other verb of
  relmap behaves as it did before delivery existed.
- **Kind 7 lost its motivating case.** The first draft derived
  "per-ecosystem version schemes" from Stadga. That code is a
  dependency rule (`51_case-stadga.md`). The mixed-language
  repositories in the fleet release SemVer lines and deliver nothing.
- **Kind 8 is decided for now.** Skerry gates its two Terraform
  environments but does not deliver them: they sit at `0.0.0` under
  "not covered". Terraform environments are not lines. A stack is a
  `topology` input whose change reaches the components bound through
  it; applying it is a named-only action. Drift between a stack and
  an account surfaces through the observation of resources.
  Whether plan-and-apply of infrastructure ever becomes a delivery is
  `90_open-questions.md`, question 8.

## The second axis: platforms

Which platforms a repository delivers to varies independently of its
kind. `62_platforms.md` says what of that axis the model carries.

## What the model must never assume

Collected from the rows above, as the checks a reviewer applies to
any change to desired state:

- that a line has two channels, or one;
- that a repository has one platform, or one account;
- that a delivered component has bindings;
- that every binding has a readiness check;
- that an environment may be applied by relmap;
- that a delivery's version label equals what another environment
  shows for the same build.
