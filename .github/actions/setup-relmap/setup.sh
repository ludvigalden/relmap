#!/usr/bin/env bash
# The steps of the setup-relmap action that are not caches: `plan` says
# where everything goes and which archive this runner takes, `install`
# puts relmap on PATH from a release archive checked against the
# release's SHA256SUMS, or builds it from a checkout. Every input comes
# from an INPUT_* variable the action sets; every result is a step
# output or a line of GITHUB_ENV / GITHUB_PATH.
set -euo pipefail

fail() {
  echo "::error title=setup-relmap::$*" >&2
  exit 1
}

out() {
  echo "$1=$2" >>"$GITHUB_OUTPUT"
}

# The release target of this machine: the archive name's triple.
target_of_host() {
  local os arch libc
  case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    *) fail "relmap ships for Linux and macOS only, not $(uname -s)" ;;
  esac
  case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) fail "relmap ships for x86_64 and aarch64 only, not $(uname -m)" ;;
  esac
  if [ "$os" = darwin ]; then
    echo "$arch-apple-darwin"
    return
  fi
  libc="${INPUT_LIBC:-auto}"
  if [ "$libc" = auto ]; then
    if [ -e /etc/alpine-release ] || ldd --version 2>&1 | grep -qi musl; then
      libc=musl
    else
      libc=gnu
    fi
  fi
  case "$libc" in
    gnu | musl) ;;
    *) fail "libc is gnu, musl or auto, not $libc" ;;
  esac
  echo "$arch-unknown-linux-$libc"
}

# A digest of the files whose content decides which tools the store
# holds: git's blob ids of the tracked files the patterns name, so an
# untracked map.local/ never moves it and no file is read.
key_files_digest() {
  local dir="$1" patterns="$2"
  local -a specs=()
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    [ -n "$line" ] && specs+=("$line")
  done <<<"$patterns"
  if [ "${#specs[@]}" -eq 0 ]; then
    echo none
    return
  fi
  git -C "$dir" ls-files --stage -- "${specs[@]}" | sha256_stdin | cut -c1-16
}

sha256_stdin() {
  if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1
}

sha256_file() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

plan() {
  local mode target base store bin_dir digest
  if [ -n "${INPUT_SOURCE:-}" ] && [ -n "${INPUT_REF:-}" ]; then
    fail "give source or ref, not both"
  fi
  if [ -n "${INPUT_SOURCE:-}" ]; then
    mode=source
  elif [ -n "${INPUT_REF:-}" ]; then
    mode=ref
  else
    mode=release
    [ -n "${INPUT_VERSION:-}" ] || fail "give the version of relmap to install"
    case "$INPUT_VERSION" in
      v*) fail "the version is X.Y.Z without the v of its tag: ${INPUT_VERSION#v}" ;;
      latest) fail "the version is pinned (X.Y.Z): latest would move the tools and the cache keys under a running pipeline" ;;
    esac
  fi
  target="$(target_of_host)"
  base="${RUNNER_TEMP:?}/relmap-ci"
  store="${INPUT_STORE:-$base/store}"
  if [ "$mode" = release ]; then
    bin_dir="${RUNNER_TOOL_CACHE:-$base/tools}/relmap/$INPUT_VERSION/$target"
  else
    bin_dir="$base/bin"
  fi
  digest="$(key_files_digest "${INPUT_WORKING_DIRECTORY:-.}" "${INPUT_CACHE_KEY_FILES:-}")"
  mkdir -p "$store" "$bin_dir"

  out mode "$mode"
  out target "$target"
  out store "$store"
  out bin-dir "$bin_dir"
  out bootstrap-target "$base/bootstrap-target"
  out digest "$digest"
}

# The archive and SHA256SUMS of a release, through the REST API: curl
# and jq where both are on PATH, else gh. The asset endpoint serves a
# private repository's assets to a token that can read it, where the
# release's download URLs do not.
download_release() {
  local version="$1" target="$2" dir="$3"
  local asset="relmap-$version-$target.tar.gz" api="${GITHUB_API_URL:-https://api.github.com}"
  local tag="repos/$INPUT_REPOSITORY/releases/tags/v$version" release name id
  local unreadable="no release v$version of $INPUT_REPOSITORY is readable with the token given;"
  unreadable="$unreadable while that repository is private, token must be one that can read it"
  if command -v curl >/dev/null && command -v jq >/dev/null; then
    local -a auth=(-H "Authorization: Bearer $GH_TOKEN" -H "X-GitHub-Api-Version: 2022-11-28")
    release="$(curl -fsSL "${auth[@]}" -H "Accept: application/vnd.github+json" "$api/$tag")" ||
      fail "$unreadable"
    for name in "$asset" SHA256SUMS; do
      id="$(jq -r --arg n "$name" '.assets[] | select(.name == $n) | .id' <<<"$release")"
      [ -n "$id" ] || fail "release v$version of $INPUT_REPOSITORY has no asset $name"
      curl -fsSL "${auth[@]}" -H "Accept: application/octet-stream" \
        -o "$dir/$name" "$api/repos/$INPUT_REPOSITORY/releases/assets/$id" ||
        fail "could not download $name of v$version"
    done
  elif command -v gh >/dev/null; then
    for name in "$asset" SHA256SUMS; do
      id="$(gh api "$tag" --jq ".assets[] | select(.name == \"$name\") | .id")" ||
        fail "$unreadable"
      [ -n "$id" ] || fail "release v$version of $INPUT_REPOSITORY has no asset $name"
      gh api -H "Accept: application/octet-stream" \
        "repos/$INPUT_REPOSITORY/releases/assets/$id" >"$dir/$name" ||
        fail "could not download $name of v$version"
    done
  else
    fail "downloading a release needs curl and jq, or gh, on PATH"
  fi
}

install_release() {
  local version="$INPUT_VERSION" target="$PLAN_TARGET" bin_dir="$PLAN_BIN_DIR"
  if [ -x "$bin_dir/relmap" ] && [ "$("$bin_dir/relmap" --version)" = "relmap $version" ]; then
    echo "relmap $version for $target is in the tool cache"
    return
  fi
  local dl
  dl="$(mktemp -d)"
  download_release "$version" "$target" "$dl"
  local asset="relmap-$version-$target.tar.gz" line
  line="$(grep -E "^[0-9a-f]{64}  $asset\$" "$dl/SHA256SUMS")" ||
    fail "SHA256SUMS of v$version lists no digest for $asset"
  if [ "${line%% *}" != "$(sha256_file "$dl/$asset")" ]; then
    fail "$asset does not have the digest SHA256SUMS of v$version lists for it"
  fi
  echo "$asset matches its digest in SHA256SUMS"
  tar -xzf "$dl/$asset" -C "$bin_dir" relmap
  rm -rf "$dl"
}

# The toolchain a relmap checkout pins, with the components relmap's
# Rust checks run (so relmap takes it from the host and installs no
# toolchain of its own into the store), then the release build of the
# command line into a target directory the build cache keeps.
install_build() {
  local src="$1" channel
  [ -f "$src/Cargo.toml" ] || fail "$src holds no Cargo.toml: it is not a relmap checkout"
  channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$src/rust-toolchain.toml" 2>/dev/null || true)"
  if [ -n "$channel" ] && command -v rustup >/dev/null; then
    rustup toolchain install "$channel" --profile minimal \
      --component rustfmt --component clippy --no-self-update
  fi
  (
    cd "$src"
    CARGO_TARGET_DIR="$PLAN_BOOTSTRAP_TARGET" cargo build --release --locked -p relmap
  )
  cp "$PLAN_BOOTSTRAP_TARGET/release/relmap" "$PLAN_BIN_DIR/relmap"
}

checkout_ref() {
  local dir="$RUNNER_TEMP/relmap-ci/src" server="${GITHUB_SERVER_URL:-https://github.com}" auth
  rm -rf "$dir"
  mkdir -p "$dir"
  auth="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$GH_TOKEN" | base64 | tr -d '\n')"
  git -C "$dir" init -q
  git -C "$dir" remote add origin "$server/$INPUT_REPOSITORY"
  git -C "$dir" -c http.extraheader="$auth" fetch -q --depth 1 origin "$INPUT_REF" ||
    fail "could not fetch $INPUT_REF of $INPUT_REPOSITORY with the token given"
  git -C "$dir" checkout -q --detach FETCH_HEAD
  echo "$dir"
}

install() {
  case "$PLAN_MODE" in
    release) install_release ;;
    source) install_build "$INPUT_SOURCE" ;;
    ref) install_build "$(checkout_ref)" ;;
  esac
  local relmap="$PLAN_BIN_DIR/relmap" said version
  chmod +x "$relmap"
  said="$("$relmap" --version)" || fail "the relmap installed does not run on $PLAN_TARGET"
  version="${said#relmap }"
  if [ "$PLAN_MODE" = release ] && [ "$version" != "$INPUT_VERSION" ]; then
    fail "the archive of v$INPUT_VERSION holds a relmap that says: $said"
  fi
  echo "$PLAN_BIN_DIR" >>"$GITHUB_PATH"
  echo "RELMAP_STORE=$PLAN_STORE" >>"$GITHUB_ENV"
  echo "$said at $relmap; store $PLAN_STORE"
  out version "$version"
  out path "$relmap"
}

case "${1:-}" in
  plan) plan ;;
  install) install ;;
  *) fail "usage: setup.sh plan|install" ;;
esac
