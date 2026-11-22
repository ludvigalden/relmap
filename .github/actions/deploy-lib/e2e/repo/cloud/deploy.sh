#!/bin/sh
# The fake cloud of e2e.sh's scratch repository, POSIX sh and no jq:
# every form of the deploy action fake-deploy, by RELMAP_DEPLOY_FORM.
# A deployment's state is the directory $FAKE_CLOUD/<deployment name>:
# `version`, `build`, `since` and `serial` (bumped by each apply). Each
# call is appended to $FAKE_CLOUD/calls as `FORM ID VERSION`.
#
#   probe  the deploy-live answer: live with the stamp, or absent
#   plan   writes the serial and the target into $RELMAP_DEPLOY_PLAN
#   apply  applies the saved plan; one whose serial is not the current
#          one is stale and refused, as terraform refuses a stale plan
#   drift  exit 2 (drift) where $FAKE_CLOUD/<name>/drift exists
#
# `since` is $FAKE_CLOUD_NOW, the clock e2e.sh gives relmap.
set -eu

: "${FAKE_CLOUD:?the fake cloud needs FAKE_CLOUD}"
dir="$FAKE_CLOUD/${RELMAP_DEPLOY_NAME:?}"
echo "${RELMAP_DEPLOY_FORM:?} ${RELMAP_DEPLOY_ID:?} ${RELMAP_DEPLOY_VERSION:-}" >>"$FAKE_CLOUD/calls"

serial() {
  cat "$dir/serial" 2>/dev/null || echo 0
}

case "$RELMAP_DEPLOY_FORM" in
  probe)
    if [ -f "$dir/build" ]; then
      printf '{"schema":"relmap.deploy-live/1.0","state":"live","version":"%s","build":"%s","since":"%s","drift":null,"detail":"serial %s"}\n' \
        "$(cat "$dir/version")" "$(cat "$dir/build")" "$(cat "$dir/since")" "$(serial)"
    else
      printf '{"schema":"relmap.deploy-live/1.0","state":"absent"}\n'
    fi
    ;;
  plan)
    printf 'serial=%s\nversion=%s\nbuild=%s\n' "$(serial)" "${RELMAP_DEPLOY_VERSION:?}" "${RELMAP_DEPLOY_BUILD:?}" \
      >"${RELMAP_DEPLOY_PLAN:?}"
    echo "plan: $RELMAP_DEPLOY_ID ${RELMAP_DEPLOY_PREVIOUS_VERSION:-nothing} to $RELMAP_DEPLOY_VERSION"
    ;;
  apply)
    [ -f "${RELMAP_DEPLOY_PLAN:?}" ] || {
      echo "fake cloud: no saved plan at $RELMAP_DEPLOY_PLAN" >&2
      exit 1
    }
    planned="$(sed -n 's/^serial=//p' "$RELMAP_DEPLOY_PLAN")"
    [ "$planned" = "$(serial)" ] || {
      echo "Error: Saved plan is stale" >&2
      exit 1
    }
    next=$(($(serial) + 1))
    mkdir -p "$dir"
    sed -n 's/^version=//p' "$RELMAP_DEPLOY_PLAN" >"$dir/version"
    sed -n 's/^build=//p' "$RELMAP_DEPLOY_PLAN" >"$dir/build"
    echo "${FAKE_CLOUD_NOW:?}" >"$dir/since"
    echo "$next" >"$dir/serial"
    echo "applied $RELMAP_DEPLOY_ID $(cat "$dir/version")"
    ;;
  drift)
    [ ! -f "$dir/drift" ] || exit 2
    ;;
  *)
    echo "fake cloud: no form $RELMAP_DEPLOY_FORM" >&2
    exit 64
    ;;
esac
