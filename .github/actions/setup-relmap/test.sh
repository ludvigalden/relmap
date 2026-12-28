#!/usr/bin/env bash
# Runs setup.sh's token paths against a git server on 127.0.0.1 that
# reads a repository only with one token's header and refuses any
# request carrying another. Every case first persists a stale token's
# header for the server the way actions/checkout does, so a token given
# must win over it: the local action probing a token, a ref resolved, and
# a revision cloned and installed (with a fake cargo). Then runs its
# build of a checkout in a directory a build cache brought back, and of
# a release's commit checked out with its tag and without. Last, holds
# the actions other repositories use to pinned commits. Needs git and
# python3; talks to nothing but 127.0.0.1.
#
#   .github/actions/setup-relmap/test.sh
#
# Prints one line per case and exits nonzero when one fails.
#
# The cases are functions check calls, and the conditions it evals are
# single-quoted, expanded when it evals them.
# shellcheck disable=SC2016,SC2329
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# Physical, as git reports a checkout's top level.
work="$(cd "$(mktemp -d)" && pwd -P)"
trap 'kill "${pid:-}" 2>/dev/null || true; rm -rf "$work"' EXIT
failed=0
port=$((20000 + RANDOM % 20000))

check() {
  local what="$1"
  shift
  if "$@"; then
    echo "$what: ok"
  else
    echo "$what: FAIL"
    failed=1
  fi
}

# No config of this machine takes part; each case sets what it needs.
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
: >"$GIT_CONFIG_GLOBAL"
header() { printf 'AUTHORIZATION: basic %s' "$(printf 'x-access-token:%s' "$1" | base64 | tr -d '\n')"; }

# git http-backend behind a check of the Authorization headers: exactly
# the good token's, or 401.
cat >"$work/server.py" <<'EOF'
import http.server, os, subprocess, sys
port, root, good, ready = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def serve(self):
        if (self.headers.get_all("Authorization") or []) != [good]:
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="test"')
            self.end_headers()
            return
        path, _, query = self.path.partition("?")
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        env = dict(
            os.environ, GIT_PROJECT_ROOT=root, GIT_HTTP_EXPORT_ALL="1", PATH_INFO=path,
            QUERY_STRING=query, REQUEST_METHOD=self.command,
            CONTENT_TYPE=self.headers.get("Content-Type", ""), CONTENT_LENGTH=str(len(body)),
            GIT_PROTOCOL=self.headers.get("Git-Protocol", ""))
        out = subprocess.run(["git", "http-backend"], input=body, env=env, capture_output=True).stdout
        head, _, rest = out.partition(b"\r\n\r\n")
        self.send_response(200)
        for line in head.split(b"\r\n"):
            key, _, value = line.decode().partition(":")
            if key.lower() != "status":
                self.send_header(key.strip(), value.strip())
        self.end_headers()
        self.wfile.write(rest)
    do_GET = do_POST = serve
server = http.server.HTTPServer(("127.0.0.1", port), Handler)
open(ready, "w").close()
server.serve_forever()
EOF

# The served repository: a relmap-shaped tree on main.
git init -q --bare "$work/srv/o/r"
git -C "$work/srv/o/r" config uploadpack.allowFilter true
git -C "$work/srv/o/r" config uploadpack.allowAnySHA1InWant true
git init -q "$work/src"
mkdir -p "$work/src/tools/relmap"
echo '[workspace]' >"$work/src/Cargo.toml"
touch "$work/src/tools/relmap/.keep"
git -C "$work/src" add -A
git -C "$work/src" -c user.name=t -c user.email=t@t commit -q -m init
git -C "$work/src" push -q "$work/srv/o/r" HEAD:refs/heads/main
main="$(git -C "$work/src" rev-parse HEAD)"

python3 -I "$work/server.py" "$port" "$work/srv" "basic $(printf x-access-token:good | base64 | tr -d '\n')" "$work/ready" &
pid=$!
for _ in $(seq 50); do
  [ -e "$work/ready" ] && break
  sleep 0.1
done
[ -e "$work/ready" ] || { echo "the test server did not start" >&2; exit 2; }
export GITHUB_SERVER_URL="http://127.0.0.1:$port"

# The workspace a job checked out, with the header actions/checkout
# persists for the server, holding a token that reads nothing here; the
# local action's relmap checkout sits in it.
git init -q "$work/ws"
git -C "$work/ws" config "http.$GITHUB_SERVER_URL/.extraheader" "$(header stale)"
git init -q "$work/ws/relmap"
mkdir -p "$work/ws/relmap/.github/actions/setup-relmap"
git -C "$work/ws/relmap" -c user.name=t -c user.email=t@t commit -q --allow-empty -m init

export RUNNER_TEMP="$work/runner" GITHUB_OUTPUT="$work/output"
mkdir -p "$RUNNER_TEMP"
output() { sed -n "s/^$1=//p" "$GITHUB_OUTPUT" | tail -n 1; }

# setup.sh plan in the workspace, as the local action ($1 = token).
plan_local() {
  : >"$GITHUB_OUTPUT"
  (cd "$work/ws" && GH_TOKEN="$1" INPUT_TOKEN_GIVEN=true INPUT_REPOSITORY=o/r \
    GITHUB_ACTION_PATH="$work/ws/relmap/.github/actions/setup-relmap" \
    "$here/setup.sh" plan) >"$work/log" 2>&1
}
check "the local action takes a token that reads the repository over the persisted header" \
  plan_local good
check "and plans the checkout" eval '[ "$(output mode)" = checkout ]'
check "the local action still refuses a token that cannot read it" eval '! plan_local bad'
check "and says why" grep -q "the token given cannot read o/r" "$work/log"

# setup.sh plan in the workspace, with a ref of the repository.
plan_ref() {
  : >"$GITHUB_OUTPUT"
  (cd "$work/ws" && GH_TOKEN=good INPUT_REPOSITORY=o/r INPUT_REF=main \
    GITHUB_ACTION_PATH="$work/_actions/o/r/main/.github/actions/setup-relmap" \
    "$here/setup.sh" plan) >"$work/log" 2>&1
}
check "a ref resolves with the token over the persisted header" plan_ref
check "to the branch's commit" eval '[ "$(output mode)" = clone ] && [ "$(output commit)" = "$main" ]'

# The clone of that commit, with the stale header in the global config
# too, built by a cargo that writes a relmap script.
mkdir -p "$work/bin"
cat >"$work/bin/cargo" <<'EOF'
#!/usr/bin/env bash
mkdir -p "$CARGO_TARGET_DIR/release"
printf '#!/bin/sh\n[ "$1" = --version ] && echo "relmap 0.0.0" || echo 0.0.0+unknown.0\n' >"$CARGO_TARGET_DIR/release/relmap"
chmod +x "$CARGO_TARGET_DIR/release/relmap"
EOF
chmod +x "$work/bin/cargo"
git config --global "http.$GITHUB_SERVER_URL/.extraheader" "$(header stale)"
install_clone() {
  : >"$GITHUB_OUTPUT"
  (cd "$work/ws" && PATH="$work/bin:$PATH" GH_TOKEN=good INPUT_CACHE=false PLAN_MODE=clone \
    PLAN_REPOSITORY=o/r PLAN_COMMIT="$main" PLAN_TARGET=x86_64-unknown-linux-gnu \
    PLAN_BIN_DIR="$work/runner/bin" PLAN_STORE="$work/runner/store" \
    PLAN_BOOTSTRAP_TARGET="$work/runner/bootstrap" GITHUB_PATH="$work/path" GITHUB_ENV="$work/env" \
    "$here/setup.sh" install) >"$work/log" 2>&1
}
mkdir -p "$work/runner/bin"
check "a revision clones with the token over the persisted headers" install_clone
check "and installs the relmap built from it" eval '[ "$(output version)" = 0.0.0+unknown.0 ]'
check "and the clone keeps no token" \
  eval '! git -C "$RUNNER_TEMP/relmap-ci/src" config --local --get-regexp "extraheader" >/dev/null'

# A checkout built in the store's cargo target directory an earlier run
# recorded and the build cache brought back, by a cargo whose relmap does
# what the real one does here: `tools exec` first removes the caches
# whose lock is older than 30 days (relmap's own upkeep), then names the
# directory the checkout has now, made and still empty, which the build
# moves to.
cat >"$work/bin/cargo" <<'EOF'
#!/usr/bin/env bash
mkdir -p "$CARGO_TARGET_DIR/release"
touch "$CARGO_TARGET_DIR/release/built"
cat >"$CARGO_TARGET_DIR/release/relmap" <<'RELMAP'
#!/usr/bin/env bash
case "$1" in
  --version) echo "relmap 0.0.0" ;;
  tools)
    caches="$RELMAP_STORE/v1/cache/rust.cargo/target"
    find "$caches" -name '*.lock' -mtime +30 | while read -r lock; do rm -rf "${lock%.lock}"; done
    [ -z "${UPKEEP_TAKES:-}" ] || rm -rf "$UPKEEP_TAKES"
    mkdir -p "$caches/new"
    echo "{\"target_directory\":\"$caches/new\",\"version\":1}"
    ;;
  *) echo 0.0.0+unknown.0 ;;
esac
RELMAP
chmod +x "$CARGO_TARGET_DIR/release/relmap"
EOF
caches="$work/runner/store/v1/cache/rust.cargo/target"
# $1 is how many days ago the directory was last used; UPKEEP_TAKES names
# one the upkeep removes whatever its lock says.
install_checkout() {
  rm -rf "$work/runner/store" "$work/runner/bin" "$work/runner/bootstrap"
  mkdir -p "$caches/old/release" "$work/runner/bin" "$work/runner/bootstrap"
  echo "$caches/old" >"$work/runner/bootstrap/cargo-target"
  touch -t "$(date -u -d "@$(($(date +%s) - $1 * 86400))" +%Y%m%d%H%M 2>/dev/null ||
    date -u -r "$(($(date +%s) - $1 * 86400))" +%Y%m%d%H%M)" "$caches/old.lock"
  : >"$GITHUB_OUTPUT"
  (cd "$work/ws" && PATH="$work/bin:$PATH" GH_TOKEN=good INPUT_CACHE=false PLAN_MODE=checkout \
    PLAN_REPOSITORY=o/r PLAN_ROOT="$work/src" PLAN_COMMIT="$main" PLAN_TARGET=x86_64-unknown-linux-gnu \
    PLAN_BIN_DIR="$work/runner/bin" PLAN_STORE="$work/runner/store" \
    PLAN_BOOTSTRAP_TARGET="$work/runner/bootstrap" GITHUB_PATH="$work/path" GITHUB_ENV="$work/env" \
    "$here/setup.sh" install) >"$work/log" 2>&1
}
installed='[ "$(output version)" = 0.0.0+unknown.0 ] && [ "$(cat "$work/runner/bootstrap/cargo-target")" = "$caches/new" ]'
for days in 29 32; do
  check "a build in a directory last used $days days ago installs" install_checkout "$days"
  check "and is kept, in the directory relmap names" eval "$installed"' && [ -e "$caches/new/release/built" ]'
done
export UPKEEP_TAKES="$caches/old"
check "a build whose directory is gone installs too" install_checkout 1
check "and records the directory relmap names" eval "$installed"
check "and says what is lost" grep -q "::warning title=setup-relmap::.*$caches/old is gone" "$work/log"
unset UPKEEP_TAKES
# A move that breaks off halfway, as one across filesystems can.
cat >"$work/bin/mv" <<'EOF'
#!/usr/bin/env bash
mkdir -p "$2/release"
: >"$2/release/half"
exit 1
EOF
chmod +x "$work/bin/mv"
check "a build that cannot move installs too" install_checkout 1
check "and leaves no half of it where relmap builds" eval "$installed"' && [ ! -e "$caches/new" ]'
check "and says so" grep -q "::warning title=setup-relmap::the build could not move from $caches/old" "$work/log"
rm "$work/bin/mv"

# A release's commit checked out: its tag is what says it is a release.
# The archive is asked of an API that has none, so both end in a build.
printf '[workspace.package]\nversion = "1.2.3"\n' >>"$work/src/Cargo.toml"
git -C "$work/src" -c user.name=t -c user.email=t@t commit -q -a -m release
main="$(git -C "$work/src" rev-parse HEAD)"
export GITHUB_API_URL="http://127.0.0.1:$port"
check "a release's commit checked out without its tag installs" install_checkout 1
check "as a build, no release looked for" eval '! grep -q "v1\.2\.3" "$work/log"'
git -C "$work/src" tag v1.2.3
check "with its tag it installs" install_checkout 1
check "after asking for the release's archive" \
  grep -q "::warning title=setup-relmap::the archive of v1.2.3 for" "$work/log"
unset GITHUB_API_URL

# What a caller pins by naming relmap's commit: the actions of others
# that relmap's actions and reusable workflow use, each at a commit.
pinned() {
  python3 -I - "$here/../.." <<'EOF'
import pathlib, re, sys
root = pathlib.Path(sys.argv[1]).resolve()
files = sorted(root.glob("actions/**/action.y*ml"))
files += [path for path in sorted(root.glob("workflows/*.y*ml")) if "workflow_call:" in path.read_text()]
used = loose = 0
for path in files:
    for number, line in enumerate(path.read_text().splitlines(), 1):
        # Any spelling of the key counts; one the pattern below does not
        # know (a flow mapping, a value on the next line) is refused.
        named = re.match(r"[^#]*?\buses[\"']?\s*:(?!\S)\s*(.*)", line)
        if not named or named[1].startswith("./"):
            continue
        used += 1
        if not re.fullmatch(r"[\w.-]+(?:/[\w.-]+)+@[0-9a-f]{40} # v\d+(\.\d+)*", named[1]):
            loose += 1
            print(f"{path.relative_to(root)}:{number}: {named[1]} is not a full commit with its version in a comment")
sys.exit(1 if loose or not used else 0)
EOF
}
check "the actions others use name every action at a full commit" pinned

if [ "$failed" -ne 0 ]; then
  echo "--- the last case's output:" >&2
  cat "$work/log" >&2
fi
exit "$failed"
