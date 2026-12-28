# shellcheck shell=bash disable=SC2034,SC2154
# What the deploy-* actions share: running `relmap deploy`, holding its
# documents to the schemas they read (relmap.deploy-plan/1.0,
# relmap.deploy-probe/1.0, relmap.deploy-result/1.0), the environments
# of a plan, the GitHub environment's protection, and the checks that a
# deployment's sources hold the digests its release's tag lists.
# Sourced after release.sh, github.sh, oci.sh and store.sh, with
# RELEASE_ACTION set to the action's name and release_init called.
#
# relmap answers what to deploy from git and the cloud; it cannot see
# GitHub's environments or the registries, which these functions ask.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

# The schemas these actions read. Like every reader of relmap's
# documents (exports.md, schema identities), they take a later minor of
# the same name and major, whose added members they ignore, and stop on
# any other name or major.
PLAN_SCHEMA=relmap.deploy-plan/1.0
PROBE_SCHEMA=relmap.deploy-probe/1.0
RESULT_SCHEMA=relmap.deploy-result/1.0

# The path $1 from the directory the step started in, so it stays the
# same path after the script changes to the working directory.
abs_path() {
  case "$1" in
    "" | /*) echo "$1" ;;
    *) echo "$PWD/$1" ;;
  esac
}

# The checkout's tags, which relmap judges releases by.
deploy_fetch() {
  git fetch --quiet --tags "${1:-origin}" </dev/null 2>"$work/fetch.err" || {
    cat "$work/fetch.err" >&2
    fail "could not fetch the tags of ${1:-origin}: relmap deploy judges each release by its tag; check the checkout's remote and token"
  }
}

# relmap_deploy OUT ARGS...: runs `relmap deploy ARGS... --json` with
# its document in OUT and its stderr in $work/relmap.err; sets
# relmap_status to its exit status.
relmap_deploy() {
  local out="$1"
  shift
  relmap_status=0
  relmap deploy "$@" --json >"$out" 2>"$work/relmap.err" </dev/null || relmap_status=$?
}

# The first line of relmap's stderr that says what went wrong: a
# diagnostic (`error[...]`, `error:`), else one of its `relmap:` lines.
relmap_first_error() {
  grep -m1 '^error' "$work/relmap.err" 2>/dev/null ||
    grep -m1 '^relmap: ' "$work/relmap.err" 2>/dev/null ||
    echo "see its output above"
}

# logged TITLE PREFIX FILE...: the files' lines in a group of the log.
# None of them is a command to the runner, whatever a form printed: it
# takes none until it is given the token. But a value a form asked it to
# mask is masked first, and the line that holds it is not shown.
logged() {
  local title="$1" prefix="$2" token
  shift 2
  token="relmap-$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
  lines masks "" "$@" >&2
  echo "::group::$title" >&2
  echo "::stop-commands::$token" >&2
  lines shown "$prefix" "$@" >&2
  echo "::$token::" >&2
  echo "::endgroup::" >&2
}

# lines masks|shown PREFIX FILE...: the add-mask commands in the files,
# each alone on its line, or every line that holds none. A carriage
# return ends a line to the runner, and it passes over the spaces before
# a command; relmap puts `  | ` before what it shows of a form.
lines() {
  local what="$1" prefix="$2"
  shift 2
  LC_ALL=C awk -v what="$what" -v prefix="$prefix" '{
    held = 0
    count = split($0, part, "\r")
    for (i = 1; i <= count; i++) {
      sub(/^[ \t]*(\| )?[ \t]*/, "", part[i])
      if (tolower(substr(part[i], 1, 12)) != "::add-mask::") continue
      held = 1
      if (what == "masks") print "::add-mask::" substr(part[i], 13)
    }
    if (what == "shown" && !held) print prefix $0
  }' "$@"
}

# Shows what relmap said on stderr, in a group of the log.
relmap_said() {
  [ -s "$work/relmap.err" ] || return 0
  logged "relmap deploy $1 said" "" "$work/relmap.err"
}

# relmap_printed FILE: what the plan and apply forms of a result document
# that succeeded printed, each in a group of the log; relmap itself has
# shown it of one that failed. relmap keeps it in its store, which ends
# with a hosted runner's job.
relmap_printed() {
  local id form stdout stderr
  while IFS=$'\t' read -r id form stdout stderr <&8; do
    [ -s "$stdout" ] || [ -s "$stderr" ] || continue
    logged "what the $form form of $id printed" "  | " "$stdout" "$stderr"
  done 8< <(jq -r '.deployments[] | .id as $id | .tasks[]
    | select((.form == "plan" or .form == "apply") and .log and .exit == 0)
    | [$id, .form, .log.stdout, .log.stderr] | @tsv' "$1")
}

# doc_check FILE SCHEMA: the document must be JSON of that schema's
# name and major, of any minor.
doc_check() {
  local file="$1" want="$2" got minor
  if [ ! -s "$file" ] || ! jq -e 'type == "object"' "$file" >/dev/null 2>&1; then
    fail "relmap deploy wrote no JSON document where $want was due"
  fi
  got="$(jq -r '.schema // "none"' "$file")"
  # The minor of $got when it has $want's name and major, else $got.
  minor="${got#"${want%.*}".}"
  if [ "$minor" != "$got" ] && [ -n "$minor" ] && [ -z "$(printf %s "$minor" | tr -d 0-9)" ]; then
    return 0
  fi
  fail "relmap deploy wrote a document of schema $got; this action reads $want. Use the deploy actions of the same revision as the relmap that deploys"
}

# The environments of the plan $1 in its order (relmap lists them in
# order), each as {name, observe, apply, approval, after, source};
# observe is the unprotected GitHub environment of the read-only probe
# identity, <name>-observe, after the environments it follows (promotes
# from), and source true for an environment a plan limited with --env
# reads only for the promotions it sources: listed with apply false and
# none of its deployments in `order`, it is probed, never applied.
plan_environments() {
  jq -c '.order as $order
    | [.environments[]
      | {name, observe: "\(.name)-observe", apply, approval, after: (.after // []),
          source: (all(.deployments[]; . as $d | $order | index($d) == null) and (.deployments | length) > 0)}]' "$1"
}

# Sets protection to `protected` (required reviewers, at least one),
# `unprotected` (none; a wait timer delays a deploy and approves
# nothing, and branch policies alone hold no deploy back), or `absent`
# (GitHub has no such environment: one a job names is created on its
# first use, with no protection) for the environment $2 of the
# repository $1. The name goes into the path encoded: an environment's
# name may hold spaces and slashes. A failed lookup fails the step:
# approval is never assumed.
environment_protection() {
  local repo="$1" name="$2" body encoded
  encoded="$(jq -rn --arg n "$name" '$n | @uri')"
  if ! body="$(api "repos/$repo/environments/$encoded")"; then
    if not_found; then
      protection=absent
      return 0
    fi
    api_failed "could not read the protection rules of the GitHub environment $name of $repo, which this deploy needs approved: give the token read access to the repository's environments (actions: read)"
  fi
  if jq -e '[.protection_rules // [] | .[]
      | select(.type == "required_reviewers" and ((.reviewers // []) | length) > 0)] | length > 0' \
    >/dev/null <<<"$body"; then
    protection=protected
  else
    protection=unprotected
  fi
}

# source_check ITEM: holds each source of the deployment item (a plan's
# deployments[] object) to its release's tag: an OCI registry's version
# tag must be the image digest, a GitHub release's asset and an
# object's sha256 metadata the file's sha256. Appends what is wrong to
# $work/sources.bad; a source that cannot be asked fails the step.
source_check() {
  local item="$1" id source kind ref want got url file rest repo release_tag rel asset base key
  id="$(jq -r .id <<<"$item")"
  while IFS= read -r source <&6; do
    kind="$(jq -r .kind <<<"$source")"
    case "$kind" in
      oci-registry)
        ref="$(jq -r '.ref // ""' <<<"$source")"
        want="$(jq -r '.artifact.image.digest // ""' <<<"$item")"
        [ -n "$ref" ] && [ -n "$want" ] ||
          fail "the plan gives $id an oci-registry source without a ref or an image digest: it is no plan of relmap.deploy-plan/1.0"
        got="$(oci_digest "$ref")"
        if [ "$got" = absent ]; then
          echo "$id: $ref is not in the registry" >>"$work/sources.bad"
        elif [ "$got" != "$want" ]; then
          echo "$id: $ref is the manifest $got, not the $want its tag lists" >>"$work/sources.bad"
        else
          say "$id: $ref is the manifest $want its tag lists"
        fi
        ;;
      github-release)
        url="$(jq -r '.url // ""' <<<"$source")"
        # https://github.com/OWNER/REPO/releases/download/TAG/FILE
        rest="${url#https://github.com/}"
        case "$rest" in
          */*/releases/download/*/*) ;;
          *) fail "the plan gives $id the GitHub release source '$url', which is no release asset URL" ;;
        esac
        repo="${rest%%/releases/download/*}"
        rest="${rest#*/releases/download/}"
        release_tag="${rest%%/*}"
        file="${rest#*/}"
        want="$(jq -r --arg f "$file" '.artifact.files[] | select(.name == $f) | .sha256' <<<"$item")"
        [ -n "$want" ] || fail "the plan gives $id the source $url for a file its artifact does not have"
        api --paginate "repos/$repo/releases?per_page=100" | jq -s 'add // []' >"$work/releases.json" ||
          api_failed "could not list the releases of $repo to check $url"
        rel="$(jq -c --arg t "$release_tag" '[.[] | select(.tag_name == $t and (.draft | not))] | first // empty' "$work/releases.json")"
        asset=""
        [ -z "$rel" ] || asset="$(jq -c --arg f "$file" '.assets[] | select(.name == $f)' <<<"$rel")"
        if [ -z "$asset" ]; then
          echo "$id: $repo has no published release $release_tag with the asset $file" >>"$work/sources.bad"
          continue
        fi
        got="$(asset_digest "$asset" "$repo")"
        if [ "$got" != "$want" ]; then
          echo "$id: the asset $file of $release_tag in $repo has sha256 $got, not the $want its tag lists" >>"$work/sources.bad"
        else
          say "$id: $url is the file its tag lists"
        fi
        ;;
      object-store)
        url="$(jq -r '.url // ""' <<<"$source")"
        case "$url" in
          s3://*/* | gs://*/*)
            rest="${url#*://}"
            base="${url%%://*}://${rest%%/*}"
            key="${rest#*/}"
            ;;
          https://*.blob.core.windows.net/*/*)
            rest="${url#https://}"
            base="https://${rest%%/*}"
            rest="${rest#*/}"
            base="$base/${rest%%/*}"
            key="${rest#*/}"
            ;;
          *) fail "the plan gives $id the object source '$url', which names no bucket and key" ;;
        esac
        store_locate "$base" "$key"
        got="$(store_probe </dev/null)"
        # An object key need not carry the file's name: the object
        # must hold the digest of one of the artifact's files.
        if [ "$got" = absent ]; then
          echo "$id: $store_where is not there" >>"$work/sources.bad"
        elif ! jq -e --arg d "$got" 'any(.artifact.files[]; .sha256 == $d)' >/dev/null <<<"$item"; then
          echo "$id: $store_where has the sha256 '$got', which its tag lists for no file of $(jq -r .artifact.name <<<"$item")" >>"$work/sources.bad"
        else
          say "$id: $store_where holds the file its tag lists"
        fi
        ;;
      *)
        fail "the plan gives $id a source of kind $kind, which deploy-apply cannot check: use the deploy actions of the same revision as the relmap that plans"
        ;;
    esac
  done 6< <(jq -c '.artifact.sources // [] | .[]' <<<"$item")
}
