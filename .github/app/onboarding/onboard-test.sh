#!/usr/bin/env bash
# Drives onboard.sh against the fakes beside it: a gh keeping a tiny
# GitHub in a JSON file, and an openssl that signs with a digest. One
# world holds a repository for each case; a run over it, a re-run, an
# explicit re-request, a dry run and the usage errors follow. Then,
# where openssl is on PATH, a run with the real openssl and a key made
# for the test checks the App's JWT. Needs jq and python3; talks to
# nothing. Prints one line per case and exits nonzero when one fails.
#
# The conditions handed to check are single-quoted, expanded when it
# evals them; the variables they read are set for them alone.
# shellcheck disable=SC2016,SC2034
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
# KEEP_WORK=1 keeps the scratch directory, to look at a failed case.
trap '[ -n "${KEEP_WORK:-}" ] && echo "kept $work" >&2 || rm -rf "$work"' EXIT
failed=0
cases=0

check() {
  local what="$1"
  shift
  cases=$((cases + 1))
  if "$@"; then
    echo "$what: ok"
  else
    echo "$what: FAIL"
    failed=1
  fi
}

# A fake that cannot run would let the real tool answer: stop first.
for fake in gh openssl; do
  [ -x "$here/fakes/$fake" ] || {
    echo "the fake $here/fakes/$fake is not executable" >&2
    exit 2
  }
done
real_openssl="$(command -v openssl || true)"
mkdir -p "$work/bin" "$work/bin-real"
ln -s "$here/fakes/gh" "$work/bin/gh"
ln -s "$here/fakes/openssl" "$work/bin/openssl"
ln -s "$here/fakes/gh" "$work/bin-real/gh"

export FAKE_GH_STATE="$work/state.json" FAKE_GH_LOG="$work/log" FAKE_GH_JWT="$work/jwts"
export APP_ID=4242 APP_KEY="fake-app-key" GITHUB_REPOSITORY=ludvigalden/relmap
unset BRANCH GITHUB_API_URL FAKE_GH_FAIL FAKE_GH_FORBID

# A stand-in for the caller workflow, so the cases do not hang on the
# one committed beside onboard.sh; that one is checked on its own last.
# Its expressions open with ${{, which is no placeholder.
cat >"$work/template.yml" <<'EOF'
name: relmap
on:
  push:
    branches: [main]
  pull_request:
concurrency:
  group: ${{ github.workflow }}-${{ github.ref }}
jobs:
  relmap:
    uses: ludvigalden/relmap/.github/workflows/relmap.yml@v0
    with:
      app-id: "{{app-id}}"
    secrets: inherit
EOF
export TEMPLATE="$work/template.yml"

edit() {
  jq "$@" "$FAKE_GH_STATE" >"$FAKE_GH_STATE.new"
  mv "$FAKE_GH_STATE.new" "$FAKE_GH_STATE"
}

world() {
  echo '{"installations": [], "repos": {}, "next": 100}' >"$FAKE_GH_STATE"
}

# installation ID LOGIN TYPE [suspended]
installation() {
  edit --argjson id "$1" --arg login "$2" --arg type "$3" --arg s "${4:-}" \
    '.installations += [{id: $id, account: {login: $login, type: $type},
       suspended_at: (if $s == "" then null else "2026-11-01T00:00:00Z" end)}]'
}

# repo NAME INSTALLATION [JQ-OBJECT]: the object's `files` make the
# default branch, `branch_files` add the onboarding branch on top of
# them; its other keys (archived, fork, empty, pulls, secrets,
# org_secrets, secrets_forbidden) go to the fake as they are.
repo() {
  edit --arg name "$1" --argjson inst "$2" "
    (.installations[] | select(.id == \$inst) | .account.type) as \$type
    | .repos[\$name] = ({installation: \$inst, owner_type: \$type, default_branch: \"main\",
        pulls: [], secrets: {}, org_secrets: [], files: {}} + (${3:-{\}}))
    | .repos[\$name] |= (.refs = {(.default_branch): (\$name + \"-c0\")}
        | .trees = {(\$name + \"-c0\"): .files}
        | if .branch_files then
            .refs[\"relmap/onboard\"] = (\$name + \"-c1\")
            | .trees[\$name + \"-c1\"] = (.files + .branch_files)
          else . end
        | del(.files, .branch_files))"
}

MAP='"map/repo.kdl": "repo r {}\n"'
CI='".github/workflows/ci.yml": "jobs:\n  check:\n    steps:\n      - uses: ./.github/actions/setup-relmap\n"'
# A reusable workflow that names its caller form in a comment, as
# relmap's own might: setup-relmap still makes it relmap's own.
REUSABLE='".github/workflows/relmap.yml": "# call it as ludvigalden/relmap/.github/workflows/relmap.yml@v0\non: workflow_call\n"'
CALLER='".github/workflows/relmap.yml": "jobs:\n  relmap:\n    uses: ludvigalden/relmap/.github/workflows/relmap.yml@v0\n"'

# run ARGS...: onboard.sh over the world, with the fakes on PATH.
run() {
  : >"$FAKE_GH_LOG"
  code=0
  PATH="$work/bin:$PATH" "$here/onboard.sh" "$@" >"$work/out" 2>"$work/err" || code=$?
}

line() {
  grep -qxF "$1" "$work/out"
}

# An onboarded line: $1 the repository, $2 how its key is arranged.
onboarded() {
  grep -Eqx "onboarded $1: https://github.com/$1/pull/[0-9]+ \\($2\\)" "$work/out"
}

pull() {
  jq -r --arg r "$1" --arg f "$2" '[.repos[$r].pulls[] | select(.state == "open")][0][$f] // empty' "$FAKE_GH_STATE"
}

branch_file() {
  jq -r --arg r "$1" '.repos[$r] | .trees[.refs["relmap/onboard"] // ""]?[".github/workflows/relmap.yml"] // empty' "$FAKE_GH_STATE"
}

secret() {
  jq -r --arg r "$1" '.repos[$r].secrets.RELMAP_APP_KEY // empty' "$FAKE_GH_STATE"
}

logged() {
  grep -Eq "$1" "$FAKE_GH_LOG"
}

# The world: a repository per case, over a personal account, an
# organization, a suspended installation, and one with more
# repositories than one page holds.
world
installation 1 octo User
installation 2 tern-org Organization
installation 3 gull User suspended
installation 4 big User
# The first repository listed fails, so the ones after it show that a
# failure stops nothing.
repo octo/aaa-broken 1 "{files: {$MAP}}"
repo octo/tern 1 "{files: {$MAP}}"
repo octo/trunk 1 "{files: {$MAP}, default_branch: \"trunk\"}"
repo octo/plain 1 '{files: {"README.md": "plain\n"}}'
repo octo/mapfile 1 '{files: {"map": "not a directory\n"}}'
repo octo/relmap 1 "{files: {$MAP, $CI, $REUSABLE}}"
repo octo/called 1 "{files: {$MAP, $CALLER}}"
repo octo/foreign 1 "{files: {$MAP, \".github/workflows/relmap.yml\": \"on: push\\n\"}}"
repo octo/open 1 "{files: {$MAP}, pulls: [{number: 1, head: \"relmap/onboard\", base: \"main\", state: \"open\", merged_at: null}]}"
repo octo/gone 1 "{files: {$MAP}, pulls: [{number: 1, head: \"relmap/onboard\", base: \"main\", state: \"closed\", merged_at: null}]}"
repo octo/merged 1 "{files: {$MAP}, pulls: [{number: 1, head: \"relmap/onboard\", base: \"main\", state: \"closed\", merged_at: \"2026-11-01T00:00:00Z\"}]}"
repo octo/half 1 "{files: {$MAP}, branch_files: {}, secrets: {RELMAP_APP_KEY: \"stored before\"}}"
repo octo/attic 1 "{files: {$MAP}, archived: true}"
repo octo/fork 1 "{files: {$MAP}, fork: true}"
repo octo/void 1 '{empty: true}'
repo octo/locked 1 "{files: {$MAP}, secrets_forbidden: true}"
repo tern-org/shared 2 "{files: {$MAP}, org_secrets: [\"OTHER\", \"RELMAP_APP_KEY\"]}"
repo tern-org/unshared 2 "{files: {$MAP}, org_secrets: [\"OTHER\"]}"
repo gull/nest 3 "{files: {$MAP}}"
for n in $(seq -w 1 101); do
  repo "big/a$n" 4 "{files: {$MAP}, archived: true}"
done
repo big/last 4 '{files: {}}'
cp "$FAKE_GH_STATE" "$work/world.json"

# A run over it, with the PUT of octo/aaa-broken's file failing.
FAKE_GH_FAIL='^PUT repos/octo/aaa-broken/' run
unset FAKE_GH_FAIL
check "a run with a failed repository exits 1 (exit $code)" [ "$code" = 1 ]
check "the failed repository says why" line "failed octo/aaa-broken: could not write .github/workflows/relmap.yml on relmap/onboard"
check "with exactly one annotation, naming the fix" eval \
  '[ "$(grep -c "^::error" "$work/err")" = 2 ] && grep -q "^::error title=onboard::octo/aaa-broken: .*: re-run; the steps already done are kept and reused$" "$work/err"'
check "the repositories after it still run" onboarded octo/tern "stored the App's key as its Actions secret RELMAP_APP_KEY"

# A fresh personal repository: key, branch, file and pull request.
check "a personal repository gets the App's key as its secret" [ "$(secret octo/tern)" = "fake-app-key" ]
check "through gh secret set, with its installation's token" logged '^secret set RELMAP_APP_KEY --repo octo/tern --app actions as=ghs_1$'
check "the branch starts at the default branch's head" \
  [ "$(jq -r '.repos["octo/tern"].refs["relmap/onboard"]' "$FAKE_GH_STATE")" != "null" ]
# A placeholder is a {{ that is not the ${{ of an expression.
placeholder='(^|[^$])[{][{]'
check "the file carries the App's ID" eval 'branch_file octo/tern | grep -qx "      app-id: \"4242\""'
check "and no placeholder, its expressions kept" eval \
  '! branch_file octo/tern | grep -Eq "$placeholder" && branch_file octo/tern | grep -qF "\${{ github.ref }}"'
check "the file is the template, otherwise unchanged" eval \
  '[ "$(branch_file octo/tern)" = "$(sed "s/{{app-id}}/4242/" "$TEMPLATE")" ]'
check "a repository releasing from another branch gets that branch in the file" eval \
  'branch_file octo/trunk | grep -qx "    branches: \[\"trunk\"\]"'
check "and the file is otherwise the template" eval \
  '[ "$(branch_file octo/trunk | grep -v "^    branches: ")" = "$(sed "s/{{app-id}}/4242/" "$TEMPLATE" | grep -v "^    branches: ")" ]'
check "and its pull request goes to that branch" [ "$(pull octo/trunk base)" = trunk ]
check "the pull request goes from relmap/onboard to main" \
  [ "$(pull octo/tern head) $(pull octo/tern base)" = "relmap/onboard main" ]
check "its title names the change" [ "$(pull octo/tern title)" = "Add relmap's workflow" ]
body="$(pull octo/tern body)"
check "its body says what merging does" grep -qF "**Merging** is the opt-in" <<<"$body"
check "and how to override it" grep -qF 'edit the inputs under `with:`' <<<"$body"
check "and that closing declines for good, and how to ask again" eval \
  'grep -qF "declines for good" <<<"$body" && grep -qF "the \`onboard\` workflow of ludvigalden/relmap by hand with \`repositories: octo/tern\` and \`again: true\`" <<<"$body"'
check "and that the key was stored, and where" eval \
  'grep -qF "stored the App'"'"'s private key as this repository'"'"'s Actions secret \`RELMAP_APP_KEY\`" <<<"$body" && grep -qF "https://github.com/octo/tern/settings/secrets/actions" <<<"$body"'
check "and the key's risk" grep -qF "act as the App on every repository the App is installed on" <<<"$body"
check "and the workflow it calls" grep -qF 'ludvigalden/relmap/.github/workflows/relmap.yml@v0' <<<"$body"

# An organization's repository with its secret shared: nothing stored.
check "an organization repository with the shared secret is onboarded" \
  onboarded tern-org/shared "the organization's RELMAP_APP_KEY serves"
check "and stores no key" eval '! logged "^secret set .*tern-org/shared" && [ -z "$(secret tern-org/shared)" ]'
check "its body says the organization's secret serves" eval \
  'pull tern-org/shared body | grep -qF "from the organization'"'"'s Actions secret \`RELMAP_APP_KEY\`, which this repository can see. Nothing was stored here."'
check "an organization repository without it gets its own" eval \
  'onboarded tern-org/unshared "stored the App'"'"'s key as its Actions secret RELMAP_APP_KEY" && [ "$(secret tern-org/unshared)" = fake-app-key ]'
check "a personal repository's organization secrets are never asked for" eval '! logged "^GET repos/octo/[^ ]*/actions/organization-secrets"'
check "each installation's repositories are read with its own token" eval \
  '! logged "^[A-Z]+ repos/tern-org/[^ ]* as=ghs_1$" && ! logged "^[A-Z]+ repos/octo/[^ ]* as=ghs_2$"'

check "a repository with no map/ is left alone" line "no-map octo/plain"
check "nor one whose map is a file" line "no-map octo/mapfile: map is a file, not a directory"
check "relmap itself runs its own workflow" line "own-workflow octo/relmap: .github/workflows/ci.yml uses setup-relmap"
check "one already calling relmap's workflow is done" line "done octo/called: .github/workflows/relmap.yml calls relmap's workflow"
check "another workflow named relmap.yml is not replaced" \
  line "skipped octo/foreign: .github/workflows/relmap.yml at main is another workflow, which onboarding would replace"
check "an open pull request is pending" line "pending octo/open: https://github.com/octo/open/pull/1"
check "a closed one is declined" line "declined octo/gone: https://github.com/octo/gone/pull/1 was closed unmerged"
check "a merged one is done" line "done octo/merged: https://github.com/octo/merged/pull/1 was merged"
check "archived, forked and empty repositories are skipped" eval \
  'line "skipped octo/attic: archived" && line "skipped octo/fork: a fork" && line "skipped octo/void: empty"'
check "a suspended installation is skipped" line "skipped gull/*: the App's installation 3 is suspended"
check "a second page of repositories is read" eval 'line "no-map big/last" && [ "$(grep -c "^skipped big/a" "$work/out")" = 101 ]'
check "no write touches a repository left alone" eval \
  '! logged "^(POST|PUT) repos/(octo/(plain|mapfile|relmap|called|foreign|open|gone|merged|attic|fork|void)|big/)" && ! logged "^secret set .*octo/(open|gone|merged|relmap)"'
check "a repository whose installation withholds Secrets fails, naming the fix" eval \
  'line "failed octo/locked: the App may not read its Actions secrets" && grep -q "^::error title=onboard::octo/locked: .*accept the App'"'"'s Secrets permission" "$work/err" && ! logged "^POST repos/octo/locked/"'

# Half-way: a branch from an earlier run, no pull request.
check "a repository left half-way is finished" \
  onboarded octo/half "its RELMAP_APP_KEY was already set"
check "its branch is reused and its key kept" eval \
  '! logged "^POST repos/octo/half/git/refs" && ! logged "^secret set .*octo/half" && [ "$(secret octo/half)" = "stored before" ]'
check "and its file written" eval 'branch_file octo/half | grep -qx "      app-id: \"4242\""'

# Every App call carried a JWT of the App's ID.
payload="$(sed -n 1p "$FAKE_GH_JWT" | cut -d. -f2)"
check "the App's calls carry its JWT" eval \
  '[ "$(python3 -I -c "import base64,json,sys; p=sys.argv[1]; print(json.loads(base64.urlsafe_b64decode(p + \"=\" * (-len(p) % 4)))[\"iss\"])" "$payload")" = 4242 ]'

# A re-run finishes the failed repository and changes nothing else.
run
check "a re-run exits 1 for the repository still failing (exit $code)" [ "$code" = 1 ]
check "it finishes the failed repository from its branch" \
  onboarded octo/aaa-broken "its RELMAP_APP_KEY was already set"
check "without making the branch or storing the key again" eval \
  '! logged "^POST repos/octo/aaa-broken/git/refs" && ! logged "^secret set .*aaa-broken"'
check "the onboarded repositories are pending" eval \
  '[ "$(grep -Ec "^pending (octo/(tern|half)|tern-org/(shared|unshared)): https://github.com/[^ ]+/pull/[0-9]+$" "$work/out")" = 4 ]'
check "and nothing is written to them" eval '! logged "^(POST|PUT) repos/(octo/(tern|half)|tern-org/)" && ! logged "^secret set .*(octo/tern|tern-org)"'
check "a declined repository stays declined" line "declined octo/gone: https://github.com/octo/gone/pull/1 was closed unmerged"

# A decline holds against --repo alone; --again with --repo re-proposes.
run --repo octo/gone
check "--repo alone keeps a decline (exit $code)" eval '[ "$code" = 0 ] && line "declined octo/gone: https://github.com/octo/gone/pull/1 was closed unmerged"'
check "and runs only the repositories it names, minting no other installation's token" eval \
  '[ "$(wc -l <"$work/out" | tr -d " ")" = 1 ] && ! logged "^POST app/installations/[234]/"'
run --repo Octo/Gone --again
check "--again with --repo proposes again (exit $code)" \
  onboarded octo/gone "stored the App's key as its Actions secret RELMAP_APP_KEY"
check "with a new pull request, not the closed one reopened" \
  [ "$(jq '[.repos["octo/gone"].pulls[] | select(.state == "open")] | length' "$FAKE_GH_STATE")" = 1 ]
run --repo octo/merged --again
check "--again leaves a merged repository done" line "done octo/merged: https://github.com/octo/merged/pull/1 was merged"
run --again
check "--again without --repo is refused (exit $code)" eval '[ "$code" = 2 ] && [ ! -s "$FAKE_GH_LOG" ]'
run --repo octo/nowhere
check "a named repository the App cannot see fails (exit $code)" eval \
  '[ "$code" = 1 ] && line "failed octo/nowhere: the App is not installed on it" && [ "$(grep -c "^::error" "$work/err")" = 1 ]'

# A dry run over the fresh world reads and writes nothing.
cp "$work/world.json" "$FAKE_GH_STATE"
run --dry-run
check "a dry run exits 1 only for the repository that cannot be read (exit $code)" eval \
  '[ "$code" = 1 ] && line "failed octo/locked: the App may not read its Actions secrets"'
check "it names what it would do" eval \
  'line "onboarded octo/tern: dry run, nothing written: would store the App'"'"'s key as RELMAP_APP_KEY, create relmap/onboard, write .github/workflows/relmap.yml, open a pull request" && line "onboarded octo/half: dry run, nothing written: would write .github/workflows/relmap.yml, open a pull request"'
check "and writes nothing" eval \
  '! grep -vE "^POST app/installations/[0-9]+/access_tokens " "$FAKE_GH_LOG" | grep -Eq "^(POST|PUT|PATCH|DELETE|secret)" && cmp -s "$work/world.json" "$FAKE_GH_STATE"'

# A write the installation is not allowed names the permission.
world
installation 1 octo User
repo octo/tern 1 "{files: {$MAP}}"
FAKE_GH_FORBID='^PUT repos/octo/tern/contents/' run
unset FAKE_GH_FORBID
check "a refused file write names the Workflows permission (exit $code)" eval \
  '[ "$code" = 1 ] && grep -q "^::error title=onboard::octo/tern: could not write .github/workflows/relmap.yml on relmap/onboard: accept the App'"'"'s Workflows permission (write) on the installation for octo" "$work/err"'

# What onboard.sh refuses before it calls anything.
APP_KEY=not-a-key run
check "a key openssl cannot sign with stops the run (exit $code)" eval \
  '[ "$code" = 1 ] && grep -q "^::error title=onboard::openssl cannot sign with APP_KEY" "$work/err" && [ ! -s "$FAKE_GH_LOG" ]'
APP_ID=relmap run
check "an APP_ID that is not a number stops the run (exit $code)" eval '[ "$code" = 1 ] && [ ! -s "$FAKE_GH_LOG" ]'
printf 'jobs:\n  relmap:\n    uses: ludvigalden/relmap/.github/workflows/relmap.yml@v0\n' >"$work/bare.yml"
TEMPLATE="$work/bare.yml" run
check "a template without {{app-id}} stops the run (exit $code)" eval \
  '[ "$code" = 1 ] && grep -q "carries no {{app-id}}" "$work/err" && [ ! -s "$FAKE_GH_LOG" ]'
sed 's/^name: relmap$/name: {{name}}/' "$TEMPLATE" >"$work/other.yml"
TEMPLATE="$work/other.yml" run
check "a template with another placeholder stops the run (exit $code)" eval \
  '[ "$code" = 1 ] && grep -q "placeholder other than {{app-id}}" "$work/err" && [ ! -s "$FAKE_GH_LOG" ]'

# The real openssl: the JWT is RS256 over the App's claims, signed by
# a key made for this run and verified with its public half.
if [ -n "$real_openssl" ]; then
  world
  installation 1 octo User
  repo octo/plain 1 '{files: {}}'
  : >"$FAKE_GH_JWT"
  "$real_openssl" genrsa -out "$work/app.pem" 2048 2>/dev/null
  "$real_openssl" rsa -in "$work/app.pem" -pubout -out "$work/app.pub" 2>/dev/null
  before="$(date +%s)"
  code=0
  PATH="$work/bin-real:$PATH" APP_KEY="$(cat "$work/app.pem")" "$here/onboard.sh" >"$work/out" 2>"$work/err" || code=$?
  after="$(date +%s)"
  check "a run with the real openssl succeeds (exit $code)" eval '[ "$code" = 0 ] && line "no-map octo/plain"'
  jwt="$(sed -n 1p "$FAKE_GH_JWT")"
  decode() {
    python3 -I -c 'import base64,sys; p=sys.argv[1]; sys.stdout.buffer.write(base64.urlsafe_b64decode(p + "=" * (-len(p) % 4)))' "$1"
  }
  check "the JWT is three base64url parts, unpadded" eval \
    '[ "$(tr -cd . <<<"$jwt")" = .. ] && ! grep -q "[=+/]" <<<"$jwt"'
  check "its header asks for RS256" [ "$(decode "${jwt%%.*}" | jq -c .)" = '{"alg":"RS256","typ":"JWT"}' ]
  claims="$(decode "$(cut -d. -f2 <<<"$jwt")")"
  check "it is issued by the App's ID" [ "$(jq -r .iss <<<"$claims")" = 4242 ]
  check "a minute back, for clock skew" eval \
    'iat="$(jq .iat <<<"$claims")" && [ "$iat" -ge $((before - 60)) ] && [ "$iat" -le $((after - 60)) ]'
  check "and expires nine minutes on, within GitHub's ten" [ "$(jq '.exp - .iat' <<<"$claims")" = 600 ]
  decode "${jwt##*.}" >"$work/sig"
  printf '%s' "${jwt%.*}" >"$work/signed"
  check "its signature verifies with the key's public half" eval \
    '"$real_openssl" dgst -sha256 -verify "$work/app.pub" -signature "$work/sig" "$work/signed" >/dev/null'
else
  echo "the JWT with the real openssl: not checked, openssl is not on PATH"
fi

# The caller workflow committed beside onboard.sh, once it is there.
if [ -f "$here/relmap.yml" ]; then
  world
  installation 1 octo User
  repo octo/tern 1 "{files: {$MAP}}"
  TEMPLATE="" run
  check "the committed template onboards a repository (exit $code)" eval '[ "$code" = 0 ] && grep -q "^onboarded octo/tern: " "$work/out"'
  check "with the App's ID and no placeholder left" eval \
    'branch_file octo/tern | grep -q 4242 && ! branch_file octo/tern | grep -Eq "$placeholder"'
else
  echo "the committed template: not checked, $here/relmap.yml is not there yet"
fi

if [ "$failed" = 0 ]; then
  echo "every case passed ($cases)"
else
  exit 1
fi
