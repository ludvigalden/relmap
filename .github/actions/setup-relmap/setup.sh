#!/usr/bin/env bash
# The steps of the setup-relmap action that are not caches. `plan` says
# which relmap this run gets and where everything goes; `install` puts
# that relmap on PATH and says the version it presents.
#
# Which relmap: by default the one of the action's own revision, so the
# relmap a caller gets moves with the ref it names the action by, and a
# pull request of this repository gets the relmap of its own tree. That
# revision is the checkout the action sits in when it is used as a
# local action, else a clone of the action's repository at the ref the
# action was named by. `ref` names another revision of the repository,
# `source` another checkout, and `version` a release, installed from
# its archive.
#
# A revision is built from source unless it is exactly a release: its
# workspace version X.Y.Z is the tag vX.Y.Z's commit and that release
# has an archive for this runner, which is then installed instead. The
# version a revision presents is what `relmap version tools/relmap`
# says in it: X.Y.Z for a release, X.Y.Z+unknown.HASH while changes are
# unreleased.
#
# Every input comes from an INPUT_* or PLAN_* variable the action sets;
# every result is a step output or a line of GITHUB_ENV / GITHUB_PATH.
set -euo pipefail

# Fails the step; while an attempt that has a fallback runs (TRYING
# set), says why as a warning and fails only the attempt.
fail() {
  if [ -n "${TRYING:-}" ]; then
    echo "::warning title=setup-relmap::$*" >&2
  else
    echo "::error title=setup-relmap::$*" >&2
  fi
  exit 1
}

warn() {
  echo "::warning title=setup-relmap::$*" >&2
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

sha256_stdin() {
  if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1
}

sha256_file() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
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

# The header git sends the token in, as actions/checkout sends it.
auth_header() {
  printf 'AUTHORIZATION: basic %s' "$(printf 'x-access-token:%s' "$GH_TOKEN" | base64 | tr -d '\n')"
}

repo_url() {
  echo "${GITHUB_SERVER_URL:-https://github.com}/$1"
}

# The commit a ref of a remote repository names: a full hash as it is,
# else a tag (peeled) before a branch.
resolve_ref() {
  local repository="$1" ref="$2" refs sha
  if [[ "$ref" =~ ^[0-9a-f]{40}$ ]]; then
    echo "$ref"
    return
  fi
  refs="$(git -c http.extraheader="$(auth_header)" ls-remote "$(repo_url "$repository")" \
    "refs/tags/$ref^{}" "refs/tags/$ref" "refs/heads/$ref")" ||
    fail "could not read the refs of $repository with the token given;" \
      "while that repository is private, token must be one that can read it"
  for want in "refs/tags/$ref^{}" "refs/tags/$ref" "refs/heads/$ref"; do
    sha="$(awk -v r="$want" '$2 == r { print $1 }' <<<"$refs")"
    if [ -n "$sha" ]; then
      echo "$sha"
      return
    fi
  done
  fail "$repository has no tag or branch $ref; give a tag, a branch or a full commit hash"
}

# The repository and ref the action was named by, from where the runner
# put it: _actions/OWNER/REPO/REF/.github/actions/setup-relmap.
action_origin() {
  local path="${GITHUB_ACTION_PATH:?}" rest
  rest="${path#*/_actions/}"
  [ "$rest" != "$path" ] || return 1
  rest="${rest%/.github/actions/setup-relmap}"
  local owner="${rest%%/*}"
  rest="${rest#*/}"
  local repo="${rest%%/*}"
  local ref="${rest#*/}"
  [ -n "$owner" ] && [ -n "$repo" ] && [ -n "$ref" ] && [ "$ref" != "$rest" ] || return 1
  echo "$owner/$repo $ref"
}

plan() {
  local mode target base store bin_dir digest repository="${INPUT_REPOSITORY:-}"
  local root="" ref="" commit="" key=""
  local given=0
  for v in "${INPUT_VERSION:-}" "${INPUT_SOURCE:-}" "${INPUT_REF:-}"; do
    [ -n "$v" ] && given=$((given + 1))
  done
  [ "$given" -le 1 ] || fail "give at most one of version, source and ref"
  target="$(target_of_host)"
  base="${RUNNER_TEMP:?}/relmap-ci"

  if [ -n "${INPUT_VERSION:-}" ]; then
    mode=release
    case "$INPUT_VERSION" in
      v*) fail "the version is X.Y.Z without the v of its tag: ${INPUT_VERSION#v}" ;;
      latest) fail "the version is a release, X.Y.Z; leave it out to take the relmap of the action's own revision" ;;
    esac
    [ -n "$repository" ] || repository=ludvigalden/relmap
    key="relmap-bin-$INPUT_VERSION-$target"
  else
    if [ -n "${INPUT_SOURCE:-}" ]; then
      root="$(cd "$INPUT_SOURCE" && pwd)" || fail "no directory $INPUT_SOURCE"
    elif [ -n "${INPUT_REF:-}" ]; then
      ref="$INPUT_REF"
    elif root="$(cd "${GITHUB_ACTION_PATH:?}/../../.." 2>/dev/null && pwd)" &&
      [ "$(git -C "$root" rev-parse --show-toplevel 2>/dev/null)" = "$root" ]; then
      : # a local action: the relmap checkout it sits in
    else
      root=""
      local origin
      origin="$(action_origin)" ||
        fail "cannot tell which revision $GITHUB_ACTION_PATH is; give version, ref or source"
      [ -n "$repository" ] || repository="${origin%% *}"
      ref="${origin#* }"
    fi
    [ -n "$repository" ] || repository=ludvigalden/relmap
    if [ -n "$root" ]; then
      mode=checkout
      git -C "$root" rev-parse HEAD >/dev/null 2>&1 ||
        fail "$root is not a git checkout of relmap: the version it presents is read from its history"
      commit="$(git -C "$root" rev-parse HEAD)"
      if [ -n "$(git -C "$root" status --porcelain --untracked-files=no)" ]; then
        commit="$commit-dirty-$(git -C "$root" diff HEAD | sha256_stdin | cut -c1-16)"
      fi
    else
      mode=clone
      commit="$(resolve_ref "$repository" "$ref")"
    fi
    key="relmap-bin-$target-$commit"
  fi

  store="${INPUT_STORE:-$base/store}"
  bin_dir="$base/bin/$target"
  digest="$(key_files_digest "${INPUT_WORKING_DIRECTORY:-.}" "${INPUT_CACHE_KEY_FILES:-}")"
  mkdir -p "$store" "$bin_dir"

  out mode "$mode"
  out repository "$repository"
  out root "$root"
  out commit "$commit"
  out target "$target"
  out store "$store"
  out bin-dir "$bin_dir"
  out bin-key "$key"
  # One per mode: cargo keys path crates relative to their workspace,
  # so two checkouts sharing a target directory can reuse each other's.
  out bootstrap-target "$base/bootstrap-target/$mode"
  out digest "$digest"
}

# The archive and SHA256SUMS of a release, through the REST API: curl
# and jq where both are on PATH, else gh. The asset endpoint serves a
# private repository's assets to a token that can read it, where the
# release's download URLs do not.
download_release() {
  local version="$1" target="$2" dir="$3"
  local asset="relmap-$version-$target.tar.gz" api="${GITHUB_API_URL:-https://api.github.com}"
  local tag="repos/$PLAN_REPOSITORY/releases/tags/v$version" release name id
  local unreadable="no release v$version of $PLAN_REPOSITORY is readable with the token given;"
  unreadable="$unreadable while that repository is private, token must be one that can read it"
  if command -v curl >/dev/null && command -v jq >/dev/null; then
    local -a auth=(-H "Authorization: Bearer $GH_TOKEN" -H "X-GitHub-Api-Version: 2022-11-28")
    release="$(curl -fsSL "${auth[@]}" -H "Accept: application/vnd.github+json" "$api/$tag")" ||
      fail "$unreadable"
    for name in "$asset" SHA256SUMS; do
      id="$(jq -r --arg n "$name" '.assets[] | select(.name == $n) | .id' <<<"$release")"
      [ -n "$id" ] || fail "release v$version of $PLAN_REPOSITORY has no asset $name"
      curl -fsSL "${auth[@]}" -H "Accept: application/octet-stream" \
        -o "$dir/$name" "$api/repos/$PLAN_REPOSITORY/releases/assets/$id" ||
        fail "could not download $name of v$version"
    done
  elif command -v gh >/dev/null; then
    for name in "$asset" SHA256SUMS; do
      id="$(gh api "$tag" --jq ".assets[] | select(.name == \"$name\") | .id")" ||
        fail "$unreadable"
      [ -n "$id" ] || fail "release v$version of $PLAN_REPOSITORY has no asset $name"
      gh api -H "Accept: application/octet-stream" \
        "repos/$PLAN_REPOSITORY/releases/assets/$id" >"$dir/$name" ||
        fail "could not download $name of v$version"
    done
  else
    fail "downloading a release needs curl and jq, or gh, on PATH"
  fi
}

# The release archive of this runner, checked against SHA256SUMS and
# unpacked into the bin directory. In a subshell, so a failure is the
# caller's to judge.
install_release() {
  local version="$1" dl asset line
  dl="$(mktemp -d)"
  download_release "$version" "$PLAN_TARGET" "$dl"
  asset="relmap-$version-$PLAN_TARGET.tar.gz"
  line="$(grep -E "^[0-9a-f]{64}  $asset\$" "$dl/SHA256SUMS")" ||
    fail "SHA256SUMS of v$version lists no digest for $asset"
  if [ "${line%% *}" != "$(sha256_file "$dl/$asset")" ]; then
    fail "$asset does not have the digest SHA256SUMS of v$version lists for it"
  fi
  echo "$asset matches its digest in SHA256SUMS"
  tar -xzf "$dl/$asset" -C "$PLAN_BIN_DIR" relmap
  command rm -rf "$dl"
}

# The toolchain a relmap checkout pins, with the components relmap's
# Rust checks run (so relmap takes it from the host and installs no
# toolchain of its own into the store), then the release build of the
# command line into a target directory the build cache keeps.
install_build() {
  local src="$1" channel
  if [ ! -f "$src/Cargo.toml" ] || [ ! -d "$src/tools/relmap" ]; then
    fail "$src is not a relmap checkout"
  fi
  command -v cargo >/dev/null || fail "building relmap needs cargo (rustup) on PATH"
  channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$src/rust-toolchain.toml" 2>/dev/null || true)"
  if [ -n "$channel" ] && command -v rustup >/dev/null; then
    rustup toolchain install "$channel" --profile minimal \
      --component rustfmt --component clippy --no-self-update
  fi
  local target
  target="$(build_target_dir)"
  (
    cd "$src"
    CARGO_TARGET_DIR="$target" cargo build --release --locked -p relmap
  )
  cp "$target/release/relmap" "$PLAN_BIN_DIR/relmap"
  if [ "$PLAN_MODE" = checkout ]; then
    adopt_cargo_target "$src" "$target"
  fi
}

# Where a checkout's relmap is built: the target directory relmap's own
# cargo tasks use in that checkout, once a run before this one has
# learned it (and the build cache has brought it back), so that the
# map's build action (relmap's `bins`) finds relmap built and builds
# only what it adds; else one of the action's own.
build_target_dir() {
  local record="$PLAN_BOOTSTRAP_TARGET/cargo-target" dir
  if [ "$PLAN_MODE" = checkout ] && [ -s "$record" ]; then
    dir="$(cat "$record")"
    case "$dir" in
      "$PLAN_STORE"/*)
        echo "$dir"
        return
        ;;
    esac
  fi
  echo "$PLAN_BOOTSTRAP_TARGET/build"
}

# Learn the target directory relmap's cargo tasks use in the checkout
# and record it for the next run. When this build went elsewhere and
# that directory holds nothing yet, the build moves there, so this run's
# relmap check builds nothing twice either. Only a directory in the
# store is taken: the build cache keeps the store, and nothing else.
adopt_cargo_target() {
  local root="$1" used="$2" dir
  dir="$(cd "$root" && RELMAP_STORE="$PLAN_STORE" "$PLAN_BIN_DIR/relmap" tools exec cargo -- \
    metadata --format-version 1 --no-deps 2>/dev/null |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')" || true
  case "$dir" in
    "$PLAN_STORE"/*) ;;
    *)
      echo "relmap names no cargo target directory in its store for $root; keeping the build where it is"
      return 0
      ;;
  esac
  if [ "$used" != "$dir" ] && { [ ! -e "$dir" ] || [ -z "$(ls -A "$dir")" ]; }; then
    mkdir -p "$(dirname "$dir")"
    rmdir "$dir" 2>/dev/null || true
    mv "$used" "$dir"
    echo "moved the build into relmap's cargo target directory $dir"
  fi
  mkdir -p "$PLAN_BOOTSTRAP_TARGET"
  echo "$dir" >"$PLAN_BOOTSTRAP_TARGET/cargo-target"
}

# A clone of the repository at the planned commit, with the history the
# presented version is read from. Blobless, so the history costs
# commits and trees only; the token stays in the clone's config while
# git may still fetch blobs, and is removed by forget_token.
clone_commit() {
  local dir="${RUNNER_TEMP:?}/relmap-ci/src"
  command rm -rf "$dir"
  git init -q "$dir"
  git -C "$dir" config http.extraheader "$(auth_header)"
  git -C "$dir" remote add origin "$(repo_url "$PLAN_REPOSITORY")"
  git -C "$dir" fetch -q --filter=blob:none --tags origin "$PLAN_COMMIT" ||
    fail "could not fetch $PLAN_COMMIT of $PLAN_REPOSITORY with the token given"
  git -C "$dir" checkout -q --detach "$PLAN_COMMIT"
  echo "$dir"
}

forget_token() {
  git -C "$1" config --unset-all http.extraheader 2>/dev/null || true
}

# The release a revision is exactly, if any: its workspace version when
# the tag of that version is its commit.
release_of() {
  local root="$1" version
  version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"
  [ -n "$version" ] || return 1
  [ "$(git -C "$root" rev-parse -q --verify "refs/tags/v$version^{commit}" 2>/dev/null)" = \
    "$(git -C "$root" rev-parse HEAD)" ] || return 1
  git -C "$root" diff --quiet HEAD || return 1
  echo "$version"
}

# What relmap presents for a build of root: what `relmap version` says
# there, else, where it cannot judge (a shallow history), the workspace
# version marked unknown.
presented_version() {
  local relmap="$1" root="$2" said
  if said="$(cd "$root" && "$relmap" version tools/relmap 2>/dev/null)" && [ -n "$said" ]; then
    echo "$said"
    return
  fi
  said="$("$relmap" --version)"
  warn "relmap version could not judge $root (is its history shallow?);" \
    "presenting ${said#relmap }+unknown"
  echo "${said#relmap }+unknown"
}

install_revision() {
  local root="$1" release
  if release="$(release_of "$root")" && (TRYING=1 install_release "$release"); then
    echo "$PLAN_COMMIT is release v$release: installed its archive"
  else
    [ -z "${release:-}" ] || warn "the archive of v$release for $PLAN_TARGET could not be had; building it"
    install_build "$root"
  fi
  chmod +x "$PLAN_BIN_DIR/relmap"
  presented_version "$PLAN_BIN_DIR/relmap" "$root" >"$PLAN_BIN_DIR/presented"
}

# What a build reads beside its sources: the action's own script, the
# toolchain and the relmap in use, then the blob ids of the build inputs.
# Equal fingerprints mean the same files built by the same tools.
build_fingerprint() {
  local dir="${INPUT_WORKING_DIRECTORY:-.}" specs line
  local -a inputs=()
  while IFS= read -r line; do inputs+=("$line"); done < <(trimmed_lines "${INPUT_BUILD_INPUTS:-}")
  [ "${#inputs[@]}" -gt 0 ] || return 1
  specs="$(git -C "$dir" ls-files --stage -- "${inputs[@]}")" || return 1
  [ -n "$specs" ] || return 1
  {
    echo "setup $(sha256_file "$GITHUB_ACTION_PATH/setup.sh")"
    echo "toolchain $(cd "$dir" && RUSTUP_AUTO_INSTALL=0 rustc -vV 2>/dev/null | sha256_stdin)"
    # A checkout's relmap is its sources, not its commit, which every
    # change moves; a release or another revision is its version or commit.
    if [ "$PLAN_MODE" = checkout ]; then
      echo "relmap checkout"
      git -C "$PLAN_ROOT" ls-files --stage -- Cargo.toml Cargo.lock rust-toolchain.toml map pkg tools
    else
      echo "relmap $PLAN_MODE ${INPUT_VERSION:-} $PLAN_COMMIT"
    fi
    echo "inputs"
    echo "$specs"
  } | sha256_stdin
}

# Each non-empty line of $1, trimmed.
trimmed_lines() {
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    [ -z "$line" ] || printf '%s\n' "$line"
  done <<<"$1"
}

# A file whose time is the epoch second $2, for find -newer.
stamp_at() {
  local file="$1" at="$2" when
  when="$(date -u -d "@$at" +%Y%m%d%H%M.%S 2>/dev/null || date -u -r "$at" +%Y%m%d%H%M.%S)"
  TZ=UTC touch -t "$when" "$file"
}

# The packages of the cargo workspaces the build inputs hold: the only
# units cargo judges by file times.
workspace_packages() {
  local dir="$1"
  git -C "$dir" ls-files -z -- 'Cargo.toml' '*/Cargo.toml' |
    (cd "$dir" && xargs -0 sed -n '/^\[package\]/,/^\[/s/^name *= *"\([^"]*\)".*/\1/p')
}

# Remove cargo's fingerprint of every unit of those packages that no run
# has built since the inputs last changed (its files all older than
# $1, an epoch second): cargo then builds it again instead of trusting
# it. What is left was built from the very inputs the record names.
prune_stale_units() {
  local since="$1" dir="${INPUT_WORKING_DIRECTORY:-.}" stamp fp unit name removed=0 ours
  ours=$'\n'"$(workspace_packages "$dir")"$'\n'
  stamp="$(mktemp)"
  stamp_at "$stamp" "$since"
  while IFS= read -r -d '' fp; do
    for unit in "$fp"/*/; do
      [ -d "$unit" ] || continue
      name="$(basename "$unit")"
      name="${name%-*}"
      case "$ours" in *$'\n'"$name"$'\n'*) ;; *) continue ;; esac
      if [ -z "$(find "$unit" -type f -newer "$stamp" -print -quit)" ]; then
        command rm -rf "$unit"
        removed=$((removed + 1))
      fi
    done
  done < <(find "$PLAN_STORE/v1/cache" "$PLAN_BOOTSTRAP_TARGET" -type d -name .fingerprint -print0 2>/dev/null)
  command rm -f "$stamp"
  echo "$removed unit(s) not built since the inputs last changed will be built again"
}

# A fresh checkout gives every file the time of the checkout, so cargo
# would rebuild every crate of the workspace even when the restored
# build caches hold them built from the very same files. The caches come
# with a record: the fingerprint they were built under, and the time
# since which every unit built is current for it. When this run's
# fingerprint is the record's, the units not built since then are
# dropped, every build input gets a time older than any build, and
# cargo reuses the rest; whatever this job's commands need that the
# caches lack is built. With any difference nothing is touched: cargo
# rebuilds what the checkout's new times reach, and the record starts
# over at this job's start. A job saves its caches only when it passes.
reuse_builds() {
  local record="$PLAN_BOOTSTRAP_TARGET/fingerprint" now started was="" since=""
  started="$(date -u +%s)"
  now="$(build_fingerprint)" || return 0
  if [ -s "$record" ]; then
    was="$(sed -n 1p "$record")"
    since="$(sed -n 2p "$record")"
  fi
  if [ "$was" = "$now" ] && [ -n "$since" ]; then
    prune_stale_units "$since"
    local dir="${INPUT_WORKING_DIRECTORY:-.}" line
    local -a inputs=()
    while IFS= read -r line; do inputs+=("$line"); done < <(trimmed_lines "$INPUT_BUILD_INPUTS")
    # Every input and every directory above one, since cargo reads a
    # directory's newest entry for a build script that watches it.
    (
      cd "$dir"
      git ls-files -z -- "${inputs[@]}" | xargs -0 touch -h -t 200001010000
      git ls-files -- "${inputs[@]}" |
        awk -F/ '{ p = ""; for (i = 1; i < NF; i++) { p = p (i > 1 ? "/" : "") $i; print p } }' |
        sort -u | tr '\n' '\0' | xargs -0 touch -h -t 200001010000 2>/dev/null || true
    )
    echo "the build inputs are those the cached builds were made from: cargo reuses them"
  else
    [ -z "$was" ] || echo "the build inputs differ from the cached builds': cargo rebuilds what they reach"
    since="$started"
  fi
  mkdir -p "$PLAN_BOOTSTRAP_TARGET"
  printf '%s\n%s\n' "$now" "$since" >"$record"
}

install() {
  local relmap="$PLAN_BIN_DIR/relmap" said presented
  if [ "${INPUT_CACHE:-true}" = true ]; then
    reuse_builds
  fi
  if [ -x "$relmap" ] && [ -s "$PLAN_BIN_DIR/presented" ]; then
    echo "relmap of $PLAN_BIN_KEY is in the tool cache"
  else
    case "$PLAN_MODE" in
      release)
        install_release "$INPUT_VERSION"
        echo "$INPUT_VERSION" >"$PLAN_BIN_DIR/presented"
        ;;
      checkout) install_revision "$PLAN_ROOT" ;;
      clone)
        local dir
        dir="$(clone_commit)"
        install_revision "$dir"
        forget_token "$dir"
        ;;
    esac
  fi
  chmod +x "$relmap"
  said="$("$relmap" --version)" || fail "the relmap installed does not run on $PLAN_TARGET"
  presented="$(cat "$PLAN_BIN_DIR/presented")"
  if [ "$PLAN_MODE" = release ] && [ "$said" != "relmap $INPUT_VERSION" ]; then
    fail "the archive of v$INPUT_VERSION holds a relmap that says: $said"
  fi
  echo "$PLAN_BIN_DIR" >>"$GITHUB_PATH"
  echo "RELMAP_STORE=$PLAN_STORE" >>"$GITHUB_ENV"
  echo "relmap $presented at $relmap; store $PLAN_STORE"
  out version "$presented"
  out base-version "${presented%%+*}"
  out released "$([ "$presented" = "${presented%%+*}" ] && echo true || echo false)"
  out path "$relmap"
}

case "${1:-}" in
  plan) plan ;;
  install) install ;;
  *) fail "usage: setup.sh plan|install" ;;
esac
