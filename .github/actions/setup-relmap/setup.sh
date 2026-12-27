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

# In a container job the checkout belongs to the runner's user, not the
# container's, and git refuses it as of dubious ownership. Trust that
# repository then, and only then, so a runner's global config is left
# alone. actions/checkout trusts it for its own process only.
trust_if_dubious() {
  local dir err top
  dir="$(cd "$1" 2>/dev/null && pwd)" || return 0
  err="$(git -C "$dir" rev-parse --git-dir 2>&1 >/dev/null)" && return 0
  case "$err" in
    *"dubious ownership"*) ;;
    *) return 0 ;;
  esac
  top="$(sed -n "s/.*dubious ownership in repository at '\(.*\)'.*/\1/p" <<<"$err")"
  git config --global --add safe.directory "${top:-$dir}"
  echo "trusting ${top:-$dir}: the checkout belongs to another user (a container job), so it is added to git's safe.directory"
}

# The header git sends the token in, as actions/checkout sends it.
auth_header() {
  printf 'AUTHORIZATION: basic %s' "$(printf 'x-access-token:%s' "$GH_TOKEN" | base64 | tr -d '\n')"
}

repo_url() {
  echo "${GITHUB_SERVER_URL:-https://github.com}/$1"
}

# The config key the token's header goes under: scoped to the
# repository's URL, so it outranks a header actions/checkout persists
# for the whole host, which git would otherwise send as well or instead.
# An empty value set first drops every header configured for that URL.
token_key() {
  echo "http.$(repo_url "$1").extraheader"
}

# git with the token as the only header sent to the repository $1,
# whatever the configs name; no config is written.
git_with_token() {
  local key
  key="$(token_key "$1")"
  shift
  git -c "$key=" -c "$key=$(auth_header)" "$@"
}

# The commit a ref of a remote repository names: a full hash as it is,
# else a tag (peeled) before a branch.
resolve_ref() {
  local repository="$1" ref="$2" refs sha
  if [[ "$ref" =~ ^[0-9a-f]{40}$ ]]; then
    echo "$ref"
    return
  fi
  refs="$(git_with_token "$repository" ls-remote "$(repo_url "$repository")" \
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

# A token given (not the default github.token) where the plan never
# needs one: the checkout's relmap is built from the checkout. A token
# that cannot read the repository is a mistake that would otherwise pass
# silently, so it is refused; a working one is left unused.
refuse_unusable_token() {
  local repository="$1" why
  why="the token given cannot read $repository; with the local action or source,"
  why="$why relmap is built from that checkout and needs no token, so leave token out or give one that reads $repository"
  [ -n "${GH_TOKEN:-}" ] || fail "token is given but empty (an unset secret?); leave it out, or set the secret"
  GIT_TERMINAL_PROMPT=0 git_with_token "$repository" ls-remote "$(repo_url "$repository")" HEAD \
    >/dev/null 2>&1 || fail "$why"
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
  trust_if_dubious "${GITHUB_ACTION_PATH:?}/../../.."
  [ -z "${INPUT_SOURCE:-}" ] || trust_if_dubious "$INPUT_SOURCE"
  trust_if_dubious "${INPUT_WORKING_DIRECTORY:-.}"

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
      [ "${INPUT_TOKEN_GIVEN:-false}" != true ] || refuse_unusable_token "$repository"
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
  mark_used "$target"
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

# Say that the store's cache directory $1 is in use now, as relmap says
# it: the time of the lock file beside it. A build cache brings back the
# time of the run that saved it, and relmap's upkeep, which the first
# `relmap tools exec` runs, removes a cache not used for 30 days.
mark_used() {
  case "$1" in
    "$PLAN_STORE"/*)
      mkdir -p "$1"
      touch "$1.lock"
      ;;
  esac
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
    # relmap itself is installed by now, so a build that cannot move
    # costs a later build its units and nothing else.
    if [ ! -d "$used" ]; then
      warn "the build directory $used is gone, removed since relmap was built in it;" \
        "relmap is installed, and cargo builds afresh in $dir"
    elif mv "$used" "$dir"; then
      echo "moved the build into relmap's cargo target directory $dir"
    else
      # What a move across filesystems copied before it failed is no
      # build cargo could go on from.
      command rm -rf "$dir"
      warn "the build could not move from $used to relmap's cargo target directory $dir;" \
        "relmap is installed, and cargo builds afresh there"
    fi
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
  git -C "$dir" config "$(token_key "$PLAN_REPOSITORY")" ""
  git -C "$dir" config --add "$(token_key "$PLAN_REPOSITORY")" "$(auth_header)"
  git -C "$dir" remote add origin "$(repo_url "$PLAN_REPOSITORY")"
  git -C "$dir" fetch -q --filter=blob:none --tags origin "$PLAN_COMMIT" ||
    fail "could not fetch $PLAN_COMMIT of $PLAN_REPOSITORY with the token given"
  git -C "$dir" checkout -q --detach "$PLAN_COMMIT"
  echo "$dir"
}

forget_token() {
  git -C "$1" config --unset-all "$(token_key "$PLAN_REPOSITORY")" 2>/dev/null || true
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

# What the record of the build inputs' times holds besides them: its
# format, the toolchain, and the relmap in use when that relmap is not
# built from the files the record lists. A record of another header is
# not read.
inputs_header() {
  local dir="${INPUT_WORKING_DIRECTORY:-.}"
  echo "record 2"
  echo "toolchain $(cd "$dir" && RUSTUP_AUTO_INSTALL=0 rustc -vV 2>/dev/null | sha256_stdin)"
  if [ "$PLAN_MODE" = checkout ]; then
    if same_repository "$PLAN_ROOT" "$dir"; then
      echo "relmap checkout here"
    else
      echo "relmap checkout $(git -C "$PLAN_ROOT" ls-files --stage -- Cargo.toml Cargo.lock rust-toolchain.toml map pkg tools | sha256_stdin)"
    fi
  else
    echo "relmap $PLAN_MODE ${INPUT_VERSION:-} $PLAN_COMMIT"
  fi
}

# Whether the directories $1 and $2 are in the same git work tree.
same_repository() {
  local a b
  a="$(git -C "$1" rev-parse --show-toplevel 2>/dev/null)" || return 1
  b="$(git -C "$2" rev-parse --show-toplevel 2>/dev/null)" || return 1
  [ "$a" = "$b" ]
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

# The epoch second $1 as touch -t takes it.
touch_stamp() {
  date -u -d "@$1" +%Y%m%d%H%M.%S 2>/dev/null || date -u -r "$1" +%Y%m%d%H%M.%S
}

# A fresh checkout gives every file the time of the checkout, so cargo
# would rebuild every crate of the workspace even when the restored
# build caches hold them built from the very same files. The caches come
# with a record of the build inputs: each tracked file's blob id and the
# time it took that content. Every input whose blob is the record's gets
# the record's time back; an input that is new or changed, and the
# directories above an input that is gone, get this job's start. cargo
# then judges each unit as on a machine that kept its checkout: a unit
# built after every input it reads is reused, the others are built
# again. A record of another header (format, toolchain, relmap) is not
# read, so every input takes this job's start and cargo rebuilds what
# reads them. A job saves its caches, the record with them, only when it
# passes.
reuse_builds() {
  local dir="${INPUT_WORKING_DIRECTORY:-.}" record="$PLAN_BOOTSTRAP_TARGET/inputs"
  local header now line work kept=0 changed=0 at
  local -a specs=()
  while IFS= read -r line; do specs+=("$line"); done < <(trimmed_lines "${INPUT_BUILD_INPUTS:-}")
  [ "${#specs[@]}" -gt 0 ] || return 0
  # relmap built from this very checkout reads its own sources too.
  if [ "$PLAN_MODE" = checkout ] && same_repository "$PLAN_ROOT" "$dir"; then
    specs+=(Cargo.toml Cargo.lock rust-toolchain.toml map pkg tools)
  fi
  now="$(date -u +%s)"
  header="$(inputs_header | sha256_stdin)"
  work="$(mktemp -d)"
  git -C "$dir" ls-files --stage -- "${specs[@]}" |
    awk -F'\t' '{ split($1, a, " "); print a[2] "\t" $2 }' >"$work/current"
  if [ -s "$record" ] && [ "$(sed -n 1p "$record")" = "header $header" ]; then
    sed 1d "$record" >"$work/recorded"
  else
    : >"$work/recorded"
  fi
  # The record to save ("blob time path") and the times to set ("time
  # path"), the directories' last: a directory takes the newest time of
  # the inputs under it, or this job's start when one it held is gone.
  awk -F'\t' -v now="$now" -v times="$work/times" -v counts="$work/counts" '
    function up(path, t,   n, i, p, parts) {
      n = split(path, parts, "/")
      p = ""
      for (i = 1; i < n; i++) {
        p = p (i > 1 ? "/" : "") parts[i]
        if (!(p in dirs) || dirs[p] < t) dirs[p] = t
      }
    }
    FILENAME == ARGV[1] { blob[$3] = $1; at[$3] = $2; next }
    {
      if (($2 in blob) && blob[$2] == $1) { t = at[$2]; kept++ } else { t = now; changed++ }
      seen[$2] = 1
      print $1 "\t" t "\t" $2
      print t "\t" $2 >times
      up($2, t)
    }
    END {
      for (p in blob) if (!(p in seen)) up(p, now)
      for (d in dirs) print dirs[d] "\t" d >times
      print kept + 0, changed + 0 >counts
    }
  ' "$work/recorded" "$work/current" >"$work/record"
  read -r kept changed <"$work/counts"
  # One touch per distinct time; a path git quotes (a tab or newline in
  # its name) is missed and keeps the checkout's time, which only
  # rebuilds what reads it.
  cut -f1 "$work/times" | sort -u | while IFS= read -r at; do
    awk -F'\t' -v t="$at" '$1 == t { print $2 }' "$work/times" | tr '\n' '\0' |
      (cd "$dir" && xargs -0 touch -h -t "$(touch_stamp "$at")" 2>/dev/null) || true
  done
  mkdir -p "$PLAN_BOOTSTRAP_TARGET"
  { echo "header $header"; cat "$work/record"; } >"$record"
  command rm -rf "$work"
  echo "build inputs: $kept as the cached builds read them, $changed new or changed since: cargo rebuilds what reads those"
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
