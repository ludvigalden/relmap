#!/usr/bin/env bash
# Onboards the repositories the relmap App is installed on. In each one
# with a map/ at its default branch and no relmap workflow yet, it opens
# a pull request adding .github/workflows/relmap.yml, relmap's caller
# workflow, with the App's ID written in; where the repository's Actions
# cannot see an organization-wide RELMAP_APP_KEY, it first stores the
# App's private key as the repository's Actions secret of that name.
# Merging the pull request opts in; closing it unmerged declines for
# good. See the Onboarding section of ../README.md.
#
#   onboard.sh [--dry-run] [--repo OWNER/NAME]... [--again]
#
#   APP_ID          the App's numeric ID
#   APP_KEY         the App's private key, PEM
#   TEMPLATE        the caller workflow, holding {{app-id}}
#                   (default: relmap.yml beside this script)
#   BRANCH          the pull requests' branch (default: relmap/onboard)
#   GITHUB_API_URL  the REST API (default: https://api.github.com)
#
# --repo limits the run to the repositories it names. --again, which
# needs --repo, proposes again where a pull request was closed
# unmerged. --dry-run reads everything and writes nothing (it still
# mints installation tokens, to read with).
#
# Prints one line per repository, `STATUS OWNER/NAME: detail`, with
# STATUS one of onboarded, pending, declined, done, own-workflow,
# no-map, skipped or failed. A repository that fails does not stop the
# others; the run exits 1 when any failed. Every step probes before it
# writes, so a run that broke off half-way (a branch and no pull
# request) is finished by the next. Needs gh, jq and openssl.
set -euo pipefail
# A failure in a command substitution fails the assignment that holds
# it, where bash has the option (4.4 and later).
shopt -s inherit_errexit 2>/dev/null || true

here="$(cd "$(dirname "$0")" && pwd)"
dry_run=0
again=0
# Counted apart: bash before 4.4 calls an empty array unbound under
# set -u.
requested=()
nrequested=0

die() {
  echo "::error title=onboard::$*" >&2
  exit 1
}

usage() {
  echo "onboard.sh: $* (see --help)" >&2
  exit 2
}

while [ $# -gt 0 ]; do
  case "$1" in
  --dry-run) dry_run=1 && shift ;;
  --again) again=1 && shift ;;
  --repo)
    [ $# -ge 2 ] || usage "--repo takes OWNER/NAME"
    case "$2" in
    */*/* | /* | */ | *[!A-Za-z0-9._/-]*) usage "--repo takes OWNER/NAME, not '$2'" ;;
    */*) requested+=("$2") && nrequested=$((nrequested + 1)) ;;
    *) usage "--repo takes OWNER/NAME, not '$2'" ;;
    esac
    shift 2
    ;;
  -h | --help) sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//' && exit 0 ;;
  *) usage "unknown argument: $1" ;;
  esac
done
# A decline is final unless someone names the repository: --again on
# its own would re-propose everywhere a pull request was closed.
[ "$again" = 0 ] || [ "$nrequested" -gt 0 ] ||
  usage "--again re-proposes only to the repositories --repo names; name them"

for tool in gh jq openssl; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool is not on PATH: install it"
done

case "${APP_ID:-}" in
'' | *[!0-9]*) die "APP_ID is '${APP_ID:-}', not the App's numeric ID: set it (the workflow reads the Actions variable RELMAP_APP_ID)" ;;
esac
[ -n "${APP_KEY:-}" ] ||
  die "APP_KEY is empty: set it to the App's private key (the workflow reads the Actions secret RELMAP_APP_KEY)"
branch="${BRANCH:-relmap/onboard}"
template="${TEMPLATE:-$here/relmap.yml}"
# Where a declined repository asks again: the repository running this
# job, as its workflow sees it.
home="${GITHUB_REPOSITORY:-ludvigalden/relmap}"

# gh picks its token by host: GH_TOKEN for github.com, else
# GH_ENTERPRISE_TOKEN for GH_HOST. The API URL is api.github.com,
# api.SUBDOMAIN.ghe.com, or HOST/api/v3 on GitHub Enterprise Server.
api_url="${GITHUB_API_URL:-https://api.github.com}"
host="${api_url#*://}"
case "$host" in
*/api/v3 | */api/v3/) host="${host%%/*}" ;;
*) host="${host%%/*}" && host="${host#api.}" ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
chmod 700 "$work"
(
  umask 077
  printf '%s\n' "$APP_KEY" >"$work/app.pem"
)

# The caller workflow every pull request adds, rendered once. Re-runs
# detect an onboarded repository by the reusable workflow it calls, so
# a template that does not call it would be proposed again and again.
reusable='ludvigalden/relmap/.github/workflows/relmap.yml'
[ -f "$template" ] ||
  die "the caller workflow $template is not there: set TEMPLATE to its path"
grep -qF '{{app-id}}' "$template" ||
  die "$template carries no {{app-id}} placeholder for the App's ID: restore it"
sed "s/{{app-id}}/$APP_ID/g" "$template" >"$work/relmap.yml"
# A workflow's own expressions open with ${{; any other {{ is a
# placeholder nothing fills.
! grep -Eq '(^|[^$])[{][{]' "$work/relmap.yml" ||
  die "$template carries a placeholder other than {{app-id}}, which nothing fills: remove it"
grep -qF "$reusable@" "$work/relmap.yml" ||
  die "$template does not call $reusable@REF: restore its uses: line"
uses="$(grep -o "$reusable@[^[:space:]\"']*" "$work/relmap.yml" | sed -n 1p)"
workflow_path=.github/workflows/relmap.yml

b64url() {
  openssl base64 -A | tr '+/' '-_' | tr -d '='
}

# The App's JWT, which lets it list its installations and mint their
# tokens: RS256, issued a minute back for clock skew and expiring
# within GitHub's ten-minute limit.
jwt() {
  local now header payload signature
  now="$(date +%s)"
  header="$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)"
  payload="$(printf '{"iat":%s,"exp":%s,"iss":"%s"}' "$((now - 60))" "$((now + 540))" "$APP_ID" | b64url)"
  signature="$(printf '%s.%s' "$header" "$payload" |
    openssl dgst -sha256 -sign "$work/app.pem" -binary | b64url)"
  [ -n "$signature" ] || return 1
  printf '%s.%s.%s\n' "$header" "$payload" "$signature"
}
jwt >/dev/null 2>"$work/api.err" ||
  die "openssl cannot sign with APP_KEY: set it to the App's private key in PEM, as GitHub gave it ($(head -n 1 "$work/api.err"))"

# api TOKEN ARGS...: a REST call as TOKEN, with gh. The body goes to
# stdout; gh's error line stays in $work/api.err, for callers that tell
# a status (status_is 404) from a failure.
api() {
  local token="$1"
  shift
  GH_HOST="$host" GH_TOKEN="$token" GH_ENTERPRISE_TOKEN="$token" \
    gh api "$@" 2>"$work/api.err" </dev/null
}

status_is() {
  grep -q "HTTP $1" "$work/api.err"
}

# A call as the App itself, with a fresh JWT each time: a run over many
# installations outlasts one JWT. gh sends GH_TOKEN as `token`; the
# header asks for the Bearer form GitHub documents for JWTs, and gh
# keeps a header it is given.
app_api() {
  local token
  token="$(jwt)"
  api "$token" -H "Authorization: Bearer $token" "$@"
}

# The value $1 encoded for a query string.
enc() {
  jq -rn --arg v "$1" '$v | @uri'
}

lower() {
  printf '%s\n' "$1" | tr '[:upper:]' '[:lower:]'
}

: >"$work/requested"
: >"$work/seen"
for repo in ${requested[@]+"${requested[@]}"}; do
  lower "$repo" >>"$work/requested"
done

# The result line of the repository being onboarded.
say() {
  local status="$1" detail="${2:-}"
  printf '%s %s%s\n' "$status" "$repo" "${detail:+: $detail}"
}

# The fix for a write GitHub refused: a permission the installation
# lacks when the status is 403, else another try.
fix_for() {
  if status_is 403; then
    echo "accept the App's $1 permission (write) on the installation for $owner (its settings show the request), then re-run"
  else
    echo "re-run; the steps already done are kept and reused"
  fi
}

# Fails the repository being onboarded, with gh's error when the cause
# is a call: one result line, and one annotation naming the cause and
# the fix. Run in the repository's subshell, so the others go on.
repo_fail() {
  local cause="$1" fix="$2"
  [ ! -s "$work/api.err" ] || sed 's/^/  /' "$work/api.err" >&2
  say failed "$cause"
  echo "::error title=onboard::$repo: $cause: $fix" >&2
  : >"$work/reported"
  exit 1
}

# pages AS PATH ITEMS OUT: every page of a GET, as the App (AS=app)
# or with the token AS, into OUT, one JSON value per line, ITEMS being
# the jq filter yielding a page's items. A page shorter than the 100
# asked for is the last. Lists are paged by hand, as gh's --paginate
# prints one JSON document per page.
pages() {
  local as="$1" path="$2" items="$3" out="$4" page=1 sep="?" n
  case "$path" in *\?*) sep="&" ;; esac
  : >"$out"
  while :; do
    if [ "$as" = app ]; then
      app_api "$path${sep}per_page=100&page=$page" >"$work/page.json" || return 1
    else
      api "$as" "$path${sep}per_page=100&page=$page" >"$work/page.json" || return 1
    fi
    jq -c "$items" "$work/page.json" >>"$out"
    n="$(jq "[$items] | length" "$work/page.json")"
    [ "$n" -ge 100 ] || return 0
    page=$((page + 1))
  done
}

# The pull request's body, for the key's arrangement $1: org, present
# or stored.
pr_body() {
  local key="$1" secrets_page="https://${host}/$repo/settings/secrets/actions"
  cat <<EOF
This adds \`$workflow_path\`, a caller of relmap's reusable workflow (\`$uses\`). Once merged, it runs what this repository's \`map/\` declares, with tokens minted for each run from the relmap GitHub App (ID $APP_ID), which is installed here.

**Merging** is the opt-in: nothing runs here until you merge.

**To change what it runs**, edit the inputs under \`with:\` in \`$workflow_path\`, in this pull request or later. Once merged, the file is yours: onboarding never touches it again.

**Closing this pull request without merging declines for good**: relmap's onboarding will not reopen it, or propose relmap here again. To ask for it later, run the \`onboard\` workflow of $home by hand with \`repositories: $repo\` and \`again: true\`.

EOF
  case "$key" in
  org)
    cat <<EOF
**The App's key**: the workflow reads it from the organization's Actions secret \`RELMAP_APP_KEY\`, which this repository can see. Nothing was stored here.
EOF
    ;;
  stored | present)
    if [ "$key" = stored ]; then
      echo "**The App's key**: this repository sees no organization's \`RELMAP_APP_KEY\`, so onboarding stored the App's private key as this repository's Actions secret \`RELMAP_APP_KEY\` ([Settings, Secrets and variables, Actions]($secrets_page))."
    else
      echo "**The App's key**: the workflow reads it from this repository's Actions secret \`RELMAP_APP_KEY\` ([Settings, Secrets and variables, Actions]($secrets_page)), which is already set: it must hold the private key of the App with ID $APP_ID."
    fi
    cat <<EOF
Anyone who can push a workflow to this repository can read that secret, and with it act as the App on every repository the App is installed on. Delete the secret to stop that; the workflow then cannot mint its tokens.
EOF
    ;;
  esac
}

# Onboards one repository, described by the installation's listing in
# $1, with the installation's token in $token. Runs in a subshell.
onboard_repo() {
  local meta="$1" owner owner_type default head_sha path caller_file="" own_file="" foreign=0
  local open merged closed key="" have_branch=0 write=0 file_sha="" url repo_content
  repo="$(jq -r .full_name "$meta")"
  owner="$(jq -r .owner.login "$meta")"
  owner_type="$(jq -r .owner.type "$meta")"
  default="$(jq -r .default_branch "$meta")"
  : >"$work/api.err"

  if [ "$(jq -r .archived "$meta")" = true ]; then
    say skipped "archived"
    return 0
  fi
  if [ "$(jq -r .fork "$meta")" = true ]; then
    say skipped "a fork"
    return 0
  fi
  # An empty repository has no commit at its default branch: GitHub
  # answers 409 (or 404) for the ref.
  if ! api "$token" "repos/$repo/git/ref/heads/$default" >"$work/head.json"; then
    if status_is 409 || status_is 404; then
      say skipped "empty"
      return 0
    fi
    repo_fail "could not read its default branch $default" "re-run; if it persists, check that the App's installation grants Contents"
  fi
  head_sha="$(jq -r .object.sha "$work/head.json")"

  if ! api "$token" "repos/$repo/contents/map" >"$work/map.json"; then
    if status_is 404; then
      say no-map
      return 0
    fi
    repo_fail "could not look for map/ at $default" "re-run; if it persists, check that the App's installation grants Contents"
  fi
  if ! jq -e 'type == "array"' "$work/map.json" >/dev/null; then
    say no-map "map is a file, not a directory"
    return 0
  fi

  # A relmap workflow of the repository's own: one that calls relmap's
  # reusable workflow (onboarded, by this job or by hand), or one that
  # uses the setup-relmap action directly (as relmap itself does).
  # GitHub runs workflows from the top of .github/workflows only.
  if api "$token" "repos/$repo/contents/.github/workflows" >"$work/workflows.json"; then
    jq -r '.[]? | select(.type == "file") | .path | split("/") | map(@uri) | join("/")' \
      "$work/workflows.json" >"$work/workflows"
    while IFS= read -r path <&3; do
      api "$token" -H "Accept: application/vnd.github.raw+json" "repos/$repo/contents/$path" >"$work/workflow" ||
        repo_fail "could not read $path at $default" "re-run; if it persists, check that the App's installation grants Contents"
      if grep -Eq '^[[:space:]]*(-[[:space:]]*)?uses:[[:space:]]*[^[:space:]#]*setup-relmap' "$work/workflow"; then
        own_file="${own_file:-$path}"
      elif grep -qF "$reusable" "$work/workflow"; then
        caller_file="${caller_file:-$path}"
      elif [ "$path" = "$workflow_path" ]; then
        foreign=1
      fi
    done 3<"$work/workflows"
  elif ! status_is 404; then
    repo_fail "could not list .github/workflows at $default" "re-run; if it persists, check that the App's installation grants Contents"
  fi
  if [ -n "$own_file" ]; then
    say own-workflow "$own_file uses setup-relmap"
    return 0
  fi
  if [ -n "$caller_file" ]; then
    say "done" "$caller_file calls relmap's workflow"
    return 0
  fi
  if [ "$foreign" = 1 ]; then
    say skipped "$workflow_path at $default is another workflow, which onboarding would replace"
    return 0
  fi

  # The pull requests from the onboarding branch: open is pending,
  # merged is done, and closed unmerged is a decline, which only an
  # explicit --again --repo overrides.
  api "$token" "repos/$repo/pulls?state=all&per_page=100&head=$(enc "$owner:$branch")" >"$work/pulls.json" ||
    repo_fail "could not list its pull requests" "re-run; if it persists, check that the App's installation grants Pull requests"
  open="$(jq -r '[.[] | select(.state == "open")][0].html_url // empty' "$work/pulls.json")"
  merged="$(jq -r '[.[] | select(.merged_at != null)][0].html_url // empty' "$work/pulls.json")"
  closed="$(jq -r '[.[] | select(.state == "closed" and .merged_at == null)][0].html_url // empty' "$work/pulls.json")"
  if [ -n "$open" ]; then
    say pending "$open"
    return 0
  fi
  if [ -n "$merged" ]; then
    say "done" "$merged was merged"
    return 0
  fi
  if [ -n "$closed" ]; then
    if [ "$again" = 0 ] || ! grep -qxF "$(lower "$repo")" "$work/requested"; then
      say declined "$closed was closed unmerged"
      return 0
    fi
  fi

  # The key: an organization's secret shared with this repository
  # serves, else the repository's own, stored when absent. A personal
  # account has no organization secrets to ask about.
  if [ "$owner_type" = Organization ]; then
    if pages "$token" "repos/$repo/actions/organization-secrets" '.secrets[]? | .name' "$work/org-secrets"; then
      if grep -qx '"RELMAP_APP_KEY"' "$work/org-secrets"; then
        key=org
      fi
    elif status_is 403; then
      repo_fail "the App may not read the Actions secrets shared with it" "accept the App's Secrets permission on the installation for $owner (its settings show the request)"
    elif ! status_is 404; then
      repo_fail "could not list the organization secrets it can see" "re-run"
    fi
  fi
  if [ -z "$key" ]; then
    if api "$token" "repos/$repo/actions/secrets/RELMAP_APP_KEY" >/dev/null; then
      key=present
    elif status_is 404; then
      key=absent
    elif status_is 403; then
      repo_fail "the App may not read its Actions secrets" "accept the App's Secrets permission on the installation for $owner (its settings show the request)"
    else
      repo_fail "could not look up its Actions secret RELMAP_APP_KEY" "re-run"
    fi
  fi

  # The template runs on pushes to main; a repository whose default
  # branch is another gets that branch instead (quoted, as a branch name
  # can hold characters YAML would read otherwise).
  if [ "$default" = main ]; then
    cp "$work/relmap.yml" "$work/repo.yml"
  else
    awk -v quoted="$(jq -n --arg b "$default" '$b')" \
      '/^    branches: \[main\]$/ { print "    branches: [" quoted "]"; next } { print }' \
      "$work/relmap.yml" >"$work/repo.yml"
  fi
  repo_content="$(openssl base64 -A <"$work/repo.yml")"

  if api "$token" "repos/$repo/git/ref/heads/$branch" >/dev/null; then
    have_branch=1
  elif ! status_is 404; then
    repo_fail "could not look up the branch $branch" "re-run"
  fi
  # The branch may hold the file from a run that broke off; it is
  # written again only when it differs from the rendered template.
  if [ "$have_branch" = 1 ]; then
    if api "$token" "repos/$repo/contents/$workflow_path?ref=$(enc "$branch")" >"$work/file.json"; then
      file_sha="$(jq -r .sha "$work/file.json")"
      jq -r .content "$work/file.json" | tr -d '\n' | openssl base64 -d -A >"$work/file" 2>/dev/null || true
      cmp -s "$work/file" "$work/repo.yml" || write=1
    elif status_is 404; then
      write=1
    else
      repo_fail "could not read $workflow_path on $branch" "re-run"
    fi
  else
    write=1
  fi

  if [ "$dry_run" = 1 ]; then
    local would=""
    [ "$key" != absent ] || would="store the App's key as RELMAP_APP_KEY, "
    [ "$have_branch" = 1 ] || would="${would}create $branch, "
    [ "$write" = 0 ] || would="${would}write $workflow_path, "
    say onboarded "dry run, nothing written: would ${would}open a pull request"
    return 0
  fi

  if [ "$key" = absent ]; then
    GH_HOST="$host" GH_TOKEN="$token" GH_ENTERPRISE_TOKEN="$token" \
      gh secret set RELMAP_APP_KEY --repo "$repo" --app actions <"$work/app.pem" >/dev/null 2>"$work/api.err" ||
      repo_fail "could not store the App's key as its Actions secret RELMAP_APP_KEY" "$(fix_for Secrets)"
    key=stored
  fi
  if [ "$have_branch" = 0 ]; then
    jq -n --arg ref "refs/heads/$branch" --arg sha "$head_sha" '{ref: $ref, sha: $sha}' >"$work/ref.json"
    api "$token" -X POST "repos/$repo/git/refs" --input "$work/ref.json" >/dev/null ||
      repo_fail "could not create the branch $branch" "$(fix_for Contents)"
  fi
  if [ "$write" = 1 ]; then
    jq -n --arg content "$repo_content" --arg branch "$branch" --arg sha "$file_sha" \
      '{message: "Add relmap'"'"'s workflow", content: $content, branch: $branch}
       + (if $sha == "" then {} else {sha: $sha} end)' >"$work/put.json"
    api "$token" -X PUT "repos/$repo/contents/$workflow_path" --input "$work/put.json" >/dev/null ||
      repo_fail "could not write $workflow_path on $branch" "$(fix_for Workflows)"
  fi
  pr_body "$key" >"$work/body.md"
  jq -n --arg head "$branch" --arg base "$default" --rawfile body "$work/body.md" \
    '{title: "Add relmap'"'"'s workflow", head: $head, base: $base, body: $body}' >"$work/pull.json"
  api "$token" -X POST "repos/$repo/pulls" --input "$work/pull.json" >"$work/pull-made.json" ||
    repo_fail "could not open the pull request from $branch" "$(fix_for "Pull requests")"
  url="$(jq -r .html_url "$work/pull-made.json")"
  case "$key" in
  org) say onboarded "$url (the organization's RELMAP_APP_KEY serves)" ;;
  present) say onboarded "$url (its RELMAP_APP_KEY was already set)" ;;
  stored) say onboarded "$url (stored the App's key as its Actions secret RELMAP_APP_KEY)" ;;
  esac
}

failed=0
total=0
pages app "app/installations" '.[]' "$work/installations" || {
  sed 's/^/  /' "$work/api.err" >&2
  die "could not list the App's installations: check that APP_ID ($APP_ID) and APP_KEY belong to the same App"
}

while IFS= read -r installation <&4; do
  id="$(jq -r .id <<<"$installation")"
  account="$(jq -r .account.login <<<"$installation")"
  repo="$account/*"
  # An installation is on one account and lists its repositories alone:
  # with --repo, the others need no token.
  if [ -s "$work/requested" ] && ! grep -q "^$(lower "$account")/" "$work/requested"; then
    continue
  fi
  if [ "$(jq -r '.suspended_at // empty' <<<"$installation")" != "" ]; then
    say skipped "the App's installation $id is suspended"
    continue
  fi
  if ! app_api -X POST "app/installations/$id/access_tokens" >"$work/token.json"; then
    sed 's/^/  /' "$work/api.err" >&2
    say failed "could not mint a token for the App's installation $id"
    echo "::error title=onboard::$account: could not mint a token for the App's installation $id: re-run; if it persists, check the installation in $account's settings" >&2
    failed=$((failed + 1))
    continue
  fi
  token="$(jq -r .token "$work/token.json")"
  if ! pages "$token" "installation/repositories" '.repositories[]' "$work/repos"; then
    sed 's/^/  /' "$work/api.err" >&2
    say failed "could not list the repositories of the App's installation $id"
    echo "::error title=onboard::$account: could not list the repositories of the App's installation $id: re-run" >&2
    failed=$((failed + 1))
    continue
  fi
  while IFS= read -r meta <&3; do
    repo="$(jq -r .full_name <<<"$meta")"
    if [ -s "$work/requested" ]; then
      grep -qxF "$(lower "$repo")" "$work/requested" || continue
    fi
    lower "$repo" >>"$work/seen"
    printf '%s\n' "$meta" >"$work/meta.json"
    total=$((total + 1))
    # Each repository in a subshell: its failure exits that alone. One
    # that exits on an error repo_fail did not report still gets its
    # line and its annotation.
    rm -f "$work/reported"
    set +e
    (
      set -e
      onboard_repo "$work/meta.json"
    ) </dev/null
    rc=$?
    set -e
    if [ "$rc" != 0 ]; then
      failed=$((failed + 1))
      if [ ! -f "$work/reported" ]; then
        say failed "the script stopped (exit $rc)"
        echo "::error title=onboard::$repo: onboarding stopped on an unexpected error (exit $rc): re-run, and report it if it persists" >&2
      fi
    fi
  done 3<"$work/repos"
done 4<"$work/installations"

# A repository named with --repo that no installation lists.
for repo in ${requested[@]+"${requested[@]}"}; do
  grep -qxF "$(lower "$repo")" "$work/seen" && continue
  say failed "the App is not installed on it"
  echo "::error title=onboard::$repo: the App is not installed on it, or cannot see it: install the App there, or correct the name" >&2
  failed=$((failed + 1))
done

if [ "$failed" -gt 0 ]; then
  echo "onboard: $failed failed, of $total repositories" >&2
  exit 1
fi
