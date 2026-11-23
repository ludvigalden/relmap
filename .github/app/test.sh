#!/usr/bin/env bash
# Drives create.sh through GitHub's manifest flow with curl in the
# browser's place and a fake gh: the page, a callback of another run, the
# callback of this one, and what is stored where. Needs curl, jq and
# python3; talks to nothing but 127.0.0.1.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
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

mkdir -p "$work/bin"
cat >"$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
# Records each call; answers the conversion and the account.
echo "$*" >>"$FAKE_LOG"
case "$*" in
"api user --jq .login") echo octocat ;;
"api -X POST app-manifests/the-code/conversions")
  jq -n '{id: 4242, slug: "relmap-octocat", html_url: "https://github.com/apps/relmap-octocat", pem: ("-----BEGIN FAKE PRIV" + "ATE KEY-----\nfake-app-key\n-----END FAKE PRIV" + "ATE KEY-----")}'
  ;;
"api -X POST app-manifests/"*) echo "gh: Not Found (HTTP 404)" >&2 && exit 1 ;;
"secret set"*) cat >>"$FAKE_SECRETS" ;;
"variable set"*) ;;
*) echo "fake gh: unexpected call: $*" >&2 && exit 1 ;;
esac
EOF
chmod +x "$work/bin/gh"
export FAKE_LOG="$work/gh.log" FAKE_SECRETS="$work/secrets"

# start ARGS...: runs create.sh in the background and waits for its page,
# served on $listen when set.
start() {
  : >"$FAKE_LOG"
  : >"$FAKE_SECRETS"
  PATH="$work/bin:$PATH" RELMAP_APP_CREATE_TIMEOUT=30 XDG_CONFIG_HOME="$work/config" \
    "$here/create.sh" --no-open --port "$port" "$@" >"$work/stdout" 2>"$work/stderr" &
  pid=$!
  for _ in $(seq 1 50); do
    curl -sf "http://${listen:-127.0.0.1:$port}/" >"$work/page" 2>/dev/null && return 0
    sleep 0.2
  done
  echo "create.sh never served its page:" && cat "$work/stderr"
  exit 1
}

# The page posts the manifest to GitHub with this run's state.
start --repo octocat/tern --repo octocat/gull
manifest="$(python3 -I -c 'import html,re,sys; print(html.unescape(re.search(r"name=\"manifest\" value=\"([^\"]*)\"", sys.stdin.read()).group(1)))' <"$work/page")"
state="$(sed -n 's/.*action="https:\/\/github.com\/settings\/apps\/new?state=\([0-9a-f]*\)".*/\1/p' "$work/page")"
check "the page posts to the account's new App form" [ "${#state}" = 32 ]
check "the manifest names the App after the account" [ "$(jq -r .name <<<"$manifest")" = relmap-octocat ]
check "GitHub sends the browser back to this run" [ "$(jq -r .redirect_url <<<"$manifest")" = "http://127.0.0.1:$port/callback" ]
check "the manifest asks for Contents and Workflows write" \
  [ "$(jq -r '.default_permissions | "\(.contents) \(.workflows)"' <<<"$manifest")" = "write write" ]

# Another run's answer is turned away, and the run keeps waiting.
status="$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/callback?code=the-code&state=0000")"
check "a callback with another state is refused" [ "$status" = 400 ]
check "and the run waits on" kill -0 "$pid"

curl -sf "http://127.0.0.1:$port/callback?code=the-code&state=$state" >/dev/null
code=0
wait "$pid" || code=$?
check "this run's callback finishes it (exit $code)" [ "$code" = 0 ]
check "it prints the App's slug" [ "$(cat "$work/stdout")" = relmap-octocat ]
key="$work/config/relmap/apps/relmap-octocat.pem"
check "the key is kept for its owner alone" [ "$(stat -c %a "$key" 2>/dev/null || stat -f %Lp "$key")" = 600 ]
# The eval expands the variables its single quotes hold for it.
# shellcheck disable=SC2016
check "both repositories get the ID" eval '[ "$(grep -c "^variable set RELMAP_APP_ID --repo octocat/\(tern\|gull\) --body 4242$" "$FAKE_LOG")" = 2 ]'
# The eval expands the variables its single quotes hold for it.
# shellcheck disable=SC2016
check "both repositories get the key" eval '[ "$(grep -c "^secret set RELMAP_APP_KEY --repo octocat/" "$FAKE_LOG")" = 2 ] && [ "$(grep -c "^fake-app-key$" "$FAKE_SECRETS")" = 2 ]'
check "it says where to install the App" grep -q "https://github.com/apps/relmap-octocat/installations/new" "$work/stderr"

# For an organization: its new App form and organization-wide settings.
port=$((port + 1))
start --org tern-org
check "the page posts to the organization's new App form" grep -q 'action="https://github.com/organizations/tern-org/settings/apps/new?state=' "$work/page"
state="$(sed -n 's/.*?state=\([0-9a-f]*\)".*/\1/p' "$work/page")"
curl -sf "http://127.0.0.1:$port/callback?code=the-code&state=$state" >/dev/null
code=0
wait "$pid" || code=$?
check "it finishes (exit $code)" [ "$code" = 0 ]
# The eval expands the variables its single quotes hold for it.
# shellcheck disable=SC2016
check "the organization gets the ID and the key for all its repositories" eval \
  'grep -q "^variable set RELMAP_APP_ID --org tern-org --visibility all --body 4242$" "$FAKE_LOG" && grep -q "^secret set RELMAP_APP_KEY --org tern-org --visibility all$" "$FAKE_LOG"'

# A code GitHub will not trade fails the run, storing nothing.
port=$((port + 1))
start --repo octocat/tern
state="$(sed -n 's/.*?state=\([0-9a-f]*\)".*/\1/p' "$work/page")"
curl -sf "http://127.0.0.1:$port/callback?code=spent&state=$state" >/dev/null
code=0
wait "$pid" || code=$?
check "a spent code fails the run (exit $code)" [ "$code" = 1 ]
# The eval expands the variables its single quotes hold for it.
# shellcheck disable=SC2016
check "and stores nothing" eval '! grep -q "set " "$FAKE_LOG"'

# A callback URL GitHub's answer would not reach is refused up front.
code=0
PATH="$work/bin:$PATH" XDG_CONFIG_HOME="$work/config" \
  "$here/create.sh" --no-open --callback-url https://example.invalid/cb >/dev/null 2>"$work/stderr" || code=$?
check "a callback URL not ending in /callback is refused (exit $code)" [ "$code" = 1 ]
check "and says why" grep -q "must end in /callback" "$work/stderr"

# Behind a tunnel: GitHub sends the browser to the given URL, while the
# callback still arrives on the listen address.
port=$((port + 1))
start --repo octocat/tern --callback-url https://example.invalid/callback
manifest="$(python3 -I -c 'import html,re,sys; print(html.unescape(re.search(r"name=\"manifest\" value=\"([^\"]*)\"", sys.stdin.read()).group(1)))' <"$work/page")"
check "the manifest sends the browser to the callback URL" [ "$(jq -r .redirect_url <<<"$manifest")" = https://example.invalid/callback ]
check "it prints the page under the callback URL" grep -q "https://example.invalid/" "$work/stderr"
state="$(sed -n 's/.*?state=\([0-9a-f]*\)".*/\1/p' "$work/page")"
curl -sf "http://127.0.0.1:$port/callback?code=the-code&state=$state" >/dev/null
code=0
wait "$pid" || code=$?
check "the forwarded callback finishes it (exit $code)" [ "$code" = 0 ]

# --listen chooses the address the page and the callback are served on.
port=$((port + 1))
other=$((port + 1))
listen="127.0.0.1:$other"
start --repo octocat/tern --listen "$listen"
manifest="$(python3 -I -c 'import html,re,sys; print(html.unescape(re.search(r"name=\"manifest\" value=\"([^\"]*)\"", sys.stdin.read()).group(1)))' <"$work/page")"
check "the page is served on the listen address" grep -q "Open http://$listen/" "$work/stderr"
check "GitHub sends the browser back there" [ "$(jq -r .redirect_url <<<"$manifest")" = "http://$listen/callback" ]
state="$(sed -n 's/.*?state=\([0-9a-f]*\)".*/\1/p' "$work/page")"
curl -sf "http://$listen/callback?code=the-code&state=$state" >/dev/null
code=0
wait "$pid" || code=$?
check "its callback finishes it (exit $code)" [ "$code" = 0 ]
unset listen

if [ "$failed" = 0 ]; then
  echo "every case passed"
else
  exit 1
fi
