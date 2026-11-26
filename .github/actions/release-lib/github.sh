# shellcheck shell=bash disable=SC2034,SC2154
# The GitHub side of a release, for the release-* actions: the one
# place they call GitHub, and the release's annotated tag, which every
# publisher reads as the commitment of what the release is. Sourced
# after release.sh and decision_load.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

# Writes the response body to stdout, and keeps gh's error line in
# $work/api.err for callers that tell a missing object (HTTP 404) from
# a failure.
api() {
  gh api "$@" 2>"$work/api.err" </dev/null
}

not_found() {
  grep -q 'HTTP 404' "$work/api.err"
}

api_failed() {
  cat "$work/api.err" >&2
  fail "$*"
}

# api_failed for a call that creates or publishes a release, a tag or a
# ref. Creating a draft release at a commit whose .github/workflows
# differ from the default branch's was refused (HTTP 403) to tokens
# without Workflows write, the workflow's own among them; tag objects
# and refs there were accepted. Any of these calls gets the same one
# error on a 403, should GitHub refuse it too.
ref_failed() {
  if grep -q 'HTTP 403' "$work/api.err"; then
    sed 's/^/  /' "$work/api.err" >&2
    # The job may name the token it passed (RELMAP_RELEASE_TOKEN_SOURCE:
    # app, secret or workflow), so the error can say which token was
    # refused rather than which one might have been.
    local need="Contents read/write and Workflows read/write on $repo"
    case "${RELMAP_RELEASE_TOKEN_SOURCE:-}" in
    app)
      fail "$* (HTTP 403): the GitHub App's token (RELMAP_APP_ID) was refused at the commit $commit of $tag, whose workflow files differ from the default branch's. The App needs $need: grant both in the App's permissions, accept the change on its installation, and install it on $repo"
      ;;
    secret)
      fail "$* (HTTP 403): the token in the secret RELMAP_RELEASE_TOKEN was refused at the commit $commit of $tag, whose workflow files differ from the default branch's. It needs $need: a fine-grained token must list this repository and not be expired"
      ;;
    workflow)
      fail "$* (HTTP 403): the commit $commit of $tag carries workflow files that differ from the default branch's, and GitHub refused the workflow's own token (GITHUB_TOKEN) there. No release token is visible to this job: install a GitHub App with $need and set the variable RELMAP_APP_ID and the secret RELMAP_APP_KEY (its private key), or store a fine-grained token with those permissions as the secret RELMAP_RELEASE_TOKEN; either must be a repository or organization Actions variable or secret, not an environment's"
      ;;
    *)
      fail "$* (HTTP 403): the commit $commit of $tag carries workflow files that differ from the default branch's, and GitHub refused the workflow's own token (GITHUB_TOKEN) there. Pass this action a token with $need as its token input: a GitHub App installation token (actions/create-github-app-token), or a fine-grained token stored as the secret RELMAP_RELEASE_TOKEN"
      ;;
    esac
  fi
  api_failed "$*"
}

# Looks up the release's tag in the repository $1. Sets tag_state to
# `absent`, or to `minted` with the annotation's digest lines in
# $work/tag.sums and its OCI manifest digest lines in $work/tag.oci
# (empty for a tag minted before release-mint wrote them). Any tag of
# that name that is not this release's (a lightweight tag, another
# commit, another first line, another list of files) fails the script
# before it writes anything.
#
# The message (relmap.tag) is the identity line, a blank line, the
# sha256sum lines of every file, and, after another blank line, one
# `oci sha256:HEX  FILE` line per OCI image layout archive.
tag_read() {
  local repo="$1" wait="${2:-}" ref type object peeled first tries=0
  tag_state=absent
  # A step that follows the one that minted the tag passes `wait`:
  # GitHub may answer 404 for a ref created moments ago, so a missing
  # tag is looked up again, for up to RELMAP_TAG_WAIT seconds (30).
  until ref="$(api "repos/$repo/git/ref/tags/$tag")"; do
    not_found || api_failed "could not look up the tag $tag in $repo"
    if [ -z "$wait" ] || [ "$tries" -ge "${RELMAP_TAG_WAIT:-30}" ]; then
      return 0
    fi
    tries=$((tries + 1))
    sleep 1
  done
  type="$(jq -r .object.type <<<"$ref")"
  [ "$type" = tag ] ||
    fail "the tag $tag exists in $repo as a lightweight tag (at $(jq -r .object.sha <<<"$ref")), not the annotated tag of $what: nothing was changed"
  object="$(api "repos/$repo/git/tags/$(jq -r .object.sha <<<"$ref")")" ||
    api_failed "could not read the tag object of $tag in $repo"
  peeled="$(jq -r '"\(.object.type) \(.object.sha)"' <<<"$object")"
  [ "$peeled" = "commit $commit" ] ||
    fail "the tag $tag in $repo points at $peeled, not at the build commit $commit of $what: nothing was changed"
  jq -r .message <<<"$object" >"$work/annotation"
  first="$(head -n 1 "$work/annotation")"
  [ "$first" = "$tag_message" ] ||
    fail "the tag $tag in $repo says '$first', not this release's '$tag_message': nothing was changed"
  # The digest lines: between the first and the second blank line. The
  # OCI lines: after the second.
  awk 'blank == 1 && /^$/ { exit } blank == 1 { print } /^$/ { blank++ }' \
    "$work/annotation" >"$work/tag.sums"
  awk 'blank >= 2 && length($0) > 0 { print } /^$/ { blank++ }' "$work/annotation" >"$work/tag.oci"
  if grep -qv '^oci sha256:[0-9a-f]\{64\}  ' "$work/tag.oci"; then
    fail "the tag $tag in $repo has lines after its digests that are no 'oci sha256:DIGEST  FILE' lines: release-mint wrote no such tag, and nothing was changed"
  fi
  cut -d' ' -f3- "$work/tag.sums" | LC_ALL=C sort >"$work/tag.names"
  cmp -s "$work/release.names" "$work/tag.names" ||
    fail "the tag $tag in $repo lists other files than $what carries: $(tr '\n' ' ' <"$work/tag.names")"
  tag_state=minted
}

# The OCI manifest digest the read tag lists for the file $1, or
# nothing when it lists none.
tag_oci_of() {
  awk -v n="$1" '{ f = $0; sub(/^oci [^ ]+  /, "", f); if (f == n) print $2 }' "$work/tag.oci"
}

# tag_read for a publisher: the tag must be minted, and each file the
# publisher is about to send must be the one the tag lists. A rebuild
# that is not byte for byte the minted one is refused here, before any
# write.
tag_require() {
  local repo="$1" dir="$2" names="$3" name got want
  tag_read "$repo" wait
  [ "$tag_state" = minted ] ||
    fail "the tag $tag of $what is not minted in $repo: run release-mint before publishing to any target"
  [ -n "$dir" ] || return 0
  while IFS= read -r name; do
    [ -f "$dir/$name" ] || fail "$dir/$name of $what is not there"
    got="$(sha256_of "$dir/$name")"
    want="$(sum_of "$name" "$work/tag.sums")"
    [ "$got" = "$want" ] ||
      fail "$dir/$name has sha256 $got; the tag $tag lists $want: the files are not the build the tag was minted from (rebuild from $commit reproducibly, or use the files that were minted): nothing was published"
  done <"$names"
}

# The releases of the tag in the repository $1, oldest first, in
# $work/ours.json: drafts have no tag yet, so they are found by listing
# every release, not by asking for the tag.
releases_of_tag() {
  api --paginate "repos/$1/releases?per_page=100" | jq -s 'add // []' >"$work/releases.json" ||
    api_failed "could not list the releases of $1"
  jq -c --arg tag "$tag" '[.[] | select(.tag_name == $tag)] | sort_by(.id)' \
    "$work/releases.json" >"$work/ours.json"
}

# The SHA-256 of a release asset of the repository $2: the digest
# GitHub reports for it, or the digest of its download where GitHub
# reports none. An upload that broke off leaves an asset that is not
# `uploaded`, which has none.
asset_digest() {
  local asset="$1" repo="$2" digest id
  if [ "$(jq -r '.state // "uploaded"' <<<"$asset")" != uploaded ]; then
    echo "incomplete"
    return
  fi
  digest="$(jq -r '.digest // ""' <<<"$asset")"
  case "$digest" in
    sha256:*)
      echo "${digest#sha256:}"
      return
      ;;
  esac
  id="$(jq -r .id <<<"$asset")"
  api -H "Accept: application/octet-stream" "repos/$repo/releases/assets/$id" >"$work/asset" ||
    api_failed "could not download the asset $(jq -r .name <<<"$asset") of $tag"
  sha256_of "$work/asset"
}

# Holds the release $1 of the repository $2 to the files named in $3
# and the sha256sum list $4 (which is also its SHA256SUMS): every file,
# SHA256SUMS itself, and nothing else. Prints what is wrong and fails
# when anything is.
assets_verify() {
  local rel="$1" repo="$2" names="$3" sums="$4" bad="" name got want asset
  while IFS= read -r name; do
    asset="$(jq -c --arg n "$name" '.assets[] | select(.name == $n)' <<<"$rel")"
    if [ -z "$asset" ]; then
      bad="$bad $name (missing)"
      continue
    fi
    got="$(asset_digest "$asset" "$repo")"
    if [ "$name" = SHA256SUMS ]; then
      want="$(sha256_of "$sums")"
    else
      want="$(sum_of "$name" "$sums")"
    fi
    [ "$got" = "$want" ] || bad="$bad $name (sha256 $got, the tag says $want)"
  done < <(cat "$names" && echo SHA256SUMS)
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    grep -qxF "$name" "$names" || [ "$name" = SHA256SUMS ] || bad="$bad $name (not of this release)"
  done < <(jq -r '.assets[].name' <<<"$rel")
  if [ -n "$bad" ]; then
    echo "$bad"
    return 1
  fi
}
