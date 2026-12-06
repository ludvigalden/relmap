# Credentials

An action that needs a credential names it; a repository says where
its value comes from; relmap hands the value to the action's tasks
through their environment and keeps it out of everything it prints.
Nothing in a committed map holds a value.

## Declaring

```kdl
tool wrangler {
    secret-name CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID
    login "~/.config/.wrangler/config/default.toml" {
        hint "wrangler login"
    }
}
action wrangler-deploy kind=run tool=cloudflare.wrangler {
    label remote
    network #true
    secret CLOUDFLARE_API_TOKEN
    secret CLOUDFLARE_ACCOUNT_ID {
        optional #true
    }
    run "wrangler" "deploy"
}
```

| Node (on an action)                   | Means                                                                                                                                                                                                                                                                                                   |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `secret NAME`                         | the action's tasks receive the value of `NAME` in the variable `NAME`. A task whose required secret no source yields, and whose tool keeps no login, is a `credentials-missing` skip                                                                                                                    |
| `secret NAME { optional #true }`      | the task runs without it when no source yields it; the variable is then not set                                                                                                                                                                                                                         |
| `secret NAME { as file }`             | the value is written to a file only the user can read (mode 0600) in a directory of the task's own, on `/dev/shm` where it exists, else in the run's scratch; `NAME` holds the file's path. The file is removed when the task ends, when the run is interrupted too, and never kept by `--keep-scratch` |
| `secret "PATTERN" { optional #true }` | a pattern over names (`*` any run of characters, `CARGO_REGISTRIES_*_TOKEN`): the task receives every variable of the caller it matches, each as an optional secret, redacted, and withheld from every task that does not declare it; a pattern declared required is `RELMAP-RUN031`                    |
| `secrets-of NS.ACTION`                | the tasks also receive every secret the named action receives once its `configure`s apply (not those it takes through a `secrets-of` of its own), bindings and all; a `secret` of the action's own of the same name wins. Two actions of one credential set declare it once                             |

| Node (on a tool)                | Means                                                                                                                                                                                                                                  |
| ------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `secret-name NAME…`             | the variables the tool reads credentials from: withheld from every task of an action that does not declare them                                                                                                                        |
| `login PATH { hint "COMMAND" }` | where the tool keeps a login of its own (`~/` is the home directory; a relative path is read from the repository root); while one exists, a required secret no source yields is no reason to skip. The hint is said when it is missing |

`configure` adds to both: `configure NS.ACTION { secret NAME }` gives
an action a secret (one of the same name is replaced), and `configure
NS.TOOL { secret-name NAME; login PATH { … } }` adds to a tool's.

A secret never reaches a command line. No placeholder expands to a
value: `{secret.NAME}` and `{env.NAME}` anywhere a placeholder is read,
and a shell in an action's command line that expands a secret the
action receives as a value (`"sh" "-c" "tool --token $NAME"`), are
`RELMAP-RUN030`. Whatever route a value takes otherwise (a variable
read from a file that holds it), a task whose arguments carry a known
value is not started: it is an error, `secret-in-argv`
(`RELMAP-RUN030`). A value `{capture.ACTION.KEY}` takes from the output
of an action that declares a secret is redacted before any other task
reuses it.

## Sources

Every name is looked for in the caller's environment unless a map
binds it:

```kdl
// map (committed): where the token is looked for, in order
secret CLOUDFLARE_API_TOKEN {
    from env
    from cf-profile
}

// map.local (this machine): replaces the map's list for the name
secret CLOUDFLARE_API_TOKEN {
    dotenv "~/.config/deploy/cloudflare.env"
    from security.vault "cloudflare/token"
}
```

A source's one main argument can follow its name: `from security.op
"op://Deploy/Cloudflare/credential"` is `from security.op { arg ref
"op://Deploy/Cloudflare/credential" }`, since `security.op` names
`ref` its positional arg. A repository that keeps its credentials in
one store binds each name in two lines, and the one credential a
machine or a CI job is then given is the store's own:

```kdl
secret CLOUDFLARE_API_TOKEN {
    from env
    from security.op "op://Deploy/Cloudflare/credential"
}
secret FORGE_API_TOKEN {
    from env
    from security.op "op://Deploy/Atlassian/credential"
}
```

With `OP_SERVICE_ACCOUNT_TOKEN` set (a 1Password service account that
reads the vault), `op` signs in with it; without, it uses the account
`op signin` keeps. Either way `op` is fetched by its recipe where the
host has none. `op` keeps an encrypted cache of what it read, with its
daemon, under `TMPDIR`, and the library gives it one per user (`cache
daemon env=TMPDIR scope=user`) in place of the private one every other
task gets: with a service account, whose reads count against the
account's daily limit, a cold read costs two requests and a warm one
none, so a run's second credential from a vault, and the next run's,
costs nothing.

| In `secret NAME { … }`             | Looks in                                                                                                                                                                                                                                                                               |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `from env`                         | the caller's environment                                                                                                                                                                                                                                                               |
| `dotenv "FILE"`                    | a dotenv file (`NAME=VALUE` lines, `export` and quotes allowed): from the repository root, absolute or `~/`. One inside the repository must be ignored by git (`RELMAP-RUN032`)                                                                                                        |
| `from SOURCE { arg NAME "VALUE" }` | a `secret-source`: the repository's own by its name, a library's as `NS.NAME`; each `arg` is `{arg.NAME}` in its command and the value of its `var NAME`                                                                                                                               |
| `from SOURCE "VALUE" { … }`        | the same, `VALUE` given as the arg the source names `positional`; giving that arg again as `arg` is `RELMAP-RUN031`, and so is a value after a source that names none, or after `env`                                                                                                  |
| `from helper "PROGRAM" "ARG"…`     | a credential helper: the command as written, run from the repository root; its standard output, trimmed of white space at both ends, is the value. One that exits non-zero, times out, is not on `PATH` or prints nothing but white space yields nothing, and the next source is tried |

The first that yields a value stands. A binding under `map.local/`
replaces the committed one for that name, so a machine chooses its own
store without the map naming it.

A credential helper is a command a machine already has that prints
one credential, where no source of a library fits or a `secret-source`
would be one line:

```kdl
// map.local (this machine)
secret NPM_TOKEN {
    from env
    from helper "pass" "show" "registry/npm"
    from helper "./scripts/token.sh" "{name}"
}
```

`helper` is no source a repository may declare, takes no `arg` and
needs a program (`RELMAP-RUN031`); only `helper` takes arguments after
its first value. Its arguments expand `{name}` and `{repo}` as a
source's command does, and it runs as a `secret-source` with no tool
does: with the caller's environment less the credentials withheld, for
at most 60 seconds, its standard error redacted, once per run for one
command line. Its value is redacted like every secret's.

```kdl
secret-source cf-profile tool=cloudflare.cf {
    network #true
    timeout "2m"
    env CLOUDFLARE_ACCOUNT_ID "{arg.account}"
    run "cf" "accounts" "tokens" "create" "--profile" "{var.profile}" … {
        format json
        value "/value"
        handle "/id"
    }
    expires "/expires_on" {
        min-left "60s"
    }
    release "sh" "-c" "read -r id && exec cf accounts tokens delete \"$id\" --force" {
        stdin handle
    }
    var profile {
        default "default"
    }
}
```

| In `secret-source NAME tool=NS.T { … }` | Means                                                                                                                                                                                                                                                                                                                                       |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `positional NAME`                       | the arg a binding may give right after the source's name, `from SOURCE "VALUE"`; the command must read `{arg.NAME}` (`RELMAP-RUN031`)                                                                                                                                                                                                       |
| `run PROGRAM ARG… { format … }`         | the command whose standard output is the value: `format value` (the output, less one trailing line break; the default), `format dotenv` (`NAME=VALUE` lines: every name it prints, from one run), `format json` with `value "/POINTER"` and optionally `handle "/POINTER"` (JSON pointers)                                                  |
| `expires "/POINTER" { min-left "60s" }` | json: when the value stops working (RFC 3339, or seconds since the epoch); a value with less than `min-left` to live is not taken, and the next source is tried                                                                                                                                                                             |
| `release PROGRAM ARG… { stdin handle }` | run once when the run ends, and when it is interrupted (SIGINT, SIGTERM, SIGHUP), for what the source yielded; `stdin handle` or `stdin value` hands it the handle or the value on standard input, never in its arguments. A release that fails is `RELMAP-EXE031`, a warning                                                               |
| `batch KIND PROGRAM ARG…`               | reads many bindings with one command: `op-item` groups `op://VAULT/ITEM/…` references by vault and item, runs the command once per item with `{batch.vault}` and `{batch.item}`, and takes each field from the JSON it prints. A binding it cannot settle runs `run`. Needs `positional`, `format value` and no `release` (`RELMAP-RUN031`) |
| `var NAME { default "V" }`              | `{var.NAME}`: the binding's `arg NAME`, else the default                                                                                                                                                                                                                                                                                    |
| `env NAME "VALUE"`                      | set for the command and its release; placeholders allowed                                                                                                                                                                                                                                                                                   |
| `network #true`                         | under `--offline` the source is skipped, and the next tried                                                                                                                                                                                                                                                                                 |
| `timeout "30s"`                         | how long the command, and its release, may run (default 60s)                                                                                                                                                                                                                                                                                |

A source's command and release expand `{name}` (the secret being
resolved), `{repo}`, `{arg.NAME}` and `{var.NAME}`. They run with the
caller's environment as a task does, less the credentials withheld,
but for the variables their own tool reads (its `secret-name`), other
than the one being resolved. Their standard output is never shown;
what they print on standard error is redacted.

Resolution is lazy: a name is resolved when the first task that needs
it is about to start, once per run, and held in memory only. A source
runs once per run for one set of arguments, and a batch once per
group; a source that releases nothing is shared by every run of one
relmap process, so the forms of one `relmap deploy` command (each
deployment's probe, plan and apply) read a credential once between
them. Nothing is kept on disk or past the process. `relmap plan`
resolves nothing; a deploy command resolves what the forms it runs
receive.

A form names the secrets of its action it receives with `secrets
NAME…` (a pattern matches as in `secret`); `secrets` with no name
receives none. Without it a form receives every secret of its action.
Each secret is resolved only when a task that receives it starts, so
a probe that reads one token resolves that one:

```kdl
action deliver kind=deploy tool=cloudflare.wrangler {
    probe "sh" "scripts/probe.sh" "{deploy.line}" {
        secrets CLOUDFLARE_API_TOKEN CLOUDFLARE_ACCOUNT_ID
    }
    apply "sh" "scripts/deploy.sh" "{deploy.line}"
    secrets-of app.deploy
}
```

A name a form's `secrets` gives that its action does not receive is
`RELMAP-RUN031`.

### What a run costs

A run counts every command its sources ran: one per batch group, one
per `op read` or other source command, cached ones not again. When
any ran, the run notes it (`secret sources ran N command(s) for M
read(s): …`, the costliest first), `--json`'s summary carries
`secret_sources` (`{"commands":N,"budget":B,"over":BOOL,"reads":[{"source":…,"read":…,"commands":…,"names":[…]}]}`,
names and references only, never a value), and so does each `relmap
deploy` document. A map sets a budget:

```kdl
repo app {
    secret-budget 40
}
```

A run whose sources ran more commands than the budget warns
(`RELMAP-EXE094`), naming the costliest reads; the warning changes no
verdict. A 1Password service account's requests count against the
whole account's daily limit, so the budget is the map's say in how
much of that limit one run may take.

The libraries ship sources as data: `security.op` (`from security.op
"op://…"`, positional `ref`; each item a run needs is read once with
`op item get ITEM --vault VAULT --format json`, and each field taken
from it as `op read` would print it: names and IDs, case ignored, a
section where the reference names one. A reference with a query
(`?attribute=otp`), one naming a file, one whose field several fields
match or that only a field in a section the reference does not name
matches, and a field that is not text are read by `op read` alone. A
missing item or field is remembered for the run, and not asked for
again), `security.sops` (a
SOPS file decrypted as dotenv, positional `file`), `security.vault`
(`vault kv get`, positional `key`, vars `mount` and `field`), `cloud.gcloud-token` (`gcloud auth print-access-token`)
and `cloudflare.cf-profile` (an account token minted through the cf
login, `arg account` and `arg policies`, revoked when the run ends).

## Exposure

A task receives the secrets its action declares, under `--env inherit`
and `--env clean` alike. Under `--env inherit` every other declared
secret, every tool's `secret-name` and every name matching a `withhold`
pattern is removed from its environment. The core library withholds
`*_TOKEN`, `*_TOKENS`, `*_SECRET`, `*_SECRET_KEY`, `*_SECRETS`,
`*_API_KEY`, `*_APIKEY`, `*_ACCESS_KEY`, `*_ACCESS_KEY_ID`,
`*_PRIVATE_KEY`, `*_PASSWORD`, `*_PASSWD`, `*_PASSPHRASE`,
`*_CREDENTIALS`, `*_LICENSE_KEY`, `*_CLIENT_SECRET` and `*_PAT`; a
library or a map adds its own (`withhold "TF_TOKEN_*"`). The run notes
how many variables it withheld, and which. `--env-allow NAME` passes a
name anyway, in both modes: a token an `.npmrc` reads as `${NPM_TOKEN}`
during an install. Tool probes and recipes are withheld from alike.

The cloud logins of a CI job leave their credentials in the
environment, and the core patterns withhold them from every task whose
action does not declare them: `AWS_ACCESS_KEY_ID`,
`AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN` match `*_ACCESS_KEY_ID`,
`*_ACCESS_KEY` and `*_TOKEN`; `GOOGLE_APPLICATION_CREDENTIALS` matches
`*_CREDENTIALS`; `ACTIONS_ID_TOKEN_REQUEST_TOKEN`, which the OIDC
providers of terraform's azurerm and aws read, matches `*_TOKEN`. The
terraform library's deploy actions declare these credentials by name,
each optional: AWS's three; `GOOGLE_APPLICATION_CREDENTIALS`,
`GOOGLE_CREDENTIALS`, `GOOGLE_OAUTH_ACCESS_TOKEN` and
`CLOUDSDK_AUTH_ACCESS_TOKEN`; the azurerm provider's
`ARM_CLIENT_SECRET`, `ARM_CLIENT_CERTIFICATE`,
`ARM_CLIENT_CERTIFICATE_PASSWORD`, `ARM_OIDC_TOKEN`, `ARM_ACCESS_KEY`
and `ARM_SAS_TOKEN`; and `ACTIONS_ID_TOKEN_REQUEST_TOKEN` and
`ACTIONS_ID_TOKEN_REQUEST_URL`. The cloud library's declare their own
cloud's, and `kubernetes.helm-deploy` those its clusters' exec plugins
read (`reference/run_libraries.md`). The region, project, profile and
ids a login exports beside them (`AWS_REGION`, `CLOUDSDK_CORE_PROJECT`,
`ARM_SUBSCRIPTION_ID`, `AZURE_CLIENT_ID`) are settings: no library
declares them, so they reach every task as they are, unmasked, and an
argument may carry their values. `KUBECONFIG` is declared by
`kubernetes.helm-deploy` and by every cluster client of the
kubernetes library, each optional: an exported one reaches the cluster
it names, not the default kubeconfig under `HOME`, and without one
they run as they are. A map adds others with `configure`
(`reference/deployments.md`). A value of six characters or more under
a declared or withheld name is masked wherever relmap shows it, on
stdout as on stderr, in a deploy's output, a probe's `detail` and a
prepared plan's `plan.txt`; a map that declares a name that holds a
setting has that setting masked, and refused in arguments, too.

Isolation covers credentials in the environment only. `HOME` passes in
both modes, so what lies under it (`~/.aws`, `~/.npmrc`, a CLI's
login) stays readable by every task.

Every value relmap knows — each resolved secret, and what the caller's
environment holds under a withheld name — is replaced by `***`
wherever relmap shows it: captured output, output shown as it comes (a
value split across two writes too), findings, records, `plan`, notes
and errors. Each value of six characters or more is matched as it is,
JSON-escaped, URL-encoded, in hex, in base64 (alone, or after a user
name and a colon, as HTTP basic credentials carry it), and each line
of a multi-line value on its own. An interactive task owns the
terminal and is not redacted. `plan --json` gives each task's secrets
by name, with where each is looked for, never a value.

## Missing credentials

A task whose required secret no source yields, and whose tool keeps no
login, is a prominent `credentials-missing` skip (`RELMAP-EXE030`) that
names the secret, every source tried and why it yielded nothing, and
the tool's login hint. It withholds the verdict, as `network-denied`
does; `--allow-skip credentials-missing` lists it without withholding.

An action in effect that check, fix or test would run (a generate,
typecheck, format, lint or test action) that requires a secret and
carries no `label` is `RELMAP-RUN033`, a warning: a plain run would
need credentials. Credentialed actions are
`kind=run`, which run only when named, or carry a label (`remote`,
`publish`) that `--with` asks for.

## Diagnostics

| Code          | Level   | Condition                                                                                                                                                                                           |
| ------------- | ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RELMAP-RUN030 | error   | a placeholder or a shell expansion would put a secret's value into a command line; at run time, an argument carries one                                                                             |
| RELMAP-RUN031 | error   | a secret, source or binding cannot be carried out as written (a pointer its format does not read, an unknown source, an argument missing or not read, a name bound twice, a helper with no program) |
| RELMAP-RUN032 | error   | a dotenv file of a binding lies in the repository and git does not ignore it                                                                                                                        |
| RELMAP-RUN033 | warning | an action in effect that check, fix or test would run requires a secret and carries no label                                                                                                        |
| RELMAP-EXE030 | error   | `credentials-missing`                                                                                                                                                                               |
| RELMAP-EXE031 | warning | a source's release failed: what it minted may still be valid                                                                                                                                        |
| RELMAP-EXE094 | warning | the run's secret sources ran more commands than the map's `secret-budget`; it names the costliest reads                                                                                             |
