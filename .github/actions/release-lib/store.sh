# shellcheck shell=bash disable=SC2034,SC2154
# Object stores as release-object-store and release-verify read them:
# the scheme of a target's url names the cloud's own CLI, which takes
# its credentials from the job (the clouds' OIDC login actions). Each
# object carries its SHA-256 as the metadata key `sha256`. Sourced
# after release.sh.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

# Where the object $2 of the store at the url $1 lives: sets store_cli
# (aws, gcloud or az), store_where (the object's url, for messages) and
# what that CLI addresses it by.
store_locate() {
  local url="${1%/}" key="${2#/}" rest host path prefix
  case "$url" in
    s3://*)
      store_cli=aws
      rest="${url#s3://}"
      s3_bucket="${rest%%/*}"
      prefix=""
      case "$rest" in */*) prefix="${rest#*/}" ;; esac
      s3_key="${prefix:+$prefix/}$key"
      store_where="s3://$s3_bucket/$s3_key"
      ;;
    gs://*)
      store_cli=gcloud
      gs_url="$url/$key"
      store_where="$gs_url"
      ;;
    https://*.blob.core.windows.net/*)
      store_cli=az
      rest="${url#https://}"
      host="${rest%%/*}"
      az_account="${host%.blob.core.windows.net}"
      path="${rest#*/}"
      az_container="${path%%/*}"
      prefix=""
      case "$path" in */*) prefix="${path#*/}" ;; esac
      az_name="${prefix:+$prefix/}$key"
      store_where="https://$host/$az_container/$az_name"
      ;;
    *)
      fail "the object store url $1 is none of s3://, gs:// or https://ACCOUNT.blob.core.windows.net/: no CLI to reach it"
      ;;
  esac
  [ -n "$key" ] || fail "an object of the store $1 has no key"
}

# The sha256 metadata of the located object; "absent" when there is no
# such object, "" when it carries none.
store_probe() {
  local status=0
  case "$store_cli" in
    aws)
      aws s3api head-object --bucket "$s3_bucket" --key "$s3_key" --output json \
        >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
    gcloud)
      gcloud storage objects describe "$gs_url" --raw --format=json \
        >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
    az)
      az storage blob show --account-name "$az_account" --container-name "$az_container" \
        --name "$az_name" --auth-mode login --output json \
        >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
  esac
  if [ "$status" != 0 ]; then
    if grep -Eq '\(404\)|Not Found|NoSuchKey|not found: 404|BlobNotFound' "$work/store.err"; then
      echo absent
      return 0
    fi
    cat "$work/store.err" >&2
    fail "could not look up $store_where"
  fi
  # S3 returns user metadata as Metadata, GCS (raw) and Azure as metadata.
  jq -r '(.Metadata // .metadata // {}).sha256 // ""' "$work/store.out"
}

# Uploads the file $1 with the sha256 $2 to the located object, only
# where no object is there: the CLIs' create-only preconditions keep an
# object that appeared since the probe.
store_put() {
  local file="$1" sha="$2" status=0
  case "$store_cli" in
    aws)
      aws s3api put-object --bucket "$s3_bucket" --key "$s3_key" --body "$file" \
        --metadata "sha256=$sha" --if-none-match '*' --output json \
        >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
    gcloud)
      gcloud storage cp "$file" "$gs_url" --custom-metadata="sha256=$sha" \
        --if-generation-match=0 >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
    az)
      az storage blob upload --account-name "$az_account" --container-name "$az_container" \
        --name "$az_name" --file "$file" --metadata "sha256=$sha" --if-none-match '*' \
        --auth-mode login --only-show-errors --no-progress --output json \
        >"$work/store.out" 2>"$work/store.err" || status=$?
      ;;
  esac
  if [ "$status" != 0 ]; then
    cat "$work/store.err" >&2
    if grep -Eq 'PreconditionFailed|412|ConditionNotMet|BlobAlreadyExists' "$work/store.err"; then
      fail "$store_where appeared while this run uploaded it: run again to check it"
    fi
    fail "could not upload $store_where"
  fi
}
