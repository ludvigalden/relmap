# shellcheck shell=bash disable=SC2034,SC2154
# What every release-* action's script shares: annotations, digests,
# version order, and reading one decision of `relmap decide --json`
# (schema 3). Sourced, never run; the script sets RELEASE_ACTION, its
# annotation title, and calls release_init first.
#
# Portable to the bash 3.2 macOS ships: no associative arrays, no
# mapfile, no ${var,,}.
#
# Its globals are shared with the sourcing script, which shellcheck
# does not see from here: hence SC2034 and SC2154 are off.

# A failure in a command substitution fails the assignment that holds
# it, where bash has the option (4.4 and later).
shopt -s inherit_errexit 2>/dev/null || true

# The target kinds decide names. A publisher handles one of them and
# leaves the others to theirs; a kind outside this list is reported
# and skipped, never guessed at.
KNOWN_KINDS="github-release homebrew-tap npm-registry oci-registry object-store"

fail() {
  echo "::error title=${RELEASE_ACTION:-release}::$*" >&2
  exit 1
}

warn() {
  echo "::warning title=${RELEASE_ACTION:-release}::$*" >&2
}

say() {
  echo "${RELEASE_ACTION:-release}: $*" >&2
}

out() {
  echo "$1=$2" >>"${GITHUB_OUTPUT:-/dev/null}"
}

# A step output that may span lines, between delimiters no line of it
# can be.
out_lines() {
  local delimiter
  delimiter="EOF_$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
  {
    echo "$1<<$delimiter"
    cat "$2"
    echo "$delimiter"
  } >>"${GITHUB_OUTPUT:-/dev/null}"
}

# A scratch directory for the script, removed when it exits.
release_init() {
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
}

sha256_of() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1"
  else
    shasum -a 256 "$1"
  fi | cut -d' ' -f1
}

# The npm registry's integrity string of a file: ssri's
# sha512-<base64>.
sha512_integrity() {
  printf 'sha512-%s\n' "$(openssl dgst -sha512 -binary "$1" | openssl base64 -A)"
}

# Semantic-version precedence, build metadata ignored: a version's sort
# key, or null for a string that is no version.
# shellcheck disable=SC2016
JQ_SEMVER='
def semver_key:
  sub("\\+.*$"; "")
  | if test("^[0-9]+\\.[0-9]+\\.[0-9]+(-[0-9A-Za-z.-]+)?$") then
      capture("^(?<c>[0-9]+\\.[0-9]+\\.[0-9]+)(-(?<p>.*))?$") as $m
      | [($m.c | split(".") | map(tonumber)),
        (if $m.p == null then [[2]]
          else [$m.p | split(".")[] | if test("^[0-9]+$") then [0, tonumber] else [1, .] end]
          end)]
    else null end;
'

# semver_cmp A B prints -1, 0 or 1, or "x" when either is no version.
semver_cmp() {
  jq -nr --arg a "$1" --arg b "$2" "$JQ_SEMVER"'
    ($a | semver_key) as $x | ($b | semver_key) as $y
    | if $x == null or $y == null then "x"
      elif $x < $y then -1 elif $x > $y then 1 else 0 end'
}

# The lines of stdin that are versions higher than $1.
semver_higher() {
  jq -Rr --arg v "$1" "$JQ_SEMVER"'
    ($v | semver_key) as $base
    | select((semver_key) as $k | $k != null and $k > $base)'
}

# Reads the decision in $1 into the globals the scripts use, refusing
# anything but a release or published decision with every field set.
decision_load() {
  decision="$1"
  jq -e 'type == "object" and (.decision == "release" or .decision == "published")' \
    >/dev/null 2>&1 <<<"$decision" ||
    fail "the release input is not a release or published decision of relmap decide"
  word="$(jq -r .decision <<<"$decision")"
  line="$(jq -r '.line // ""' <<<"$decision")"
  channel="$(jq -r '.channel // ""' <<<"$decision")"
  version="$(jq -r '.version // ""' <<<"$decision")"
  tag="$(jq -r '.tag // ""' <<<"$decision")"
  commit="$(jq -r '.build_commit // ""' <<<"$decision")"
  tag_message="$(jq -r '.tag_message // ""' <<<"$decision")"
  record="$(jq -r '.release // ""' <<<"$decision")"
  [ -n "$line" ] || fail "the release decision has no line"
  [ -n "$version" ] || fail "the release decision of $line has no version"
  [ -n "$tag" ] || fail "the release decision of $line $version has no tag"
  [ -n "$commit" ] || fail "the release decision of $line $version has no build_commit"
  [ -n "$tag_message" ] || fail "the release decision of $line $version has no tag_message"
  jq -e '.components | type == "array"' >/dev/null <<<"$decision" ||
    fail "the release decision of $line $version has no components"
  what="$line $version"
  # Every file of the release, all artifacts and platforms: the files
  # the tag's annotation lists.
  jq -r '[.components[].publish[].files[].name] | unique | .[]' <<<"$decision" |
    LC_ALL=C sort -u >"$work/release.names"
  # A release of no files (its artifacts are source tags, or name no
  # files) is its tag alone: release-mint and release-verify, which set
  # RELEASE_FILES_OPTIONAL, take one; a publisher has nothing to send.
  [ -s "$work/release.names" ] || [ -n "${RELEASE_FILES_OPTIONAL:-}" ] ||
    fail "the release decision of $what names no files"
  if grep -qxF SHA256SUMS "$work/release.names"; then
    fail "an artifact of $what names a file SHA256SUMS, which release-github writes"
  fi
}

# The artifacts in the decision's publishing order (`order`, then any
# it does not name), one JSON object a line, each with its component.
artifacts() {
  jq -c '(.order // []) as $order
    | [.components[] | .component as $c | .publish[] | . + {component: $c}]
    | sort_by((. as $a | $order | index($a.artifact)) // 1e9)[]' <<<"$decision"
}

# The distinct targets of the decision of kind $1 (every kind when
# empty), as a JSON array; $2, when given, keeps only those named so.
targets_of() {
  jq -c --arg kind "$1" --arg name "${2:-}" '
    [.components[].publish[].targets[]
    | select($kind == "" or .kind == $kind)
    | select($name == "" or .name == $name)] | unique_by(.name)' <<<"$decision"
}

# Warns once for each target whose kind no release action knows.
report_unknown_kinds() {
  local name kind
  targets_of "" | jq -r '.[] | "\(.name) \(.kind)"' | while read -r name kind; do
    case " $KNOWN_KINDS " in
      *" $kind "*) ;;
      *) warn "$what goes to the target $name of kind $kind, which no release action publishes: skipped" ;;
    esac
  done
}

# The names of the files of the artifacts that go to the target $1.
files_for_target() {
  jq -r --arg t "$1" '[.components[].publish[] | select(any(.targets[]; .name == $t))
    | .files[].name] | unique | .[]' <<<"$decision" | LC_ALL=C sort -u
}

# Fails unless the directory $1 holds a file (SHA256SUMS aside); $2 says
# what it should hold, in the message. actions/download-artifact
# succeeds with no files when its pattern matches no artifact, so an
# empty download is refused here, naming that cause.
dir_has_files() {
  local dir="$1" whatfor="$2"
  if [ -d "$dir" ] &&
    [ -n "$(find "$dir" -type f ! -path "$dir/SHA256SUMS" -print 2>/dev/null | head -n1)" ]; then
    return 0
  fi
  fail "$dir holds no files, and should hold $whatfor: a download step whose name or pattern matches no artifact succeeds with nothing; check that it matches the artifacts the build job uploaded"
}

# Holds the directory $1 to the names in the file $2: every one must be
# there, and nothing else but the names in the file $5 (by default $2)
# may be; a SHA256SUMS is ignored (release-github writes it). Writes the
# sha256sum lines of the names in $2, sorted by name, to $3; $4 says
# what the files are for, in the message.
files_check() {
  local dir="$1" names="$2" sums="$3" allowed="${5:-$2}" missing extra name
  [ -d "$dir" ] || fail "the files directory $dir does not exist"
  (cd "$dir" && find . -mindepth 1 -maxdepth 1 ! -name SHA256SUMS -print) |
    sed 's|^\./||' | LC_ALL=C sort >"$work/present"
  missing="$(comm -23 "$names" "$work/present" | tr '\n' ' ')"
  extra="$(comm -13 "$allowed" "$work/present" | tr '\n' ' ')"
  if [ -n "$missing" ] || [ -n "$extra" ]; then
    fail "$dir does not hold the files of $what${4:+ for $4}; missing: ${missing:-none}; unexpected: ${extra:-none}"
  fi
  while IFS= read -r name; do
    [ -f "$dir/$name" ] || fail "$dir/$name is not a regular file"
    printf '%s  %s\n' "$(sha256_of "$dir/$name")" "$name"
  done <"$names" >"$sums"
}

# The digest the line of a sha256sum list $2 gives the name $1.
sum_of() {
  awk -v n="$1" '{ f = $0; sub(/^[^ ]+  /, "", f); if (f == n) print $1 }' "$2"
}

# The lines of the sha256sum list $1 for the names in the file $2.
sums_for() {
  awk 'NR == FNR { want[$0] = 1; next }
    { f = $0; sub(/^[^ ]+  /, "", f); if (f in want) print }' "$2" "$1"
}
