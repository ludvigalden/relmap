# shellcheck shell=bash disable=SC2034,SC2154
# OCI registries as release-oci and release-verify read them, through
# crane, which takes its credentials from the docker config
# (docker/login-action or `crane auth login`). Sourced after release.sh.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

# The manifest digest a reference names, or "absent" when the registry
# has no such tag or repository.
oci_digest() {
  local status=0
  crane digest "$1" >"$work/crane.out" 2>"$work/crane.err" </dev/null || status=$?
  if [ "$status" = 0 ]; then
    tr -d '[:space:]' <"$work/crane.out"
    echo
    return 0
  fi
  if grep -Eq 'MANIFEST_UNKNOWN|NAME_UNKNOWN|NOT_FOUND|status code 404' "$work/crane.err"; then
    echo absent
    return 0
  fi
  cat "$work/crane.err" >&2
  fail "could not ask the registry for the digest of $1"
}

# Where the tag $2 of the repository reference $1 stands for the
# version $3 with the digest $4: `absent`, `ours`, `higher <version>`
# (it points at a version above $3, found among the repository's
# version tags), or `other <digest>` (a lower or unknown version).
oci_channel() {
  local ref="$1" channel_tag="$2" ours="$3" digest="$4" current candidate candidate_digest
  current="$(oci_digest "$ref:$channel_tag")" || exit 1
  if [ "$current" = absent ]; then
    echo absent
    return
  fi
  if [ "$current" = "$digest" ]; then
    echo ours
    return
  fi
  crane ls "$ref" >"$work/crane.tags" 2>"$work/crane.err" </dev/null || {
    cat "$work/crane.err" >&2
    fail "could not list the tags of $ref"
  }
  semver_higher "$ours" <"$work/crane.tags" >"$work/crane.higher"
  while IFS= read -r candidate; do
    candidate_digest="$(oci_digest "$ref:$candidate")" || exit 1
    if [ "$candidate_digest" = "$current" ]; then
      echo "higher $candidate"
      return
    fi
  done <"$work/crane.higher"
  echo "other $current"
}

# Unpacks the OCI image layout archive $1 into the directory $2 and
# prints the digest of the one manifest its index.json names, the
# digest crane pushes it as.
oci_layout_digest() {
  local archive="$1" dir="$2" count digest hex
  rm -rf "$dir"
  mkdir -p "$dir"
  tar -xf "$archive" -C "$dir" || fail "could not unpack $archive"
  [ -f "$dir/oci-layout" ] && [ -f "$dir/index.json" ] ||
    fail "$archive is not an OCI image layout (no oci-layout and index.json at its top)"
  count="$(jq '.manifests | length' "$dir/index.json")"
  [ "$count" = 1 ] ||
    fail "the index.json of $archive names $count manifests; a release's OCI archive is the layout of one image or one image index"
  digest="$(jq -r '.manifests[0].digest' "$dir/index.json")"
  case "$digest" in
    sha256:*) hex="${digest#sha256:}" ;;
    *) fail "the manifest of $archive has the digest $digest, not a sha256 one" ;;
  esac
  [ -f "$dir/blobs/sha256/$hex" ] || fail "$archive lacks the blob of its manifest $digest"
  [ "$(sha256_of "$dir/blobs/sha256/$hex")" = "$hex" ] ||
    fail "the manifest blob of $archive does not have its digest $digest"
  echo "$digest"
}
